//! The popup without a window: frames are run by hand, and what's drawn is read back. The clipboard is made up, and so is every copy.

use super::{pictures::Paper, *};
use clips::{board::Format, clip::Clip, keeper::New, prefs::Height};
use eframe::egui::{Event as E, PointerButton, RawInput, Shape};
use renew::Stage;
use settings::{Ask, Section};
use std::{cell::Cell, path::PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use zeroize::Zeroizing;

pub const NOW: u64 = 1_800_000_000;

thread_local! {
    /// What Windows would have been asked for.
    static KEYS: Cell<bool> = const { Cell::new(false) };
    static HIDDEN: Cell<bool> = const { Cell::new(false) };
    static SOUNDS: Cell<usize> = const { Cell::new(0) };
    static BACK: Cell<usize> = const { Cell::new(0) };
    /// How often it was said that the popup has the focus, and how often it was put somewhere.
    static FOCUS: Cell<usize> = const { Cell::new(0) };
    static PLACED: Cell<usize> = const { Cell::new(0) };
}
/// Pasting happens on another thread. Only one test does.
static PASTED: AtomicUsize = AtomicUsize::new(0);

/// Not locked by Windows, as nothing here is worth it.
pub struct Open;

impl Guard for Open {
    fn lock(&self, key: &[u8]) -> Result<Vec<u8>, String> {
        Ok(key.to_vec())
    }
    fn unlock(&self, locked: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
        Ok(Zeroizing::new(locked.to_vec()))
    }
}

pub struct Screen {
    pub ctx: egui::Context,
    pub app: App,
    pub tell: mpsc::Sender<Event>,
    pub board: Memory,
    done: mpsc::Receiver<()>,
    pub folder: PathBuf,
    time: f64,
    pub texts: Vec<(String, Rect)>,
    ink: Rect,
    /// Upright lines.
    thin: Vec<Rect>,
    pub delay: Duration,
    pub paper: Paper,
    pub focused: bool,
    /// The window is never bigger than this.
    most: Vec2,
}

/// A clock on the wall that's the same everywhere.
pub fn at_utc(at: u64) -> clips::win::Local {
    let days = at / 86_400 + 719_468;
    let (era, of) = (days / 146_097, days % 146_097);
    let year = (of - of / 1460 + of / 36_524 - of / 146_096) / 365;
    let day = of - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let (month_, day) = (if month < 10 { month + 3 } else { month - 9 }, day - (153 * month + 2) / 5 + 1);
    let year = year + era * 400 + u64::from(month_ <= 2);
    clips::win::Local { year: year as u16, month: month_ as u16, day: day as u16, time: format!("{:02}:{:02}", at / 3600 % 24, at / 60 % 60) }
}

impl Screen {
    pub fn empty(scale: f32) -> Self {
        Self::start(scale, |_| {})
    }

    pub fn full(scale: f32) -> Self {
        let mut screen = Self::empty(scale);
        screen.app.keep(|keeper| demo::fill_at(keeper, NOW));
        screen.open(false);
        screen
    }

    /// `before` may do something to the folder first.
    pub fn start(scale: f32, before: impl FnOnce(&std::path::Path)) -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let folder = std::env::temp_dir().join(format!("clips-app-{}-{}", std::process::id(), COUNT.fetch_add(1, Relaxed)));
        // An earlier run with the same number may have been stopped halfway.
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        before(&folder);
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(scale);
        look::style(&ctx);
        ctx.enable_accesskit();
        ctx.options_mut(|o| o.warn_on_id_clash = true);
        let (tell, events) = mpsc::channel();
        let (send, done) = mpsc::channel();
        let board = Memory::default();
        let prefs = Prefs::default();
        // The PC has been on for a while already, so its clock is believed.
        let on = Cell::new(0);
        let clock = Box::new(move || (engine::now(), Duration::from_secs(on.replace(600))));
        let engine = Engine::start_by(clock, folder.clone(), &prefs, Box::new(Open), Box::new(board.clone()), move || {
            let _ = send.send(());
        });
        let window = Window::of(&eframe::CreationContext::_new_kittest(ctx.clone()));
        let mut app = App::with(window, engine, prefs, events);
        app.start = |_| Ok(());
        app.starts = || false;
        app.keys = |on, _| {
            KEYS.set(on);
            true
        };
        app.hide = |_, on| {
            HIDDEN.set(on);
            true
        };
        app.running = || ["Browser", "Studio", "Stash", "Clips"].map(demo::source).to_vec();
        app.icon = |_| None;
        app.play = |_| SOUNDS.set(SOUNDS.get() + 1);
        app.visible = |_| true;
        app.whence = |_| Origin::Below;
        app.focus = || FOCUS.set(FOCUS.get() + 1);
        app.place = |_, _| PLACED.set(PLACED.get() + 1);
        app.back = |_| BACK.set(BACK.get() + 1);
        app.paste = |_| {
            PASTED.fetch_add(1, Relaxed);
        };
        app.clock = || NOW;
        app.local = at_utc;
        let mut screen = Self { ctx, app, tell, board, done, folder, time: 0.0, texts: Vec::new(), ink: Rect::NOTHING, thin: Vec::new(), delay: Duration::MAX, paper: Paper::default(), focused: true, most: Vec2::INFINITY };
        screen.frame(Vec::new());
        screen.open(false);
        screen
    }

    pub fn open(&mut self, menu: bool) {
        self.tell.send(Event::Opened { menu, again: false }).unwrap();
        self.frame(Vec::new());
        self.tell.send(Event::Shown).unwrap();
        self.wait(1.0);
    }

    /// By Windows + V.
    fn open_by_keys(&mut self) {
        self.tell.send(Event::Keyed { again: false }).unwrap();
        self.frame(Vec::new());
        // Nobody is in front in a test.
        self.app.front = Some(Front::nobody());
        self.tell.send(Event::Shown).unwrap();
        self.wait(1.0);
    }

    /// The settings, on that page.
    pub fn settings(&mut self, section: Section) {
        let ctx = self.ctx.clone();
        self.app.open_settings(&ctx, section);
        self.wait(1.0);
    }

    pub fn size(&self) -> Vec2 {
        (self.app.whole() + vec2(0.0, self.app.extra(&self.ctx))).min(self.most)
    }

    pub fn wait(&mut self, seconds: f32) {
        for _ in 0..(seconds * 60.0).round() as usize {
            self.frame(Vec::new());
        }
    }

    pub fn frame(&mut self, events: Vec<E>) {
        self.time += 1.0 / 60.0;
        let mut input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size())), time: Some(self.time), events, focused: self.focused, ..Default::default() };
        input.viewports.entry(input.viewport_id).or_default().focused = Some(self.focused);
        self.app.take_events(&self.ctx.clone());
        let out = self.ctx.clone().run_ui(input, |ui| self.app.draw(ui));
        self.delay = out.viewport_output.values().map(|v| v.repaint_delay).min().unwrap_or(Duration::MAX);
        (self.texts, self.ink) = (Vec::new(), Rect::NOTHING);
        fn read(shape: &Shape, clip: Rect, texts: &mut Vec<(String, Rect)>, ink: &mut Rect) {
            match shape {
                Shape::Vec(all) => all.iter().for_each(|s| read(s, clip, texts, ink)),
                Shape::Text(t) if t.galley.text().is_empty() => {}
                Shape::Text(t) => {
                    let rect = t.visual_bounding_rect().intersect(clip);
                    if rect.is_positive() {
                        texts.push((t.galley.text().to_owned(), rect));
                        *ink = ink.union(rect);
                    }
                }
                Shape::Noop => {}
                other => *ink = ink.union(other.visual_bounding_rect().intersect(clip)),
            }
        }
        fn thin(shape: &Shape, all: &mut Vec<Rect>) {
            match shape {
                Shape::Vec(inside) => inside.iter().for_each(|s| thin(s, all)),
                Shape::LineSegment { points, stroke } if points[0].x == points[1].x => all.push(Rect::from_two_pos(points[0], points[1]).expand2(vec2(stroke.width / 2.0, 0.0))),
                _ => {}
            }
        }
        self.thin.clear();
        for shape in &out.shapes {
            thin(&shape.shape, &mut self.thin);
            read(&shape.shape, shape.clip_rect, &mut self.texts, &mut self.ink);
        }
        self.paper.take(out.textures_delta, out.shapes);
        assert!(!self.texts.iter().any(|(t, _)| t.contains('🔥')), "two things share an id");
    }

    pub fn point(&mut self, at: Pos2) {
        self.frame(vec![E::PointerMoved(at)]);
        self.wait(0.5);
    }

    pub fn click(&mut self, at: Pos2) {
        for pressed in [true, false] {
            self.frame(vec![E::PointerMoved(at), E::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
        }
    }

    /// The other mouse button.
    pub fn other_click(&mut self, at: Pos2) {
        for pressed in [true, false] {
            self.frame(vec![E::PointerMoved(at), E::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: Default::default() }]);
        }
    }

    /// Waits for the sharp picture on a copy's own page.
    pub fn sharp(&mut self) {
        for _ in 0..500 {
            self.wait(0.1);
            if self.app.has_sharp() {
                return self.wait(0.3);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("no picture");
    }

    /// The middle of these words.
    pub fn at(&self, words: &str) -> Pos2 {
        self.texts.iter().find(|(text, _)| text.starts_with(words)).unwrap_or_else(|| panic!("no {words:?} in {:?}", self.words())).1.center()
    }

    pub fn press(&mut self, words: &str) {
        self.click(self.at(words));
        self.wait(0.5);
    }

    pub fn write(&mut self, words: &str) {
        self.frame(vec![E::Text(words.into())]);
        self.wait(0.5);
    }

    pub fn key(&mut self, key: Key) {
        self.key_with(key, Default::default());
    }

    pub fn key_with(&mut self, key: Key, modifiers: egui::Modifiers) {
        for pressed in [true, false] {
            self.frame(vec![E::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
        self.wait(0.5);
    }

    pub fn wheel(&mut self, lines: f32) {
        self.frame(vec![E::MouseWheel { source: egui::MouseWheelSource::Wheel, unit: egui::MouseWheelUnit::Line, delta: vec2(0.0, lines), phase: egui::TouchPhase::Move, modifiers: Default::default() }]);
    }

    pub fn words(&self) -> Vec<&str> {
        self.texts.iter().map(|(t, _)| t.as_str()).collect()
    }

    pub fn has(&self, words: &str) -> bool {
        self.words().iter().any(|text| text.starts_with(words))
    }

    fn clips(&self) -> Vec<Clip> {
        self.app.keep(|keeper| keeper.clips().to_vec()).unwrap()
    }

    /// What was put on the made-up clipboard, once it is.
    fn put(&self) -> String {
        self.done.recv_timeout(Duration::from_secs(20)).expect("nothing was put back");
        let inside = self.board.0.lock().unwrap();
        assert_eq!(inside.all[0].0, Format::Ours);
        inside.all.iter().find(|(format, _)| *format == Format::Text).map(|(_, bytes)| shapes::text(bytes)).unwrap_or_default()
    }

    fn away(&self) -> bool {
        self.app.closed && !self.app.had_focus && self.app.shown.is_empty()
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        // The thread that keeps things may be holding a file for a moment longer.
        *self.app.engine.state.lock().unwrap() = State::Broken(Broken::LetGo, Box::new(Open));
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

const FIRST_LINE: &str = "Let’s meet at the old lighthouse";

/// The middle of a row of text from the top, this far from the left.
fn row(at: usize, x: f32) -> Pos2 {
    pos2(ROOM + x, ROOM + 48.0 + OPTION * (at as f32 + 0.5))
}

#[test]
fn it_looks_as_it_was_drawn_up() {
    let s = Screen::full(1.0);
    assert_eq!(s.words()[..5], ["All", "Text", "Links", "Images", "Files"]);
    assert_eq!(s.words().last(), Some(&"Search"));
    assert_eq!(s.size() - Vec2::splat(2.0 * ROOM), vec2(304.0, 48.0 + (5.0 * 38.0 + 96.0 + 2.0 * 4.0) + 8.0 + 36.0 + 10.0), "it ends with a whole row");
    // The newest first, with how long ago at the end. No program is named anywhere.
    assert_eq!(s.words()[5..9], [FIRST_LINE.to_owned() + " at 10", "now".into(), "example.com/tickets/spring-concert".into(), "1m".into()]);
    for name in ["Browser", "Mail", "Notes", "Editor"] {
        assert!(!s.has(name), "{name}");
    }
    // All the times end on one line.
    for (text, rect) in s.texts.iter().filter(|(text, _)| ["now", "1m", "6m", "22m"].contains(&text.as_str())) {
        assert!((rect.max.x - ROOM - 286.0).abs() < 2.0, "{text} {rect:?}");
    }
}

#[test]
fn a_click_puts_it_back_and_closes() {
    let mut s = Screen::full(1.0);
    let before = s.clips();
    s.click(row(1, 100.0));
    assert_eq!(s.put(), "https://example.com/tickets/spring-concert");
    s.wait(0.2);
    assert!(s.away());
    assert_eq!(s.clips(), before, "it was recorded again");
}

#[test]
fn a_picture_can_be_put_back_too() {
    let mut s = Screen::full(1.0);
    s.press("Images");
    s.click(pos2(ROOM + 70.0, ROOM + 48.0 + 40.0));
    assert_eq!(s.put(), "");
    let formats: Vec<Format> = s.board.0.lock().unwrap().all.iter().map(|(format, _)| *format).collect();
    assert_eq!(formats, [Format::Ours, Format::DibV5, Format::Png]);
}

#[test]
fn the_bar_of_words_shows_one_kind() {
    let mut s = Screen::full(1.0);
    s.press("Links");
    let lines: Vec<&str> = s.words()[5..s.words().len() - 1].iter().step_by(2).copied().collect();
    assert_eq!(lines, ["example.com/tickets/spring-concert", "maps.example.com/eastbridge/old-lighthouse", "birchandbloom.example/recipes/lemon-tart?serves=6"]);
    s.press("Text");
    assert!(s.has("#3F82EE") && s.has("rgb(139") && !s.has("example.com"));
    s.press("Files");
    assert_eq!(s.words()[5..], ["Harbour.jpg  and 2 more", "5h", "Invoice 0042.pdf", "4d", "Search"]);
    s.press("Images");
    assert_eq!(s.app.shown.len(), 4);
    // Two beside each other, with as much between them as under them.
    s.press("All");
    assert_eq!(s.app.shown.len(), 15);
}

#[test]
fn typing_searches_at_once_and_nothing_jumps() {
    let mut s = Screen::full(1.0);
    let size = s.size();
    s.write("light");
    s.write("house");
    assert_eq!(s.app.shown.len(), 3, "{:?}", s.words());
    assert_eq!(s.size(), size, "the popup changed its size while someone was typing");
    s.key(Key::Enter);
    assert_eq!(s.put(), "Let’s meet at the old lighthouse at 10");
    // It starts afresh.
    s.open(false);
    assert_eq!((s.app.search.as_str(), s.app.shown.len()), ("", 15));
}

#[test]
fn escape_goes_back_one_step_at_a_time() {
    let mut s = Screen::full(1.0);
    s.write("zzz");
    assert!(s.has("Nothing found"));
    s.key(Key::Escape);
    assert!(!s.away() && s.has(FIRST_LINE));
    s.key(Key::Escape);
    assert!(!s.app.had_focus || s.app.shown.is_empty() || s.focused);
    s.open(true);
    assert_eq!(s.words(), ["Pause", "Settings", "Quit"]);
    s.press("Settings");
    assert_eq!(s.size(), settings::SETTINGS);
    s.press("Privacy");
    s.press("Ignored apps");
    assert!(s.app.settings.unwrap().ignored);
    s.key(Key::Escape);
    assert!(!s.app.settings.unwrap().ignored);
    s.press("History");
    s.press("Clear history");
    s.key(Key::Escape);
    assert_eq!(s.app.settings.unwrap().ask, None);
    s.key(Key::Escape);
    assert!(s.app.settings.is_none());
}

#[test]
fn a_popup_without_the_focus_goes_when_it_is_told_to() {
    let mut s = Screen::full(1.0);
    s.tell.send(Event::Closed).unwrap();
    s.wait(0.5);
    s.focused = false;
    FOCUS.set(0);
    s.open(false);
    s.wait(2.0);
    // By itself it can't know, so it's still being watched from outside.
    assert!(!s.away() && !s.app.had_focus && FOCUS.get() == 0);
    s.tell.send(Event::Closed).unwrap();
    s.wait(0.5);
    assert!(s.away());
    // Told before it could be seen, it goes too.
    s.tell.send(Event::Opened { menu: false, again: false }).unwrap();
    s.frame(Vec::new());
    s.tell.send(Event::Closed).unwrap();
    s.wait(0.5);
    assert!(s.away());
    // With the focus it says so once, and goes when that's lost.
    s.open(false);
    s.focused = true;
    s.wait(1.0);
    assert_eq!(FOCUS.get(), 1);
    std::thread::sleep(Duration::from_millis(260));
    s.focused = false;
    s.wait(0.5);
    assert!(s.away());
}

#[test]
fn escape_closes_it_once_it_has_the_focus() {
    let mut s = Screen::full(1.0);
    s.key(Key::Escape);
    assert!(s.away());
}

/// Each screenshot copied before the popup was ever opened used to stay in memory as a picture.
#[test]
fn started_with_windows_it_reads_nothing_until_it_is_opened() {
    let mut s = Screen::empty(1.0);
    s.app.unseen = true;
    s.app.stay_away();
    s.app.keep(|keeper| demo::fill_at(keeper, NOW));
    s.app.engine.heard.fetch_add(1, Relaxed);
    s.wait(1.0);
    assert!(s.app.shown.is_empty() && s.app.textures.is_empty(), "it read copies that nobody is looking at");
    s.open(false);
    s.wait(0.5);
    assert!(!s.app.shown.is_empty() && !s.app.textures.is_empty());
}

#[test]
fn started_with_windows_it_stays_away() {
    let mut s = Screen::empty(1.0);
    // As after a quiet start.
    s.app.unseen = true;
    s.app.stay_away();
    PLACED.set(0);
    s.wait(1.0);
    for event in [Event::Due, Event::Locked, Event::Closed] {
        s.tell.send(event).unwrap();
        s.wait(0.2);
    }
    s.app.keep(|keeper| demo::fill_at(keeper, NOW));
    s.app.engine.heard.fetch_add(1, Relaxed);
    s.wait(1.0);
    assert!(s.app.waiting && PLACED.get() == 0, "it came into view by itself");
    s.open(false);
    assert!(!s.app.waiting && PLACED.get() > 0);
}

#[test]
fn the_text_cursor_keeps_off_the_word_search() {
    for scale in [1.0, 1.5] {
        let mut s = Screen::full(scale);
        // The cursor blinks, and is the only thing as thin as this.
        s.wait(0.1);
        let word = s.texts.iter().find(|(text, _)| text == "Search").unwrap().1;
        let cursor = s.thin.iter().find(|line| (line.center().y - word.center().y).abs() < 3.0 && line.right() < word.right()).copied().expect("no cursor");
        let gap = word.left() - cursor.right();
        assert!((2.5..=4.5).contains(&gap), "{gap} between {cursor:?} and {word:?}");
        assert!(cursor.left() >= ROOM + 8.0 + 10.0, "{cursor:?}");
    }
}

#[test]
fn the_arrows_choose_and_delete_deletes() {
    let mut s = Screen::full(1.0);
    for _ in 0..3 {
        s.key(Key::ArrowDown);
    }
    s.key(Key::ArrowUp);
    assert_eq!(s.app.chosen, Some(1));
    s.key(Key::Delete);
    assert_eq!(s.clips().len(), 14);
    assert!(!s.has("example.com/tickets"));
    for _ in 0..30 {
        s.key(Key::ArrowDown);
    }
    assert_eq!(s.app.chosen, Some(13));
    // It went along with the list.
    let last = places_of(&s).last().copied().unwrap();
    assert!((s.app.scroll + s.app.high - last.bottom()).abs() < 1.0);
    // Delete is for the letters too, while nothing is chosen.
    let mut s = Screen::full(1.0);
    s.write("a");
    s.key(Key::Delete);
    assert_eq!(s.clips().len(), 15);
}

#[test]
fn delete_held_down_only_takes_one() {
    let down = |s: &mut Screen, pressed| s.frame(vec![E::Key { key: Key::Delete, physical_key: None, pressed, repeat: false, modifiers: Default::default() }]);
    let mut s = Screen::full(1.0);
    s.key(Key::ArrowDown);
    for _ in 0..20 {
        down(&mut s, true);
    }
    down(&mut s, false);
    s.wait(0.5);
    assert_eq!((s.clips().len(), s.app.chosen), (14, Some(0)));
    s.key(Key::Delete);
    assert_eq!(s.clips().len(), 13);
    // The same on a copy's own page: the list it goes back to loses nothing.
    s.key(Key::ArrowRight);
    s.wait(0.5);
    assert!(s.app.page == Page::Copy);
    for _ in 0..20 {
        down(&mut s, true);
        s.wait(0.05);
    }
    down(&mut s, false);
    s.wait(0.5);
    assert_eq!((s.clips().len(), s.app.page), (12, Page::History));
}

#[test]
fn delete_is_for_the_letters_that_are_marked() {
    let mut s = Screen::full(1.0);
    s.write("e");
    s.key(Key::ArrowDown);
    assert_eq!(s.app.chosen, Some(0));
    s.key_with(Key::A, egui::Modifiers { ctrl: true, command: true, ..Default::default() });
    s.key(Key::Delete);
    assert_eq!((s.clips().len(), s.app.search.as_str()), (15, ""));
}

fn places_of(s: &Screen) -> Vec<Rect> {
    history::places_for_tests(&s.app.shown, s.app.filter == Filter::Images)
}

#[test]
fn pointing_turns_the_time_into_a_pin() {
    let mut s = Screen::full(1.0);
    s.point(row(2, 100.0));
    assert!(!s.has("6m"), "the time is still there");
    assert!(s.has("22m"), "the next row's is gone");
    let before = s.texts.iter().find(|(text, _)| text.starts_with("Milk")).unwrap().1;
    s.click(row(2, 288.0 + 8.0 - 17.0));
    s.wait(0.5);
    assert!(s.clips()[2].pinned && !s.away(), "a click on the pin is only for the pin");
    assert!(s.board.0.lock().unwrap().all.is_empty());
    s.point(pos2(ROOM + 100.0, ROOM + 20.0));
    assert!(!s.has("6m"), "a pinned one shows its pin all the time");
    assert_eq!(s.texts.iter().find(|(text, _)| text.starts_with("Milk")).unwrap().1, before, "the words moved");
    // And typing still goes to the search box.
    s.write("lemon");
    assert_eq!(s.app.shown.len(), 2);
}

#[test]
fn more_than_eight_rows_scroll() {
    let mut s = Screen::full(1.0);
    assert!(!s.has("Invoice"));
    s.point(row(3, 100.0));
    for _ in 0..20 {
        s.wheel(-1.0);
    }
    s.wait(0.5);
    assert!(s.has("Invoice") && s.has("12 Harbour Lane") && !s.has(FIRST_LINE));
    // What has gone under the bar can't be pressed there.
    for y in [20.0, 70.0, 82.0] {
        s.click(pos2(ROOM + 40.0, ROOM + y));
        assert!(!s.away(), "{y}");
    }
}

#[test]
fn gaps_are_even() {
    let s = Screen::full(1.0);
    let all = places_of(&s);
    let picture = |at: usize| matches!(s.app.shown[at].face, Face::Picture { .. });
    for at in 1..all.len() {
        let gap = all[at].top() - all[at - 1].bottom();
        assert_eq!(gap, if picture(at) || picture(at - 1) { 4.0 } else { 0.0 });
        assert_eq!(all[at].height(), if picture(at) { 96.0 } else { 38.0 });
        assert_eq!((all[at].left(), all[at].width()), (0.0, 288.0));
    }
    let mut s = s;
    s.press("Images");
    let grid = places_of(&s);
    assert_eq!((grid[1].left() - grid[0].right(), grid[2].top() - grid[0].bottom(), grid[1].right()), (8.0, 8.0, 288.0));
}

#[test]
fn an_empty_page_has_something_to_press() {
    let mut s = Screen::empty(1.0);
    assert!(s.has("Nothing copied yet"));
    s.press("Add an example");
    assert_eq!(s.clips().len(), 1);
    assert!(s.has("Click me to copy me"));
    for (filter, words) in [("Links", "No links yet"), ("Images", "No images yet"), ("Files", "No files yet")] {
        s.press(filter);
        assert!(s.has(words));
        s.press("Show all");
        assert!(s.has("Click me"));
    }
    s.write("zzz");
    s.press("Clear search");
    assert!(s.has("Click me"));
}

#[test]
fn pausing_is_said_and_undone_in_one_press() {
    let mut s = Screen::full(1.0);
    let size = s.size();
    s.open(true);
    s.press("Pause");
    assert!(s.app.engine.rules.lock().unwrap().paused && s.has("Resume"));
    assert!(Prefs::load(&s.folder).paused, "it stays so after a restart");
    s.open(false);
    assert!(s.has("Paused") && s.size().y > size.y);
    s.press("Resume");
    assert!(!s.app.engine.rules.lock().unwrap().paused && !s.has("Paused"));
    assert_eq!(s.size(), size);
}

/// What's saved now, as the next start would find it.
fn saved(s: &Screen) -> Prefs {
    Prefs::load(&s.folder)
}

#[test]
fn fewer_copies_are_asked_about_first() {
    let mut s = Screen::full(1.0);
    s.settings(Section::History);
    assert!(s.has("15 copies"));
    // Nothing is older than that, so there's nothing to ask.
    s.press("90 days");
    assert_eq!((saved(&s).days, s.app.settings.unwrap().ask), (90, None));
    s.press("Always");
    assert_eq!((saved(&s).days, s.app.keep(|keeper| keeper.limits.days)), (0, Some(0)));
    s.press("1 day");
    let Some(Ask::Fewer { days: 1, count: 500, room: 1024, gone }) = s.app.settings.unwrap().ask else { panic!("{:?}", s.app.settings) };
    let old = s.clips().iter().filter(|clip| !clip.pinned && NOW - clip.fresh >= 86_400).count();
    assert_eq!(gone, old);
    assert!(s.has(&format!("{old} copies will be deleted.")), "{:?}", s.words());
    s.press("Cancel");
    assert_eq!((saved(&s).days, s.clips().len()), (0, 15));
    s.press("1 day");
    s.click(s.texts.iter().find(|(text, _)| text == "Delete").unwrap().1.center());
    s.wait(0.5);
    assert_eq!((saved(&s).days, s.app.keep(|keeper| keeper.limits.days)), (1, Some(1)));
    assert!(s.clips().len() == 15 - old && s.clips().iter().any(|clip| clip.pinned));
}

#[test]
fn how_many_are_kept_is_asked_about_too() {
    let mut s = Screen::full(1.0);
    s.app.keep(|keeper| (0..100).for_each(|at| drop(keeper.add(New::Text(format!("Line {at}")), demo::source("Notes"), NOW).unwrap())));
    s.settings(Section::History);
    s.press("2000");
    assert_eq!(saved(&s).count, 2000);
    s.press("100");
    assert!(matches!(s.app.settings.unwrap().ask, Some(Ask::Fewer { count: 100, gone: 15, .. })), "{:?}", s.app.settings);
    s.click(s.texts.iter().find(|(text, _)| text == "Delete").unwrap().1.center());
    s.wait(0.5);
    assert_eq!((saved(&s).count, s.app.keep(|keeper| keeper.limits.count)), (100, Some(100)));
    assert_eq!(s.clips().len(), 100);
}

#[test]
fn every_switch_of_the_history_works_and_is_saved() {
    let mut s = Screen::full(1.0);
    s.settings(Section::History);
    let chip = |s: &Screen, name: &str| s.texts.iter().filter(|(text, _)| text == name).last().unwrap().1.center();
    for name in ["Text", "Links", "Images", "Files"] {
        s.click(chip(&s, name));
        s.wait(0.5);
    }
    let rules = s.app.engine.rules.lock().unwrap().clone();
    assert!(!rules.text && !rules.links && !rules.pictures && !rules.files);
    let there = saved(&s);
    assert!(!there.text && !there.links && !there.pictures && !there.files);
    s.click(chip(&s, "Links"));
    s.wait(0.5);
    assert!(s.app.engine.rules.lock().unwrap().links);
    s.press("Pinned on top");
    assert!(saved(&s).pinned_top);
    s.open(false);
    assert!(s.has("12 Harbour Lane") && s.app.shown[0].pinned && !s.app.shown[1].pinned);
    s.settings(Section::History);
    s.press("Pinned on top");
    s.open(false);
    assert!(!s.app.shown[0].pinned);
}

#[test]
fn nothing_is_hidden_behind_another_switch() {
    let mut s = Screen::full(1.0);
    s.settings(Section::History);
    assert!(s.has("Largest image"));
    s.press("5 MB");
    assert_eq!(s.app.engine.rules.lock().unwrap().most_picture, 5 << 20);
    s.press("Move repeats");
    assert_eq!(s.app.keep(|keeper| keeper.to_top), Some(false));
    s.press("Remove extra spaces");
    assert!(s.app.engine.rules.lock().unwrap().trim);
    s.press("Keep bold");
    assert!(!s.app.engine.rules.lock().unwrap().style && !saved(&s).style);
    let there = saved(&s);
    assert_eq!((there.largest, there.to_top, there.trim), (5, false, true));
    s.press("Privacy");
    s.press("10 s");
    assert_eq!((s.app.engine.rules.lock().unwrap().after, saved(&s).after), (10_000, 10));
    s.press("General");
    assert!(s.has("Reset settings"));
}

/// As happened if a backup held on to the file when Clips started: the usual settings were saved over the real ones, ignored apps and all.
#[cfg(windows)]
#[test]
fn settings_that_cannot_be_read_yet_are_waited_for_and_never_saved_over() {
    use std::os::windows::fs::OpenOptionsExt;
    let mut s = Screen::full(1.0);
    let mut chosen = Prefs { days: 1, count: 1000, keys: false, volume: 30, sounds: true, ..Prefs::default() };
    chosen.ignore(&demo::source("Mail"), true);
    chosen.save(&s.folder).unwrap();
    let (file, many) = (s.folder.join("settings.json"), s.clips().len());
    let before = std::fs::read(&file).unwrap();
    let backup = std::fs::OpenOptions::new().read(true).share_mode(0).open(&file).unwrap();
    s.app.prefs = Prefs::load(&s.folder);
    s.app.use_prefs();
    // From 1970, so that any limit is over.
    let old = s.app.keep(|keeper| keeper.add(New::Text("old".into()), demo::source("Notes"), 1)).unwrap().unwrap();
    s.open(false);
    assert!(s.has("Paused") && HIDDEN.get());
    // Whatever is pressed, nothing is kept by the wrong rules, and nothing goes.
    s.press("Resume");
    assert!(s.has("The settings can’t be read yet"), "{:?}", s.words());
    s.settings(Section::General);
    s.wait(0.5);
    s.press("Reset settings");
    s.click(s.texts.iter().find(|(text, _)| text == "Reset").unwrap().1.center());
    s.wait(0.5);
    s.press("Open with Windows + V");
    assert!(KEYS.get() && s.app.prefs == Prefs::not_yet() && s.app.engine.rules.lock().unwrap().paused);
    s.app.engine.ask(Job::Tidy);
    s.done.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_eq!(s.clips().len(), many + 1);
    drop(backup);
    assert_eq!(std::fs::read(&file).unwrap(), before);
    // The next look finds them, and all of it counts at once.
    s.tell.send(Event::Due).unwrap();
    s.wait(0.5);
    assert_eq!(s.app.prefs, chosen);
    assert!(!KEYS.get() && !HIDDEN.get());
    assert_eq!(*s.app.engine.rules.lock().unwrap(), chosen.rules());
    s.done.recv_timeout(Duration::from_secs(20)).unwrap();
    assert!(s.clips().iter().all(|clip| clip.id != old), "it's over a day old");
    s.press("Sounds");
    assert!(!saved(&s).sounds && saved(&s).ignore == chosen.ignore);
}

/// As happened with "Close window" on the bar: all of Clips ended, and nothing was kept from then on.
#[test]
fn asked_to_close_only_the_window_goes() {
    for settings in [true, false] {
        let mut s = Screen::full(1.0);
        if settings {
            s.settings(Section::General);
        }
        let mut input = RawInput::default();
        input.viewports.entry(input.viewport_id).or_default().events.push(egui::ViewportEvent::Close);
        // The way it comes while the window is minimised, when nothing is drawn.
        let out = s.ctx.clone().run_logic(&input, |ctx| s.app.asked_to_close(ctx));
        assert!(out.viewport_commands.values().flatten().any(|command| *command == egui::ViewportCommand::CancelClose));
        s.wait(0.5);
        assert!(s.app.settings.is_none() && s.app.closed && s.texts.is_empty());
        s.open(false);
        assert_eq!(s.app.shown.len(), 15);
    }
}

#[test]
fn resetting_asks_and_leaves_what_protects() {
    let mut s = Screen::full(1.0);
    s.app.prefs = Prefs { days: 0, count: 2000, sounds: true, keys: false, paste: false, at_mouse: true, clear_after: true, hidden: true, after: 30, trim: true, ..Prefs::default() };
    s.app.prefs.ignore(&demo::source("Mail"), true);
    s.settings(Section::General);
    s.press("Reset settings");
    assert!(s.has("Your copies stay."), "{:?}", s.words());
    s.press("Cancel");
    assert!(s.app.prefs.trim);
    s.press("Reset settings");
    s.click(s.texts.iter().find(|(text, _)| text == "Reset").unwrap().1.center());
    s.wait(0.5);
    let there = saved(&s);
    assert_eq!(there, Prefs { hidden: true, after: 30, ignore: vec![demo::source("Mail")], ..Prefs::default() });
    assert!(KEYS.get() && s.clips().len() == 15);
}

#[test]
fn the_keys_can_be_given_back_and_refused() {
    let mut s = Screen::full(1.0);
    s.settings(Section::General);
    s.press("Open with Windows + V");
    assert!(!KEYS.get() && !saved(&s).keys);
    // What only matters with them goes along.
    assert!(!s.has("When I pick a copy") && !s.has("Open at"));
    s.press("Open with Windows + V");
    assert!(KEYS.get() && saved(&s).keys && s.has("Open at"));
    s.press("Open with Windows + V");
    s.app.keys = |_, _| false;
    s.press("Open with Windows + V");
    assert!(s.has("Windows won’t share it") && !s.has("Open at") && s.app.keys_refused);
}

#[test]
fn a_pick_after_the_keys_is_pasted() {
    let mut s = Screen::full(1.0);
    let count = |s: &Screen| {
        s.put();
        PASTED.load(Relaxed)
    };
    // The keyboard is enough: it's in the search box, and the arrows and Enter do the rest.
    s.open_by_keys();
    s.write("lemon");
    s.key(Key::ArrowDown);
    s.key(Key::Enter);
    assert_eq!((count(&s), BACK.get()), (1, 1));
    // Opened by the icon, nobody is there to paste into. The keyboard still goes to the last one used.
    s.open(false);
    s.click(row(0, 100.0));
    assert_eq!((count(&s), BACK.get()), (1, 2));
    s.settings(Section::General);
    s.press("Copy it");
    assert!(!saved(&s).paste);
    s.open_by_keys();
    s.click(row(0, 100.0));
    assert_eq!((count(&s), BACK.get()), (1, 3));
    // Nothing is pasted if it couldn't be copied.
    s.app.prefs.paste = true;
    s.open_by_keys();
    s.board.0.lock().unwrap().busy = true;
    s.click(row(0, 100.0));
    s.done.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_eq!(PASTED.load(Relaxed), 1);
    // Escape only gives the keyboard back.
    s.open_by_keys();
    s.key(Key::Escape);
    assert_eq!((PASTED.load(Relaxed), BACK.get()), (1, 5));
}

#[test]
fn enter_right_after_the_keys_pastes_the_newest() {
    // Of its own: other tests paste at the same time.
    static PASTES: AtomicUsize = AtomicUsize::new(0);
    let mut s = Screen::full(1.0);
    s.app.paste = |_| {
        PASTES.fetch_add(1, Relaxed);
    };
    let all = s.clips();
    let Body::Text(newest) = &all.iter().max_by_key(|clip| clip.at).unwrap().body else { panic!("the newest isn't text") };
    // Also once the mouse has moved, which puts the arrows' light out.
    for (times, moved) in [(1, false), (2, true)] {
        s.open_by_keys();
        assert_eq!(s.app.chosen, Some(0));
        if moved {
            s.point(row(3, 100.0));
            s.point(row(4, 100.0));
            assert_eq!(s.app.chosen, None);
        }
        s.key(Key::Enter);
        assert_eq!(s.put(), *newest);
        assert_eq!(PASTES.load(Relaxed), times);
        s.wait(1.0);
    }
    // The first press of an arrow goes to the second one.
    s.open_by_keys();
    s.key(Key::ArrowDown);
    assert_eq!(s.app.chosen, Some(1));
    // Opened by its icon, nothing is chosen and Enter does nothing.
    s.open(false);
    s.key(Key::Enter);
    assert!(s.app.chosen.is_none() && !s.app.closed && !s.app.leaving);
}

#[test]
fn the_keys_open_the_history_over_the_settings() {
    let mut s = Screen::full(1.0);
    s.settings(Section::About);
    s.open_by_keys();
    assert!(s.app.settings.is_none() && s.has(FIRST_LINE));
}

#[test]
fn over_the_settings_the_history_takes_the_keyboard_at_once() {
    // Of its own: other tests paste at the same time.
    static PASTES: AtomicUsize = AtomicUsize::new(0);
    let mut s = Screen::full(1.0);
    s.app.paste = |_| {
        PASTES.fetch_add(1, Relaxed);
    };
    s.settings(Section::General);
    s.open_by_keys();
    s.write("lemon");
    s.key(Key::ArrowDown);
    s.key(Key::Enter);
    s.put();
    assert_eq!((PASTES.load(Relaxed), BACK.get()), (1, 1));
    // And Escape: first what's typed, then away.
    s.settings(Section::General);
    s.open_by_keys();
    s.write("lemon");
    s.key(Key::Escape);
    assert!(!s.app.closed && s.app.search.is_empty());
    s.key(Key::Escape);
    s.wait(1.0);
    assert!(s.app.closed);
}

#[test]
fn escape_gives_the_keyboard_back_however_it_was_opened() {
    let mut s = Screen::full(1.0);
    for (times, menu) in [(1, false), (2, true)] {
        s.open(menu);
        s.key(Key::Escape);
        s.wait(1.0);
        assert!(s.app.closed);
        assert_eq!(BACK.get(), times, "menu: {menu}");
    }
}

#[test]
fn a_click_elsewhere_keeps_the_keyboard_where_it_was_clicked() {
    let mut s = Screen::full(1.0);
    // Another window took the focus, or it was told that someone clicked beside it before it ever had it.
    s.open_by_keys();
    std::thread::sleep(Duration::from_millis(260));
    s.focused = false;
    s.wait(1.0);
    assert!(s.app.closed);
    s.focused = true;
    s.open_by_keys();
    s.tell.send(Event::Closed).unwrap();
    s.wait(1.0);
    assert!(s.app.closed);
    assert_eq!(BACK.get(), 0);
}

#[test]
fn the_keys_close_it_while_it_has_the_focus() {
    // Of its own: other tests paste at the same time.
    static PASTES: AtomicUsize = AtomicUsize::new(0);
    let mut s = Screen::full(1.0);
    s.app.paste = |_| {
        PASTES.fetch_add(1, Relaxed);
    };
    for _ in 0..3 {
        s.open_by_keys();
        assert!(s.app.had_focus && !s.app.closed);
        s.write("lemon");
        s.tell.send(Event::Closed).unwrap();
        s.wait(1.0);
        assert!(s.app.closed && s.app.search.is_empty() && s.app.front.is_none());
    }
    // It pasted nothing.
    assert_eq!(PASTES.load(Relaxed), 0);
}

#[test]
fn the_rest_of_general_works() {
    let mut s = Screen::full(1.0);
    let normal = s.size().y;
    s.settings(Section::General);
    s.press("Mouse");
    assert!(saved(&s).at_mouse);
    s.press("Taskbar");
    assert!(!saved(&s).at_mouse && !saved(&s).at_text);
    s.press("Text cursor");
    assert!(!saved(&s).at_mouse && saved(&s).at_text);
    for (name, height) in [("Short", Height::Short), ("Tall", Height::Tall)] {
        s.settings(Section::General);
        s.press(name);
        assert_eq!(saved(&s).height, height);
        s.open(false);
        assert_eq!(s.size().y > normal, height == Height::Tall, "{name}");
        assert!((s.size().y - normal).abs() > OPTION);
    }
    s.settings(Section::General);
    assert_eq!(SOUNDS.get(), 0, "sounds are off until they're wanted");
    s.press("Sounds");
    assert!(saved(&s).sounds && SOUNDS.get() == 1);
    s.press("Start with Windows");
    assert!(s.app.along);
    s.app.start = |_| Err("no".into());
    s.press("Start with Windows");
    assert!(s.app.along && s.has("Windows refused that"));
    s.open(false);
    let before = SOUNDS.get();
    s.click(row(0, 100.0));
    assert_eq!(SOUNDS.get(), before + 1);
}

#[test]
fn a_pause_ends_by_itself() {
    let mut s = Screen::full(1.0);
    s.settings(Section::Privacy);
    s.press("10 min");
    assert!(s.has("Paused") && s.has("10 min left"));
    assert_eq!((saved(&s).paused, saved(&s).until), (true, Some(NOW + 600)));
    let rules = s.app.engine.rules.lock().unwrap().clone();
    assert!(rules.clone().at(NOW + 599).paused && !rules.at(NOW + 600).paused);
    s.app.clock = || NOW + 300;
    s.tell.send(Event::Due).unwrap();
    s.wait(0.5);
    assert!(s.app.prefs.paused && s.has("5 min left"));
    s.app.clock = || NOW + 600;
    s.tell.send(Event::Due).unwrap();
    s.wait(0.5);
    assert!(!s.app.prefs.paused && !saved(&s).paused && s.has("1 hour"));
    s.press("Until I resume");
    assert_eq!((saved(&s).paused, saved(&s).until), (true, None));
    s.press("Resume");
    assert!(!saved(&s).paused && !s.app.engine.rules.lock().unwrap().paused);
}

#[test]
fn the_rest_of_privacy_works() {
    let mut s = Screen::full(1.0);
    s.settings(Section::Privacy);
    assert!(s.has("Encrypted") && s.has("Kept on this PC"));
    s.press("Hide from screenshots");
    assert!(HIDDEN.get() && saved(&s).hidden);
    s.app.hide = |_, _| false;
    s.press("Hide from screenshots");
    assert!(saved(&s).hidden && s.has("Windows wouldn’t do that"), "it says it's off, and it isn't");
    s.press("After a restart");
    assert!(saved(&s).clear_restart && !saved(&s).clear_after && !s.app.clear_after.load(Relaxed));
    s.press("When I quit");
    assert!(saved(&s).clear_after && !saved(&s).clear_restart && s.app.clear_after.load(Relaxed));
    Engine::last_clear(&s.app.engine.state);
    let left = Keeper::open(&s.folder, Box::new(Open)).map_err(|(why, _)| why).unwrap();
    assert_eq!(left.clips().len(), 1);
    assert!(left.clips()[0].pinned);
}

#[test]
fn programs_can_be_ignored_but_stash_and_swap_always_are() {
    let mut s = Screen::full(1.0);
    s.settings(Section::Privacy);
    s.press("Ignored apps");
    let names: Vec<&str> = s.words().into_iter().filter(|word| ["Stash", "Swap", "Clips", "Browser", "Studio", "Mail", "Always"].contains(word)).collect();
    // "Clips" is only the name over the sidebar.
    assert_eq!(names, ["Clips", "Stash", "Always", "Swap", "Always", "Browser", "Studio", "Mail"]);
    s.press("Stash");
    s.press("Swap");
    assert!(s.app.prefs.ignore.is_empty());
    s.press("Studio");
    assert!(s.app.engine.rules.lock().unwrap().ignore.contains("studio.exe") && saved(&s).ignores(&demo::source("Studio")));
    s.press("Studio");
    assert!(s.app.engine.rules.lock().unwrap().ignore.is_empty() && saved(&s).ignore.is_empty());
}

#[test]
fn clearing_from_the_settings_asks_too() {
    let mut s = Screen::full(1.0);
    s.settings(Section::History);
    s.press("Clear history");
    let sure = |s: &mut Screen| {
        s.click(s.texts.iter().find(|(text, _)| text == "Clear").unwrap().1.center());
        s.wait(0.5);
    };
    // What's behind the question can't be pressed.
    s.press("Pinned on top");
    assert!(!s.app.prefs.pinned_top);
    sure(&mut s);
    assert!(s.clips().len() == 1 && s.has("1 copy"));
    s.press("Clear history");
    s.press("Pinned ones too");
    sure(&mut s);
    assert!(s.clips().is_empty() && s.has("No copies yet") && s.has("Copy something"));
}

#[test]
fn what_it_takes_is_said_in_few_letters() {
    for (bytes, says) in [(0, "Copy something"), (900, "Under 1 KB"), (20_480, "20 KB"), (2_600_000, "2.5 MB"), (200 << 20, "200 MB"), ((1 << 30) - 1, "1.0 GB"), (3 << 29, "1.5 GB")] {
        assert_eq!(settings::size_for_tests(bytes), says);
    }
}

#[test]
fn starting_with_windows_is_off_until_asked_for() {
    let mut s = Screen::full(1.0);
    s.settings(Section::General);
    assert!(!s.app.along);
    s.press("Start with Windows");
    assert!(s.app.along);
    s.app.start = |_| Err("no".into());
    s.press("Start with Windows");
    assert!(s.app.along && s.has("Windows refused that"));
}

#[test]
fn a_damaged_history_says_so_and_goes_back() {
    let spoil = |copy: bool| {
        move |folder: &std::path::Path| {
            Keeper::open(folder, Box::new(Open)).map_err(|(why, _)| why).unwrap().add(New::Text("From before".into()), demo::source("Notes"), NOW).unwrap();
            std::fs::write(clips::vault::file(folder), "nonsense").unwrap();
            if copy {
                std::fs::write(clips::vault::latest(folder), "nonsense").unwrap();
            }
        }
    };
    let mut s = Screen::start(1.0, spoil(false));
    assert!(s.has("The history is damaged"));
    s.press("Go back to last save");
    assert!(s.has("From before"), "{:?}", s.words());
    let mut s = Screen::start(1.0, spoil(true));
    assert!(!s.has("Go back"));
    s.press("Set it aside, start new");
    assert!(s.has("Nothing copied yet"));
    assert_eq!(std::fs::read_dir(clips::vault::aside(&s.folder)).unwrap().count(), 1);
}

#[test]
fn a_history_that_was_held_up_is_there_the_next_time_it_opens() {
    let held = std::rc::Rc::new(Cell::new(None));
    let keep = held.clone();
    let mut s = Screen::start(1.0, move |folder| {
        let mut keeper = Keeper::open(folder, Box::new(Open)).map_err(|(why, _)| why).unwrap();
        (0..6).for_each(|n| drop(keeper.add(New::Text(format!("Row {n}")), demo::source("Notes"), engine::now()).unwrap()));
        drop(keeper);
        #[cfg(windows)]
        keep.set(Some(std::fs::File::open(folder.join("in use")).unwrap()));
        #[cfg(target_os = "linux")]
        keep.set(Some(clips::disk::only(&folder.join("in use")).unwrap()));
    });
    assert!(s.has("The history is already open"));
    held.take();
    while s.done.try_recv().is_ok() {}
    s.open(false);
    s.done.recv_timeout(Duration::from_secs(20)).unwrap();
    s.wait(0.3);
    assert!(s.has("Row 5") && s.has("Row 0"), "{:?}", s.words());
    assert_eq!(s.app.high, 6.0 * OPTION);
}

#[test]
fn a_pick_that_fails_is_said_at_once() {
    thread_local! { static TOLD: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(Vec::new()) }; }
    let mut s = Screen::full(1.0);
    s.app.tell = |what, why| TOLD.with_borrow_mut(|told| told.push((what, why)));
    s.board.0.lock().unwrap().busy = true;
    s.click(row(0, 100.0));
    s.done.recv_timeout(Duration::from_secs(20)).unwrap();
    s.wait(0.5);
    s.app.speak();
    s.app.speak();
    assert_eq!(TOLD.take(), [("Nothing was copied".to_owned(), "Another app is using the clipboard".to_owned())]);
    // With the popup open again by then, it's said there.
    s.click(row(0, 100.0));
    s.open(false);
    s.click(row(0, 100.0));
    s.done.recv_timeout(Duration::from_secs(20)).unwrap();
    s.open(false);
    s.app.speak();
    s.wait(0.1);
    assert!(s.has("Another app is using") && TOLD.take().is_empty());
    s.press("OK");
    assert!(!s.has("Another app is using"));
}

#[test]
fn a_copy_that_was_left_out_is_said_once() {
    use clips::board::Skip;
    let mut s = Screen::full(1.0);
    let miss = |s: &Screen, at| *s.app.engine.missed.lock().unwrap() = Some((Skip::Near("Stash"), at));
    miss(&s, NOW - 60);
    s.open(false);
    assert!(s.has("Not kept, as Stash was open"));
    s.press("OK");
    assert!(!s.has("Not kept, as Stash was open"));
    s.open(false);
    assert!(!s.has("Not kept, as Stash was open"));
    miss(&s, NOW - 601);
    s.open(false);
    assert!(!s.has("Not kept, as Stash was open"), "nobody's looking for it any more");
}

/// So little room that the images there take this part of it.
fn leave(s: &mut Screen, part: f64) {
    s.app.keep(|keeper| keeper.limits.pictures = (keeper.room_used() as f64 / part) as u64).unwrap();
    s.open(false);
}

#[test]
fn images_have_a_meter_that_turns_amber_before_any_go() {
    let mut s = Screen::full(1.0);
    let size = s.size();
    assert!(!s.texts.iter().any(|(text, _)| text.ends_with(" of 1 GB")), "only under the images");
    s.press("Images");
    assert!(s.texts.iter().any(|(text, _)| text.ends_with(" KB of 1 GB")), "{:?}", s.words());
    assert!(!s.has("More") && s.size() == size, "the popup stays as high as it was");
    leave(&mut s, 0.86);
    s.press("Images");
    assert!(!s.has("More"));
    leave(&mut s, 0.9);
    assert!(!s.has("More"), "the others know nothing of it");
    s.press("Images");
    s.press("More");
    assert!(s.texts.iter().any(|(text, _)| text.ends_with(" KB of 5 GB")) && !s.has("More"), "{:?}", s.words());
    assert_eq!((saved(&s).room, s.app.keep(|keeper| keeper.limits.pictures)), (5120, Some(5 << 30)), "it counts at once");
    // At the most there is, there's no more to press for.
    leave(&mut s, 0.9);
    s.app.prefs.room = 20_480;
    s.press("Images");
    assert!(!s.has("More"));
}

#[test]
fn the_meter_gives_way_to_what_matters_more_and_to_no_images() {
    let mut s = Screen::full(1.0);
    let meter = |s: &Screen| s.texts.iter().any(|(text, _)| text.ends_with(" of 1 GB"));
    s.press("Images");
    assert!(meter(&s));
    s.app.note = Some("Something went wrong".into());
    s.wait(0.2);
    assert!(s.has("Something went wrong") && !meter(&s));
    s.press("OK");
    assert!(meter(&s));
    // The last row can be reached with the keyboard and with the wheel, and ends above it.
    s.key(Key::End);
    s.wait(0.5);
    let list = s.app.shown.len() - 1;
    let place = history::places_for_tests(&s.app.shown, true)[list];
    assert!(place.bottom() - s.app.scroll <= s.app.high - 44.0 + 0.5);
    s.app.keep(|keeper| keeper.clear(true, NOW)).unwrap().unwrap();
    s.app.keep(|keeper| keeper.add(New::Text("words".into()), demo::source("Notes"), NOW).map(drop)).unwrap().unwrap();
    s.wait(1.0);
    assert!(s.has("No images yet") && !meter(&s));
}

#[test]
fn less_room_for_images_asks_first() {
    // Three that say they take 100 MB each. Their files aren't needed for this.
    let clips = (0..3u8).map(|n| Clip { id: format!("{n:032x}"), at: engine::now(), fresh: engine::now(), source: demo::source("Paint"), pinned: false, body: Body::Picture { wide: 9, high: 9, bytes: 100 << 20, hash: Default::default() }, styled: 0 }).collect();
    let mut s = Screen::start(1.0, |folder| clips::vault::Vault::new(&Open).unwrap().save(folder, &clips::vault::Contents { clips }, 0).unwrap());
    assert_eq!(s.clips().len(), 3, "there's room for them now");
    s.settings(Section::History);
    assert!(s.has("300 MB"));
    s.press("5 GB");
    assert_eq!((s.app.prefs.room, Prefs::read(&s.folder).unwrap().room), (5120, 5120));
    s.press("256 MB");
    let Some(Ask::Fewer { days: 30, count: 500, room: 256, gone }) = s.app.settings.unwrap().ask else { panic!("{:?}", s.app.settings) };
    assert_eq!(gone, 1);
    assert!(s.has("1 copy will be deleted."));
    s.press("Cancel");
    assert_eq!((s.app.prefs.room, s.clips().len()), (5120, 3));
    s.press("256 MB");
    s.press("Delete");
    assert_eq!((s.app.prefs.room, s.clips().len()), (256, 2));
}

#[test]
fn words_stay_inside_and_never_cross() {
    let mut s = Screen::full(1.0);
    s.app.keep(|keeper| {
        keeper.add(New::Text("W".repeat(900)), demo::source("Notes"), NOW).unwrap();
        keeper.add(New::Text(format!("https://{}.example/{}", "w".repeat(60), "x".repeat(300))), demo::source("Notes"), NOW).unwrap();
        keeper.add(New::Text("\n\n\t  多行 العربية\r\nsecond".into()), demo::source("A program with a name that goes on and on and on"), NOW).unwrap();
        keeper.add(New::Files(vec!["C:\\".to_owned() + &"long ".repeat(40)]), demo::source("Files"), NOW).unwrap();
    });
    s.app.note = Some("Something went wrong with a name that goes on and on and on".into());
    for page in [Page::History, Page::Menu] {
        s.open(page != Page::History);
        s.app.page = page;
        s.point(row(1, 60.0));
        let sheet = Rect::from_min_size(Pos2::ZERO, s.size()).shrink(ROOM + 8.0);
        for (i, (text, rect)) in s.texts.iter().enumerate() {
            assert!(sheet.expand(0.5).contains_rect(*rect), "{text} sticks out in {page:?}: {rect:?}");
            assert!(s.texts[i + 1..].iter().all(|(_, other)| !other.shrink(1.0).intersects(*rect)), "{text} runs into something in {page:?}");
        }
        let window = Rect::from_min_size(Pos2::ZERO, s.size());
        assert!(window.expand(1.0).contains_rect(s.ink), "{:?} is cut off by {window:?}", s.ink);
    }
}

#[test]
fn nothing_moves_once_it_has_arrived() {
    let mut s = Screen::full(1.0);
    for page in [Page::History, Page::Menu] {
        s.open(page != Page::History);
        s.app.page = page;
        // The search box has a cursor that blinks, so it's the pages without one that have to be quite still.
        s.wait(1.0);
        let least = if page == Page::History { 0.2 } else { 3600.0 };
        assert!(s.delay > Duration::from_secs_f32(least), "it wants another frame in {:?} on {page:?}", s.delay);
    }
}

#[test]
fn nothing_copied_is_left_in_view_once_it_is_closed() {
    let mut s = Screen::full(1.0);
    s.write("light");
    s.tell.send(Event::Locked).unwrap();
    let ctx = s.ctx.clone();
    s.app.take_events(&ctx);
    assert!(s.app.shown.is_empty() && s.app.textures.is_empty() && s.app.search.is_empty());
}

#[test]
fn what_is_new_shows_up_while_it_is_open() {
    let mut s = Screen::full(1.0);
    s.app.keep(|keeper| keeper.add(New::Text("Brand new".into()), demo::source("Notes"), NOW)).unwrap().unwrap();
    s.wait(0.1);
    assert_eq!(s.words()[5], "Brand new");
}

#[test]
fn eight_rows_of_text_fit_exactly() {
    let mut s = Screen::empty(1.0);
    s.app.keep(|keeper| (0..12).for_each(|at| drop(keeper.add(New::Text(format!("Line {at}")), demo::source("Notes"), NOW).unwrap())));
    s.open(false);
    assert_eq!(s.app.high, 8.0 * 38.0);
}

// ------------------------------------------------------------ one copy, all of it

const LONG: &str = "Thanks Robin, see you all on Thursday at six. I’ll bring the projector and the long cable.";

/// Finds it, and opens it with the other mouse button.
fn look(s: &mut Screen, words: &str) {
    s.write(words);
    s.other_click(row(0, 100.0));
    s.wait(0.5);
    assert_eq!(s.app.page, Page::Copy);
}

#[test]
fn the_other_mouse_button_shows_all_of_a_copy() {
    let mut s = Screen::full(1.0);
    look(&mut s, "Robin");
    assert_eq!(s.words(), ["Mail", "9 hours ago", LONG, "Copy"], "opened by the icon there's nobody to paste to");
    let text = s.texts.iter().find(|(text, _)| text == LONG).unwrap().1;
    assert!(text.height() > 40.0, "it isn't all there: {text:?}");
    assert!(s.board.0.lock().unwrap().all.is_empty() && !s.away(), "it was picked");
    // Back to what was found.
    s.key(Key::Escape);
    assert_eq!((s.app.page, s.app.search.as_str(), s.app.shown.len()), (Page::History, "Robin", 1));
    s.key(Key::ArrowDown);
    s.key(Key::ArrowRight);
    assert_eq!(s.app.page, Page::Copy);
    s.key(Key::ArrowLeft);
    assert!(s.app.page == Page::History && s.app.opened.is_none());
    // With the keyboard back where it was.
    s.key(Key::Backspace);
    assert_eq!(s.app.search, "Robi");
}

#[test]
fn a_copy_is_pasted_or_only_copied_from_its_page() {
    // Of its own: other tests paste at the same time.
    static PASTES: AtomicUsize = AtomicUsize::new(0);
    let mut s = Screen::full(1.0);
    s.app.paste = |_| {
        PASTES.fetch_add(1, Relaxed);
    };
    // Pressed on purpose, it's pasted whatever a click in the list does.
    s.app.prefs.paste = false;
    for (press, pastes) in [("Copy", 0), ("Paste", 1)] {
        s.open_by_keys();
        look(&mut s, "Robin");
        s.click(s.at(press));
        assert_eq!((s.put().as_str(), PASTES.load(Relaxed)), (LONG, pastes), "{press}");
        s.wait(0.5);
        assert!(s.away() && s.app.opened.is_none());
    }
    s.open_by_keys();
    look(&mut s, "Robin");
    s.key(Key::Enter);
    s.put();
    assert_eq!((PASTES.load(Relaxed), BACK.get()), (2, 3));
    s.open(false);
    s.press("Images");
    s.other_click(row(0, 40.0));
    s.sharp();
    s.click(s.at("Copy"));
    assert_eq!(s.put(), "");
    assert!(s.board.0.lock().unwrap().all.iter().any(|(format, _)| *format == Format::Png));
}

#[test]
fn shift_and_enter_pastes_only_the_words() {
    // Of its own: other tests paste at the same time.
    static PASTES: AtomicUsize = AtomicUsize::new(0);
    let mut s = Screen::full(1.0);
    s.app.paste = |_| {
        PASTES.fetch_add(1, Relaxed);
    };
    let look = b"Version:0.9\r\nStartHTML:0000000105\r\nEndHTML:0000000200\r\nStartFragment:0000000105\r\nEndFragment:0000000124\r\n<b>Harbour lights</b>\0".to_vec();
    let add = |s: &Screen, words: &str| s.app.keep(|keeper| keeper.add(clips::keeper::New::Styled(words.into(), look.clone().into()), demo::source("Notes"), NOW + 1)).unwrap().unwrap();
    add(&s, "Harbour lights");
    let styled = |s: &Screen| s.board.0.lock().unwrap().all.iter().any(|(format, _)| *format == Format::Html);
    let mut pastes = 0;
    let mut pasted = |s: &mut Screen, plain: bool, how: &str| {
        pastes += 1;
        assert_eq!((s.put().as_str(), styled(s), PASTES.load(Relaxed)), ("Harbour lights", !plain, pastes), "{how}");
        s.wait(1.0);
        assert!(s.away(), "{how}");
    };
    for (plain, keys) in [(false, egui::Modifiers::NONE), (true, egui::Modifiers::SHIFT), (false, egui::Modifiers::NONE)] {
        // The newest, right after the keys.
        s.open_by_keys();
        s.key_with(Key::Enter, keys);
        pasted(&mut s, plain, "the newest");
        // One that was searched for.
        s.open_by_keys();
        s.write("harbour li");
        s.key_with(Key::Enter, keys);
        pasted(&mut s, plain, "searched");
        // From its own page.
        s.open_by_keys();
        s.key(Key::ArrowRight);
        assert_eq!(s.app.page, Page::Copy);
        s.key_with(Key::Enter, keys);
        pasted(&mut s, plain, "its page");
        // One that the Tab key went to: past the kinds and the gear.
        s.open_by_keys();
        let row = Id::unique(("copy", s.app.shown[0].id.as_str()));
        s.ctx.memory_mut(|m| m.request_focus(row));
        s.frame(Vec::new());
        s.key_with(Key::Enter, keys);
        pasted(&mut s, plain, "the Tab key");
    }
    // A click is as it was, and nothing of what's kept has changed.
    s.open_by_keys();
    s.click(row(0, 100.0));
    pasted(&mut s, false, "a click");
    assert_eq!(s.clips().iter().filter(|clip| clip.styled > 0).count(), 1);
    // An image has no words, so it's the image.
    s.open_by_keys();
    s.press("Images");
    s.key(Key::ArrowDown);
    s.key_with(Key::Enter, egui::Modifiers::SHIFT);
    s.put();
    assert!(s.board.0.lock().unwrap().all.iter().any(|(format, _)| *format == Format::Png));
}

#[test]
fn a_link_opens_in_the_browser() {
    thread_local! { static WENT: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) }; }
    let mut s = Screen::full(1.0);
    s.app.browse = |to| WENT.with_borrow_mut(|all| all.push(to.into()));
    s.app.keep(|keeper| keeper.add(New::Text(" www.example.org/a?b=1 ".into()), demo::source("Notes"), NOW)).unwrap().unwrap();
    for words in ["example.org", "old-lighthouse"] {
        s.open_by_keys();
        look(&mut s, words);
        assert!(s.has("Paste") && WENT.with_borrow(|all| !all.iter().any(|to| to.contains(words))));
        s.press("Open");
        assert!(s.away() && s.board.0.lock().unwrap().all.is_empty());
    }
    assert_eq!(WENT.take(), ["https://www.example.org/a?b=1", "https://maps.example.com/eastbridge/old-lighthouse"]);
    assert_eq!(BACK.get(), 0, "the keyboard is the browser's");
}

#[test]
fn a_copy_is_pinned_and_deleted_from_its_page() {
    let mut s = Screen::full(1.0);
    look(&mut s, "Robin");
    let tool = |s: &Screen, from_right: f32| pos2(s.size().x - ROOM - from_right, ROOM + 26.0);
    s.click(tool(&s, 57.0));
    s.wait(0.5);
    let robin = |s: &Screen| s.clips().into_iter().find(|clip| clip.body.text() == Some(LONG));
    assert!(robin(&s).unwrap().pinned && s.app.page == Page::Copy);
    s.click(tool(&s, 57.0));
    s.wait(0.5);
    assert!(!robin(&s).unwrap().pinned);
    s.click(tool(&s, 25.0));
    s.wait(0.5);
    assert!(robin(&s).is_none() && s.app.page == Page::History && s.has("Nothing found"));
    s.press("Clear search");
    look(&mut s, "lemons");
    s.key(Key::Delete);
    assert_eq!((s.clips().len(), s.app.page), (13, Page::History));
}

#[test]
fn a_copy_that_goes_while_it_is_looked_at_takes_its_page_along() {
    let mut s = Screen::full(1.0);
    look(&mut s, "Robin");
    s.app.keep(|keeper| keeper.clear(true, NOW)).unwrap().unwrap();
    s.wait(0.5);
    assert!(s.app.page == Page::History && s.app.opened.is_none() && !s.has("Thanks"));
    // Nor is anything of it left once the popup is closed.
    let mut s = Screen::full(1.0);
    look(&mut s, "Robin");
    s.tell.send(Event::Locked).unwrap();
    let ctx = s.ctx.clone();
    s.app.take_events(&ctx);
    assert!(s.app.opened.is_none());
    s.open(false);
    assert!(s.app.page == Page::History && s.has(FIRST_LINE));
}

#[test]
fn a_long_copy_scrolls_and_the_list_stays_where_it_was() {
    let mut s = Screen::full(1.0);
    let many: String = (0..90).map(|at| format!("Line number {at} of a long one\n")).collect();
    s.app.keep(|keeper| keeper.add(New::Text(many), demo::source("Notes"), 1)).unwrap().unwrap();
    s.open(false);
    s.point(row(3, 100.0));
    for _ in 0..30 {
        s.wheel(-1.0);
    }
    s.wait(0.5);
    let scroll = s.app.scroll;
    assert!(scroll > 100.0);
    let last = s.at("12 Harbour");
    s.other_click(last);
    s.wait(0.5);
    assert!(s.has("12 Harbour") && s.app.scroll == 0.0);
    s.key(Key::Escape);
    assert_eq!((s.app.scroll, s.at("12 Harbour")), (scroll, last));
    look(&mut s, "Line number 89");
    let sheet = Rect::from_min_size(Pos2::ZERO, s.size()).shrink(ROOM);
    assert!((sheet.height() - (52.0 + 300.0 + 10.0 + 38.0 + 10.0)).abs() < 1.0, "{sheet:?}");
    s.point(sheet.center());
    for _ in 0..60 {
        s.wheel(-1.0);
    }
    s.wait(0.5);
    // 90 lines of 20, and as much under the last one as over the first.
    assert!((s.app.scroll - (90.0 * 20.0 + 2.0 * 14.0 - 300.0)).abs() < 24.0, "{}", s.app.scroll);
}

#[test]
fn far_too_much_text_is_shown_as_far_as_it_goes() {
    let mut s = Screen::full(1.0);
    s.app.keep(|keeper| keeper.add(New::Text("wort ".repeat(400_000)), demo::source("Notes"), NOW)).unwrap().unwrap();
    s.open(false);
    let start = Instant::now();
    s.other_click(row(0, 100.0));
    s.wait(0.5);
    assert!(start.elapsed() < Duration::from_secs(8), "{:?}", start.elapsed());
    assert!(s.words()[2].ends_with("Only the start is shown") && s.words()[2].chars().count() < 20_100);
    // All of it is copied all the same.
    s.click(s.at("Copy"));
    assert_eq!(s.put().len(), 2_000_000);
}

#[test]
fn a_page_of_its_own_stays_inside_and_rests() {
    let mut s = Screen::full(1.0);
    s.app.keep(|keeper| {
        keeper.add(New::Text(format!("zz {}", "W".repeat(900))), demo::source("A program with a name that goes on and on and on"), NOW).unwrap();
        keeper.add(New::Text(format!("https://zz.{}.example/{}", "w".repeat(60), "x".repeat(300))), demo::source("Notes"), NOW).unwrap();
        keeper.add(New::Text("zz\r\n\t多行 العربية\r\nthird".into()), Source::default(), NOW).unwrap();
        keeper.add(New::Files((0..40).map(|at| format!("C:\\zz {}{at}.txt", "long ".repeat(20))).collect()), demo::source("Files"), NOW).unwrap();
    });
    for at in 0..4 {
        for keys in [false, true] {
            if keys { s.open_by_keys() } else { s.open(false) }
            s.write("zz");
            s.other_click(row(at, 60.0));
            s.wait(1.0);
            let sheet = Rect::from_min_size(Pos2::ZERO, s.size()).shrink(ROOM + 8.0);
            for (i, (text, rect)) in s.texts.iter().enumerate() {
                assert!(sheet.contains_rect(*rect), "{text} sticks out: {rect:?}");
                assert!(s.texts[i + 1..].iter().all(|(_, other)| !other.shrink(1.0).intersects(*rect)), "{text} runs into something");
            }
            assert!(s.delay > Duration::from_secs(3600), "it wants another frame in {:?}", s.delay);
        }
    }
}

#[test]
fn the_gear_opens_the_settings() {
    let mut s = Screen::full(1.0);
    s.click(pos2(s.size().x - ROOM - 26.0, ROOM + 24.0));
    s.wait(0.5);
    assert!(s.app.settings.is_some_and(|settings| settings.section == Section::Copies));
}

/// Every page of the settings, and every question.
pub fn all_settings(mut each: impl FnMut(&mut Screen, &str), scale: f32) {
    for sounds in [false, true] {
        let mut s = Screen::full(scale);
        s.app.prefs.sounds = sounds;
        for section in [Section::Copies, Section::General, Section::History, Section::Privacy, Section::About] {
            s.settings(section);
            each(&mut s, &format!("{section:?}{}", if sounds { ", with sounds" } else { "" }));
        }
    }
    let mut s = Screen::full(scale);
    s.app.running = || ["Browser", "Studio", "Files", "Paint", "Terminal", "Music", "Photos", "Calendar", "Chat", "A program with a name that goes on and on and on, further than anyone would think it could"].map(demo::source).to_vec();
    s.settings(Section::Privacy);
    s.press("Ignored apps");
    s.press("Studio");
    each(&mut s, "Ignored apps");
    for _ in 0..20 {
        s.point(pos2(500.0, 300.0));
        s.wheel(-1.0);
    }
    s.wait(0.5);
    each(&mut s, "Ignored apps, the end");
    s.key(Key::Escape);
    s.press("1 hour");
    each(&mut s, "Paused");
    s.settings(Section::History);
    s.press("7 days");
    each(&mut s, "Asked, fewer");
    s.press("Cancel");
    s.press("Clear history");
    each(&mut s, "Asked, clear");
    s.settings(Section::General);
    s.press("Reset settings");
    each(&mut s, "Asked, reset");
    s.press("Cancel");
    s.app.keys = |_, _| false;
    s.press("Open with Windows + V");
    s.press("Open with Windows + V");
    each(&mut s, "Keys refused");
    #[cfg(target_os = "linux")]
    {
        s.app.chooses = true;
        s.app.listen = |_| {
            let (tell, heard) = mpsc::channel();
            std::mem::forget(tell);
            heard
        };
        s.app.set_keys(true);
        s.wait(0.5);
        each(&mut s, "Keys refused, others to choose");
        s.press("Keys");
        s.point(pos2(500.0, 20.0));
        s.wait(0.5);
        each(&mut s, "Keys, listening");
        s.press("Keys");
    }
    s.settings(Section::Privacy);
    s.app.note = Some("Windows wouldn’t do that".into());
    s.wait(0.2);
    each(&mut s, "Trouble");
    let mut s = Screen::empty(scale);
    s.settings(Section::History);
    each(&mut s, "Nothing saved");
}

#[test]
fn the_settings_stay_inside_and_never_cross() {
    all_settings(
        |s, name| {
            let window = Rect::from_min_size(Pos2::ZERO, settings::SETTINGS);
            assert!(window.contains_rect(s.ink), "{name}: {:?}", s.ink);
            let asked = s.app.settings.unwrap().ask.is_some();
            for (i, (text, rect)) in s.texts.iter().enumerate() {
                assert!(window.shrink(14.0).contains_rect(*rect), "{text} sticks out in {name}: {rect:?}");
                // A question lies over what's behind it.
                assert!(asked || s.texts[i + 1..].iter().all(|(_, other)| !other.shrink(1.0).intersects(*rect)), "{text} runs into something in {name}");
            }
            // A search box has a cursor that blinks.
            let still = if s.app.settings.unwrap().section == Section::Copies { Duration::from_millis(200) } else { Duration::from_secs(if s.app.prefs.paused { 1 } else { 3600 }) };
            assert!(s.delay >= still, "{name} wants another frame in {:?}", s.delay);
        },
        1.0,
    );
}

/// On Linux Windows + V may belong to the desktop, so other keys can be chosen.
#[cfg(target_os = "linux")]
#[test]
fn other_keys_can_be_chosen() {
    thread_local!(static TAKEN: Cell<Option<(u32, u32)>> = const { Cell::new(None) }; static NEXT: Cell<Option<(u32, u32)>> = const { Cell::new(None) });
    let mut s = Screen::full(1.0);
    s.app.chooses = true;
    s.app.keys = |on, keys| {
        TAKEN.set(on.then_some(keys));
        // As if the desktop had this one.
        keys != (8, 0x56)
    };
    s.app.listen = |_| {
        let (tell, heard) = mpsc::channel();
        tell.send(NEXT.get()).unwrap();
        heard
    };
    s.settings(Section::General);
    s.press("Open with a shortcut");
    assert!(TAKEN.get().is_none() && !s.has("Keys"));
    s.press("Open with a shortcut");
    assert!(TAKEN.get() == Some((8, 0x56)) && s.has("Something else uses it") && s.has("Open at"), "{:?}", s.words());
    NEXT.set(Some((12, 0x56)));
    s.press("Keys");
    assert!(TAKEN.get() == Some((12, 0x56)) && saved(&s).shortcut == Some((12, 0x56)) && !s.has("Something else uses it"), "{:?}", s.words());
    // Ctrl + C is everyone's, and Escape changes nothing.
    for other in [Some((2, 0x43)), None] {
        NEXT.set(other);
        s.press("Keys");
        assert_eq!((TAKEN.get(), saved(&s).shortcut, s.has("Use Super, or two of Ctrl, Alt and Shift")), (Some((12, 0x56)), Some((12, 0x56)), other.is_some()));
    }
    // Nobody presses anything: they're let go meanwhile, and taken again when it's called off or the settings close.
    s.app.listen = |_| {
        let (tell, heard) = mpsc::channel();
        std::mem::forget(tell);
        heard
    };
    for leave in [(|s: &mut Screen| s.press("Keys")) as fn(&mut Screen), |s| s.press("Privacy"), |s| s.key(Key::Escape)] {
        s.settings(Section::General);
        s.press("Keys");
        assert!(TAKEN.get().is_none() && s.has("Press the keys"));
        leave(&mut s);
        assert!(TAKEN.get() == Some((12, 0x56)) && s.app.listening.is_none());
    }
}

/// Full HD at 200%, with a taskbar.
#[test]
fn on_a_small_screen_all_of_the_settings_can_be_reached() {
    let mut s = Screen::full(2.0);
    s.most = vec2(960.0, 492.0);
    s.app.prefs = Prefs { sounds: true, ..Prefs::default() };
    let window = Rect::from_min_size(Pos2::ZERO, vec2(settings::SETTINGS.x, 492.0));
    for (section, last) in [(Section::General, "Reset settings"), (Section::History, "Remove extra spaces"), (Section::Privacy, "Skip copies after Stash"), (Section::About, "Show its files"), (Section::Privacy, "Skip copies after Stash")] {
        s.settings(section);
        assert!(window.shrink(14.0).contains(s.at("About")), "About is cut off");
        assert!(!s.has("Quit"), "that's in the menu of the icon");
        s.point(pos2(500.0, 300.0));
        for _ in 0..10 {
            s.wheel(-1.0);
        }
        s.wait(0.5);
        assert!(s.has(last), "{last} can't be reached: {:?}", s.words());
        for (text, rect) in &s.texts {
            assert!(window.shrink(14.0).contains_rect(*rect), "{text} sticks out in {section:?}: {rect:?}");
        }
        assert!(window.contains_rect(s.ink), "{section:?}: {:?}", s.ink);
    }
    // What's pressed is what's there.
    s.press("30 s");
    assert_eq!(s.app.prefs.after, 30);
}

// ------------------------------------------------------------ how things move

/// How see-through the popup's own sheet is, and where its top is. Nothing if nothing's drawn.
fn sheet(s: &Screen) -> Option<(f32, f32)> {
    s.paper.shapes.iter().find_map(|shape| match &shape.shape {
        Shape::Rect(rect) if rect.stroke.width > 0.0 && rect.rect.width() > 250.0 => Some((f32::from(rect.fill.a()) / 255.0, rect.rect.top())),
        _ => None,
    })
}

fn y(s: &Screen, words: &str) -> f32 {
    s.at(words).y
}

/// Never further in one picture than this, and always the same way.
fn smooth(all: &[f32], most: f32) {
    for two in all.windows(2) {
        assert!((two[1] - two[0]).abs() <= most, "it jumps: {all:?}");
    }
    let ways: Vec<bool> = all.windows(2).filter(|two| (two[1] - two[0]).abs() > 0.01).map(|two| two[1] > two[0]).collect();
    assert!(ways.windows(2).all(|two| two[0] == two[1]), "it turns round: {all:?}");
}

#[test]
fn it_rises_from_the_bar_and_goes_faster_than_it_came() {
    let mut s = Screen::full(1.0);
    s.tell.send(Event::Opened { menu: false, again: false }).unwrap();
    s.frame(Vec::new());
    assert_eq!(sheet(&s).map(|at| at.0), None.or(sheet(&s).map(|_| 0.0)), "it was seen too early");
    s.tell.send(Event::Shown).unwrap();
    let mut all = Vec::new();
    for _ in 0..20 {
        s.frame(Vec::new());
        all.push(sheet(&s).unwrap_or((0.0, ROOM + 8.0)));
    }
    let (there, top): (Vec<f32>, Vec<f32>) = all.iter().copied().unzip();
    assert!(there[0] < 0.05 && (0.3..0.7).contains(&there[7]) && *there.last().unwrap() == 1.0, "{there:?}");
    assert!(top[0] >= ROOM + 7.0 && *top.last().unwrap() == ROOM);
    smooth(&there, 0.15);
    smooth(&top, 2.0);
    let comes = there.iter().filter(|there| **there < 1.0).count();
    // Escape.
    s.frame(vec![E::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    let mut goes = 0;
    while s.app.leaving {
        s.frame(Vec::new());
        goes += 1;
        assert!(goes < 30);
    }
    assert!((4..=comes * 2 / 3).contains(&goes), "{comes} pictures to come and {goes} to go");
    assert!(s.away() && s.app.textures.is_empty(), "something is left of it");
}

#[test]
fn opened_again_while_it_goes_it_turns_round() {
    let mut s = Screen::full(1.0);
    s.tell.send(Event::Closed).unwrap();
    for _ in 0..4 {
        s.frame(Vec::new());
    }
    let before = sheet(&s).unwrap().0;
    assert!((0.1..0.9).contains(&before), "{before}");
    s.tell.send(Event::Opened { menu: false, again: true }).unwrap();
    let mut all = vec![before];
    for _ in 0..16 {
        s.frame(Vec::new());
        all.push(sheet(&s).unwrap().0);
    }
    // What's drawn first is where it had got to by then.
    assert!((all[1] - all[0]).abs() < 0.24, "{all:?}");
    smooth(&all[1..], 0.15);
    assert_eq!(all.last(), Some(&1.0));
    assert!(!s.app.leaving && s.has(FIRST_LINE));
}

#[test]
fn on_its_way_out_it_hears_nothing() {
    let mut s = Screen::full(1.0);
    s.tell.send(Event::Closed).unwrap();
    s.frame(Vec::new());
    s.frame(vec![E::Text("abc".into()), E::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    assert!(s.app.leaving && s.app.search.is_empty());
    s.click(row(1, 100.0));
    s.wait(0.3);
    assert!(s.away() && s.board.0.lock().unwrap().all.is_empty(), "it was still pressed");
}

#[test]
fn a_picked_copy_is_passed_on_before_the_popup_is_gone() {
    let mut s = Screen::full(1.0);
    s.click(row(1, 100.0));
    assert_eq!(s.put(), "https://example.com/tickets/spring-concert");
    assert!(s.app.leaving && s.app.picked.is_some(), "it waited for the popup to go");
    // Locking the PC doesn't wait either.
    s.tell.send(Event::Locked).unwrap();
    s.app.take_events(&s.ctx.clone());
    assert!(s.away() && !s.app.leaving);
}

#[test]
fn a_new_copy_slides_in_and_the_others_move_down() {
    let mut s = Screen::full(1.0);
    let old = y(&s, FIRST_LINE);
    let add = |s: &Screen, words: &str| s.app.keep(|keeper| keeper.add(New::Text(words.into()), demo::source("Notes"), NOW).map(drop)).unwrap().unwrap();
    add(&s, "Something new");
    let mut all = Vec::new();
    for _ in 0..18 {
        s.frame(Vec::new());
        all.push(y(&s, FIRST_LINE));
    }
    assert_eq!((all[0], *all.last().unwrap()), (old, old + OPTION), "{all:?}");
    assert!((old + 10.0..old + 28.0).contains(&all[7]), "{all:?}");
    smooth(&all, 6.0);
    assert_eq!(y(&s, "Something new"), old);
    // Another one while the first is on its way.
    add(&s, "And another");
    let mut all = vec![y(&s, FIRST_LINE)];
    for at in 0..26 {
        if at == 6 {
            add(&s, "And one more");
        }
        s.frame(Vec::new());
        all.push(y(&s, FIRST_LINE));
    }
    smooth(&all, 9.0);
    assert_eq!(*all.last().unwrap(), old + 3.0 * OPTION);
    assert!(s.app.shift.gone_for_tests() == 0 && s.delay > Duration::from_millis(100), "it goes on drawing");
}

#[test]
fn deleting_closes_the_gap() {
    let mut s = Screen::full(1.0);
    let (gone, next) = (y(&s, FIRST_LINE), y(&s, "example.com/tickets"));
    s.key(Key::ArrowDown);
    s.frame(vec![E::Key { key: Key::Delete, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    let mut all = Vec::new();
    for at in 0..18 {
        all.push(y(&s, "example.com/tickets"));
        assert!(at > 3 || s.has(FIRST_LINE), "it's gone at once");
        s.frame(Vec::new());
    }
    assert!((all[0] - next).abs() < 3.0, "{all:?}");
    assert_eq!(*all.last().unwrap(), gone);
    smooth(&all, 6.0);
    assert!(!s.has(FIRST_LINE));
}

#[test]
fn choosing_a_kind_fades_one_list_into_the_other() {
    let mut s = Screen::full(1.0);
    s.click(s.at("Links"));
    let place = y(&s, "example.com/tickets");
    let mut both = 0;
    for _ in 0..12 {
        s.frame(Vec::new());
        both += usize::from(s.has(FIRST_LINE) && s.has("maps.example"));
        assert_eq!(s.at("maps.example").x, s.at("example.com/tickets").x + s.at("maps.example").x - s.at("example.com/tickets").x);
    }
    assert!(both > 0 && !s.has(FIRST_LINE), "{both}");
    assert!(y(&s, "example.com/tickets") < place, "it's the first one now");
    // From one to the next without waiting.
    for kind in ["Text", "Images", "Files", "All", "Links", "All"] {
        s.click(s.at(kind));
        s.frame(Vec::new());
    }
    s.wait(0.5);
    assert_eq!(s.app.shown.len(), 15);
    assert!(s.app.shift.gone_for_tests() == 0 && s.delay > Duration::from_millis(100));
}

#[test]
fn a_pin_pops_and_a_repeat_goes_to_the_top() {
    let mut s = Screen::full(1.0);
    s.click(row(2, 279.0));
    s.wait(0.05);
    assert!(s.delay < Duration::from_millis(50), "nothing pops");
    s.wait(0.6);
    // What's copied again fades out below and in on top, so it isn't written over the others on the way.
    let first = y(&s, FIRST_LINE);
    s.app.keep(|keeper| keeper.add(New::Text("Milk, eggs, sourdough, two lemons".into()), demo::source("Notes"), NOW + 1).map(drop)).unwrap().unwrap();
    let mut others = Vec::new();
    for _ in 0..18 {
        s.frame(Vec::new());
        others.push(y(&s, FIRST_LINE));
        for (text, rect) in s.texts.iter().filter(|(text, _)| text.starts_with("Milk")) {
            assert!(rect.center().y < first + 2.0 || rect.center().y > first + 1.5 * OPTION, "{text} runs over the others at {rect:?}");
        }
    }
    smooth(&others, 6.0);
    assert_eq!((y(&s, "Milk"), y(&s, FIRST_LINE)), (first, first + OPTION));
}

#[test]
fn a_switch_turned_back_half_way_does_not_jump() {
    let ctx = egui::Context::default();
    let id = Id::unique("made up");
    let mut all = Vec::new();
    for at in 0..40 {
        let input = RawInput { time: Some(f64::from(at) / 60.0), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| all.push(motion::turn(ui.ctx(), id, (3..7).contains(&at) || at > 20, motion::QUICK)));
        out.textures_delta.clear();
    }
    assert!(all[..4].iter().all(|at| *at == 0.0) && all[39] == 1.0, "{all:?}");
    assert!(all[7] > 0.6 && all[20] == 0.0, "{all:?}");
    assert!((all[8] - all[7]).abs() < 0.35, "{all:?}");
}

#[test]
fn with_animations_off_in_windows_everything_is_there_at_once() {
    let mut s = Screen::full(1.0);
    motion::settle(true);
    let first = y(&s, FIRST_LINE);
    s.app.keep(|keeper| keeper.add(New::Text("Something new".into()), demo::source("Notes"), NOW).map(drop)).unwrap().unwrap();
    s.frame(Vec::new());
    assert_eq!((y(&s, "Something new"), y(&s, FIRST_LINE)), (first, first + OPTION));
    s.click(s.at("Links"));
    s.frame(Vec::new());
    assert!(!s.has(FIRST_LINE));
    s.tell.send(Event::Closed).unwrap();
    s.frame(Vec::new());
    assert!(s.away() && !s.app.leaving);
    motion::settle(false);
}

#[test]
fn the_parts_of_the_settings_open_and_close_smoothly() {
    let mut s = Screen::full(1.0);
    s.settings(Section::General);
    let before = y(&s, "Reset settings");
    for (from, to, there) in [(before, before + 80.0, true), (before + 80.0, before, false)] {
        s.click(s.at("Sounds"));
        let mut all = vec![from];
        for _ in 0..18 {
            all.push(y(&s, "Reset settings"));
            s.frame(Vec::new());
        }
        assert_eq!((*all.last().unwrap(), s.has("Volume")), (to, there), "{all:?}");
        smooth(&all, 17.0);
    }
    assert!(s.delay > Duration::from_secs(3600));
    s.click(s.at("Privacy"));
    s.wait(0.05);
    let first = s.at("Encrypted").y;
    s.wait(0.4);
    assert!((1.0..=8.0).contains(&(first - s.at("Encrypted").y)), "the page doesn't come up");
}

// ------------------------------------------------------------ what can be heard

#[test]
fn sounds_have_a_volume_and_can_be_tried() {
    let mut s = Screen::full(1.0);
    s.settings(Section::General);
    s.press("Sounds");
    let before = SOUNDS.get();
    // Along the line and let go.
    let line = s.at("Volume").y;
    let button = |pressed, x| vec![E::PointerMoved(pos2(x, line)), E::PointerButton { pos: pos2(x, line), button: PointerButton::Primary, pressed, modifiers: Default::default() }];
    s.frame(button(true, 700.0));
    s.frame(vec![E::PointerMoved(pos2(740.0, line))]);
    let half = s.app.prefs.volume;
    s.frame(vec![E::PointerMoved(pos2(850.0, line))]);
    assert!((1..100).contains(&half) && s.app.prefs.volume == 100, "{half}");
    assert_eq!(SOUNDS.get(), before, "it's heard once it's let go");
    s.frame(button(false, 850.0));
    s.wait(0.2);
    assert_eq!((SOUNDS.get(), saved(&s).volume), (before + 1, 100));
    s.click(pos2(808.0, line));
    assert_eq!(SOUNDS.get(), before + 2, "the button plays nothing");
    // All the way down is as good as off.
    s.click(pos2(641.0, line));
    s.click(pos2(808.0, line));
    assert_eq!((SOUNDS.get(), saved(&s).volume), (before + 2, 0));
}

#[test]
fn a_new_copy_is_only_heard_if_that_is_wanted_too() {
    let mut s = Screen::full(1.0);
    let hear = |s: &mut Screen| {
        let before = SOUNDS.get();
        let raw = clips::board::Raw::Text(format!("Copy {before} {}", s.app.heard));
        s.app.engine.ask(Job::New(clips::board::Taken { raw, source: demo::source("Notes") }));
        s.done.recv_timeout(Duration::from_secs(20)).unwrap();
        s.app.hear_new();
        s.app.hear_new();
        SOUNDS.get() - before
    };
    assert_eq!(hear(&mut s), 0);
    s.app.prefs.sound_new = true;
    assert_eq!(hear(&mut s), 0, "sounds are off altogether");
    (s.app.prefs.sounds, s.app.prefs.sound_new) = (true, false);
    assert_eq!(hear(&mut s), 0);
    s.app.prefs.sound_new = true;
    assert_eq!(hear(&mut s), 1);
    s.app.prefs.volume = 0;
    assert_eq!(hear(&mut s), 0);
}

#[test]
fn everything_is_silent_until_sounds_are_on() {
    for on in [false, true] {
        let mut s = Screen::full(1.0);
        s.app.prefs.sounds = on;
        let before = SOUNDS.get();
        s.open(false);
        s.click(row(2, 279.0));
        s.key(Key::ArrowDown);
        s.key(Key::Delete);
        s.click(row(1, 100.0));
        s.wait(0.3);
        assert_eq!(SOUNDS.get() - before, if on { 4 } else { 0 }, "open, pin, delete, pick");
    }
}

// ------------------------------------------------------------ the copy for filming

#[test]
fn the_filming_copy_reaches_nothing_real() {
    let mut s = Screen::full(1.0);
    s.app.pretend();
    let ctx = s.ctx.clone();
    assert!((s.app.start)(true).is_err() && !(s.app.starts)());
    assert!((s.app.running)().iter().all(|program| program.path.starts_with("C:\\Made up")));
    for _ in 0..2 {
        s.app.asked(&ctx, demo::ask::NEW);
        s.done.recv_timeout(Duration::from_secs(20)).unwrap();
        s.app.hear_new();
        s.wait(0.5);
    }
    assert!(s.has("example.com/harbour-walks") && s.has("Table for four"), "{:?}", s.words());
    s.app.asked(&ctx, demo::ask::SETTINGS);
    s.wait(0.5);
    assert!(s.has("General"));
    let args = |all: &[&str]| demo::asked(all.iter().map(|arg| (*arg).to_owned()));
    assert_eq!((args(&["x", "--new"]), args(&["x", "--settings"]), args(&["x"]), args(&["--new"])), (Some(1), Some(2), None, None));
}

#[test]
fn a_copy_brings_a_lost_icon_back_but_not_every_copy() {
    thread_local! { static CHECKED: Cell<usize> = const { Cell::new(0) }; }
    let mut s = Screen::full(1.0);
    s.app.check = || CHECKED.set(CHECKED.get() + 1);
    s.app.checked = None;
    s.app.hear_new();
    assert_eq!(CHECKED.get(), 0, "nothing was copied");
    let copy = |s: &mut Screen, words: &str| {
        s.app.engine.ask(Job::New(clips::board::Taken { raw: clips::board::Raw::Text(words.into()), source: demo::source("Notes") }));
        s.done.recv_timeout(Duration::from_secs(20)).unwrap();
        s.app.hear_new();
        CHECKED.get()
    };
    assert_eq!((copy(&mut s, "One"), copy(&mut s, "Two"), copy(&mut s, "Three")), (1, 1, 1));
    s.app.checked = Instant::now().checked_sub(Duration::from_secs(61));
    assert_eq!(copy(&mut s, "Four"), 2);
}

// ------------------------------------------------------------ the keyboard

#[test]
fn a_new_copy_does_not_put_the_arrows_on_another_one() {
    let mut s = Screen::full(1.0);
    s.key(Key::ArrowDown);
    s.key(Key::ArrowDown);
    let on = s.app.shown[1].id.clone();
    let add = |s: &Screen, words: &str| s.app.keep(|keeper| keeper.add(New::Text(words.into()), demo::source("Notes"), NOW).map(drop)).unwrap().unwrap();
    add(&s, "Something new");
    s.wait(0.5);
    assert_eq!(s.app.chosen, Some(2));
    // At the bottom of what's in view it doesn't go out of it.
    for _ in 0..4 {
        s.key(Key::ArrowDown);
    }
    let bottom = |s: &Screen| places_of(s)[s.app.chosen.unwrap()].bottom() - s.app.scroll;
    assert!((bottom(&s) - s.app.high).abs() < 1.0);
    add(&s, "And another");
    s.wait(0.5);
    assert!((bottom(&s) - s.app.high).abs() < 1.0);
    for _ in 0..4 {
        s.key(Key::ArrowUp);
    }
    // One that comes in the moment something's pressed counts too.
    add(&s, "And one more");
    s.key(Key::Delete);
    assert!(s.clips().iter().all(|clip| clip.id != on) && s.clips().len() == 17, "another one was deleted");
    // The next one has its place now. If the one it's on goes by itself, it's on none.
    let on = s.app.shown[s.app.chosen.unwrap()].id.clone();
    s.app.keep(|keeper| keeper.delete(&on, NOW)).unwrap().unwrap();
    s.key(Key::Enter);
    assert!(!s.app.leaving && !s.app.closed, "it took one nobody chose");
}

#[test]
fn enter_is_for_whatever_the_tab_key_went_to() {
    let mut s = Screen::full(1.0);
    s.write("light");
    // The cross, "All", "Text", "Links".
    for _ in 0..4 {
        s.key(Key::Tab);
    }
    s.key(Key::Enter);
    assert!(!s.app.closed, "it took a copy instead");
    assert_eq!(s.app.filter, Filter::Links);
    // An arrow goes back to the list, and to typing.
    s.key(Key::ArrowDown);
    assert_eq!((s.app.chosen, s.ctx.memory(|m| m.focused())), (Some(0), Some(history::search_box())));
    s.key(Key::Enter);
    assert_eq!(s.put(), "https://maps.example.com/eastbridge/old-lighthouse");
}

#[test]
fn enter_in_the_same_moment_as_the_last_letter_counts_it() {
    let mut s = Screen::full(1.0);
    s.frame(vec![E::Text("lemon".into()), E::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    assert_eq!(s.put(), "Milk, eggs, sourdough, two lemons");
}

#[test]
fn the_arrows_get_to_every_image() {
    let mut s = Screen::full(1.0);
    s.press("Images");
    for (key, on) in [(Key::ArrowDown, 0), (Key::ArrowRight, 1), (Key::ArrowDown, 3), (Key::ArrowRight, 3), (Key::ArrowLeft, 2), (Key::ArrowUp, 0), (Key::ArrowLeft, 0)] {
        s.key(key);
        assert_eq!(s.app.chosen, Some(on), "{key:?}");
    }
}

#[test]
fn a_question_has_the_keyboard_to_itself() {
    let mut s = Screen::full(1.0);
    s.settings(Section::History);
    s.press("Clear history");
    s.key(Key::Tab);
    s.key(Key::Space);
    assert_eq!(s.app.settings.unwrap().section, Section::History, "something behind it was pressed");
    assert_eq!(s.app.settings.unwrap().ask, Some(Ask::Clear { pinned_too: true }));
    // Past the last one it starts again, and Enter does what the button says.
    for _ in 0..4 {
        s.key(Key::Tab);
    }
    s.key(Key::Tab);
    s.key(Key::Enter);
    assert!(s.clips().is_empty() && s.app.settings.unwrap().ask.is_none());
}

// ------------------------------------------------------------ what's left once it's closed

#[test]
fn with_animations_off_nothing_copied_is_left_either() {
    for key in [Key::Escape, Key::Enter] {
        let mut s = Screen::full(1.0);
        motion::settle(true);
        s.key(Key::ArrowDown);
        s.frame(vec![E::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
        assert!(s.app.closed && s.app.shown.is_empty() && s.app.textures.is_empty(), "{key:?}");
        motion::settle(false);
    }
}

#[test]
fn locking_the_pc_over_the_settings_leaves_nothing_copied() {
    let mut s = Screen::full(1.0);
    s.settings(Section::Privacy);
    s.tell.send(Event::Locked).unwrap();
    s.wait(0.2);
    assert!(s.app.settings.is_none() && s.app.shown.is_empty() && s.app.textures.is_empty(), "the history was drawn in their place");
    s.settings(Section::Privacy);
    assert!(s.has("Encrypted"));
}

#[test]
fn a_question_left_open_is_gone_the_next_time() {
    let mut s = Screen::full(1.0);
    s.settings(Section::History);
    s.press("Clear history");
    s.open_by_keys();
    let ctx = s.ctx.clone();
    s.app.open_settings(&ctx, Section::General);
    s.frame(Vec::new());
    s.frame(Vec::new());
    assert!(!s.has("Clear history?"), "{:?}", s.words());
}

#[test]
fn nothing_jumps_while_paused_either() {
    let mut s = Screen::full(1.0);
    s.app.pause(true);
    s.open(false);
    let size = s.size();
    s.write("zzz");
    assert!(s.has("Nothing found") && s.has("Paused"));
    assert_eq!(s.size(), size, "the popup changed its size while someone was typing");
    // It isn't said twice.
    s.app.keep(|keeper| keeper.clear(true, NOW)).unwrap().unwrap();
    s.open(false);
    assert_eq!(s.words().iter().filter(|word| **word == "Paused").count(), 1);
}

#[test]
fn fewer_days_count_from_now_on() {
    let mut s = Screen::empty(1.0);
    s.app.clock = engine::now;
    // The engine worked out when this one ends while it was still 30 days.
    let raw = clips::board::Raw::Text("From yesterday".into());
    s.app.engine.ask(Job::New(clips::board::Taken { raw, source: demo::source("Notes") }));
    s.done.recv_timeout(Duration::from_secs(20)).unwrap();
    s.app.keep(|keeper| {
        keeper.clear(true, engine::now()).unwrap();
        keeper.add(New::Text("From yesterday".into()), demo::source("Notes"), engine::now() - 86_400 + 4).unwrap();
    });
    s.settings(Section::History);
    s.press("1 day");
    assert_eq!((saved(&s).days, s.clips().len()), (1, 1));
    std::thread::sleep(Duration::from_secs(6));
    assert!(s.clips().is_empty(), "it stays until the end by the old number");
}

#[test]
fn what_goes_wrong_is_said_in_full() {
    let s = Screen::full(1.0);
    let painter = s.ctx.layer_painter(egui::LayerId::background());
    for words in ["Another app is using the clipboard", "Windows won’t report new copies", "Windows wouldn’t take that copy", "That image can’t be read any more", "That copy is gone", "Something went wrong", "No room for more pins", "The settings can’t be read yet", "Screenshots can show this", "Windows couldn’t lock the key."] {
        let room = inside() - (parts::button_width(&painter, "OK") - 8.0) - 28.0;
        let wide = parts::cut(&painter, words, medium(13.0), f32::INFINITY, TEXT).size().x;
        assert!(wide <= room, "{words} is cut off: {wide} of {room}");
    }
}

/// A new version, as if it had been found.
pub fn found(s: &Screen, stage: Stage) {
    s.app.updates.pretend("9.8.7", &["Quicker search", "Bigger pictures"], stage);
}

#[test]
fn a_new_version_is_told_about_on_the_corner() {
    let mut s = Screen::full(1.0);
    // Only the cursor in the search box moves.
    s.wait(0.5);
    let (words, size, rests) = (s.words().len(), s.size(), s.delay);
    found(&s, Stage::Found);
    s.wait(0.5);
    // Only the badge: the popup keeps its size and its words.
    assert_eq!((s.words().len(), s.size()), (words, size));
    assert!(s.delay + Duration::from_millis(600) >= rests && s.delay > Duration::from_millis(17), "it rests: {:?}, before {rests:?}", s.delay);
    // The half of it that's outside the popup counts as well, and doesn't close it.
    let sheet = Rect::from_min_size(Pos2::ZERO, size).shrink(ROOM);
    s.click(sheet.right_top() + vec2(2.0, -2.0));
    s.wait(0.5);
    assert_eq!(s.words(), ["Clips 9.8.7", "Quicker search", "Bigger pictures", "Later", "Update"]);
    s.press("Update");
    assert_eq!(s.app.updates.stage(), Stage::Getting(0));
    for (stage, words) in [
        (Stage::Getting(62), &["Getting 9.8.7", "62%", "Stop"][..]),
        (Stage::Ready, &["Got 9.8.7", "Waits until it’s free", "Stop"]),
        (Stage::Starting, &["Starting 9.8.7", "One moment"]),
        (Stage::Trouble("It didn’t start. The old one is back".into()), &["Didn’t update", "It didn’t start. The old one is back", "Later", "Again"]),
        (Stage::Done, &["Clips is up to date", "This is the new version", "OK"]),
    ] {
        found(&s, stage.clone());
        s.wait(0.5);
        assert_eq!(s.words(), words);
        assert!(s.delay > Duration::from_secs(3600), "{stage:?} wants another frame");
        let sheet = Rect::from_min_size(Pos2::ZERO, s.size()).shrink(ROOM + 7.0);
        assert!(s.texts.iter().all(|(_, rect)| sheet.contains_rect(*rect)), "{stage:?} sticks out");
    }
    // Once it's been read that it's up to date, that goes.
    s.press("OK");
    s.wait(0.5);
    assert_ne!(s.app.updates.stage(), Stage::Done);
    assert_eq!((s.app.page, s.size()), (Page::History, size));
}

/// The badge goes, and it can still be had from the menu and from the About page.
#[test]
fn later_leaves_it_one_press_away() {
    let mut s = Screen::full(1.0);
    let size = s.size();
    found(&s, Stage::Found);
    s.wait(0.5);
    let sheet = Rect::from_min_size(Pos2::ZERO, size).shrink(ROOM);
    s.click(sheet.right_top() + vec2(2.0, -2.0));
    s.wait(0.5);
    s.press("Later");
    s.wait(0.5);
    assert_eq!((s.app.updates.stage(), s.app.page, s.size()), (Stage::Quiet, Page::History, size));
    assert!(!s.app.updates.dot());
    let sheet = Rect::from_min_size(Pos2::ZERO, size).shrink(ROOM);
    assert!(!notice::on_badge(&s.app.updates, sheet, sheet.right_top()));
    s.open(true);
    assert_eq!(s.words()[0], "Update to 9.8.7");
    s.press("Update to 9.8.7");
    s.wait(0.5);
    assert_eq!((s.app.updates.stage(), s.app.page), (Stage::Getting(0), Page::News));
    // Stopped, it's as left alone as before.
    s.press("Stop");
    found(&s, Stage::Quiet);
    s.wait(0.5);
    assert!(s.words().contains(&"Update") && s.words().contains(&"Later"));
    s.settings(Section::About);
    assert!(s.words().contains(&"Clips 9.8.7") && s.words().contains(&"Update"), "{:?}", s.words());
    // Escape goes back to the popup first.
    s.open(false);
    s.app.page = Page::News;
    s.wait(0.3);
    s.key(Key::Escape);
    assert_eq!(s.app.page, Page::History);
}

/// The bar and Alt + F4 can ask for it, also when nothing is drawn.
#[test]
fn closing_a_window_leaves_clips_running() {
    let mut s = Screen::full(1.0);
    for big in [false, true] {
        if big {
            s.settings(Section::General);
        }
        let mut input = RawInput::default();
        input.viewports.entry(input.viewport_id).or_default().events.push(egui::ViewportEvent::Close);
        let out = s.ctx.clone().run_logic(&input, |ctx| s.app.asked_to_close(ctx));
        assert!(out.viewport_commands.values().flatten().any(|command| *command == egui::ViewportCommand::CancelClose), "all of Clips would end");
        assert!(s.app.settings.is_none());
    }
}

/// Every time it opens until there's an answer, and never after.
#[test]
fn it_asks_once_how_someone_wants_new_versions() {
    const ASKS: &str = "Keep Clips up to date?";
    for (answer, on, auto) in [("Automatically", true, true), ("Just tell me", true, false), ("No", false, false)] {
        let mut s = Screen::full(1.0);
        s.open(false);
        let (small, page) = (s.size(), s.app.page);
        assert!(!s.words().contains(&ASKS));
        s.app.updates.pretend_new();
        for _ in 0..2 {
            s.app.close();
            s.open(false);
            assert_eq!(s.size() - small, vec2(0.0, 114.0));
            assert!(s.words().contains(&ASKS) && s.app.page == page);
            assert!(!s.app.updates.on() && !s.folder.join("updates.json").exists(), "nothing goes online before that");
        }
        // Beside its buttons nothing happens, and the popup stays.
        s.press(ASKS);
        assert!(s.app.updates.asks() && s.words().contains(&ASKS) && s.app.page == page);
        s.press(answer);
        s.wait(0.5);
        assert_eq!((s.app.updates.on(), s.app.updates.auto()), (on, auto));
        assert!(!s.words().contains(&ASKS) && s.app.page == page);
        s.app.close();
        s.open(false);
        assert!(!s.words().contains(&ASKS) && s.size() == small);
        s.settings(Section::About);
        s.press("Update automatically");
        assert_eq!((s.app.updates.on(), s.app.updates.auto()), (on, !auto));
    }
}

#[test]
fn looking_for_versions_is_off_until_its_switched_on() {
    let mut s = Screen::full(1.0);
    s.settings(Section::About);
    let said = s.folder.join("updates.json");
    assert!(!s.app.updates.on() && !said.exists());
    s.press("Tell me about new versions");
    assert!(s.app.updates.on() && std::fs::read_to_string(&said).unwrap().contains("\"on\": true"));
    found(&s, Stage::Found);
    s.wait(0.5);
    assert!(s.has("Bigger pictures") && !s.words().iter().any(|words| words.starts_with("New in")));
    s.press("Tell me about new versions");
    assert!(!s.app.updates.on());
    // Putting everything back switches it off too.
    s.press("Tell me about new versions");
    assert!(s.app.updates.on());
    s.settings(Section::General);
    s.press("Reset settings");
    s.click(s.texts.iter().find(|(text, _)| text == "Reset").unwrap().1.center());
    assert!(!s.app.updates.on());
}

/// The new version finds the files free, and if it doesn't start everything's as it was.
#[test]
fn a_new_version_gets_the_files_and_the_keys() {
    let mut s = Screen::full(1.0);
    let before = s.clips();
    s.app.prefs.keys = true;
    s.app.use_prefs();
    assert!(KEYS.get() && s.app.is_free());
    assert!(Keeper::open(&s.folder, Box::new(Open)).is_err(), "only one can have them");
    found(&s, Stage::Starting);
    s.app.lend();
    assert!(!KEYS.get());
    assert_eq!(Keeper::open(&s.folder, Box::new(Open)).unwrap_or_else(|_| panic!("they're held on to")).clips(), before);
    // Nothing's written meanwhile, whatever is pressed or copied.
    let there = std::fs::metadata(s.folder.join("settings.json")).map(|file| file.modified().unwrap()).ok();
    s.app.pause(true);
    s.app.pause(false);
    s.app.engine.ask(Job::Tidy);
    s.done.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_eq!(std::fs::metadata(s.folder.join("settings.json")).map(|file| file.modified().unwrap()).ok(), there);
    found(&s, Stage::Trouble("It didn’t start. The old one is back".into()));
    s.app.lend();
    assert!(KEYS.get());
    assert_eq!(s.clips(), before);
    s.app.page = Page::History;
    s.wait(0.3);
    assert!(s.has(FIRST_LINE), "{:?}", s.words());
    s.app.picked = Some("one".into());
    assert!(!s.app.is_free());
}

/// Saving takes a moment, so the popup doesn't wait for it when its icon was somewhere else than before.
#[test]
fn a_new_place_is_only_saved_once_it_has_closed() {
    let mut s = Screen::full(1.0);
    let path = s.folder.join("settings.json");
    s.app.close();
    s.wait(1.0);
    assert!(s.app.closed && !s.app.elsewhere);
    // No icon was pressed in a test, so it's nowhere now.
    s.app.prefs.anchor = Some((1, 2));
    s.app.keep_prefs();
    let before = std::fs::read(&path).unwrap();
    s.open(false);
    assert!(s.app.elsewhere && std::fs::read(&path).unwrap() == before, "it's open and nothing was written");
    s.app.close();
    s.wait(1.0);
    assert!(s.app.closed && !s.app.elsewhere);
    assert_eq!(Prefs::load(&s.folder).anchor, None);
}

#[test]
fn a_shaking_table_does_not_take_what_the_arrows_are_on() {
    let mut s = Screen::full(1.0);
    s.point(row(4, 100.0));
    s.open_by_keys();
    s.point(row(4, 100.0));
    s.key(Key::ArrowDown);
    s.key(Key::ArrowDown);
    for far in [1.0, -2.0, 3.0, 0.0] {
        s.point(row(4, 100.0 + far));
        assert_eq!(s.app.chosen, Some(2));
    }
    s.point(row(4, 110.0));
    assert_eq!(s.app.chosen, None, "now it's the mouse");
    // From the next arrow on it starts anew.
    s.key(Key::ArrowDown);
    s.point(row(4, 112.0));
    assert_eq!(s.app.chosen, Some(0));
}

#[test]
fn a_copy_that_comes_right_after_the_keys_is_the_one_enter_pastes() {
    let mut s = Screen::full(1.0);
    // Other tests count what's pasted.
    s.app.paste = |_| {};
    let add = |s: &Screen, words: &str| s.app.keep(|keeper| keeper.add(New::Text(words.into()), demo::source("Notes"), NOW).map(drop)).unwrap().unwrap();
    s.open_by_keys();
    s.app.since = Instant::now();
    add(&s, "Copied just before");
    s.frame(Vec::new());
    assert_eq!(s.app.chosen, Some(0));
    // Later it's one nobody asked for, and the light stays where it was.
    s.app.since = Instant::now().checked_sub(Duration::from_secs(5)).unwrap();
    add(&s, "Copied by itself");
    s.frame(Vec::new());
    assert_eq!(s.app.chosen, Some(1));
    s.key(Key::Enter);
    assert_eq!(s.put(), "Copied just before");
}

#[test]
fn page_keys_home_and_end_go_through_the_list() {
    let mut s = Screen::full(1.0);
    let last = s.app.shown.len() - 1;
    let seen = |s: &Screen| {
        let place = places_of(s)[s.app.chosen.unwrap()];
        place.top() >= s.app.scroll - 0.5 && place.bottom() <= s.app.scroll + s.app.high + 0.5
    };
    s.key(Key::End);
    assert!(s.app.chosen == Some(last) && seen(&s));
    s.key(Key::Home);
    assert!(s.app.chosen == Some(0) && seen(&s) && s.app.scroll == 0.0);
    let mut at = 0;
    while at < last {
        s.key(Key::PageDown);
        let now = s.app.chosen.unwrap();
        assert!(now > at && seen(&s), "from {at} to {now}");
        at = now;
    }
    s.key(Key::PageDown);
    assert_eq!(s.app.chosen, Some(last));
    while at > 0 {
        s.key(Key::PageUp);
        let now = s.app.chosen.unwrap();
        assert!(now < at && seen(&s), "from {at} to {now}");
        at = now;
    }
    // With something typed they're for the letters.
    s.write("lemon");
    s.key(Key::ArrowDown);
    s.key(Key::End);
    s.write("x");
    assert_eq!(*s.app.search, *"lemonx");
    // Side by side, an image alone in the last row is under both.
    assert_eq!([(2, 4), (3, 4), (1, 4), (4, 4), (2, 3), (3, 3)].map(|(at, last)| history::below(at, last, 2)), [4, 4, 3, 4, 2, 3]);
}

/// Pasting would put in whatever was on the clipboard before.
#[test]
fn nothing_is_pasted_if_the_history_was_let_go() {
    static PASTES: AtomicUsize = AtomicUsize::new(0);
    static TOLD: AtomicUsize = AtomicUsize::new(0);
    let mut s = Screen::full(1.0);
    s.app.tell = |_, _| {
        TOLD.fetch_add(1, Relaxed);
    };
    s.app.paste = |_| {
        PASTES.fetch_add(1, Relaxed);
    };
    s.open_by_keys();
    let id = s.app.shown[0].id.clone();
    s.app.engine.let_go();
    s.app.take(id, As::Copied);
    s.done.recv_timeout(Duration::from_secs(20)).unwrap();
    s.app.speak();
    assert_eq!((PASTES.load(Relaxed), TOLD.load(Relaxed)), (0, 1));
}

/// With the screen off nothing is drawn, so the fade never comes to its end. Windows' own timer hides the window then.
#[test]
fn a_popup_that_went_without_its_fade_keeps_nothing_either() {
    let mut s = Screen::full(1.0);
    s.app.close();
    assert!(s.app.leaving && !s.app.shown.is_empty());
    s.app.visible = |_| false;
    s.tell.send(Event::Closed).unwrap();
    s.app.take_events(&s.ctx.clone());
    assert!(s.away() && !s.app.leaving && s.app.textures.is_empty());
}

#[test]
fn letters_typed_before_it_is_drawn_are_not_lost() {
    let mut s = Screen::full(1.0);
    for keyed in [true, false] {
        s.key(Key::Escape);
        s.tell.send(if keyed { Event::Keyed { again: false } } else { Event::Opened { menu: false, again: false } }).unwrap();
        s.frame(vec![E::Text("light".into())]);
        s.frame(vec![E::Text("house".into())]);
        s.tell.send(Event::Shown).unwrap();
        s.wait(0.5);
        assert_eq!((s.app.search.as_str(), s.app.shown.len()), ("lighthouse", 3), "opened by keys {keyed}");
    }
}

// ------------------------------------------------------------ the table of everything

fn table(scale: f32) -> Screen {
    let mut s = Screen::empty(scale);
    s.app.keep(|keeper| demo::fill_more_at(keeper, NOW));
    s.settings(Section::Copies);
    s
}

/// The first words of every line, from the top.
fn lines(s: &Screen) -> Vec<String> {
    s.app.table.ids().iter().map(|id| s.app.keep(|keeper| keeper.get(id).map(|clip| clip.line().0)).unwrap().unwrap()).collect()
}

/// The last one with exactly these words.
fn last(s: &Screen, words: &str) -> Pos2 {
    s.texts.iter().rfind(|(text, _)| text == words).unwrap_or_else(|| panic!("no {words:?} in {:?}", s.words())).1.center()
}

fn dropped(s: &mut Screen, at: Pos2) {
    s.click(at);
    s.wait(0.5);
}

/// The pin and the bin of the one that's open, by its blue button.
fn beside_copy(s: &Screen, nth: f32) -> Pos2 {
    pos2(668.0 + 24.0 + 112.0 - 42.0 * (1.0 - nth), last(s, "Copy").y)
}

#[test]
fn the_table_has_everything_and_sorts_it() {
    let mut s = table(1.0);
    let all = s.app.table.ids();
    assert_eq!(all, s.clips().iter().map(|clip| clip.id.clone()).collect::<Vec<_>>(), "the newest first");
    assert_eq!(lines(&s)[..2], [FIRST_LINE.to_owned() + " at 10", "example.com".into()]);
    for (words, there) in [("29 copies", true), ("Today", true), ("07:59", true), ("Yesterday", true), ("13 Jan", true), ("Mail", true)] {
        assert_eq!(s.has(words), there, "{words}: {:?}", s.words());
    }
    s.press("Copied");
    assert_eq!(s.app.table.ids(), all.iter().rev().cloned().collect::<Vec<_>>(), "once more turns it round");
    s.press("Copied");
    assert_eq!(s.app.table.ids(), all);
    s.press("Copy");
    let words: Vec<String> = lines(&s).into_iter().filter(|words| !words.starts_with("Image") && !words.starts_with("Picture")).collect();
    assert!(words.is_sorted_by_key(|words| words.to_lowercase()) && words.len() == 23, "{words:?}");
    s.press("Kind");
    assert!(lines(&s)[0].starts_with('#'), "colours come first");
    s.press("From");
    let from: Vec<String> = s.app.table.ids().iter().map(|id| s.clips().iter().find(|clip| clip.id == *id).unwrap().source.name.clone()).collect();
    assert!(from.is_sorted(), "{from:?}");
}

#[test]
fn the_tabs_of_the_table_count_what_is_found() {
    let mut s = table(1.0);
    for (name, many) in [("Text", 13), ("Links", 6), ("Images", 6), ("Files", 4), ("Pinned", 1), ("All", 29)] {
        s.press(name);
        assert_eq!(s.app.table.ids().len(), many, "{name}");
        assert!(s.has(&many.to_string()) && s.has(&if many == 1 { "1 copy".into() } else { format!("{many} copies") }), "{name}: {:?}", s.words());
    }
    s.write("boat");
    assert_eq!(lines(&s), ["Hi Alex,"], "it's further down in that text");
    s.press("Links");
    assert!(s.app.table.ids().is_empty() && s.has("Nothing found"));
    s.press("Clear search");
    assert_eq!(s.app.table.ids().len(), 6);
    s.press("All");
    assert_eq!(s.app.table.ids().len(), 29);
}

#[test]
fn a_line_of_the_table_opens_and_what_is_in_it_works() {
    let mut s = table(1.0);
    let before = s.clips();
    s.press("Milk");
    for words in ["Words", "Letters", "33", "Kept until", "14 Feb"] {
        assert!(s.has(words), "{words}: {:?}", s.words());
    }
    assert_eq!(s.words().iter().filter(|words| words.starts_with("Milk")).count(), 2, "on its line, and all of it below");
    // It's put back as it was, and the window stays for the next one.
    s.click(last(&s, "Copy"));
    assert_eq!(s.put(), "Milk, eggs, sourdough, two lemons");
    s.wait(0.3);
    assert!(s.has("Copied") && s.app.settings.is_some() && s.clips() == before);
    s.wait(1.6);
    assert_eq!(s.words().iter().filter(|words| **words == "Copied").count(), 1, "it stays green");
    let id = s.app.table.open.clone().unwrap();
    let place = beside_copy(&s, 0.0);
    dropped(&mut s, place);
    assert!(s.clips().iter().find(|clip| clip.id == id).unwrap().pinned && s.has("Always"));
    dropped(&mut s, place);
    assert!(!s.clips().iter().find(|clip| clip.id == id).unwrap().pinned && s.has("14 Feb"));
    let place = beside_copy(&s, 1.0);
    dropped(&mut s, place);
    assert!(s.clips().iter().all(|clip| clip.id != id) && s.app.table.open.is_none() && s.app.table.ids().len() == 28);
    // Another line closes the one before.
    s.press("maps.example.com");
    let first = s.app.table.open.clone();
    s.press("Let’s");
    assert!(s.app.table.open.is_some() && s.app.table.open != first && !s.has("Open in browser"));
    s.press("Let’s");
    assert!(s.app.table.open.is_none() && !s.has("Kept until"));
}

/// The list gets shorter while it's drawn.
#[test]
fn the_bin_works_with_the_end_of_the_table_in_sight() {
    for tab in ["Files", "Links", "Images"] {
        let mut s = table(1.0);
        s.press(tab);
        s.wait(0.5);
        // From the top, so there are lines below it, and every second time the last one.
        for turn in 0.. {
            let ids = s.app.table.ids();
            let many = ids.len();
            let Some(id) = (if turn % 2 == 0 { ids.first() } else { ids.last() }).cloned() else { break };
            s.key(if turn % 2 == 0 { Key::Home } else { Key::End });
            s.key(Key::Enter);
            s.wait(0.6);
            assert_eq!(s.app.table.open.as_ref(), Some(&id), "{tab}");
            let place = beside_copy(&s, 1.0);
            dropped(&mut s, place);
            assert_eq!(s.app.table.ids().len(), many - 1, "{tab}");
            assert!(s.clips().iter().all(|clip| clip.id != id), "{tab}");
        }
        assert!(s.app.settings.is_some() && !s.clips().is_empty(), "{tab}");
    }
    // The only one that's pinned goes from there when it no longer is.
    let mut s = table(1.0);
    s.press("Pinned");
    s.wait(0.5);
    let id = s.app.table.ids()[0].clone();
    s.key(Key::Home);
    s.key(Key::Enter);
    s.wait(0.6);
    let place = beside_copy(&s, 0.0);
    dropped(&mut s, place);
    assert!(s.app.table.ids().is_empty() && s.clips().iter().any(|clip| clip.id == id && !clip.pinned));
}

#[test]
fn a_link_in_the_table_opens_in_the_browser() {
    static WENT: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
    let mut s = table(1.0);
    s.app.browse = |address| *WENT.lock().unwrap() = address.to_owned();
    s.press("example.com/tickets");
    s.press("Open in browser");
    assert_eq!(*WENT.lock().unwrap(), "https://example.com/tickets/spring-concert");
    s.press("Text");
    s.press("rgb(");
    for words in ["139, 123, 255", "247°, 100%, 74%"] {
        assert!(s.has(words), "{words}: {:?}", s.words());
    }
    s.press("Images");
    s.press("Picture");
    for _ in 0..500 {
        s.wait(0.05);
        if s.app.table.is_sharp() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(s.app.table.is_sharp() && s.has("1920 × 1080"));
}

#[test]
fn the_table_goes_by_the_keys_too() {
    let mut s = table(1.0);
    let ids = s.app.table.ids();
    s.key(Key::ArrowDown);
    s.key(Key::ArrowDown);
    s.key(Key::ArrowDown);
    s.key(Key::ArrowUp);
    assert_eq!(s.app.table.lit(), Some(ids[1].as_str()));
    s.key(Key::Enter);
    assert_eq!(s.app.table.open.as_ref(), Some(&ids[1]));
    s.frame(vec![E::Copy]);
    assert_eq!(s.put(), "https://example.com/tickets/spring-concert");
    s.key(Key::Delete);
    assert_eq!((s.app.table.ids().len(), s.app.table.lit()), (28, Some(ids[2].as_str())), "it goes on from there");
    s.key(Key::End);
    assert!(s.app.table.lit() == Some(ids[28].as_str()) && s.has("Wi-Fi"), "the end isn't seen: {:?}", s.words());
    s.key(Key::Home);
    assert!(s.app.table.lit() == Some(ids[0].as_str()) && s.has("Let’s"));
    // Letters are for the search, and then the first one is meant.
    s.write("boat");
    s.key(Key::Enter);
    assert_eq!(s.app.table.open.as_ref(), Some(&s.app.table.ids()[0]));
    s.key(Key::Delete);
    assert_eq!(s.clips().len(), 28, "with letters typed that's for them");
    // One thing at a time, and the window last.
    s.key(Key::Escape);
    assert!(s.app.table.typed.is_empty() && s.app.table.open.is_some() && s.app.table.ids().len() == 28);
    s.key(Key::Escape);
    assert!(s.app.table.open.is_none() && s.app.settings.is_some());
    s.key(Key::Escape);
    assert!(s.away() && s.app.settings.is_none() && s.app.table.is_empty());
}

#[test]
fn a_long_text_in_the_table_scrolls_by_itself_first() {
    let mut s = table(1.0);
    s.write("boat");
    s.key(Key::Enter);
    assert!(s.has("482"), "{:?}", s.words());
    s.key(Key::Escape);
    assert!(s.app.table.ids().len() == 29 && s.app.scroll > 0.0 && last(&s, "Copy").y < 520.0, "it's still in view among all of them");
    s.point(pos2(400.0, 400.0));
    let scroll = s.app.scroll;
    s.wheel(-1.0);
    s.wait(0.3);
    assert_eq!(s.app.scroll, scroll, "the list moved, and not the text");
    for _ in 0..8 {
        s.wheel(-1.0);
    }
    s.wait(0.3);
    assert!(s.app.scroll > scroll, "at its end the list goes on");
}

#[test]
fn the_bar_of_the_table_can_be_dragged() {
    let mut s = table(1.0);
    let at = |y: f32| pos2(831.0, y);
    s.point(at(150.0));
    s.frame(vec![E::PointerButton { pos: at(150.0), button: PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
    s.frame(vec![E::PointerMoved(at(300.0))]);
    s.frame(vec![E::PointerMoved(at(560.0))]);
    s.frame(vec![E::PointerButton { pos: at(560.0), button: PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
    s.wait(0.5);
    assert!(s.has("Wi-Fi") && s.app.table.open.is_none(), "{:?}", s.words());
}

#[test]
fn what_is_copied_meanwhile_is_in_the_table() {
    let mut s = table(1.0);
    s.press("Milk");
    s.app.keep(|keeper| keeper.add(New::Text("Brand new".into()), demo::source("Notes"), NOW)).unwrap().unwrap();
    s.wait(0.2);
    assert!(s.has("Brand new") && s.has("30 copies") && s.has("Kept until"));
    // The one that's open can go without anyone pressing anything.
    let id = s.app.table.open.clone().unwrap();
    s.app.keep(|keeper| keeper.delete(&id, NOW)).unwrap().unwrap();
    s.wait(0.5);
    assert!(s.app.table.open.is_none() && !s.has("Kept until") && s.has("29 copies"));
}

#[test]
fn nothing_of_the_table_is_left_once_it_is_away() {
    for way in 0..3 {
        let mut s = table(1.0);
        s.write("example");
        s.press("example.com");
        assert!(!s.app.table.is_empty());
        match way {
            0 => s.press("General"),
            1 => s.tell.send(Event::Locked).unwrap(),
            _ => s.app.close(),
        }
        s.wait(0.5);
        assert!(s.app.table.is_empty() && s.app.textures.is_empty(), "way {way}");
    }
}

#[test]
fn an_empty_table_offers_something() {
    let mut s = Screen::empty(1.0);
    s.settings(Section::Copies);
    assert!(s.has("Nothing copied yet"));
    s.press("Images");
    s.press("Show all");
    s.press("Add an example");
    assert_eq!(lines(&s), ["Click me to copy me"]);
}

#[test]
fn the_gear_keeps_the_kind_that_was_shown() {
    let mut s = Screen::full(1.0);
    s.press("Links");
    s.click(pos2(s.size().x - ROOM - 26.0, ROOM + 24.0));
    s.wait(0.5);
    assert!(s.has("Copies") && s.app.table.ids().len() == 3, "{:?}", s.words());
}

/// Every line is open once, in every order there is.
#[test]
fn the_table_stays_inside_and_never_crosses() {
    for (scale, most) in [(1.0, vec2(860.0, 580.0)), (1.5, vec2(860.0, 492.0))] {
        let mut s = table(scale);
        s.most = most;
        s.app.keep(|keeper| {
            keeper.add(New::Text("W".repeat(900)), demo::source("A program with a name that goes on and on and on"), NOW).unwrap();
            keeper.add(New::Text(format!("https://{}.example/{}", "w".repeat(60), "x".repeat(300))), demo::source("Notes"), NOW).unwrap();
            let id = keeper.add(New::Text("\n\n\t  多行 العربية\r\nsecond".into()), demo::source("Notes"), NOW).unwrap();
            keeper.pin(&id, true, NOW).unwrap();
        });
        s.wait(0.3);
        let window = Rect::from_min_size(Pos2::ZERO, most);
        let many = s.app.table.ids().len();
        for nth in 0..many {
            s.key(Key::ArrowDown);
            s.key(Key::Enter);
            assert_eq!(s.app.table.open.as_deref(), s.app.table.lit(), "line {nth}");
            assert!(s.has("Kept") && window.contains_rect(s.ink), "line {nth}: {:?}", s.words());
            // All of it is seen.
            assert!(last(&s, "Copy").y + 17.0 < most.y - 60.0, "line {nth} is cut off");
            for (i, (text, rect)) in s.texts.iter().enumerate() {
                assert!(window.shrink(14.0).contains_rect(*rect), "{text} sticks out: {rect:?}");
                assert!(s.texts[i + 1..].iter().all(|(_, other)| !other.shrink(1.0).intersects(*rect)), "{text} runs into something, line {nth}");
            }
        }
    }
}

/// The most it can hold.
#[test]
fn two_thousand_copies_in_the_table_are_quick() {
    let mut s = Screen::empty(1.0);
    s.app.prefs.count = 2000;
    s.app.use_prefs();
    s.app.keep(|keeper| (0..2000).for_each(|at| drop(keeper.add(New::Text(format!("Line {at} of many, with a few more words")), demo::source("Notes"), NOW).unwrap())));
    s.settings(Section::Copies);
    assert_eq!(s.app.table.ids().len(), 2000);
    s.key(Key::End);
    assert!(s.has("Line 0 of"));
    let since = Instant::now();
    s.wait(1.0);
    let spent = since.elapsed();
    println!("sixty frames in {spent:?}");
    assert!(spent < Duration::from_secs(1));
}

#[test]
fn about_leads_to_the_site_the_source_and_someone_to_write_to() {
    let mut s = Screen::full(1.0);
    s.settings(Section::About);
    let new = &*format!("New in {VERSION}");
    for link in ["Website", "Source code", new, "Contact"] {
        s.press(link);
    }
    s.wait(0.5);
    // A PC without anything to write mail with still says where to.
    assert!(s.words().contains(&popup::links::CONTACT) && !s.words().contains(&"Contact"), "{:?}", s.words());
}

/// The log is written before a version goes out, and its first line has to fit into its row.
#[test]
fn the_log_starts_with_this_version() {
    let (version, line) = popup::links::newest(CHANGELOG).expect("CHANGELOG.md has no newest version");
    assert_eq!(version, VERSION, "CHANGELOG.md doesn't have this version yet");
    assert!(line.chars().count() <= 60 && !line.contains(['*', '`', '[', '#']), "{line}");
}

#[test]
fn the_wheel_opens_the_settings_wherever_it_was() {
    // While it's closed, over the popup, over its menu, and over the popup as it's going.
    for before in 0..4 {
        let mut s = Screen::full(1.0);
        if before > 0 {
            s.open(before == 2);
        }
        if before == 3 {
            s.app.close();
        }
        s.tell.send(Event::Middle).unwrap();
        s.frame(Vec::new());
        assert!(s.app.settings.is_some(), "{before}");
        s.tell.send(Event::Shown).unwrap();
        s.wait(1.0);
        assert!(s.app.settings.is_some() && s.app.settings.as_ref().unwrap().section == Section::General, "{before}");
        // Once more, and they stay on the page they're on.
        s.app.settings.as_mut().unwrap().section = Section::About;
        s.tell.send(Event::Middle).unwrap();
        s.wait(1.0);
        assert!(s.app.settings.is_some() && !(s.app.settings.as_ref().unwrap().section == Section::General), "{before}");
    }
}
