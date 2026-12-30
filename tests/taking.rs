//! Which copies are kept, on a made-up clipboard.
mod common;

use clips::{
    board::{Around, Format, Fronts, LATELY, MOST_TEXT, Memory, Raw, Rules, Skip, Taken, Who, take, wait},
    clip::{Body, Source, ago, hsl, is_colour, is_link, rgb},
    shapes,
};
use common::app;

const ME: &str = "clips.exe";

fn board(all: &[(Format, &[u8])], owner: Who) -> Memory {
    let board = Memory::default();
    {
        let mut inside = board.0.lock().unwrap();
        inside.all = all.iter().map(|(format, bytes)| (*format, bytes.to_vec())).collect();
        inside.owner = owner;
    }
    board
}

fn text(words: &str) -> Vec<u8> {
    shapes::text_bytes(words).to_vec()
}

fn notes() -> Who {
    Who::App(app("Notes"))
}

/// Also makes sure that nothing of a skipped copy was read, apart from the mark that says whether it may be.
fn left_alone(all: &[(Format, &[u8])], owner: Who, lately: &[Who], why: Skip) {
    let mut board = board(all, owner);
    assert_eq!(take(&mut board, &Rules::default(), lately, ME), Err(why));
    let read = board.0.lock().unwrap().read.clone();
    assert!(read.iter().all(|format| *format == Format::MayKeep), "{read:?} was read");
}

#[test]
fn an_ordinary_copy_is_taken_with_its_program() {
    let mut board = board(&[(Format::Text, &text("Hello"))], notes());
    let taken = take(&mut board, &Rules::default(), &[Who::App(app("Browser"))], ME).unwrap();
    assert_eq!(taken, Taken { raw: Raw::Text("Hello".into()), source: app("Notes") });
}

#[test]
fn without_an_owner_it_is_from_whoever_is_in_front() {
    let mut board = board(&[(Format::Text, &text("Hello"))], Who::Nobody);
    assert_eq!(take(&mut board, &Rules::default(), &[app("Old"), app("Browser")].map(Who::App), ME).unwrap().source, app("Browser"));
}

#[test]
fn every_mark_that_says_private_is_kept_to() {
    let words = text("made-up secret");
    for mark in [Format::NoMonitor, Format::NoViewer] {
        for value in [&[0u8, 0, 0, 0][..], &[1, 0, 0, 0], &[]] {
            left_alone(&[(mark, value), (Format::Text, &words)], notes(), &[notes()], Skip::Private);
            left_alone(&[(Format::Text, &words), (mark, value)], notes(), &[notes()], Skip::Private);
        }
    }
    left_alone(&[(Format::MayKeep, &[0; 4]), (Format::Text, &words)], notes(), &[notes()], Skip::Private);
    // One that says it may be kept.
    let mut board = board(&[(Format::MayKeep, &[1, 0, 0, 0]), (Format::Text, &words)], notes());
    assert!(take(&mut board, &Rules::default(), &[notes()], ME).is_ok());
}

#[test]
fn what_cannot_be_found_out_counts_as_private() {
    let words = text("made-up secret");
    // The mark is there, but what it says can't be read.
    left_alone(&[(Format::MayKeep, &[0, 0]), (Format::Text, &words)], notes(), &[notes()], Skip::Unsure);
    left_alone(&[(Format::MayKeep, &[]), (Format::Text, &words)], notes(), &[notes()], Skip::Unsure);
    left_alone(&[(Format::MayKeep, &[1; 80]), (Format::Text, &words)], notes(), &[notes()], Skip::Unsure);
    left_alone(&[(Format::Text, &words)], Who::Unknown, &[notes()], Skip::Unsure);
    left_alone(&[(Format::Text, &words)], notes(), &[Who::Unknown], Skip::Unsure);
    left_alone(&[(Format::Text, &words)], notes(), &[Who::Unknown, notes()], Skip::Unsure);
    left_alone(&[(Format::Text, &words)], notes(), &[Who::Nobody], Skip::Unsure);
    left_alone(&[(Format::Text, &words)], notes(), &[], Skip::Unsure);
    let mut board = board(&[(Format::Text, &words)], notes());
    board.0.lock().unwrap().broken = true;
    assert_eq!(take(&mut board, &Rules::default(), &[notes()], ME), Err(Skip::Unsure));
    assert!(board.0.lock().unwrap().read.is_empty());
}

#[test]
fn nothing_from_stash_or_swap_is_ever_taken() {
    let words = text("made-up name");
    let renamed = Source { name: "Stash".into(), path: "C:\\Made up\\something else.exe".into() };
    let loud = Source { name: String::new(), path: "C:\\Made up\\STASH.EXE".into() };
    for keeper in [app("Stash"), app("Swap"), renamed, loud].map(Who::App) {
        left_alone(&[(Format::Text, &words)], keeper.clone(), &[notes()], Skip::Ignored);
        // Stash copies names without a mark and without saying whose they are.
        left_alone(&[(Format::Text, &words)], Who::Nobody, &[keeper.clone()], Skip::Ignored);
        // And its popup may be gone by the time anyone looks.
        left_alone(&[(Format::Text, &words)], Who::Nobody, &[keeper, notes()], Skip::Ignored);
    }
}

#[test]
fn someone_in_front_counts_for_a_while_after() {
    let mut fronts = Fronts::default();
    fronts.came(Who::App(app("Stash")), 1_000);
    // However long it was there, it counts until a while after someone else came.
    fronts.came(notes(), 900_000);
    assert_eq!(fronts.lately(900_000 + LATELY, 0).len(), 2);
    assert_eq!(fronts.lately(900_001 + LATELY, 0), [notes()]);
    assert_eq!(fronts.lately(90_000_000, 0), [notes()], "whoever is there now always counts");
}

#[test]
fn a_copy_that_can_only_be_looked_at_late_is_still_whose_it_was() {
    let words = text("Hello");
    let from = |lately: &[Who]| take(&mut board(&[(Format::Text, &words)], Who::Nobody), &Rules::default(), lately, ME).map(|taken| taken.source);
    let browser = || Who::App(app("Browser"));
    // Someone else has come to the front meanwhile, or Clips itself was opened.
    let mut around = Around::default();
    around.look(vec![notes()], notes());
    assert_eq!(from(&around.look(vec![notes(), browser()], browser())), Ok(app("Notes")));
    assert_eq!(from(&around.look(vec![browser(), Who::App(app("Clips"))], Who::App(app("Clips")))), Ok(app("Notes")));
    assert_eq!(from(&around.look(vec![Who::Nobody], Who::Nobody)), Ok(app("Notes")));
    // Whoever keeps secrets counts, before it and after it.
    around.look(vec![], Who::App(app("Stash")));
    assert_eq!(from(&around.look(vec![browser()], browser())), Err(Skip::Ignored));
    let mut around = Around::default();
    around.look(vec![Who::App(app("Stash")), notes()], notes());
    assert_eq!(from(&around.look(vec![notes()], notes())), Err(Skip::Ignored), "it's too long ago for those that are in front, but not for this copy");
    // It wasn't known whose it was.
    let mut around = Around::default();
    around.look(vec![], Who::Nobody);
    assert_eq!(from(&around.look(vec![notes()], notes())), Err(Skip::Unsure));
}

#[test]
fn another_programs_copy_is_left_alone_near_a_secret_keeper_and_said_so() {
    let words = text("Hello");
    let stash = || Who::App(app("Stash"));
    // It's known to be from Notes, but Stash was there just before.
    left_alone(&[(Format::Text, &words)], notes(), &[stash(), notes()], Skip::Near("Stash"));
    left_alone(&[(Format::Text, &words)], notes(), &[Who::App(app("Swap")), notes()], Skip::Near("Swap"));
    // Nobody said whose it is, or it's from Stash: whoever did that knows why it isn't here.
    left_alone(&[(Format::Text, &words)], Who::Nobody, &[stash(), notes()], Skip::Ignored);
    left_alone(&[(Format::Text, &words)], stash(), &[notes()], Skip::Ignored);
    left_alone(&[(Format::Text, &words)], notes(), &[notes(), stash()], Skip::Ignored);
    assert_eq!(Skip::Near("Stash").news().as_deref(), Some("Stash was open. Copy it again"));
    for quiet in [Skip::Private, Skip::Ignored, Skip::Ours, Skip::Nothing] {
        assert_eq!(quiet.news(), None);
    }
}

#[test]
fn someone_named_twice_is_there_once() {
    let mut fronts = Fronts::default();
    for now in [0, 500, 900] {
        fronts.came(Who::App(app("Stash")), now);
    }
    fronts.came(notes(), 1000);
    fronts.came(notes(), 1500);
    assert_eq!(fronts.lately(1000 + LATELY, 0).len(), 2);
    assert_eq!(fronts.lately(1001 + LATELY, 0), [notes()], "it left when Notes came, not when that was said again");
}

#[test]
fn a_busy_clipboard_is_waited_for_but_not_for_ever() {
    let (mut gone, mut tries) = (40u64, 0);
    while let Some(next) = wait(tries, gone) {
        (gone, tries) = (gone + u64::from(next), tries + 1);
    }
    assert!((30_000..32_000).contains(&gone) && tries < 40, "{gone} ms, {tries} looks");
}

#[test]
fn ignored_programs_and_a_pause_are_kept_to() {
    let words = text("Hello");
    let rules = Rules { ignore: ["notes.exe".to_owned()].into(), ..Default::default() };
    let mut there = board(&[(Format::Text, &words)], notes());
    assert_eq!(take(&mut there, &rules, &[Who::App(app("Browser"))], ME), Err(Skip::Ignored));
    assert_eq!(take(&mut there, &Rules { paused: true, ..Default::default() }, &[notes()], ME), Err(Skip::Ignored));
    assert!(there.0.lock().unwrap().read.is_empty());
}

#[test]
fn its_own_copies_do_not_come_back() {
    let words = text("Hello");
    left_alone(&[(Format::Ours, &[1]), (Format::Text, &words)], Who::Nobody, &[notes()], Skip::Ours);
    // Copied out of its own search box.
    left_alone(&[(Format::Text, &words)], Who::Nobody, &[Who::App(app("Clips"))], Skip::Ours);
}

#[test]
fn a_busy_or_empty_clipboard_is_no_trouble() {
    let mut there = board(&[], notes());
    assert_eq!(take(&mut there, &Rules::default(), &[notes()], ME), Err(Skip::Nothing));
    there.0.lock().unwrap().busy = true;
    assert_eq!(take(&mut there, &Rules::default(), &[notes()], ME), Err(Skip::Busy));
    let mut blank = board(&[(Format::Text, &text(" \r\n\t")), (Format::Other(7), b"x")], notes());
    assert_eq!(take(&mut blank, &Rules::default(), &[notes()], ME), Err(Skip::Nothing));
}

#[test]
fn far_too_much_is_left_alone() {
    let mut there = board(&[(Format::Text, &text(&"x".repeat(MOST_TEXT + 1)))], notes());
    assert_eq!(take(&mut there, &Rules::default(), &[notes()], ME), Err(Skip::TooBig));
    let mut there = board(&[(Format::Text, &text(&"x".repeat(MOST_TEXT)))], notes());
    assert!(take(&mut there, &Rules::default(), &[notes()], ME).is_ok());
    // Few letters, but three bytes for each of them.
    let mut there = board(&[(Format::Text, &text(&"€".repeat(MOST_TEXT / 2)))], notes());
    assert_eq!(take(&mut there, &Rules::default(), &[notes()], ME), Err(Skip::TooBig));
    let many: Vec<String> = (0..1001).map(|n| format!("C:\\{n}")).collect();
    let mut there = board(&[(Format::Files, &shapes::files_bytes(&many))], notes());
    assert_eq!(take(&mut there, &Rules::default(), &[notes()], ME), Err(Skip::TooBig));
}

#[test]
fn files_go_before_text_and_text_before_pictures() {
    let paths = vec!["C:\\Made up\\Plan.pdf".to_owned(), "D:\\Größe ✓.txt".to_owned()];
    let (files, words) = (shapes::files_bytes(&paths), text("Plan.pdf"));
    let mut there = board(&[(Format::Dib, &[0]), (Format::Text, &words), (Format::Files, &files)], notes());
    assert_eq!(take(&mut there, &Rules::default(), &[notes()], ME).unwrap().raw, Raw::Files(paths));
    let mut there = board(&[(Format::Png, &[0]), (Format::Text, &words)], notes());
    assert_eq!(take(&mut there, &Rules::default(), &[notes()], ME).unwrap().raw, Raw::Text("Plan.pdf".into()));
    let mut there = board(&[(Format::Dib, &[5]), (Format::DibV5, &[6])], notes());
    assert!(matches!(take(&mut there, &Rules::default(), &[notes()], ME).unwrap().raw, Raw::Dib(bytes) if *bytes == [5]));
    assert_eq!(take(&mut there, &Rules { pictures: false, ..Default::default() }, &[notes()], ME), Err(Skip::Nothing));
}

#[test]
fn paths_and_text_that_make_no_sense_are_no_trouble() {
    for bytes in [&[][..], &[20], &[20, 0, 0, 0], &[0xFF; 20], &[0xFF; 40]] {
        assert!(shapes::files(bytes).is_empty());
    }
    // The old way of writing them, one byte a letter.
    let old = [&[20u8, 0, 0, 0][..], &[0; 16], b"C:\\a.txt\0C:\\b.txt\0\0"].concat();
    assert_eq!(shapes::files(&old), ["C:\\a.txt", "C:\\b.txt"]);
    assert_eq!(shapes::text(&[0x41, 0, 0x42]), "A");
    assert_eq!(shapes::text(&[0, 0xD8, 0x41, 0]), "\u{FFFD}A");
}

#[test]
fn links_and_colours_are_told_from_text() {
    for link in ["https://example.com", " http://example.com/a?b=c#d \n", "www.example.com/x", "http://localhost:3000/", "HTTPS://EXAMPLE.COM", "https://[::1]/x", "http://ünal.example/a", "www.é.example"] {
        assert!(is_link(link), "{link}");
    }
    for no in ["example.com", "https://", "https://x", "www.", "see https://example.com now", "https:// example.com", "report.pdf", "ftp", "", "€€€", "www.€"] {
        assert!(!is_link(no), "{no}");
    }
    for colour in ["#fff", "#FFFA", "#3f82ee", "#3f82eeff", " #abc ", "rgb(1, 2, 3)", "rgba(1,2,3,.5)", "hsl(210deg 50% 40% / 0.5)"] {
        assert!(is_colour(colour), "{colour}");
    }
    for no in ["#", "#ff", "#fffff", "#ggg", "abc", "rgb()", "rgb(1,2)", "rgb(a,b,c)", "#1 thing", "rgb(1,2,3", "rgb(nan,1,2)"] {
        assert!(!is_colour(no), "{no}");
    }
    assert_eq!(Body::of_text("#fff".into()), Body::Colour("#fff".into()));
}

#[test]
fn how_long_ago_is_short() {
    assert_eq!([0, 59, 60, 3599, 3600, 86_399, 86_400, 40 * 86_400].map(|gone| ago(1_000, 1_000 + gone)), ["now", "now", "1m", "59m", "1h", "23h", "1d", "40d"]);
    assert_eq!(ago(2_000, 1_000), "now", "the clock went back");
}

mod pictures {
    use super::*;
    use image::{Rgba, RgbaImage};
    use zeroize::Zeroizing;

    fn made_up(wide: u32, high: u32) -> RgbaImage {
        RgbaImage::from_fn(wide, high, |x, y| Rgba([(x * 7) as u8, (y * 11) as u8, (x + y) as u8, 255]))
    }

    fn dib(bytes: Vec<u8>) -> Raw {
        Raw::Dib(Zeroizing::new(bytes))
    }

    /// The oldest and commonest way: 40 bytes in front, from the bottom up or the top down.
    fn plain_dib(picture: &RgbaImage, bits: u16, down: bool, solid: u8) -> Vec<u8> {
        let (wide, high) = picture.dimensions();
        let mut out = Vec::new();
        out.extend(40u32.to_le_bytes());
        out.extend(wide.to_le_bytes());
        out.extend((if down { -(high as i32) } else { high as i32 }).to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(bits.to_le_bytes());
        out.extend([0; 24]);
        for i in 0..high {
            let y = if down { i } else { high - 1 - i };
            let start = out.len();
            for x in 0..wide {
                let [r, g, b, _] = picture.get_pixel(x, y).0;
                out.extend([b, g, r]);
                if bits == 32 {
                    out.push(solid);
                }
            }
            while (out.len() - start) % 4 != 0 {
                out.push(0);
            }
        }
        out
    }

    #[test]
    fn every_way_a_picture_comes_gives_the_same_one() {
        let picture = made_up(13, 7);
        let whole = shapes::shot_of(&picture).unwrap();
        for (bits, down, solid) in [(24, false, 0), (24, true, 0), (32, false, 0), (32, true, 0), (32, false, 255)] {
            let shot = shapes::shot(dib(plain_dib(&picture, bits, down, solid))).unwrap();
            assert_eq!(shot, whole, "{bits} {down} {solid}");
        }
        assert_eq!(shapes::shot(dib(shapes::dib_v5(&picture))).unwrap(), whole);
        // Some programs repeat which bits are which colour behind the header.
        let mut twice = shapes::dib_v5(&picture);
        let masks = twice[40..52].to_vec();
        twice.splice(124..124, masks);
        assert_eq!(shapes::shot(dib(twice)).unwrap(), whole);
        // Windows may give a little more room than was asked for.
        let mut longer = shapes::dib_v5(&picture);
        longer.extend([0; 12]);
        assert_eq!(shapes::shot(dib(longer)).unwrap(), whole);
        // A list of colours for old screens may come before the dots, or only its length is there.
        for (from, head) in [(plain_dib(&picture, 24, false, 0), 40), (plain_dib(&picture, 32, true, 0), 40), (shapes::dib_v5(&picture), 124)] {
            let mut listed = from;
            listed[32..36].copy_from_slice(&3u32.to_le_bytes());
            assert_eq!(shapes::shot(dib(listed.clone())).unwrap(), whole);
            listed.splice(head..head, [0x55; 12]);
            assert_eq!(shapes::shot(dib(listed)).unwrap(), whole);
        }
        assert_eq!(shapes::shot(Raw::Png(Zeroizing::new(whole.png.clone()))).unwrap(), whole);
        assert_eq!(shapes::picture(&whole.png).unwrap(), picture);
    }

    #[test]
    fn see_through_dots_survive_going_back() {
        let mut picture = made_up(5, 5);
        picture.put_pixel(2, 3, Rgba([10, 20, 30, 128]));
        let shot = shapes::shot(dib(shapes::dib_v5(&picture))).unwrap();
        assert_eq!(shapes::picture(&shot.png).unwrap(), picture);
    }

    #[test]
    fn the_small_one_fills_a_row_and_is_never_bigger() {
        for ((wide, high), small) in [((3840, 2160), (576, 324)), ((1000, 4000), (576, 384)), ((4000, 100), (576, 100)), ((40, 30), (40, 30)), ((1000, 50), (576, 29)), ((100, 3000), (6, 192))] {
            let shot = shapes::shot_of(&made_up(wide, high)).unwrap();
            assert_eq!(shapes::picture(&shot.small).unwrap().dimensions(), small, "{wide} x {high}");
            assert_eq!((shot.wide, shot.high), (wide, high));
        }
    }

    #[test]
    fn nonsense_and_monsters_are_left_out() {
        for bytes in [vec![], vec![40], vec![0xFF; 200], plain_dib(&made_up(9, 9), 32, false, 0)[..100].to_vec()] {
            assert!(shapes::shot(Raw::Png(Zeroizing::new(bytes.clone()))).is_none());
            let _ = shapes::shot(dib(bytes));
        }
        // It says it's 60,000 by 60,000, and must be turned down without room being made for it.
        let mut huge = plain_dib(&made_up(1, 1), 32, false, 0);
        huge[4..8].copy_from_slice(&60_000u32.to_le_bytes());
        huge[8..12].copy_from_slice(&60_000u32.to_le_bytes());
        assert!(shapes::shot(dib(huge.clone())).is_none());
        huge[4..12].fill(0xFF);
        huge[8..12].copy_from_slice(&i32::MIN.to_le_bytes());
        huge[32..36].fill(0xFF);
        assert!(shapes::shot(dib(huge)).is_none());
    }
}

#[test]
fn those_with_secrets_can_count_for_longer_but_never_shorter() {
    let mut fronts = Fronts::default();
    fronts.came(Who::App(app("Stash")), 0);
    fronts.came(notes(), 1000);
    fronts.came(Who::App(app("Browser")), 1100);
    let names = |fronts: &mut Fronts, now, after| fronts.lately(now, after).len();
    assert_eq!(names(&mut fronts, 1000 + LATELY, 0), 3, "less than two seconds can't be asked for");
    assert_eq!(fronts.lately(5000, 10_000), [Who::App(app("Stash")), Who::App(app("Browser"))]);
    assert_eq!(names(&mut fronts, 11_000, 10_000), 2);
    assert_eq!(names(&mut fronts, 11_001, 10_000), 1);
}

#[test]
fn only_the_wanted_kinds_are_taken() {
    let taken = |rules: Rules, words: &str| take(&mut board(&[(Format::Text, &text(words))], notes()), &rules, &[notes()], ME).map(|taken| taken.raw);
    let without = |what: fn(&mut Rules)| {
        let mut rules = Rules::default();
        what(&mut rules);
        rules
    };
    assert_eq!(taken(without(|r| r.text = false), "Hello"), Err(Skip::Nothing));
    assert!(taken(without(|r| r.text = false), "https://example.com/a").is_ok());
    assert_eq!(taken(without(|r| r.links = false), "https://example.com/a"), Err(Skip::Nothing));
    assert!(taken(without(|r| r.links = false), "Hello").is_ok());
    assert_eq!(taken(without(|r| r.trim = true), "  \r\n Hello  you \t\n"), Ok(Raw::Text("Hello  you".into())));
    assert_eq!(taken(Rules::default(), "  Hello "), Ok(Raw::Text("  Hello ".into())));
}

#[test]
fn a_pause_is_over_when_its_time_has_come() {
    let rules = Rules { paused: true, until: Some(100), ..Default::default() };
    assert!(rules.clone().at(99).paused && !rules.at(100).paused);
    assert!(Rules { paused: true, ..Default::default() }.at(u64::MAX).paused);
    assert!(!Rules { until: Some(100), ..Default::default() }.at(1).paused);
}

#[test]
fn text_keeps_what_it_looks_like() {
    let (words, look) = (text("Größe"), common::bold("Größe"));
    let took = |all: &[(Format, &[u8])], rules: Rules| take(&mut board(all, notes()), &rules, &[notes()], ME).unwrap().raw;
    let both = [(Format::Html, &look[..]), (Format::Text, &words[..])];
    assert_eq!(took(&both, Rules::default()), Raw::Styled("Größe".into(), look.clone().into()));
    // Some leave the nought out, and some put more behind it.
    for other in [look[..look.len() - 1].to_vec(), [&look[..], b"\0more"].concat()] {
        assert_eq!(took(&[(Format::Text, &words), (Format::Html, &other)], Rules::default()), Raw::Styled("Größe".into(), look.clone().into()));
    }
    // Not wanted, no such thing, far too much, or for text that's cut.
    assert_eq!(took(&both, Rules { style: false, ..Default::default() }), Raw::Text("Größe".into()));
    let huge = [&look[..look.len() - 1], &vec![b' '; clips::board::MOST_STYLE]].concat();
    for bad in [&b""[..], b"\0", b"<b>Hello</b>", b"Version:0.9\r\n", &huge] {
        assert_eq!(took(&[(Format::Text, &words), (Format::Html, bad)], Rules::default()), Raw::Text("Größe".into()));
    }
    let wide = text(" Größe\n");
    let rules = || Rules { trim: true, ..Default::default() };
    assert_eq!(took(&[(Format::Text, &wide), (Format::Html, &look)], rules()), Raw::Text("Größe".into()));
    assert!(matches!(took(&both, rules()), Raw::Styled(..)));
    // It's looked at no sooner than the text itself.
    for who in ["Stash", "Swap"] {
        left_alone(&both, Who::App(app(who)), &[notes()], Skip::Ignored);
        left_alone(&both, notes(), &[Who::App(app(who)), notes()], Skip::Near(who));
    }
    left_alone(&[both[0], both[1], (Format::NoMonitor, &[0])], notes(), &[notes()], Skip::Private);
}

#[test]
fn a_colour_is_read_the_way_a_browser_does() {
    for (words, there) in [
        ("#3F82EE", [63, 130, 238, 255]), ("#fff", [255; 4]), ("#1af8", [17, 170, 255, 136]), ("#11aaff80", [17, 170, 255, 128]), (" rgb(139, 123, 255) ", [139, 123, 255, 255]), ("rgb(100% 0% 50% / 50%)", [255, 0, 128, 128]),
        ("rgba(300, -4, 7.4, 0.25)", [255, 0, 7, 64]), ("hsl(0, 100%, 50%)", [255, 0, 0, 255]), ("hsl(120deg 100% 25%)", [0, 128, 0, 255]), ("hsl(-120, 100%, 50%)", [0, 0, 255, 255]), ("hsla(39, 100%, 50%, .5)", [255, 166, 0, 128]), ("hsl(200, 0%, 50%)", [128, 128, 128, 255]),
    ] {
        assert_eq!(rgb(words), Some(there), "{words}");
    }
    assert!(["blue", "#12", "rgb(1, 2)", "#ggg", "rgb()"].iter().all(|no| rgb(no).is_none()));
    for (colour, there) in [([63, 130, 238], (217, 84, 59)), ([255; 3], (0, 0, 100)), ([0; 3], (0, 0, 0)), ([255, 0, 0], (0, 100, 50)), ([255, 0, 1], (0, 100, 50)), ([0, 128, 0], (120, 100, 25))] {
        assert_eq!(hsl(colour), there, "{colour:?}");
    }
}
