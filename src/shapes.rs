//! How text, files and pictures lie on the clipboard, there and back.

use crate::board::Raw;
use image::{DynamicImage, ImageDecoder, ImageFormat, Limits, RgbaImage, codecs::{bmp::BmpDecoder, png::{CompressionType, FilterType, PngDecoder, PngEncoder}}, imageops};
use sha2::{Digest, Sha256};
use std::io::Cursor;
use zeroize::Zeroizing;

const WIDEST: u32 = 16_384;
const MOST_DOTS: u64 = 50_000_000;
/// As a PNG.
pub const MOST_PNG: usize = 40 * 1024 * 1024;
/// The small one fills a row on a screen at 200%.
const SMALL: (u32, u32) = (576, 192);

/// Up to the nought at the end. Made with all its room at once: growing would leave pieces behind.
pub fn text(bytes: &[u8]) -> String {
    let units = || bytes.chunks_exact(2).map(|two| u16::from_le_bytes([two[0], two[1]])).take_while(|unit| *unit != 0);
    let letters = || char::decode_utf16(units()).map(|letter| letter.unwrap_or(char::REPLACEMENT_CHARACTER));
    let mut out = String::with_capacity(letters().map(char::len_utf8).sum());
    out.extend(letters());
    out
}

pub fn text_bytes(text: &str) -> Zeroizing<Vec<u8>> {
    let mut out = Zeroizing::new(Vec::with_capacity(text.len() * 2 + 2));
    for unit in text.encode_utf16().chain([0]) {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

/// What text looks like: a few lines that say where things are in it, and then the piece of a web page. It's kept as it is, up to the
/// nought at the end and with one there. None if it's something else.
pub fn style(bytes: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let long = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
    let has = |word: &[u8]| bytes[..long].windows(word.len()).take(1000).any(|there| there == word);
    if !bytes.starts_with(b"Version:") || !has(b"StartFragment:") || !has(b"EndFragment:") {
        return None;
    }
    let mut out = Zeroizing::new(Vec::with_capacity(long + 1));
    out.extend_from_slice(&bytes[..long]);
    out.push(0);
    Some(out)
}

/// What File Explorer copies: twenty bytes that say where the paths start and how they're written, and then the paths with a nought
/// after each.
pub fn files(bytes: &[u8]) -> Vec<String> {
    let number = |at: usize| bytes.get(at..at + 4).map(|four| u32::from_le_bytes(four.try_into().unwrap()));
    let (Some(start), Some(wide)) = (number(0), number(16)) else { return Vec::new() };
    let Some(rest) = bytes.get(start as usize..) else { return Vec::new() };
    if wide != 0 {
        let units: Vec<u16> = rest.chunks_exact(2).map(|two| u16::from_le_bytes([two[0], two[1]])).collect();
        units.split(|unit| *unit == 0).take_while(|path| !path.is_empty()).map(String::from_utf16_lossy).collect()
    } else {
        rest.split(|byte| *byte == 0).take_while(|path| !path.is_empty()).map(|path| String::from_utf8_lossy(path).into_owned()).collect()
    }
}

pub fn files_bytes(paths: &[String]) -> Vec<u8> {
    let mut out = [20u32, 0, 0, 0, 1].iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
    for path in paths {
        out.extend(path.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    }
    out.extend([0, 0]);
    out
}

/// A picture that's ready to be kept.
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    pub wide: u32,
    pub high: u32,
    pub png: Vec<u8>,
    pub small: Vec<u8>,
    /// Of its dots, so the same picture is known however it came.
    pub hash: String,
}

/// None if it isn't a picture after all, or far too big.
pub fn shot(raw: Raw) -> Option<Shot> {
    let picture = decode(&raw)?;
    // A whole screen is many megabytes, and what's next needs as much again.
    drop(raw);
    shot_of(&picture)
}

fn decode(raw: &Raw) -> Option<RgbaImage> {
    match raw {
        Raw::Png(bytes) => decoded(PngDecoder::new(Cursor::new(&bytes[..])).ok()?),
        Raw::Dib(bytes) => usual(bytes).or_else(|| decode_dib(bytes)),
        _ => None,
    }
}

/// Any of the many kinds there are.
fn decode_dib(bytes: &[u8]) -> Option<RgbaImage> {
    let better = as_expected(bytes);
    decoded(BmpDecoder::new_without_file_header(Cursor::new(better.as_ref().map_or(bytes, |better| &better[..]))).ok()?)
}

/// The kind that nearly every program copies, and Windows for a picture of the screen: four bytes a dot, blue first. The decoder takes
/// ten times as long for the same. None if it's anything else, or doesn't look right.
fn usual(bytes: &[u8]) -> Option<RgbaImage> {
    let Layout { head, dots, start, .. } = layout(bytes)?;
    let number = |at: usize| bytes.get(at..at + 4).map(|four| u32::from_le_bytes(four.try_into().unwrap()));
    let (wide, high, kind) = (number(4)?, number(8)?.cast_signed(), number(16)?);
    let (lines, down) = (high.unsigned_abs(), high < 0);
    if number(12)? != 1 | 32 << 16 || !(1..=WIDEST).contains(&wide) || !(1..=WIDEST).contains(&lines) || u64::from(wide) * u64::from(lines) > MOST_DOTS {
        return None;
    }
    // Only the newer headers can say that there's more to a dot than its colour.
    let solid = match kind {
        0 => false,
        3 if [number(40)?, number(44)?, number(48)?] == [0xFF_0000, 0xFF00, 0xFF] => match if head == 40 { 0 } else { number(52)? } {
            0 => false,
            0xFF00_0000 => true,
            _ => return None,
        },
        _ => return None,
    };
    let from = bytes.get(start..start.checked_add(dots)?)?;
    let long = wide as usize * 4;
    let mut out = vec![0; dots];
    let mut any = 0;
    let turn = |(to, from): (&mut [u8], &[u8])| {
        for (to, from) in to.as_chunks_mut::<4>().0.iter_mut().zip(from.as_chunks::<4>().0) {
            let dot = u32::from_le_bytes(*from);
            any |= dot;
            *to = (dot & 0xFF00_FF00 | dot >> 16 & 0xFF | (dot & 0xFF) << 16).to_le_bytes();
        }
    };
    if down { out.chunks_exact_mut(long).zip(from.chunks_exact(long)).for_each(turn) } else { out.chunks_exact_mut(long).zip(from.chunks_exact(long).rev()).for_each(turn) }
    // Many programs leave how solid each dot is at nought and mean that it's there.
    if !solid || any >> 24 == 0 {
        out.as_chunks_mut::<4>().0.iter_mut().for_each(|dot| dot[3] = 255);
    }
    RgbaImage::from_raw(wide, lines, out)
}

/// Where things are in it, in bytes.
struct Layout<'a> {
    head: usize,
    masks: &'a [u8],
    /// The masks are behind the header, or in it if it's an old one.
    there: bool,
    /// A list of colours that nothing needs.
    colours: usize,
    dots: usize,
    /// Where the dots begin.
    start: usize,
}

/// The newer headers say in themselves which bits are red, green and blue. Some programs say it once more behind the header and some
/// don't. And even a picture that needs none may have a list of colours for old screens.
fn layout(bytes: &[u8]) -> Option<Layout<'_>> {
    let number = |at: usize| bytes.get(at..at + 4).map(|four| u32::from_le_bytes(four.try_into().unwrap()));
    let head = number(0).filter(|head| matches!(head, 40 | 108 | 124))? as usize;
    let masks = if number(16)? == 3 { bytes.get(40..52)? } else { &[] };
    let there = head == 40 || bytes.get(head..)?.starts_with(masks);
    let start = head + if there { masks.len() } else { 0 };
    let bits = u64::from(number(12)? >> 16);
    let dots = (u64::from(number(4)?) * bits).div_ceil(32).saturating_mul(4 * u64::from(number(8)?.cast_signed().unsigned_abs()));
    // Some give a number but no list.
    let colours = Some(u64::from(number(32)?) * 4).filter(|list| bits >= 16 && dots.saturating_add(start as u64 + list) <= bytes.len() as u64).unwrap_or(0) as usize;
    Some(Layout { head, masks, there, colours, dots: dots as usize, start: start + colours })
}

/// The decoder counts on the masks being behind the header, so this puts them there if they aren't. And it takes out the list of colours,
/// which the decoder would take for the first dots.
fn as_expected(bytes: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let Layout { head, masks, there, colours, start, .. } = layout(bytes)?;
    if there && colours == 0 {
        return None;
    }
    let mut out = Zeroizing::new(Vec::with_capacity(bytes.len() + 12));
    for part in [&bytes[..head], masks, &bytes[start..]] {
        out.extend_from_slice(part);
    }
    Some(out)
}

pub fn shot_of(picture: &RgbaImage) -> Option<Shot> {
    let (wide, high) = picture.dimensions();
    let png = png(picture)?;
    let mut hash = Sha256::new();
    hash.update(wide.to_le_bytes());
    hash.update(picture.as_raw());
    let hash = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    (png.len() <= MOST_PNG).then_some(())?;
    Some(Shot { wide, high, png, small: self::png(&small(picture))?, hash })
}

fn decoded(mut decoder: impl ImageDecoder) -> Option<RgbaImage> {
    let (wide, high) = decoder.dimensions();
    if wide == 0 || high == 0 || wide > WIDEST || high > WIDEST || u64::from(wide) * u64::from(high) > MOST_DOTS {
        return None;
    }
    let mut limits = Limits::default();
    limits.max_alloc = Some(512 * 1024 * 1024);
    decoder.set_limits(limits).ok()?;
    let mut picture = DynamicImage::from_decoder(decoder).ok()?.into_rgba8();
    // Many programs leave how solid each dot is at nought and mean that it's there.
    if picture.pixels().all(|dot| dot[3] == 0) {
        picture.pixels_mut().for_each(|dot| dot[3] = 255);
    }
    Some(picture)
}

fn png(picture: &RgbaImage) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    picture.write_with_encoder(PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Adaptive)).ok()?;
    Some(out)
}

/// Fills a row, with the middle of what's too high or too wide for that. Never bigger than it was. One that couldn't fill a row is
/// whole instead.
fn small(picture: &RgbaImage) -> RgbaImage {
    let (wide, high) = picture.dimensions();
    let (across, down) = (SMALL.0 as f32 / wide as f32, SMALL.1 as f32 / high as f32);
    let size = |long: u32, scale: f32| ((long as f32 * scale).round() as u32).max(1);
    if wide < SMALL.0 / 2 || high < SMALL.1 / 2 {
        let scale = across.min(down).min(1.0);
        return smaller(picture, (0, 0, wide, high), (size(wide, scale), size(high, scale)));
    }
    let scale = across.max(down).min(1.0);
    let part_wide = ((SMALL.0 as f32 / scale) as u32).clamp(1, wide);
    let part_high = ((2.0 * SMALL.1 as f32 / scale) as u32).clamp(1, high);
    let part = ((wide - part_wide) / 2, (high - part_high) / 2, part_wide, part_high);
    smaller(picture, part, if scale == 1.0 { (part_wide, part_high) } else { (size(part_wide, scale), size(part_high, scale)) })
}

/// This part of a picture, from the left, from the top, how wide and how high, in another size. Each dot is what the ones it stands for
/// are on average. The same as `imageops::thumbnail` gives, to the last bit, in a tenth of the time.
pub fn smaller(picture: &RgbaImage, (left, top, wide, high): (u32, u32, u32, u32), to: (u32, u32)) -> RgbaImage {
    let part = || imageops::crop_imm(picture, left, top, wide, high);
    if to == (wide, high) {
        return part().to_image();
    }
    // From where to where each dot reaches, down one side.
    let steps = |long: u32, to: u32| -> Vec<(usize, usize)> {
        let ratio = long as f32 / to as f32;
        let ends = |at: u32| (at as f32 * ratio, at as f32 * ratio + ratio);
        (0..to).map(ends).map(|(from, end)| ((from.ceil() as u32).min(long - 1), end.ceil() as u32)).map(|(from, end)| (from as usize, end.clamp(from, long) as usize)).collect()
    };
    let (across, down) = (steps(wide, to.0), steps(high, to.1));
    // Made bigger, some have no dot of their own.
    if across.iter().chain(&down).any(|(from, end)| from == end) {
        return imageops::thumbnail(&*part(), to.0, to.1);
    }
    let line = picture.width() as usize * 4;
    let mut out = Vec::with_capacity(across.len() * down.len() * 4);
    // Two of a dot's four parts in each number, which is twice as fast as one by one.
    let mut sums = vec![[0u64; 2]; across.len()];
    let two = |dot: u32| u64::from(dot & 0xFF) | u64::from(dot & 0xFF_0000) << 16;
    for (from, end) in down {
        sums.fill([0; 2]);
        for y in from..end {
            let dots = &picture.as_raw()[(top as usize + y) * line..][left as usize * 4..][..wide as usize * 4];
            let dots = dots.as_chunks::<4>().0;
            for (sum, (from, end)) in sums.iter_mut().zip(&across) {
                for dot in &dots[*from..*end] {
                    let dot = u32::from_le_bytes(*dot);
                    sum[0] += two(dot);
                    sum[1] += two(dot >> 8);
                }
            }
        }
        for (sum, (left, right)) in sums.iter().zip(&across) {
            let many = ((right - left) * (end - from)) as u32;
            out.extend([sum[0] as u32, sum[1] as u32, (sum[0] >> 32) as u32, (sum[1] >> 32) as u32].map(|sum| ((sum + many / 2) / many) as u8));
        }
    }
    RgbaImage::from_raw(to.0, to.1, out).expect("as many dots as that needs")
}

pub fn picture(png: &[u8]) -> Option<RgbaImage> {
    Some(image::load_from_memory_with_format(png, ImageFormat::Png).ok()?.into_rgba8())
}

/// The way every program understands pictures: from the bottom up, blue first.
pub fn dib_v5(picture: &RgbaImage) -> Vec<u8> {
    let (wide, high) = picture.dimensions();
    let size = wide * high * 4;
    let mut out = Vec::with_capacity(124 + size as usize);
    for number in [124, wide, high, 1 | 32 << 16, 3, size, 0, 0, 0, 0, 0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000, 0x7352_4742u32] {
        out.extend(number.to_le_bytes());
    }
    // The colours' ends and curves don't count with sRGB. After them comes what the picture is for: 4 is pictures.
    out.resize(108, 0);
    out.extend(4u32.to_le_bytes());
    out.resize(124, 0);
    for line in picture.as_raw().chunks_exact(wide as usize * 4).rev() {
        out.extend_from_slice(line);
    }
    out[124..].as_chunks_mut::<4>().0.iter_mut().for_each(|dot| dot.swap(0, 2));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Always the same ones.
    fn dice(mut at: u32) -> impl FnMut() -> u32 {
        move || {
            at ^= at << 13;
            at ^= at >> 17;
            at ^= at << 5;
            at
        }
    }

    #[test]
    fn the_quick_way_sees_the_same_picture_as_the_decoder() {
        let mut dice = dice(7);
        let mut quick = 0;
        for at in 0..4000 {
            let (wide, high) = (dice() % 6 + 1, dice() % 6 + 1);
            let head = [40, 108, 124][at % 3];
            let bits = if dice() % 8 == 0 { 24 } else { 32 };
            let kind = if bits == 32 && dice() % 2 == 0 { 3 } else { 0 };
            let mut bytes: Vec<u8> = [head, wide, if dice() % 2 == 0 { high } else { high.wrapping_neg() }, 1 | bits << 16, kind, 0, 0, 0, if dice() % 4 == 0 { 3 } else { 0 }, 0].iter().flat_map(|n| n.to_le_bytes()).collect();
            bytes.resize(head as usize, 0);
            let masks: Vec<u8> = if dice() % 5 == 0 { [0xFFu32, 0xFF00, 0xFF_0000] } else { [0xFF_0000u32, 0xFF00, 0xFF] }.iter().flat_map(|n| n.to_le_bytes()).collect();
            if kind == 3 && head > 40 {
                bytes[40..52].copy_from_slice(&masks);
                bytes[52..56].copy_from_slice(&[0, 0xFF00_0000u32, 0xFF][dice() as usize % 3].to_le_bytes());
            }
            if kind == 3 && (head == 40 || dice() % 2 == 0) {
                bytes.extend(&masks);
            }
            let solid = dice() % 3;
            for dot in 0..wide * high {
                bytes.extend(dice().to_le_bytes());
                if solid == 0 || solid == 1 && dot > 0 {
                    *bytes.last_mut().unwrap() = 0;
                }
            }
            match dice() % 8 {
                0 => bytes.extend([9; 12]),
                1 => bytes.truncate(bytes.len() - dice() as usize % 20),
                _ => {}
            }
            if let Some(found) = usual(&bytes) {
                quick += 1;
                assert_eq!(Some(found), decode_dib(&bytes), "{at}: {bytes:?}");
            }
        }
        assert!(quick > 1500, "only {quick} went the quick way");
    }

    #[test]
    fn smaller_is_the_same_as_the_library_makes_it() {
        let mut dice = dice(3);
        let picture = RgbaImage::from_fn(97, 61, |_, _| image::Rgba(dice().to_le_bytes()));
        for _ in 0..400 {
            let (left, top) = (dice() % 97, dice() % 61);
            let (wide, high) = (dice() % (97 - left) + 1, dice() % (61 - top) + 1);
            // Now and then it's made bigger, one way or both.
            let to = (dice() % (wide + 3) + 1, dice() % (high + 3) + 1);
            let part = imageops::crop_imm(&picture, left, top, wide, high).to_image();
            assert_eq!(smaller(&picture, (left, top, wide, high), to), imageops::thumbnail(&part, to.0, to.1), "{left} {top} {wide} {high} {to:?}");
        }
    }
}
