//! Someone who presses anything, in any order, while things are copied, Windows is locked and time goes by. Nothing may fall over, what's
//! pasted is what was lit, what's written down is what's shown, and everything has to come to rest again.
//! `MONKEYS=500 cargo test monkey -- --nocapture` for a long one, `MONKEY=<start> MONKEYS=1` for one of them again.

use super::tests::{NOW, Open, Screen};
use super::*;
use clips::{board::{Raw, Taken}, clip::Clip, prefs::{COUNTS, DAYS}};
use eframe::egui::{Event as E, Modifiers, PointerButton};
use settings::Section;
use std::{cell::Cell, path::Path};

/// Quit is pressed as well, and would end the test itself.
pub static STAYS: AtomicBool = AtomicBool::new(false);

thread_local! {
    static LATER: Cell<u64> = const { Cell::new(0) };
    /// Windows shows it.
    static SEEN: Cell<bool> = const { Cell::new(true) };
}

/// Small, and the same for the same start.
struct Dice(u64);

impl Dice {
    fn new(start: u64) -> Self {
        Self(start.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn roll(&mut self, below: usize) -> usize {
        (self.0 ^= self.0 << 13, self.0 ^= self.0 >> 7, self.0 ^= self.0 << 17);
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % below.max(1)
    }

    fn one<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.roll(of.len())]
    }
}

/// Says what was done if it ends badly.
struct Diary(u64, Vec<String>);

impl Drop for Diary {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let from = self.1.len().saturating_sub(25);
            println!("start {}: … {}", self.0, self.1[from..].join(" | "));
        }
    }
}

fn button(at: Pos2, which: PointerButton, pressed: bool) -> E {
    E::PointerButton { pos: at, button: which, pressed, modifiers: Default::default() }
}

/// Until the thread that keeps things has done all it was asked. It answers when it's asked for a copy that isn't there.
fn done(screen: &Screen) {
    let aloud = &screen.app.engine.aloud;
    let before = aloud.lock().unwrap().take();
    screen.app.engine.ask(Job::Copy("none".into(), As::Copied, None));
    let since = Instant::now();
    while aloud.lock().unwrap().is_none() {
        assert!(since.elapsed() < Duration::from_secs(20), "the keeper hangs");
        std::thread::sleep(Duration::from_millis(1));
    }
    *aloud.lock().unwrap() = before;
}

fn clips(screen: &Screen) -> Vec<Clip> {
    screen.app.keep(|keeper| keeper.clips().to_vec()).unwrap_or_default()
}

fn whole(screen: &Screen, diary: &Diary) {
    let (app, last) = (&screen.app, diary.1.last());
    assert!(app.closed || app.chosen.is_none_or(|at| at < app.shown.len()), "the light is on nothing, after {last:?}");
    assert!(app.scroll.is_finite() && app.scroll >= 0.0 && app.high.is_finite(), "after {last:?}");
    if app.closed || app.settings.is_some() {
        assert!(app.shown.is_empty() && app.opened.is_none() && app.search.is_empty() && app.made.is_none(), "something of it is left, after {last:?}");
    }
    if app.settings.is_none_or(|settings| settings.section != Section::Copies) {
        assert!(app.table.is_empty() && (app.settings.is_none() && !app.closed || app.textures.is_empty()), "something of the table is left, after {last:?}");
    }
    if app.closed {
        assert!(app.settings.is_none() && !app.leaving && !app.had_focus, "{:?} after {last:?}", (app.settings, app.leaving, app.had_focus));
    } else if app.settings.is_none() {
        assert!(app.page != Page::Copy || app.opened.is_some(), "a page about nothing, after {last:?}");
    }
    let all = clips(screen);
    let mut ids: Vec<&str> = all.iter().map(|clip| clip.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), all.len(), "two copies are one, after {last:?}");
    assert!(all.iter().filter(|clip| !clip.pinned).count() <= app.prefs.count, "after {last:?}");
    assert!(DAYS.contains(&app.prefs.days) && COUNTS.contains(&app.prefs.count) && app.prefs.volume <= 100);
    assert!(app.prefs.paused || app.prefs.until.is_none(), "after {last:?}");
}

/// Something is copied, and arrives when it arrives.
fn copied(screen: &Screen, dice: &mut Dice) -> String {
    let what = dice.roll(8);
    let n = dice.roll(6);
    let raw = match what {
        0 => Raw::Text(format!("made up number {n}")),
        1 => Raw::Text(["", " ", "\r\n\r\n", "a\tb", "\u{202e}abc", "🙂🙃", "ﷺ夜e\u{301}"][n].into()),
        2 => Raw::Text("one line and another\n".repeat(n * 400 + 1)),
        3 => Raw::Text(["https://example.com/a?b=c", "https://", "http://é.example/%zz", "#12345", "rgb(1,2,300)", "mailto:robin@example.com"][n].into()),
        4 => Raw::Files((0..n).map(|at| format!("C:\\Made up\\{at}.txt")).collect()),
        5 => Raw::Styled(format!("bold {n}"), zeroize::Zeroizing::new(b"Version:0.9\r\nStartHTML:0\r\n<b>bold</b>".to_vec())),
        6 => {
            let mut png = std::io::Cursor::new(Vec::new());
            image::RgbaImage::from_pixel(1 + n as u32 * 37, 1 + n as u32 * 11, image::Rgba([n as u8 * 40, 90, 160, 255])).write_to(&mut png, image::ImageFormat::Png).unwrap();
            Raw::Png(zeroize::Zeroizing::new(png.into_inner()))
        }
        _ => Raw::Png(zeroize::Zeroizing::new(vec![137, 80, 78, 71, n as u8])),
    };
    screen.app.engine.ask(Job::New(Taken { raw, source: demo::source(["Mail", "Studio", "Browser"][n % 3]) }));
    if dice.roll(2) == 0 {
        done(screen);
    }
    format!("copied {what} {n}")
}

/// One of many things someone may do.
fn act(screen: &mut Screen, dice: &mut Dice) -> String {
    let size = screen.size();
    let anywhere = pos2(dice.roll(size.x as usize) as f32, dice.roll(size.y as usize) as f32);
    let word = if screen.texts.is_empty() { None } else { Some(dice.one(&screen.texts).clone()) };
    let which = if dice.roll(6) == 0 { PointerButton::Secondary } else { PointerButton::Primary };
    let press = |screen: &mut Screen, at: Pos2| {
        screen.frame(vec![E::PointerMoved(at)]);
        screen.frame(vec![E::PointerMoved(at), button(at, which, true)]);
        screen.frame(vec![button(at, which, false)]);
    };
    // The buttons in the table have no words, and there are too many other places.
    if screen.app.table.open.is_some() && dice.roll(3) == 0
        && let Some((_, copy)) = screen.texts.iter().rfind(|(text, _)| text == "Copy")
    {
        let nth = dice.roll(3);
        press(screen, pos2([copy.center().x, 762.0, 804.0][nth], copy.center().y));
        return format!("{} in the table, {} left", ["copy", "pin", "bin"][nth], screen.app.table.ids().len());
    }
    match dice.roll(34) {
        0..=8 => {
            let Some((word, place)) = word else { return "nothing to press".into() };
            press(screen, place.center());
            format!("press {which:?} {word:?} at {:?}", place.center())
        }
        9..=11 => {
            press(screen, anywhere);
            format!("press {which:?} {anywhere:?}")
        }
        12 => {
            let to = pos2(dice.roll(size.x as usize) as f32, dice.roll(size.y as usize) as f32);
            screen.frame(vec![E::PointerMoved(anywhere)]);
            screen.frame(vec![button(anywhere, which, true)]);
            for step in 1..=6 {
                screen.frame(vec![E::PointerMoved(anywhere + (to - anywhere) * step as f32 / 6.0)]);
            }
            screen.frame(vec![button(to, which, false)]);
            format!("drag {anywhere:?} to {to:?}")
        }
        13 => {
            let lines = dice.roll(61) as f32 - 30.0;
            screen.frame(vec![E::PointerMoved(anywhere)]);
            screen.wheel(lines);
            format!("wheel {lines}")
        }
        14..=19 => {
            let key = *dice.one(&[Key::Tab, Key::Enter, Key::Space, Key::Escape, Key::ArrowDown, Key::ArrowDown, Key::ArrowUp, Key::ArrowLeft, Key::ArrowRight, Key::Backspace, Key::Delete, Key::Home, Key::End, Key::PageUp, Key::PageDown, Key::P, Key::A]);
            let modifiers = *dice.one(&[Modifiers::NONE, Modifiers::NONE, Modifiers::NONE, Modifiers::COMMAND, Modifiers::SHIFT, Modifiers { ctrl: true, alt: true, ..Default::default() }]);
            let repeat = dice.roll(8) == 0;
            for pressed in [true, false] {
                screen.frame(vec![E::Key { key, physical_key: None, pressed, repeat: pressed && repeat, modifiers }]);
            }
            format!("key {key:?} {modifiers:?} again {repeat}")
        }
        20..=21 => {
            let text = *dice.one(&["made", "e", "zzz", "Zoë’s 夜", "", " ", "\u{301}", "\\.*[", "a long line that goes on and on and on and on and on"]);
            screen.frame(vec![E::Text(text.into())]);
            format!("type {text:?}")
        }
        22..=23 => {
            let (menu, keyed, again) = (dice.roll(4) == 0, dice.roll(2) == 0, dice.roll(4) == 0);
            screen.focused = true;
            screen.tell.send(if keyed { Event::Keyed { again } } else { Event::Opened { menu, again } }).unwrap();
            screen.frame(Vec::new());
            SEEN.set(true);
            if keyed {
                screen.app.front = Some(Front::nobody());
            }
            if dice.roll(5) > 0 {
                screen.tell.send(Event::Shown).unwrap();
            }
            format!("open, keys {keyed}, menu {menu}, again {again}")
        }
        24 => {
            let event = *dice.one(&["closed", "locked", "due", "shown", "middle"]);
            screen.tell.send(match event {
                "closed" => Event::Closed,
                "locked" => Event::Locked,
                "due" => Event::Due,
                "shown" => Event::Shown,
                _ => Event::Middle,
            }).unwrap();
            event.into()
        }
        25 => {
            let section = *dice.one(&[Section::Copies, Section::Copies, Section::General, Section::History, Section::Privacy, Section::About]);
            // Nothing in it can be pressed while it goes.
            if screen.app.leaving {
                return "going".into();
            }
            screen.app.open_settings(&screen.ctx.clone(), section);
            format!("settings {section:?}")
        }
        26 => {
            screen.focused ^= true;
            format!("in front {}", screen.focused)
        }
        27 => {
            let busy = dice.roll(2) == 0;
            screen.board.0.lock().unwrap().busy = busy;
            format!("clipboard busy {busy}")
        }
        28 => {
            let later = *dice.one(&[1, 60, 3600, 86_400, 9 * 86_400]);
            LATER.set(LATER.get() + later);
            screen.tell.send(Event::Due).unwrap();
            format!("{later} s go by")
        }
        _ => copied(screen, dice),
    }
}

/// If the keyboard is on a copy, it's what Enter pastes.
fn enter(screen: &mut Screen) -> Option<String> {
    let app = &screen.app;
    if app.closed || app.leaving || app.settings.is_some() || app.page != Page::History || app.unseen || screen.board.0.lock().unwrap().busy {
        return None;
    }
    done(screen);
    screen.frame(Vec::new());
    let app = &screen.app;
    let lit = app.shown.get(app.chosen?)?.id.clone();
    if app.closed || screen.ctx.memory(|m| m.focused()).is_some_and(|on| on != history::search_box()) {
        return None;
    }
    let want = app.keep(|keeper| keeper.get(&lit).and_then(|clip| clip.body.text().map(str::to_owned)))??;
    screen.frame(vec![E::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    screen.frame(Vec::new());
    done(screen);
    let inside = screen.board.0.lock().unwrap();
    let got = inside.all.iter().find(|(format, _)| *format == clips::board::Format::Text).map(|(_, bytes)| shapes::text(bytes));
    assert_eq!(got.map(|got| got.replace("\r\n", "\n")), Some(want.replace("\r\n", "\n")), "something else was pasted");
    Some("enter on the lit one".into())
}

fn made(scale: f32, before: impl FnOnce(&Path)) -> Screen {
    let mut screen = Screen::start(scale, before);
    LATER.set(0);
    screen.app.clock = || NOW + LATER.get();
    screen.app.browse = |_| {};
    screen.app.tell = |_, _| {};
    screen.app.check = || {};
    screen.app.paste = |_| {};
    screen.app.visible = |_| SEEN.get();
    SEEN.set(true);
    screen
}

fn run(start: u64, long: usize) {
    let mut dice = Dice::new(start);
    let mut diary = Diary(start, Vec::new());
    let mut screen = made(*dice.one(&[1.0, 1.25, 1.5, 2.0]), |_| {});
    if dice.roll(4) > 0 {
        screen.app.keep(|keeper| demo::fill_at(keeper, NOW));
    }
    screen.open(false);
    for _ in 0..long {
        let did = if dice.roll(12) == 0 { enter(&mut screen) } else { None }.unwrap_or_else(|| act(&mut screen, &mut dice));
        diary.1.push(did);
        // Sometimes the next one comes before the last has settled.
        screen.wait(if dice.roll(3) == 0 { 0.6 } else { dice.roll(12) as f32 / 60.0 });
        SEEN.set(!screen.app.closed);
        whole(&screen, &diary);
    }
    diary.1.push("the end".into());
    screen.board.0.lock().unwrap().busy = false;
    done(&screen);
    screen.wait(1.0);
    // Open or not, it comes to rest.
    screen.frame(vec![E::PointerGone]);
    screen.wait(8.0);
    std::thread::sleep(Duration::from_millis(300));
    screen.wait(0.5);
    // The cursor in the search box still blinks.
    let rests = (0..4).any(|_| {
        screen.wait(0.02);
        screen.delay > Duration::from_millis(10)
    });
    let page = (screen.app.closed, screen.app.page, screen.app.settings);
    assert!(rests, "it never rests: {page:?}, {:?}, {:?}", screen.words(), screen.ctx.repaint_causes());
    // However deep, Escape gets out of it.
    screen.focused = true;
    for _ in 0..8 {
        if screen.app.closed {
            break;
        }
        screen.key(Key::Escape);
    }
    let page = (screen.app.page, screen.app.settings, screen.app.unseen, screen.app.leaving);
    assert!(screen.app.closed, "Escape doesn't get out of {page:?}");
    screen.wait(0.2);
    assert!(screen.delay >= Duration::from_millis(400), "it never rests while it's closed");
    whole(&screen, &diary);
    done(&screen);
    if !screen.app.prefs.unread && Prefs::default() != screen.app.prefs {
        let mut saved = Prefs::read(&screen.folder).unwrap();
        // Written down with the next thing that changes.
        saved.anchor = screen.app.prefs.anchor;
        assert_eq!(saved, screen.app.prefs, "what's written down is what's shown");
    }
    let shown = clips(&screen);
    *screen.app.engine.state.lock().unwrap() = State::Broken(Broken::LetGo, Box::new(Open));
    let Ok(kept) = Keeper::open(&screen.folder, Box::new(Open)) else { panic!("the history can't be opened any more") };
    assert_eq!(kept.clips(), shown, "the history isn't what was shown");
}

fn numbers(usual: u64) -> (u64, u64) {
    let number = |name: &str| std::env::var(name).ok().and_then(|n| n.parse().ok());
    (number("MONKEY").unwrap_or(1), number("MONKEYS").unwrap_or(usual))
}

fn many(usual: u64, one: impl Fn(u64) + Sync + std::panic::RefUnwindSafe) {
    STAYS.store(true, Relaxed);
    let (first, many) = numbers(usual);
    let next = std::sync::atomic::AtomicU64::new(first);
    let fell = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|all| {
        for _ in 0..4 {
            all.spawn(|| {
                loop {
                    let start = next.fetch_add(1, Relaxed);
                    if start >= first + many {
                        return;
                    }
                    if std::panic::catch_unwind(|| one(start)).is_err() {
                        fell.lock().unwrap().push(start);
                    }
                }
            });
        }
    });
    let fell = fell.into_inner().unwrap();
    assert!(fell.is_empty(), "these fell, try each with MONKEY=<start> MONKEYS=1: {fell:?}");
}

#[test]
fn a_monkey_breaks_nothing() {
    many(8, |start| run(start, 80));
}

/// Any place in it, somewhere deep.
fn spoil(value: &mut serde_json::Value, dice: &mut Dice) {
    use serde_json::{Value, json};
    let deeper = dice.roll(5) > 0;
    match value {
        Value::Array(all) if deeper && !all.is_empty() => {
            let at = dice.roll(all.len());
            spoil(&mut all[at], dice);
        }
        Value::Object(all) if deeper && !all.is_empty() => {
            let at = dice.roll(all.len());
            spoil(all.values_mut().nth(at).unwrap(), dice);
        }
        _ => *value = dice.one(&[json!(null), json!(-1), json!(1e300), json!(65535), json!(255), json!(0), json!("x"), json!(""), json!([]), json!({}), json!(true), json!([1, 2]), json!([i32::MAX, i32::MIN]), json!(i64::MAX), json!(u64::MAX), json!("\u{0}/..\\:*")]).clone(),
    }
}

/// Someone wrote in the settings' file, or half of it is from another version.
#[test]
fn settings_with_nonsense_in_them_never_stop_it() {
    let usual = Prefs { ignore: vec![demo::source("Mail"), demo::source("Studio")], paused: true, until: Some(NOW + 60), anchor: Some((3, 4)), advanced: true, sounds: true, sound_new: true, ..Prefs::default() };
    let usual = serde_json::to_value(&usual).unwrap();
    many(60, |start| {
        let mut dice = Dice::new(start);
        let mut prefs = usual.clone();
        for _ in 0..=dice.roll(4) {
            spoil(&mut prefs, &mut dice);
        }
        let mut bytes = prefs.to_string().into_bytes();
        if dice.roll(4) == 0 {
            // It stopped halfway, or one byte is another.
            let at = dice.roll(bytes.len());
            if dice.roll(2) == 0 { bytes.truncate(at) } else { bytes[at] ^= 1 << dice.roll(8) }
        }
        let _diary = Diary(start, vec![String::from_utf8_lossy(&bytes).into_owned()]);
        let mut screen = made(1.0, |_| {});
        std::fs::write(screen.folder.join("settings.json"), &bytes).unwrap();
        screen.app.prefs = Prefs::load(&screen.folder);
        let ignored = serde_json::from_slice::<serde_json::Value>(&bytes).ok().and_then(|all| serde_json::from_value::<Vec<Source>>(all.get("ignore")?.clone()).ok());
        match ignored {
            Some(all) => assert_eq!(screen.app.prefs.ignore, all),
            None => assert!(screen.app.prefs.paused && screen.app.prefs.until.is_none(), "nobody knows what to ignore, and it goes on"),
        }
        screen.app.use_prefs();
        screen.app.keep(|keeper| demo::fill_at(keeper, NOW));
        screen.app.tidy();
        screen.open(false);
        for section in [Section::Copies, Section::Copies, Section::General, Section::History, Section::Privacy, Section::About] {
            screen.settings(section);
        }
        LATER.set(100);
        screen.tell.send(Event::Due).unwrap();
        screen.open(false);
        // What's written then can be read, and is the same.
        screen.app.changed();
        assert_eq!(Prefs::read(&screen.folder).unwrap(), screen.app.prefs);
        done(&screen);
    });
}
