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
pub fn shot(raw: &Raw) -> Option<Shot> {
    let picture = match raw {
        Raw::Png(bytes) => decoded(PngDecoder::new(Cursor::new(&bytes[..])).ok()?)?,
        Raw::Dib(bytes) => match as_expected(bytes) {
            Some(bytes) => decoded(BmpDecoder::new_without_file_header(Cursor::new(&bytes[..])).ok()?)?,
            None => decoded(BmpDecoder::new_without_file_header(Cursor::new(&bytes[..])).ok()?)?,
        },
        _ => return None,
    };
    shot_of(&picture)
}

/// The newer headers say in themselves which bits are red, green and blue. Some programs say it once more behind the header and some
/// don't, and the decoder counts on it. This puts it there if it isn't. And it takes out a list of colours, which even a picture that
/// needs none may have for old screens: the decoder would take it for the first dots.
fn as_expected(bytes: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let number = |at: usize| bytes.get(at..at + 4).map(|four| u32::from_le_bytes(four.try_into().unwrap()));
    let head = number(0).filter(|head| matches!(head, 40 | 108 | 124))? as usize;
    let masks = if number(16)? == 3 { bytes.get(40..52)? } else { &[] };
    let there = head == 40 || bytes.get(head..)?.starts_with(masks);
    let start = head + if there { masks.len() } else { 0 };
    let bits = u64::from(number(12)? >> 16);
    let dots = (u64::from(number(4)?) * bits).div_ceil(32) .saturating_mul(4 * u64::from(number(8)?.cast_signed().unsigned_abs()));
    // Some give a number but no list.
    let colours = Some(u64::from(number(32)?) * 4).filter(|list| bits >= 16 && dots.saturating_add(start as u64 + list) <= bytes.len() as u64).unwrap_or(0) as usize;
    if there && colours == 0 {
        return None;
    }
    let mut out = Zeroizing::new(Vec::with_capacity(bytes.len() + 12));
    for part in [&bytes[..head], masks, &bytes[start + colours..]] {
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
        return if scale == 1.0 { picture.clone() } else { imageops::thumbnail(picture, size(wide, scale), size(high, scale)) };
    }
    let scale = across.max(down).min(1.0);
    let part_wide = ((SMALL.0 as f32 / scale) as u32).clamp(1, wide);
    let part_high = ((2.0 * SMALL.1 as f32 / scale) as u32).clamp(1, high);
    let part = imageops::crop_imm(picture, (wide - part_wide) / 2, (high - part_high) / 2, part_wide, part_high).to_image();
    if scale == 1.0 { part } else { imageops::thumbnail(&part, size(part_wide, scale), size(part_high, scale)) }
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
        out.extend(line.chunks_exact(4).flat_map(|dot| [dot[2], dot[1], dot[0], dot[3]]));
    }
    out
}
