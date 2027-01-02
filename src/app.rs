//! The popup: what it knows, and what happens when something is pressed. The history's page is in `history`, the menu in `pages`, and
//! the settings' window in `settings`.

use clips::{
    NAME,
    board::{Board, Memory},
    caret,
    clip::{Body, Filter, Source},
    drawing,
    engine::{self, As, Engine, Job, State},
    keeper::Keeper,
    keys,
    prefs::Prefs,
    shapes,
    sounds::{self, Sound},
    vault::{Broken, Guard},
    win,
};
use eframe::egui::{self, Color32, CornerRadius, Id, Key, Pos2, Rect, TextureHandle, Vec2, emath::TSTransform, pos2, vec2};
use popup::{
    ending,
    look::{self, BLUE, QUIET, ROOM, TEXT, WIDTH, bold, medium, white},
    menu::{self, Choice},
    motion, notice, paint,
    platform::{self, Event, Front, Origin, Picture, Place, Window},
    pull::{self, Limits},
};
use std::{
    collections::HashMap,
    sync::{Arc, atomic::{AtomicBool, Ordering::Relaxed}, mpsc},
    time::{Duration, Instant},
};
use zeroize::Zeroize;

#[cfg(any(test, feature = "demo"))]
pub mod demo;
mod copies;
mod history;
mod opened;
mod pages;
mod parts;
mod settings;
#[cfg(test)]
mod monkey;
#[cfg(test)]
mod pictures;
#[cfg(test)]
mod tests;

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// What each version brought. The newest is on the About page.
const CHANGELOG: &str = include_str!("../CHANGELOG.md");
const MARGIN: f32 = 8.0;
/// How wide the popup can be pulled.
const WIDEST: f32 = 600.0;

/// As wide as everything in it.
fn inside() -> f32 {
    pull::wide() - 2.0 * MARGIN
}

/// A copy's row in the history.
const OPTION: f32 = 38.0;

/// How long the popup takes to go, in seconds. Half of what it takes to come.
const LEAVE: f32 = 0.11;

/// How big the window is before anything is known.
pub const FIRST: Vec2 = Vec2::new(WIDTH + 2.0 * ROOM, 454.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    History,
    /// One copy, all of it.
    Copy,
    Menu,
    /// What the new version brings.
    News,
}

/// The keys that were pressed, once they have been. None if it was called off.
#[cfg(target_os = "linux")]
type Heard = mpsc::Receiver<Option<keys::Combo>>;

/// One copy as it's shown.
#[derive(Clone)]
struct Shown {
    id: String,
    at: u64,
    pinned: bool,
    face: Face,
}


#[derive(Clone)]
enum Face {
    Line(String, String),
    Picture { wide: u32, high: u32 },
}

/// What the list was made for. It's made again if any of this is different.
#[derive(Clone, PartialEq, Default)]
struct Made {
    version: u64,
    search: String,
    filter: Filter,
    pinned_top: bool,
}

pub struct App {
    window: Window,
    engine: Engine,
    prefs: Prefs,
    events: mpsc::Receiver<Event>,
    page: Page,
    /// While they're open, the window is theirs.
    settings: Option<settings::Settings>,
    search: String,
    filter: Filter,
    shown: Vec<Shown>,
    made: Option<Made>,
    /// What the list is on its way from.
    shift: history::Shift,
    /// The copy that was picked, which lights up while the popup goes.
    picked: Option<String>,
    /// The popup is fading away. Nothing in it can be pressed any more.
    leaving: bool,
    /// It has gone, and nothing of what was copied is kept for it.
    closed: bool,
    /// The icon is somewhere else than what was saved.
    elsewhere: bool,
    /// Where it comes from and goes to.
    origin: Origin,
    /// How many new copies have been heard of.
    heard: u64,
    /// When the icon was last put on the bar again after a copy, and what does it.
    checked: Option<Instant>,
    check: fn(),
    /// A message from Windows.
    tell: fn(String, String),
    broken: Option<Broken>,
    /// The copy that's looked at.
    opened: Option<opened::Opened>,
    /// How high the list is. Decided when the popup opens, so that nothing moves while someone's typing.
    high: f32,
    /// The same while nobody has pulled the popup, and what it would take to show everything.
    itself: f32,
    most: f32,
    scroll: f32,
    /// The row the arrow keys are on.
    chosen: Option<usize>,
    /// The arrows put it there. Otherwise it's on the newest one because keys opened the popup.
    by_hand: bool,
    /// Where the mouse was when one was chosen.
    still: Option<Pos2>,
    /// Pictures in view. None if one can't be read.
    textures: HashMap<String, Option<TextureHandle>>,
    /// A few colours of each of them, for what's seen through the bar.
    tones: HashMap<String, Vec<Color32>>,
    /// Something went wrong, in words.
    note: Option<String>,
    /// A copy was left alone, and why. Said once, the next time the popup opens.
    missed: Option<String>,
    /// How much all images together take, and how much they may. None if there are none.
    room: Option<(u64, u64)>,
    /// Programs on the page of ignored ones.
    programs: Vec<Source>,
    /// The last question in the settings, which is still there while it fades.
    asked: Option<settings::Ask>,
    /// Their icons. None for one that has none.
    faces: HashMap<String, Option<TextureHandle>>,
    /// Who was in front when keys opened the popup.
    front: Option<Front>,
    /// Windows didn't let go of Windows + V.
    keys_refused: bool,
    /// Whether the history goes when the program ends.
    clear_after: Arc<AtomicBool>,
    along: bool,
    refused: bool,
    /// Turns starting with Windows on or off.
    start: fn(bool) -> Result<(), String>,
    starts: fn() -> bool,
    /// The rest of what only happens on a real PC.
    keys: fn(bool, keys::Combo) -> bool,
    /// Whether others than Windows + V can be chosen, what listens for them, and whether it does just now.
    chooses: bool,
    #[cfg(target_os = "linux")]
    listen: fn(egui::Context) -> Heard,
    #[cfg(target_os = "linux")]
    listening: Option<Heard>,
    hide: fn(Window, bool) -> bool,
    running: fn() -> Vec<Source>,
    icon: fn(&str) -> Option<image::RgbaImage>,
    play: fn(Vec<u8>),
    /// The popup has the focus, so it knows by itself when to go.
    focus: fn(),
    /// Puts the popup where it belongs, in this size.
    place: fn(Window, (i32, i32)),
    /// Whether the popup is in view, and where it comes from.
    visible: fn(Window) -> bool,
    whence: fn(Window) -> Origin,
    back: fn(Option<Front>),
    paste: fn(Front),
    /// Opens a link in the browser.
    browse: fn(&str),
    /// Always the same in tests and pictures.
    clock: fn() -> u64,
    /// What the clock on the wall said then.
    local: fn(u64) -> win::Local,
    /// The table of everything that was copied, in the settings' window.
    table: copies::Table,
    free: i32,
    tall: f32,
    /// Drawn, but nobody has seen it yet: everything's still at its start.
    unseen: bool,
    /// Started with Windows, and not opened since.
    waiting: bool,
    since: Instant,
    had_focus: bool,
    size: Vec2,
    updates: renew::Updates,
    /// The files and the keys are with a new version that's starting.
    lent: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, quietly: bool, demo: bool) -> Self {
        look::style(&cc.egui_ctx);
        let window = Window::of(cc);
        #[cfg(not(feature = "demo"))]
        let folder = platform::data_folder();
        #[cfg(feature = "demo")]
        let folder = demo::folder();
        pull::remember(&folder);
        #[cfg_attr(not(feature = "demo"), allow(unused_mut))]
        let mut prefs = Prefs::load(&folder);
        #[cfg(feature = "demo")]
        {
            // Everything there is to see and hear.
            prefs = Prefs { sounds: true, sound_new: true, keys: false, paste: false, hidden: false, anchor: prefs.anchor, ..Prefs::default() };
            let _ = prefs.save(&folder);
        }
        platform::set_anchor(prefs.anchor);
        let waker = cc.egui_ctx.clone();
        // The demo's clipboard is as made up as its copies.
        let board: Box<dyn Board> = if demo { Box::new(Memory::default()) } else { Box::new(win::Real) };
        #[cfg(not(feature = "demo"))]
        let engine = Engine::start_in(Box::new(win::Session(r"Software\Clips, until signing out")), folder, &prefs, Box::new(win::Dpapi) as Box<dyn Guard>, board, move || waker.request_repaint());
        #[cfg(feature = "demo")]
        let engine = Engine::start(folder, &prefs, Box::new(win::Dpapi) as Box<dyn Guard>, board, move || waker.request_repaint());
        if !demo && !win::watch(engine.jobs.clone(), engine.rules.clone(), engine.missed.clone()) {
            *engine.trouble.lock().unwrap() = Some(popup::here("Windows won’t report new copies", "New copies can’t be heard of here").into());
        }
        let (tell, events) = mpsc::channel();
        let waker = cc.egui_ctx.clone();
        platform::start_shell(window, move |event| {
            let _ = tell.send(event);
            waker.request_repaint();
        });
        let mut app = Self::with(window, engine, prefs, events);
        // The demo isn't the one to replace.
        if !demo {
            app.updates = notice::begin(&cc.egui_ctx, NAME, VERSION, &["settings.json", "clips.dat", "clips latest.dat"]);
        }
        #[cfg(feature = "demo")]
        if demo {
            app.pretend();
            app.keep(demo::fill);
        }
        let (jobs, state, clear) = (app.engine.jobs.clone(), app.engine.state.clone(), app.clear_after.clone());
        ending::at_last(move || Engine::finish(&jobs, &state, clear.load(Relaxed)));
        app.use_prefs();
        app.read_again();
        if quietly {
            app.stay_away();
            window.hide_once_drawn();
        } else {
            // Nothing opened it, so nothing will say that it can be seen either.
            motion::settle(false);
            app.free = platform::free_height();
            app.begin(&cc.egui_ctx, Page::History);
            app.asks_again(&cc.egui_ctx);
            app.unseen = false;
            motion::jump(&cc.egui_ctx, opening(), 0.0);
            // Windows may have given the focus to nobody.
            platform::watch();
        }
        app
    }

    /// Started without being opened: there's nothing to read or draw until it is, whatever gets copied until then.
    fn stay_away(&mut self) {
        (self.waiting, self.closed) = (true, true);
    }

    fn with(window: Window, engine: Engine, prefs: Prefs, events: mpsc::Receiver<Event>) -> Self {
        let clear_after = Arc::new(AtomicBool::new(prefs.clear_after));
        Self {
            updates: notice::asleep(NAME, VERSION, &engine.folder),
            lent: false,
            window,
            engine,
            prefs,
            events,
            page: Page::History,
            settings: None,
            search: String::new(),
            filter: Filter::All,
            shown: Vec::new(),
            made: None,
            shift: history::Shift::default(),
            picked: None,
            leaving: false,
            closed: false,
            elsewhere: false,
            origin: Origin::Below,
            heard: 0,
            checked: None,
            check: platform::check_icon,
            tell: |title, text| {
                let size = 64;
                platform::notify(Picture { size, dots: drawing::dots(&drawing::sheets(), size, 0.86, 2.0, [0x3F, 0x82, 0xEE]) }, title, text);
            },
            broken: None,
            opened: None,
            high: 0.0,
            itself: 0.0,
            most: 0.0,
            scroll: 0.0,
            chosen: None,
            by_hand: false,
            still: None,
            textures: HashMap::new(),
            tones: HashMap::new(),
            note: None,
            missed: None,
            room: None,
            programs: Vec::new(),
            asked: None,
            faces: HashMap::new(),
            front: None,
            keys_refused: false,
            clear_after,
            along: false,
            refused: false,
            start: platform::set_starts_with_windows,
            starts: platform::starts_with_windows,
            #[cfg(windows)]
            keys: |on, _| keys::set(on, platform::open_by_keys),
            #[cfg(target_os = "linux")]
            keys: keys::set,
            chooses: popup::here(false, true),
            #[cfg(target_os = "linux")]
            listen: |ctx| {
                let (tell, heard) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tell.send(keys::next());
                    ctx.request_repaint();
                });
                heard
            },
            #[cfg(target_os = "linux")]
            listening: None,
            hide: Window::hide_from_capture,
            running: win::running,
            icon: win::icon,
            play: platform::play,
            focus: platform::has_focus,
            place: pull::place,
            visible: Window::visible,
            whence: Window::origin,
            back: platform::hand_back,
            paste: |front| {
                front.paste();
            },
            browse: platform::open_page,
            clock: engine::now,
            local: win::local,
            table: copies::Table::default(),
            free: i32::MAX,
            tall: f32::INFINITY,
            unseen: true,
            waiting: false,
            since: Instant::now(),
            had_focus: false,
            size: Vec2::ZERO,
        }
    }

    /// Nothing the demo does reaches the PC: no keys, no pasting, no start with Windows, and no names of real programs.
    #[cfg(any(test, feature = "demo"))]
    fn pretend(&mut self) {
        self.start = |_| Err(String::new());
        self.starts = || false;
        self.keys = |_, _| true;
        self.hide = |_, _| true;
        self.running = || ["Browser", "Studio", "Files", "Paint", "Terminal", "Music", "Photos", "Calendar"].map(demo::source).to_vec();
        self.icon = |_| None;
        self.back = |_| {};
        self.paste = |_| {};
        self.browse = |_| {};
    }

    /// Something the demo was asked for from outside.
    #[cfg(any(test, feature = "demo"))]
    fn asked(&mut self, ctx: &egui::Context, what: usize) {
        match what {
            demo::ask::NEW => {
                let (from, raw) = demo::next(self.heard as usize);
                self.engine.ask(Job::New(clips::board::Taken { raw, source: demo::source(from) }));
            }
            demo::ask::SETTINGS if self.settings.is_none() => {
                (self.waiting, self.leaving) = (false, false);
                self.open_settings(ctx, settings::Section::General);
            }
            _ => {}
        }
    }

    /// Two sheets on the bar, fainter while it's paused.
    fn show_icon(&self) {
        let size = platform::icon_size();
        let mut dots = drawing::dots(&drawing::sheets(), size, 0.86, 2.0, [255; 3]);
        if self.prefs.paused {
            dots.chunks_exact_mut(4).for_each(|dot| dot[3] = (f32::from(dot[3]) * 0.45) as u8);
        }
        let name = if cfg!(feature = "demo") { "Clips Demo" } else { NAME };
        platform::set_icon(Picture { size, dots }, if self.prefs.paused { format!("{name}, paused") } else { name.into() });
    }

    /// Does something with the history, if there is one.
    fn keep<T>(&self, what: impl FnOnce(&mut Keeper) -> T) -> Option<T> {
        match &mut *self.engine.state.lock().unwrap() {
            State::Open(keeper) => Some(what(keeper)),
            State::Broken(..) => None,
        }
    }

    /// The same for what may go wrong.
    fn attempt(&mut self, what: impl FnOnce(&mut Keeper) -> Result<(), String>) {
        if let Some(Err(why)) = self.keep(what) {
            self.note = Some(why);
        }
    }

    /// Does all that the settings say.
    fn use_prefs(&mut self) {
        self.engine.follow(&self.prefs);
        self.clear_after.store(self.prefs.clear_after, Relaxed);
        self.set_keys(self.prefs.keys);
        self.place_keys();
        if !(self.hide)(self.window, self.prefs.hidden) && self.prefs.hidden {
            self.note = Some("Screenshots can show this".into());
        }
        self.watch_pause();
        self.show_icon();
    }

    /// Something held on to the settings' file at the start. It's looked at again every few seconds until they're there, and only then.
    fn read_again(&mut self) {
        if !self.prefs.unread {
            return;
        }
        let Ok(prefs) = Prefs::read(&self.engine.folder) else { return platform::wake_in(5000) };
        self.prefs = prefs;
        if platform::anchor().is_none() {
            platform::set_anchor(self.prefs.anchor);
        }
        self.use_prefs();
        if let Err(why) = self.engine.begin() {
            self.note = Some(why);
        }
        self.engine.ask(Job::Tidy);
    }

    fn keep_prefs(&mut self) {
        self.elsewhere = false;
        // A new version that's starting has the files to itself.
        if self.lent {
            return;
        }
        if self.prefs.unread {
            // What was just pressed is let go: nothing counts before it's known what was chosen.
            self.prefs = Prefs::not_yet();
            self.read_again();
            if self.prefs.unread {
                self.use_prefs();
                self.note = self.prefs.save(&self.engine.folder).err();
            }
            return;
        }
        *self.engine.rules.lock().unwrap() = self.prefs.rules();
        self.clear_after.store(self.prefs.clear_after, Relaxed);
        if let Err(why) = self.prefs.save(&self.engine.folder) {
            self.note = Some(why);
        }
    }

    fn pause(&mut self, on: bool) {
        (self.prefs.paused, self.prefs.until) = (on, None);
        self.keep_prefs();
        self.show_icon();
    }

    /// For that many seconds, or until it's turned back on.
    fn pause_for(&mut self, seconds: Option<u64>) {
        (self.prefs.paused, self.prefs.until) = (true, seconds.map(|seconds| (self.clock)() + seconds));
        self.keep_prefs();
        self.show_icon();
        self.watch_pause();
    }

    /// Ends a pause that's over. Copies count again from then on, whenever this gets to hear of it.
    fn watch_pause(&mut self) {
        let Some(until) = self.prefs.until.filter(|_| self.prefs.paused) else { return };
        match until.saturating_sub((self.clock)()) {
            0 => self.pause(false),
            left => platform::wake_in((left.min(3600) * 1000) as u32),
        }
    }

    /// Says where Windows + V opens it.
    fn place_keys(&self) {
        platform::open_by_keys_at(match (self.prefs.at_mouse, self.prefs.at_text) {
            (true, _) => Place::Mouse,
            (_, true) => Place::Text(caret::find),
            _ => Place::Icon,
        });
    }

    /// Takes Windows + V, or gives it back.
    fn set_keys(&mut self, on: bool) {
        self.keys_refused = !(self.keys)(on, keys::wanted(self.prefs.shortcut)) && on;
        if self.prefs.keys != on {
            self.prefs.keys = on;
            self.sound(Sound::Switch);
            self.keep_prefs();
        }
    }

    fn sound(&self, which: Sound) {
        if self.prefs.sounds && self.prefs.volume > 0 {
            (self.play)(sounds::wav(which, self.prefs.volume));
        }
    }

    /// Says so when something was copied, if that's wanted. Several at once are one.
    fn hear_new(&mut self) {
        let heard = self.engine.heard.load(Relaxed);
        if std::mem::replace(&mut self.heard, heard) == heard {
            return;
        }
        if self.prefs.sound_new {
            self.sound(Sound::New);
        }
        // It's awake now anyway, so a lost icon never stays away for long.
        if self.checked.is_none_or(|at| at.elapsed() > Duration::from_secs(60)) {
            self.checked = Some(Instant::now());
            (self.check)();
        }
    }

    /// Something went wrong that can't wait until the popup is opened the next time.
    fn speak(&mut self) {
        let Some((what, why)) = self.engine.aloud.lock().unwrap().take() else { return };
        if self.closed || self.leaving || self.waiting {
            (self.tell)(what.into(), why);
        } else {
            self.note = Some(why);
        }
    }

    /// Whether a new version can take over: not while a copy is on its way back to the clipboard.
    fn is_free(&self) -> bool {
        self.picked.is_none() && !self.leaving
    }

    /// Only one copy of the program can have the files and the keys, so a new version gets them before it asks. If it didn't start,
    /// everything's taken up again.
    fn lend(&mut self) {
        let starts = self.updates.stage() == renew::Stage::Starting;
        if starts == self.lent {
            return;
        }
        self.lent = starts;
        if starts {
            self.engine.let_go();
            (self.keys)(false, keys::wanted(self.prefs.shortcut));
        } else {
            self.engine.take_back(&self.prefs);
            self.made = None;
            self.use_prefs();
        }
    }

    fn quit(&mut self) {
        self.window.hide();
        self.keep_place();
        #[cfg(test)]
        if monkey::STAYS.load(Relaxed) {
            return self.close();
        }
        platform::leave();
    }

    /// Whether the card that asks about new versions is there this time.
    fn asks_again(&self, ctx: &egui::Context) {
        notice::opened(ctx, &self.updates, (!cfg!(test)).then(platform::room));
    }

    /// How much higher the window is for it.
    fn extra(&self, ctx: &egui::Context) -> f32 {
        if self.settings.is_none() && self.page == Page::History { notice::extra(ctx, self.whole().y - 2.0 * ROOM) } else { 0.0 }
    }

    fn take_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.events.try_recv() {
            // The wheel leads to the settings as the menu does, without showing that.
            let wheel = event == Event::Middle;
            if wheel && self.settings.is_some() {
                continue;
            }
            let event = if wheel { Event::Opened { menu: true, again: false } } else { event };
            match event {
                Event::Opened { again, .. } | Event::Keyed { again } => {
                    let keyed = matches!(event, Event::Keyed { .. });
                    let menu = matches!(event, Event::Opened { menu: true, .. });
                    // It may not have got to the end of closing. Then it comes back from where it is.
                    let again = std::mem::take(&mut self.leaving) && again;
                    self.put_away();
                    self.closed = false;
                    self.front = if keyed { platform::before() } else { None };
                    self.settings = None;
                    self.read_again();
                    self.watch_pause();
                    motion::settle(false);
                    self.free = platform::free_height();
                    // If it closed with a button held down, nobody heard it being let go.
                    ctx.input_mut(|i| i.pointer = Default::default());
                    ctx.memory_mut(|m| m.stop_text_input());
                    (self.waiting, self.unseen, self.refused) = (false, !again, false);
                    (self.since, self.had_focus) = (Instant::now(), false);
                    self.begin(ctx, if menu { Page::Menu } else { Page::History });
                    self.asks_again(ctx);
                    if menu {
                        self.along = (self.starts)();
                    }
                    // As with Windows' own list, Enter pastes the newest one right away and the arrows go on from there.
                    if keyed && !self.shown.is_empty() {
                        (self.chosen, self.by_hand, self.still) = (Some(0), false, None);
                    }
                    self.sound(Sound::Open);
                    // Written down once it has closed: saving takes a moment, and the popup would come that much later.
                    let here = platform::anchor();
                    if self.prefs.anchor != here && !self.prefs.unread {
                        (self.prefs.anchor, self.elsewhere) = (here, true);
                    }
                }
                Event::Shown => {
                    self.unseen = false;
                    self.origin = (self.whence)(self.window);
                    motion::jump(ctx, opening(), 0.0);
                }
                // It went while nothing could be drawn, as with the screen off, so the fade never got to its end.
                Event::Closed if self.leaving && !(self.visible)(self.window) => self.vanish(),
                Event::Closed if self.settings.is_none() => self.close(),
                Event::Closed => {}
                // Nothing may be left to see.
                Event::Locked => {
                    self.close();
                    self.vanish();
                }
                Event::Back => keys::again(),
                Event::Due => {
                    self.read_again();
                    self.watch_pause();
                }
                #[cfg(feature = "demo")]
                Event::Asked(what) => self.asked(ctx, what),
                // The real one takes no orders.
                #[cfg(not(feature = "demo"))]
                Event::Asked(_) => {}
                Event::Middle => {}
            }
            if wheel {
                self.open_settings(ctx, settings::Section::General);
            }
        }
    }

    /// Opened afresh: the whole history from the top.
    fn begin(&mut self, ctx: &egui::Context, page: Page) {
        self.tall = self.free as f32 / ctx.pixels_per_point();
        pull::begin(&ctx, WIDEST);
        self.search.zeroize();
        ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(history::search_box()));
        self.filter = Filter::All;
        // By then nobody's looking for it any more.
        let now = (self.clock)();
        self.missed = self.engine.missed.lock().unwrap().take().filter(|(_, at)| now.saturating_sub(*at) < 600).and_then(|(why, _)| why.news());
        self.turn_to(ctx, page);
        self.refresh();
        self.settle_height();
        if self.broken.is_some() {
            // Whatever was in its way may be gone.
            self.engine.ask(Job::Tidy);
        }
    }

    /// The next size up.
    fn give_room(&mut self, room: u64) {
        self.prefs.room = room;
        self.changed();
        self.room = self.room.map(|(used, _)| (used, self.prefs.limits().pictures));
    }

    fn turn_to(&mut self, ctx: &egui::Context, page: Page) {
        self.page = page;
        self.to_top(ctx);
        motion::begin(ctx, turned());
    }

    fn to_top(&mut self, ctx: &egui::Context) {
        (self.scroll, self.chosen) = (0.0, None);
        motion::jump(ctx, scrolled(), 0.0);
    }

    /// Brings the list up to date, if anything about it has changed.
    fn refresh(&mut self) {
        if let Some(why) = self.engine.trouble.lock().unwrap().take() {
            self.note = Some(why);
        }
        let state = self.engine.state.lock().unwrap();
        let keeper = match &*state {
            State::Open(keeper) => keeper,
            State::Broken(why, _) => {
                self.broken = Some(why.clone());
                self.shown.clear();
                self.made = None;
                return;
            }
        };
        let late = self.broken.take().is_some();
        // Taken from the list as it was drawn last, so that whatever is on its way goes on from there.
        let made = Made { version: keeper.version, search: self.search.clone(), filter: self.filter, pinned_top: self.prefs.pinned_top };
        if self.made.as_ref() == Some(&made) {
            return;
        }
        let shown: Vec<Shown> = keeper
            .find(&self.search, self.filter)
            .map(|clip| Shown {
                id: clip.id.clone(),
                at: clip.at,
                pinned: clip.pinned,
                face: match &clip.body {
                    Body::Picture { wide, high, .. } => Face::Picture { wide: *wide, high: *high },
                    _ => {
                        let (first, then) = clip.line();
                        Face::Line(first, then)
                    }
                },
            })
            .collect();
        self.room = Some((keeper.room_used(), keeper.limits.pictures)).filter(|(used, _)| *used > 0);
        drop(state);
        let mut shown = shown;
        if made.pinned_top {
            // Those stay in order among themselves.
            shown.sort_by_key(|shown| !shown.pinned);
        }
        self.shift = match &self.made {
            // What's typed is answered at once, and what nobody sees doesn't move.
            Some(before) if self.page == Page::History && !self.unseen && (&before.search, before.pinned_top) == (&made.search, made.pinned_top) => self.shift_to(&shown, before.filter, made.filter),
            _ => history::Shift::default(),
        };
        // The arrows stay on the same copy, wherever it is now.
        let on = self.chosen.and_then(|at| self.shown.get(at)).and_then(|was| shown.iter().position(|next| next.id == was.id));
        // Copied the moment before Windows + V, it only gets here once the popup is open. It's still the newest that Enter should paste.
        let on = if self.chosen == Some(0) && !self.by_hand && self.since.elapsed() < Duration::from_secs(1) { on.map(|_| 0) } else { on };
        self.shown = shown;
        self.made = Some(made);
        if on != std::mem::replace(&mut self.chosen, on)
            && let Some(at) = on
        {
            self.bring_into_view(at);
        }
        if late {
            self.settle_height();
        }
    }

    /// Puts one back on the clipboard and gets out of the way. If keys opened this, it then goes straight to where they were pressed.
    fn take(&mut self, id: String, how: As) {
        self.take_and(id, how, self.prefs.paste);
    }

    fn take_and(&mut self, id: String, how: As, paste: bool) {
        let front = self.give_back().filter(|_| paste);
        let press = self.paste;
        self.picked = Some(id.clone());
        self.engine.ask(Job::Copy(id, how, front.map(|front| Box::new(move || press(front)) as engine::Then)));
        self.sound(Sound::Pick);
        self.close();
    }

    /// The keyboard goes back at once to whoever had it before this, so that nothing that's typed waits for the popup to go. What comes
    /// back is who was in front when keys opened it: only that one gets a paste.
    fn give_back(&mut self) -> Option<Front> {
        let front = self.front.take();
        (self.back)(front);
        front
    }

    fn close(&mut self) {
        if self.settings.take().is_some() {
            self.put_away();
            self.closed = true;
            self.updates.seen();
            self.window.gather();
            self.page = Page::History;
            self.keep_place();
        } else if !self.leaving && !self.unseen && !motion::calm() && (self.visible)(self.window) {
            // The rest once it has faded.
            self.leaving = true;
            self.window.leave();
        } else if !self.leaving {
            self.put_away();
            self.closed = true;
            self.updates.seen();
            self.window.hide();
            self.keep_place();
        }
    }

    /// The bar and Alt + F4 can ask any window to close. That's for the window: the program goes on, or nothing would be kept any more.
    fn asked_to_close(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        if self.settings.is_none() && !self.closed && !self.leaving {
            self.give_back();
        }
        self.close();
    }

    /// The end of closing.
    fn vanish(&mut self) {
        if std::mem::take(&mut self.leaving) {
            self.put_away();
            self.closed = true;
            self.updates.seen();
            self.window.gone();
            self.keep_place();
        }
    }

    /// Where the icon was, if it was somewhere else than before.
    fn keep_place(&mut self) {
        if self.elsewhere {
            self.keep_prefs();
        }
    }

    fn put_away(&mut self) {
        pull::let_go();
        #[cfg(target_os = "linux")]
        self.stop_listening();
        self.had_focus = false;
        self.shift = history::Shift::default();
        self.picked = None;
        // Nothing of what was copied has to lie about while it's closed.
        self.opened = None;
        self.textures.clear();
        self.tones.clear();
        self.shown.clear();
        self.made = None;
        self.search.zeroize();
        self.table.put_away();
        self.faces.clear();
        self.programs.clear();
        self.asked = None;
        self.missed = None;
        self.room = None;
        self.front = None;
    }

    /// How big the window has to be for what's shown now, with the room for its shadow.
    fn whole(&self) -> Vec2 {
        if self.settings.is_some() {
            return settings::SETTINGS;
        }
        let sheet = match self.page {
            Page::History => vec2(pull::wide(), self.history_high()),
            page => self.page_size(page),
        };
        sheet + Vec2::splat(2.0 * ROOM)
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        notice::drawn(&ctx);
        self.tall = self.free as f32 / ctx.pixels_per_point();
        pull::begin(&ctx, WIDEST);
        if self.settings.is_some() {
            // Whatever the popup was doing.
            ctx.set_transform_layer(ui.layer_id(), TSTransform::IDENTITY);
            self.draw_settings(ui);
            if self.settings.is_some() {
                let size = (settings::SETTINGS * ctx.pixels_per_point()).round();
                self.window.centre((size.x as i32, size.y as i32));
            }
            return;
        }
        if self.closed {
            return;
        }
        if self.leaving {
            // It's as good as closed, so it hears nothing. It also stays as it was.
            ctx.input_mut(|i| i.events.clear());
        } else {
            self.refresh();
        }
        if self.unseen || pull::busy() {
            self.settle_height();
        }
        let whole = self.whole();
        let extra = self.extra(&ctx);
        let window = whole + vec2(0.0, extra);
        let all = Rect::from_min_size(pull::corner(&ctx, window).unwrap_or(pos2(menu::across(&ctx, whole.x), 0.0)), window).shrink(ROOM);
        let sheet = notice::beside(&ctx, all, extra);
        let asks = notice::card_at(&ctx, all);
        let (focused, escape, beside) = ctx.input(|i| {
            let beside = i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !sheet.contains(at) && !(self.page == Page::History && pull::holds(i, sheet, at)) && !(self.page == Page::History && notice::on_badge(&self.updates, sheet, at)) && !asks.is_some_and(|card| card.contains(at)));
            (i.viewport().focused == Some(true), i.key_pressed(Key::Escape), beside)
        });
        // Clicking anywhere else closes it, on the shadow too.
        let left = !focused && self.had_focus && self.since.elapsed() > Duration::from_millis(250);
        if focused && !self.had_focus {
            self.had_focus = true;
            (self.focus)();
        }
        // One step at a time: what's typed, then back, then away.
        let back = escape && (self.page != Page::History || !self.search.is_empty());
        let away = !self.leaving && (beside || left || (escape && !back));
        let back = back && !self.leaving;
        if away {
            if escape && !beside && !left {
                self.give_back();
            }
            self.close();
        } else if !focused && self.had_focus && !self.leaving {
            // Lost right after opening. It may come back, but if it doesn't, nothing else would ask again.
            ctx.request_repaint_after(Duration::from_millis(260).saturating_sub(self.since.elapsed()));
        }
        if back {
            self.step_back(&ctx);
        }
        // Without a fade it has gone by now, and drawing it would fetch everything again.
        if self.closed {
            return;
        }
        // How much of it is there, from 0 to 1. Opened again while it goes, it turns round.
        let open = if self.unseen { 0.0 } else { motion::travel(&ctx, opening(), f32::from(u8::from(!self.leaving)), if self.leaving { LEAVE } else { motion::SMOOTH }) };
        if self.leaving && open <= 0.0 {
            return self.vanish();
        }
        ctx.set_transform_layer(ui.layer_id(), self.place_at(&ctx, sheet, open));
        egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
            ui.multiply_opacity(open);
            look::sheet(ui.painter(), sheet);
            let there = motion::run(&ctx, turned(), motion::SMOOTH).map_or(1.0, |gone| motion::glide(gone / motion::SMOOTH));
            ui.multiply_opacity(there);
            let page = self.page;
            match page {
                Page::History => {
                    self.draw_history(ui, sheet);
                    if notice::badge(ui, sheet, &self.updates) {
                        self.turn_to(&ctx, Page::News);
                    }
                }
                Page::Copy => self.draw_opened(ui, sheet),
                Page::News => {
                    if !notice::page(ui, sheet, &self.updates, NAME, settings::mark) {
                        self.turn_to(&ctx, Page::History);
                    }
                }
                Page::Menu => self.menu(ui, sheet),
            }
            if page == Page::History && self.page == Page::History && self.settings.is_none() && self.broken.is_none() && !self.leaving {
                pull::edges(ui, sheet, self.limits(), |at| notice::on_badge(&self.updates, sheet, at));
            }
            if page == Page::History && self.page == Page::History && self.settings.is_none()
                && let Some(answer) = notice::ask(ui, all, NAME, settings::mark)
            {
                self.updates.answer(answer);
            }
            if self.leaving {
                // Over everything, so nothing under it can be pressed.
                ui.interact(all, Id::unique("leaving"), egui::Sense::click_and_drag());
                ui.ctx().request_repaint();
            }
        });
        if self.settings.is_some() {
            // It's another window from the next frame on.
            ctx.request_repaint();
            return;
        }
        // Another page may have been asked for just now.
        let size = (if self.leaving { whole } else { self.whole() }) + vec2(0.0, self.extra(&ctx));
        let size = (size * ctx.pixels_per_point()).round();
        if size != self.size {
            self.size = size;
            ctx.request_repaint();
        }
        if !self.waiting {
            (self.place)(self.window, (size.x as i32, size.y as i32));
        }
    }

    /// Where the popup is while it comes or goes: a little closer to the bar, or smaller, with its corner at the mouse.
    fn place_at(&self, ctx: &egui::Context, sheet: Rect, open: f32) -> TSTransform {
        let far = motion::near(ctx, 8.0 * (1.0 - open));
        match self.origin {
            _ if open >= 1.0 => TSTransform::IDENTITY,
            Origin::Below => TSTransform::from_translation(vec2(0.0, far)),
            Origin::Above => TSTransform::from_translation(vec2(0.0, -far)),
            Origin::At(x, y) => {
                let from = sheet.clamp(pos2(x as f32, y as f32) / ctx.pixels_per_point());
                let size = 0.9 + 0.1 * open;
                TSTransform::new(from.to_vec2() * (1.0 - size), size)
            }
        }
    }

    fn step_back(&mut self, ctx: &egui::Context) {
        match self.page {
            Page::History => {
                self.search.zeroize();
                self.to_top(ctx);
            }
            Page::Menu => {
                self.give_back();
                self.close();
            }
            Page::Copy => self.back_to_list(ctx),
            Page::News => self.turn_to(ctx, Page::History),
        }
    }

    /// Where a list is that may be longer than what's in view of it, with a bar beside it.
    fn roll(&mut self, ui: &egui::Ui, sheet: Rect, list: Rect, all: f32) -> f32 {
        let more = (all - list.height()).max(0.0);
        if more > 0.0 && ui.rect_contains_pointer(list) {
            let turned = notches(ui.ctx());
            self.scroll -= turned * 2.0 * OPTION;
        }
        self.scroll = self.scroll.clamp(0.0, more);
        let scroll = motion::follow(ui.ctx(), scrolled(), self.scroll, motion::QUICK).min(more);
        if more > 0.0 {
            let track = Rect::from_min_max(pos2(sheet.right() - 5.5, list.top() + 4.0), pos2(sheet.right() - 2.5, list.bottom() - 4.0));
            let long = (track.height() * list.height() / all).max(24.0);
            let bar = Rect::from_min_size(track.min + vec2(0.0, (track.height() - long) * scroll / more), vec2(3.0, long));
            ui.painter().rect_filled(bar, CornerRadius::same(2), white(46));
        }
        scroll
    }
}

impl eframe::App for App {
    /// Also runs while the popup is hidden.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.asked_to_close(ctx);
        // A new version is taking over, and whatever comes in is for that one.
        if platform::is_aside() {
            return;
        }
        self.take_events(ctx);
        self.hear_new();
        self.speak();
        notice::tend(&self.updates, NAME, self.is_free(), true);
        self.lend();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.draw(ui);
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
}

/// Enter was pressed with Shift: then text goes without its bold, colours and links. To be asked before anyone takes the key.
fn enter_as(ctx: &egui::Context) -> As {
    let plain = ctx.input(|i| i.events.iter().any(|event| matches!(event, egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if modifiers.shift)));
    if plain { As::Plain } else { As::Copied }
}

/// Delete was pressed just now. Held down, a key comes thirty times a second, and that would empty the list.
fn deletes(ctx: &egui::Context) -> bool {
    let mut pressed = false;
    ctx.input_mut(|i| {
        i.events.retain(|event| match event {
            egui::Event::Key { key: Key::Delete, pressed: true, repeat, modifiers, .. } if modifiers.is_none() => {
                pressed |= !repeat;
                false
            }
            _ => true,
        });
    });
    pressed
}

fn opening() -> Id {
    Id::unique("opening")
}

fn turned() -> Id {
    Id::unique("turned")
}

fn scrolled() -> Id {
    Id::unique("scroll")
}

/// How far the wheel turned in this frame, up being more.
fn notches(ctx: &egui::Context) -> f32 {
    ctx.input(|i| {
        let turned = i.events.iter().filter_map(|event| match event {
            egui::Event::MouseWheel { unit, delta, .. } => Some(match unit {
                egui::MouseWheelUnit::Point => delta.y / 50.0,
                egui::MouseWheelUnit::Line => delta.y,
                egui::MouseWheelUnit::Page => delta.y * 5.0,
            }),
            _ => None,
        });
        turned.sum()
    })
}
