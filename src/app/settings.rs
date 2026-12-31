//! The settings: an ordinary window with a sidebar, made like the other apps' own.

use super::{parts::{CARD, Kind, VIOLET, cut, glow, press, write_mid}, *};
use clips::{
    board::NEVER,
    icons::Icon,
    prefs::{AFTER, COUNTS, DAYS, Height, LARGEST, ROOMS},
};
use eframe::egui::{Painter, PointerButton, Response, Sense, Stroke, StrokeKind, UiBuilder, epaint::RectShape};
use popup::{careful, look::{AMBER, PANEL}, paint};

pub const SETTINGS: Vec2 = Vec2::new(860.0, 580.0);
const SIDE: f32 = 192.0;
const EDGE: f32 = 24.0;
const LINE: f32 = 46.0;
const BAR: Color32 = Color32::from_rgb(0x1B, 0x1D, 0x1F);
const GREY: Color32 = Color32::from_rgb(0x6B, 0x72, 0x80);
const LEAF: Color32 = Color32::from_rgb(0x34, 0xA8, 0x53);
const ORANGE: Color32 = Color32::from_rgb(0xF0, 0xA3, 0x2E);
const PINK: Color32 = Color32::from_rgb(0xE8, 0x57, 0x8E);
const RED: Color32 = Color32::from_rgb(0xE5, 0x54, 0x4B);
const TEAL: Color32 = Color32::from_rgb(0x2F, 0xA8, 0xB5);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    /// Everything that was copied, as a table.
    Copies,
    General,
    History,
    Privacy,
    About,
}

/// What's asked before anything is lost.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    /// These limits, and how many copies are over them.
    Fewer { days: u64, count: usize, room: u64, gone: usize },
    Clear { pinned_too: bool },
    Reset { gone: usize },
}

impl Ask {
    /// The button that does it.
    fn yes(self) -> &'static str {
        match self {
            Self::Fewer { .. } => "Delete",
            Self::Clear { .. } => "Clear",
            Self::Reset { .. } => "Reset",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub section: Section,
    /// The page of ignored programs, inside Privacy.
    pub ignored: bool,
    pub ask: Option<Ask>,
}

/// What's at the right of a line on a card.
enum End<'a> {
    Value(&'a str),
    Switch(bool),
    More,
}

struct Line<'a> {
    icon: Icon,
    colour: Color32,
    words: &'a str,
    end: End<'a>,
    /// Whether there's one above it on the same card.
    below: bool,
}

fn page_turned() -> Id {
    Id::unique("page turned")
}

/// How much it takes, in as few letters as it can be said.
pub(super) fn size(bytes: u64) -> String {
    let megabytes = bytes as f64 / f64::from(1 << 20);
    match bytes {
        0 => "Copy something".into(),
        1..=1023 => "Under 1 KB".into(),
        _ if megabytes < 0.95 => format!("{} KB", bytes / 1024),
        _ if megabytes < 9.95 => format!("{megabytes:.1} MB"),
        _ if megabytes < 1023.5 => format!("{megabytes:.0} MB"),
        _ => format!("{:.1} GB", megabytes / 1024.0),
    }
}

/// One of the sizes to choose from, given in megabytes.
pub(super) fn room(megabytes: u64) -> String {
    if megabytes < 1024 { format!("{megabytes} MB") } else { format!("{} GB", megabytes / 1024) }
}

pub(super) fn copies(many: usize) -> String {
    match many {
        0 => "No copies yet".into(),
        1 => "1 copy".into(),
        _ => format!("{many} copies"),
    }
}

impl App {
    pub(super) fn open_settings(&mut self, ctx: &egui::Context, section: Section) {
        self.put_away();
        self.closed = false;
        self.settings = Some(Settings { section, ignored: false, ask: None });
        self.along = (self.starts)();
        self.refused = false;
        self.turn_page(ctx);
        self.window.spread();
    }

    fn turn_page(&mut self, ctx: &egui::Context) {
        self.to_top(ctx);
        motion::begin(ctx, page_turned());
    }

    fn asks(&self) -> Option<Ask> {
        self.settings.and_then(|settings| settings.ask)
    }

    fn ask(&mut self, ask: Option<Ask>) {
        if let Some(settings) = &mut self.settings {
            settings.ask = ask;
        }
    }

    /// After any of the switches and choices: saved, and used from now on.
    pub(super) fn changed(&mut self) {
        self.sound(Sound::Switch);
        self.keep_prefs();
        self.engine.follow(&self.prefs);
    }

    pub(super) fn draw_settings(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| self.settings_window(ui));
    }

    fn settings_window(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        // On a small screen, or a large scale, there's less room than that.
        let all = Rect::from_min_size(Pos2::ZERO, SETTINGS.min(ctx.content_rect().size()));
        ui.painter().rect_filled(all, 0.0, PANEL);
        // It can be dragged by whatever isn't there to be pressed.
        if ui.interact(all, Id::unique("window"), Sense::drag()).drag_started_by(PointerButton::Primary) {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        // Whatever went wrong before has been read by the time something else is pressed.
        if ctx.input(|i| i.pointer.any_pressed()) {
            self.note = None;
        }
        if let Some(ask) = self.asks() {
            keep_focus(&ctx, ask);
        }
        self.sidebar(ui, all.with_max_x(SIDE));
        let Some(settings) = self.settings else { return };
        let gone = motion::run(&ctx, page_turned(), motion::SMOOTH).map_or(1.0, |at| motion::glide(at / motion::SMOOTH));
        let room = Rect::from_min_max(pos2(SIDE, 0.0), all.max).shrink2(vec2(EDGE, 18.0));
        // It comes up a little as it appears.
        let still = room;
        let room = room.translate(vec2(0.0, motion::near(&ctx, 8.0 * (1.0 - gone))));
        let page = &mut fade(ui, "page", gone);
        match settings.section {
            Section::Copies => self.copies_page(page, room),
            Section::General => self.general(page, room),
            Section::History => self.history_page(page, room),
            Section::Privacy if settings.ignored => self.ignored(page, room),
            Section::Privacy => self.privacy(page, room),
            Section::About => self.about(page, room),
        }
        if icon_button(ui, pos2(all.right() - 28.0, 28.0), Icon::Cross, "Close").clicked() {
            return self.close();
        }
        self.draw_ask(ui, all);
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.asks().is_some() {
                self.ask(None);
            } else if settings.ignored {
                self.leave_ignored(&ctx);
            } else if settings.section != Section::Copies || !self.leave_copy(&ctx) {
                return self.close();
            }
        }
        if let Some(note) = &self.note {
            let galley = cut(ui.painter(), note, bold(13.0), room.width() - 60.0, AMBER);
            let pill = Rect::from_center_size(pos2(still.center().x, all.bottom() - 34.0), galley.size() + vec2(32.0, 18.0));
            ui.painter().rect(pill, round(12.0), Color32::from_rgb(0x30, 0x34, 0x37), Stroke::new(1.0, white(26)), StrokeKind::Inside);
            ui.painter().galley(pill.center() - galley.size() / 2.0, galley, AMBER);
        }
    }

    fn sidebar(&mut self, ui: &egui::Ui, side: Rect) {
        let ctx = ui.ctx().clone();
        let painter = ui.painter();
        painter.rect_filled(side, 0.0, BAR);
        painter.vline(side.right() - 0.5, side.y_range(), Stroke::new(1.0, white(14)));
        write(painter, pos2(18.0, 28.0), NAME, bold(16.0), 100.0, TEXT);
        let place = |top: f32| Rect::from_min_size(pos2(10.0, top), vec2(SIDE - 21.0, 34.0));
        let now = self.settings.map(|s| s.section);
        let many = self.keep(|keeper| keeper.clips().len()).unwrap_or(0);
        for (section, top, icon, colour, words) in [
            (Section::Copies, 55.0, Icon::Sheets, PINK, "Copies"),
            (Section::General, side.bottom() - 152.0, Icon::Sliders, GREY, "General"),
            (Section::History, side.bottom() - 116.0, Icon::Clock, BLUE, "History"),
            (Section::Privacy, side.bottom() - 80.0, Icon::Lock, LEAF, "Privacy"),
            (Section::About, side.bottom() - 44.0, Icon::Info, GREY, "About"),
        ] {
            let rect = place(top);
            let answer = press(ui, rect, Id::unique(("section", section)), words);
            let on = motion::turn(&ctx, answer.id.with("on"), now == Some(section), motion::QUICK);
            glow(painter, rect, 9, white(26), on.max(0.45 * near(&ctx, &answer)));
            focused(painter, rect, 9.0, &answer);
            badge(painter, rect.left_center() + vec2(20.0, 0.0), icon, colour, 22.0);
            write(painter, rect.left_center() + vec2(41.0, 0.0), words, medium(14.0), 100.0, TEXT);
            if section == Section::Copies && many > 0 {
                write_to(painter, rect.right_center() - vec2(10.0, 0.0), &many.to_string(), medium(12.5), 40.0, QUIET);
            }
            if section == Section::About {
                notice::spot(painter, rect.right_center() - vec2(17.0, 0.0), motion::turn(&ctx, answer.id.with("spot"), self.updates.dot(), motion::QUICK));
            }
            if answer.clicked() {
                self.settings = Some(Settings { section, ignored: false, ask: None });
                self.table.put_away();
                self.textures.clear();
                self.turn_page(&ctx);
            }
        }
    }

    /// A page that's `long` and may not fit where it's shown. Gives back what to draw it on and where its top is.
    fn rolled(&mut self, ui: &egui::Ui, room: Rect, long: f32) -> (egui::Ui, f32) {
        let list = room.expand2(vec2(4.0, 0.0));
        let scroll = self.roll(ui, list.expand2(vec2(8.0, 0.0)), list, long);
        let mut part = fade(ui, "scrolled", 1.0);
        part.set_clip_rect(list.intersect(ui.clip_rect()));
        let top = list.top() - motion::near(ui.ctx(), scroll);
        (part, top)
    }

    // ------------------------------------------------------------ general

    fn general(&mut self, ui: &egui::Ui, room: Rect) {
        title(ui, room, "General");
        // With everything open it's longer than the window.
        let keys = motion::travel(ui.ctx(), Id::unique("keys open"), f32::from(u8::from(self.prefs.keys && !self.keys_refused)), motion::SMOOTH);
        let sounds = motion::travel(ui.ctx(), Id::unique("sounds open"), f32::from(u8::from(self.prefs.sounds)), motion::SMOOTH);
        let more = self.advanced_open(ui.ctx());
        let long = 23.0 + 112.0 + 12.0 + LINE * (1.0 + 2.0 * keys) + 10.0 + LINE * (2.0 + 2.0 * sounds) + 10.0 + LINE * (1.0 + more);
        let (ui, mut y) = self.rolled(ui, room.with_min_y(room.top() + 45.0), long);
        let ui = &ui;
        write(ui.painter(), pos2(room.left() + 2.0, y + 8.0), "Popup height", bold(12.5), 200.0, QUIET);
        y += 23.0;
        let wide = (room.width() - 20.0) / 3.0;
        for (at, height) in Height::ALL.into_iter().enumerate() {
            let rect = Rect::from_min_size(pos2(room.left() + at as f32 * (wide + 10.0), y), vec2(wide, 112.0));
            if height_tile(ui, rect, height, self.prefs.height == height) && self.prefs.height != height {
                self.prefs.height = height;
                self.changed();
            }
        }
        y += 112.0 + 12.0;

        let on = self.prefs.keys && !self.keys_refused;
        let open = keys;
        card(ui.painter(), rows(room, y, 0, 1.0 + 2.0 * open));
        let words = if self.keys_refused { "Windows won’t share Windows + V" } else { "Open with Windows + V" };
        if line(ui, rows(room, y, 0, 1.0), &Line { icon: Icon::Sheets, colour: BLUE, words, end: End::Switch(on), below: false }).clicked() {
            self.set_keys(!on);
        }
        if open > 0.0 {
            let part = &opened(ui, "keys", rows(room, y, 0, 1.0 + 2.0 * open), open);
            if let Some(at) = choice(part, rows(room, y, 1, 1.0), (Icon::Tick, LEAF, "When I pick a copy", true), &["Paste it", "Copy it"], usize::from(!self.prefs.paste)) {
                self.prefs.paste = at == 0;
                self.changed();
            }
            if let Some(at) = choice(part, rows(room, y, 2, 1.0), (Icon::Mouse, VIOLET, "Open at", true), &["Text cursor", "Taskbar", "Mouse"], if self.prefs.at_mouse { 2 } else { usize::from(!self.prefs.at_text) }) {
                (self.prefs.at_text, self.prefs.at_mouse) = (at == 0, at == 2);
                self.place_keys();
                self.changed();
            }
        }
        y += LINE * (1.0 + 2.0 * open) + 10.0;

        card(ui.painter(), rows(room, y, 0, 2.0 + 2.0 * sounds));
        if line(ui, rows(room, y, 0, 1.0), &Line { icon: Icon::Sound, colour: PINK, words: "Sounds", end: End::Switch(self.prefs.sounds), below: false }).clicked() {
            self.prefs.sounds ^= true;
            self.changed();
        }
        if sounds > 0.0 {
            let part = &opened(ui, "sounds", rows(room, y, 0, 1.0 + 2.0 * sounds), sounds);
            self.volume(part, rows(room, y, 1, 1.0));
            if line(part, rows(room, y, 2, 1.0), &Line { icon: Icon::Sheets, colour: TEAL, words: "Sound for new copies", end: End::Switch(self.prefs.sound_new), below: true }).clicked() {
                self.prefs.sound_new ^= true;
                self.changed();
            }
        }
        y += 2.0 * LINE * sounds;
        let words = if self.refused { "Windows refused that" } else { "Start with Windows" };
        if line(ui, rows(room, y, 1, 1.0), &Line { icon: Icon::Windows, colour: BLUE, words, end: End::Switch(self.along), below: true }).clicked() {
            self.flip_along();
        }
        y += 2.0 * LINE + 10.0;
        if let Some(part) = &self.advanced(ui, room, y, 1)
            && line(part, rows(room, y, 1, 1.0), &Line { icon: Icon::Again, colour: RED, words: "Reset settings", end: End::More, below: true }).clicked()
        {
            let gone = self.over(&self.prefs.reset());
            self.ask(Some(Ask::Reset { gone }));
        }
    }

    /// How loud, with a button to hear them all.
    fn volume(&mut self, ui: &egui::Ui, rect: Rect) {
        let ctx = ui.ctx();
        front(ui.painter(), rect, Icon::Bars, LEAF, "Volume", true);
        if icon_button(ui, rect.right_center() - vec2(28.0, 0.0), Icon::Play, "Play the sounds").clicked() && self.prefs.volume > 0 {
            (self.play)(sounds::all(self.prefs.volume));
        }
        let place = Rect::from_min_max(pos2(rect.right() - 236.0, rect.center().y - 14.0), pos2(rect.right() - 56.0, rect.center().y + 14.0));
        let id = Id::unique("volume");
        let answer = ui.interact(place, id, Sense::click_and_drag());
        answer.widget_info(|| egui::WidgetInfo::slider(true, f64::from(self.prefs.volume), "Volume"));
        let track = Rect::from_center_size(place.center(), vec2(place.width() - 16.0, 4.0));
        let mut next = self.prefs.volume;
        if (answer.is_pointer_button_down_on() || answer.dragged()) && let Some(at) = answer.interact_pointer_pos() {
            next = (((at.x - track.left()) / track.width()).clamp(0.0, 1.0) * 100.0).round() as u8;
        }
        let mut done = answer.drag_stopped() || answer.clicked();
        if answer.has_focus() {
            ctx.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
            let step = ctx.input(|i| i16::from(i.key_pressed(Key::ArrowRight)) - i16::from(i.key_pressed(Key::ArrowLeft)));
            next = (i16::from(next) + step * 5).clamp(0, 100) as u8;
            done |= step != 0;
        }
        self.prefs.volume = next;
        if done {
            // Heard as loud as it now is.
            self.sound(Sound::Pick);
            self.keep_prefs();
        }
        let painter = ui.painter();
        let x = track.left() + track.width() * f32::from(self.prefs.volume) / 100.0;
        painter.rect_filled(track, round(2.0), white(38));
        painter.rect_filled(track.with_max_x(x), round(2.0), BLUE);
        let lit = near(ctx, &answer);
        painter.circle_filled(pos2(x, track.center().y), 7.0 + lit, Color32::WHITE);
        if answer.has_focus() {
            painter.circle_stroke(pos2(x, track.center().y), 10.5, Stroke::new(1.5, BLUE));
        }
    }

    pub(super) fn flip_along(&mut self) {
        self.refused = (self.start)(!self.along).is_err();
        self.along ^= !self.refused;
        self.sound(Sound::Switch);
    }

    /// The card with the switch for what's rarely needed, the same one on every page, and room for that many lines under it. There's
    /// something to put them on once it's open.
    fn advanced(&mut self, ui: &egui::Ui, room: Rect, y: f32, lines: usize) -> Option<egui::Ui> {
        let open = self.advanced_open(ui.ctx());
        card(ui.painter(), rows(room, y, 0, 1.0 + lines as f32 * open));
        if line(ui, rows(room, y, 0, 1.0), &Line { icon: Icon::Sliders, colour: GREY, words: "Advanced options", end: End::Switch(self.prefs.advanced), below: false }).clicked() {
            self.prefs.advanced ^= true;
            self.changed();
        }
        (open > 0.0).then(|| opened(ui, "advanced", rows(room, y, 0, 1.0 + lines as f32 * open), open))
    }

    fn advanced_open(&self, ctx: &egui::Context) -> f32 {
        motion::travel(ctx, Id::unique("advanced open"), f32::from(u8::from(self.prefs.advanced)), motion::SMOOTH)
    }

    // ------------------------------------------------------------ history

    /// How many copies would go by these settings.
    fn over(&self, prefs: &Prefs) -> usize {
        let now = (self.clock)();
        self.keep(|keeper| keeper.too_many(prefs.limits(), now)).unwrap_or(0)
    }

    /// Used at once if nothing is lost by it.
    fn limit(&mut self, days: u64, count: usize, room: u64) {
        let gone = self.over(&Prefs { days, count, room, ..self.prefs.clone() });
        if gone > 0 {
            return self.ask(Some(Ask::Fewer { days, count, room, gone }));
        }
        self.set_limits(days, count, room);
        // The next one to go may have to go sooner than was worked out.
        self.engine.ask(Job::Tidy);
    }

    fn set_limits(&mut self, days: u64, count: usize, room: u64) {
        (self.prefs.days, self.prefs.count, self.prefs.room) = (days, count, room);
        self.changed();
    }

    /// What's over the limits goes now, and the next time is worked out again.
    pub(super) fn tidy(&mut self) {
        let now = (self.clock)();
        self.attempt(|keeper| keeper.tidy(now).map(drop));
        self.engine.ask(Job::Tidy);
    }

    fn history_page(&mut self, ui: &egui::Ui, room: Rect) {
        title(ui, room, "History");
        let long = 92.0 + 12.0 + 5.0 * LINE + 10.0 + LINE * (1.0 + 4.0 * self.advanced_open(ui.ctx()));
        let (ui, top) = self.rolled(ui, room.with_min_y(room.top() + 45.0), long);
        let ui = &ui;
        let hero = Rect::from_min_size(pos2(room.left(), top), vec2(room.width(), 92.0));
        let (kinds, bytes) = self.keep(|keeper| keeper.sums()).unwrap_or_default();
        let many = kinds.iter().sum::<usize>();
        hero_card(ui.painter(), hero, BLUE, Icon::Clock, &copies(many), &size(bytes));
        let words = "Clear history";
        let wide = button_width(ui, words);
        let button_at = Rect::from_center_size(pos2(hero.right() - 18.0 - wide / 2.0, hero.center().y), vec2(wide, 34.0));
        if many > 0 {
            if button(ui, button_at, words, Kind::Quiet) {
                self.ask(Some(Ask::Clear { pinned_too: false }));
            }
            for (at, (words, many)) in ["Text", "Links", "Images", "Files"].iter().zip(kinds).enumerate() {
                let middle = pos2(button_at.left() - 34.0 - (3 - at) as f32 * 52.0, hero.center().y);
                write_mid(ui.painter(), middle - vec2(0.0, 9.0), &many.to_string(), bold(15.0), 50.0, TEXT);
                write_mid(ui.painter(), middle + vec2(0.0, 10.0), words, medium(12.0), 50.0, white(176));
            }
        }
        let y = hero.bottom() + 12.0;
        card(ui.painter(), rows(room, y, 0, 5.0));
        let on = DAYS.iter().position(|days| *days == self.prefs.days).unwrap_or(2);
        if let Some(at) = choice(ui, rows(room, y, 0, 1.0), (Icon::Clock, ORANGE, "Keep copies for", false), &["1 day", "7 days", "30 days", "90 days", "Always"], on) {
            self.limit(DAYS[at], self.prefs.count, self.prefs.room);
        }
        let on = COUNTS.iter().position(|count| *count == self.prefs.count).unwrap_or(1);
        if let Some(at) = choice(ui, rows(room, y, 1, 1.0), (Icon::Bars, VIOLET, "Keep up to", true), &["100", "500", "1000", "2000"], on) {
            self.limit(self.prefs.days, COUNTS[at], self.prefs.room);
        }
        let on = ROOMS.iter().position(|room| *room == self.prefs.room).unwrap_or(1);
        if let Some(at) = choice(ui, rows(room, y, 2, 1.0), (Icon::Image, LEAF, "Room for images", true), &["256 MB", "1 GB", "5 GB", "20 GB"], on) {
            self.limit(self.prefs.days, self.prefs.count, ROOMS[at]);
        }
        let rect = rows(room, y, 3, 1.0);
        front(ui.painter(), rect, Icon::Sheets, BLUE, "Save", true);
        let all = [("Text", Icon::Letters, self.prefs.text), ("Links", Icon::Link, self.prefs.links), ("Images", Icon::Image, self.prefs.pictures), ("Files", Icon::File, self.prefs.files)];
        if let Some(at) = chips(ui, rect.right_center() - vec2(13.0, 0.0), &all) {
            let which = [&mut self.prefs.text, &mut self.prefs.links, &mut self.prefs.pictures, &mut self.prefs.files];
            *which.into_iter().nth(at).expect("there are four") ^= true;
            self.changed();
        }
        if line(ui, rows(room, y, 4, 1.0), &Line { icon: Icon::Pin, colour: PINK, words: "Pinned on top", end: End::Switch(self.prefs.pinned_top), below: true }).clicked() {
            self.prefs.pinned_top ^= true;
            self.changed();
        }
        let y = y + 5.0 * LINE + 10.0;
        let Some(part) = &self.advanced(ui, room, y, 4) else { return };
        let on = LARGEST.iter().position(|most| *most == self.prefs.largest).unwrap_or(3);
        if let Some(at) = choice(part, rows(room, y, 1, 1.0), (Icon::Image, TEAL, "Largest image", true), &["5 MB", "10 MB", "20 MB", "40 MB"], on) {
            self.prefs.largest = LARGEST[at];
            self.changed();
        }
        if line(part, rows(room, y, 2, 1.0), &Line { icon: Icon::Up, colour: BLUE, words: "Move repeated copies to the top", end: End::Switch(self.prefs.to_top), below: true }).clicked() {
            self.prefs.to_top ^= true;
            self.changed();
        }
        if line(part, rows(room, y, 3, 1.0), &Line { icon: Icon::Space, colour: TEAL, words: "Remove extra spaces around text", end: End::Switch(self.prefs.trim), below: true }).clicked() {
            self.prefs.trim ^= true;
            self.changed();
        }
        if line(part, rows(room, y, 4, 1.0), &Line { icon: Icon::Letters, colour: ORANGE, words: "Keep bold, colours and links", end: End::Switch(self.prefs.style), below: true }).clicked() {
            self.prefs.style ^= true;
            self.changed();
        }
    }

    // ------------------------------------------------------------ privacy

    fn privacy(&mut self, ui: &egui::Ui, room: Rect) {
        let ctx = ui.ctx().clone();
        title(ui, room, "Privacy");
        let long = 92.0 + 12.0 + 4.0 * LINE + 10.0 + LINE * (1.0 + self.advanced_open(&ctx));
        let (ui, top) = self.rolled(ui, room.with_min_y(room.top() + 45.0), long);
        let ui = &ui;
        let hero = Rect::from_min_size(pos2(room.left(), top), vec2(room.width(), 92.0));
        hero_card(ui.painter(), hero, LEAF, Icon::Lock, "Encrypted", "Only on this PC");
        let y = hero.bottom() + 12.0;
        card(ui.painter(), rows(room, y, 0, 4.0));
        let rect = rows(room, y, 0, 1.0);
        if self.prefs.paused {
            front(ui.painter(), rect, Icon::Pause, ORANGE, "Paused", false);
            let wide = button_width(ui, "Resume");
            let place = Rect::from_min_size(pos2(rect.right() - 13.0 - wide, rect.center().y - 15.0), vec2(wide, 30.0));
            if let Some(until) = self.prefs.until {
                let left = until.saturating_sub((self.clock)());
                write_to(ui.painter(), pos2(place.left() - 12.0, rect.center().y), &format!("{} min left", left.div_ceil(60).max(1)), medium(13.5), 120.0, QUIET);
                ctx.request_repaint_after(Duration::from_secs(left % 60 + 1));
            }
            if button(ui, place, "Resume", Kind::Main) {
                self.sound(Sound::Switch);
                self.pause(false);
            }
        } else if let Some(at) = choice_none(ui, rect, (Icon::Pause, ORANGE, "Pause", false), &["10 min", "1 hour", "Until I resume"]) {
            self.sound(Sound::Switch);
            self.pause_for([Some(600), Some(3600), None][at]);
        }
        let many = (self.prefs.ignore.len() + NEVER.len()).to_string();
        if line(ui, rows(room, y, 1, 1.0), &Line { icon: Icon::Offline, colour: VIOLET, words: "Ignored apps", end: End::More, below: true }).clicked() {
            self.find_programs();
            if let Some(settings) = &mut self.settings {
                settings.ignored = true;
            }
            self.turn_page(&ctx);
        }
        write_to(ui.painter(), rows(room, y, 1, 1.0).right_center() - vec2(34.0, 0.0), &many, medium(13.5), 40.0, QUIET);
        // Shutting down is quitting too, so the last one does more than the one before it.
        let on = if self.prefs.clear_after { 2 } else { usize::from(self.prefs.clear_restart) };
        if let Some(at) = choice(ui, rows(room, y, 2, 1.0), (Icon::Bin, RED, "Clear by itself", true), &["Never", "After a restart", "When I quit"], on) {
            (self.prefs.clear_restart, self.prefs.clear_after) = (at == 1, at == 2);
            self.changed();
        }
        if line(ui, rows(room, y, 3, 1.0), &Line { icon: Icon::Eye, colour: PINK, words: "Hide from screenshots", end: End::Switch(self.prefs.hidden), below: true }).clicked() {
            if (self.hide)(self.window, !self.prefs.hidden) {
                self.prefs.hidden ^= true;
                self.changed();
            } else {
                self.note = Some("Windows wouldn’t do that".into());
            }
        }
        let y = y + 4.0 * LINE + 10.0;
        let Some(part) = &self.advanced(ui, room, y, 1) else { return };
        let on = AFTER.iter().position(|after| *after == self.prefs.after).unwrap_or(0);
        if let Some(at) = choice(part, rows(room, y, 1, 1.0), (Icon::Shield, LEAF, "Skip after Stash or Swap", true), &["2 s", "5 s", "10 s", "30 s"], on) {
            self.prefs.after = AFTER[at];
            self.changed();
        }
    }

    /// Those that are ignored already, then everything that's open, then everyone something was copied from.
    pub(super) fn find_programs(&mut self) {
        let mut all = self.prefs.ignore.clone();
        let from: Vec<Source> = self.keep(|keeper| keeper.clips().iter().map(|clip| clip.source.clone()).collect()).unwrap_or_default();
        for source in (self.running)().into_iter().chain(from) {
            let exe = source.exe();
            let own = exe.is_empty() || source.name == NAME || NEVER.iter().any(|(file, _)| *file == exe);
            if !own && !all.iter().any(|there| there.exe() == exe) {
                all.push(source);
            }
        }
        self.programs = all;
    }

    fn leave_ignored(&mut self, ctx: &egui::Context) {
        if let Some(settings) = &mut self.settings {
            settings.ignored = false;
        }
        self.turn_page(ctx);
    }

    fn ignored(&mut self, ui: &egui::Ui, room: Rect) {
        let ctx = ui.ctx().clone();
        if icon_button(ui, room.min + vec2(9.0, 13.0), Icon::Left, "Back").clicked() {
            return self.leave_ignored(&ctx);
        }
        title(ui, room.with_min_x(room.left() + 30.0), "Ignored apps");
        let many = NEVER.len() + self.programs.len();
        let list = Rect::from_min_max(room.min + vec2(0.0, 45.0), room.max);
        let list = list.with_max_y(list.bottom().min(list.top() + many as f32 * LINE));
        card(ui.painter(), list);
        let scroll = self.roll(ui, list.expand2(vec2(10.0, 0.0)), list, many as f32 * LINE);
        let mut part = fade(ui, "list", 1.0);
        part.set_clip_rect(list.intersect(ui.clip_rect()));
        let mut flipped = None;
        for at in 0..many {
            let rect = rows(room, list.top() - motion::near(&ctx, scroll), at, 1.0);
            if !rect.shrink(0.5).intersects(list) {
                continue;
            }
            let (name, path, exe, end) = if let Some((file, name)) = NEVER.get(at) {
                ((*name).to_owned(), String::new(), (*file).to_owned(), End::Value("Always"))
            } else {
                let source = &self.programs[at - NEVER.len()];
                (source.name.clone(), source.path.clone(), source.exe(), End::Switch(self.prefs.ignores(source)))
            };
            let never = matches!(end, End::Value(_));
            // Only what can be seen of it can be pressed.
            let answer = part.interact(rect.intersect(list), Id::unique(("ignored", &exe)), if never { Sense::hover() } else { Sense::click() });
            answer.widget_info(|| egui::WidgetInfo::labeled(egui::Role::CheckBox, !never, &name));
            let painter = part.painter();
            if at > 0 {
                painter.hline(rect.left() + 14.0..=rect.right(), rect.top(), Stroke::new(1.0, white(14)));
            }
            if !never {
                glow(painter, rect.shrink(4.0), 9, white(12), near(&ctx, &answer));
                focused(painter, rect.shrink(4.0), 9.0, &answer);
            }
            let tile = Rect::from_center_size(rect.left_center() + vec2(25.0, 0.0), Vec2::splat(26.0));
            match self.face(&ctx, &path) {
                Some(face) => {
                    painter.add(RectShape::filled(tile, round(5.0), Color32::WHITE).with_texture(face.id(), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))));
                }
                None => {
                    painter.rect_filled(tile, round(7.0), [VIOLET, BLUE, ORANGE, LEAF, PINK, TEAL][name.bytes().map(usize::from).sum::<usize>() % 6]);
                    let letter = name.chars().next().unwrap_or('?').to_uppercase().to_string();
                    write_mid(painter, tile.center(), &letter, bold(13.5), 26.0, Color32::WHITE);
                }
            }
            write(painter, rect.left_center() + vec2(50.0, 0.0), &name, medium(14.0), rect.width() - 160.0, TEXT);
            ending(&part, rect, &end, answer.id, 0.0);
            if answer.clicked() {
                flipped = Some(at - NEVER.len());
            }
        }
        if let Some(at) = flipped {
            let source = self.programs[at].clone();
            let on = !self.prefs.ignores(&source);
            self.prefs.ignore(&source, on);
            self.changed();
        }
    }

    /// A program's own icon, read once.
    fn face(&mut self, ctx: &egui::Context, path: &str) -> Option<TextureHandle> {
        if path.is_empty() {
            return None;
        }
        let read = self.icon;
        let made = self.faces.entry(path.to_owned()).or_insert_with(|| {
            let icon = read(path)?;
            let icon = image::imageops::thumbnail(&icon, 52, 52);
            Some(ctx.load_texture(path, egui::ColorImage::from_rgba_unmultiplied([52, 52], icon.as_raw()), egui::TextureOptions::LINEAR))
        });
        made.clone()
    }

    // ------------------------------------------------------------ about

    fn about(&mut self, ui: &egui::Ui, room: Rect) {
        let (ui, top) = self.rolled(ui, room, 372.0 + notice::SWITCH + LINE);
        let ui = &ui;
        let painter = ui.painter();
        let middle = pos2(room.center().x, top + 118.0);
        mark(painter, middle, 88.0);
        write_mid(painter, middle + vec2(0.0, 72.0), NAME, bold(22.0), 200.0, TEXT);
        write_mid(painter, middle + vec2(0.0, 96.0), &format!("Version {VERSION}"), medium(13.0), 200.0, QUIET);
        let many = self.keep(|keeper| keeper.clips().len()).unwrap_or(0);
        let tiles = [
            (Icon::Sheets, BLUE, many.to_string(), if many == 1 { "Copy" } else { "Copies" }),
            (Icon::Lock, LEAF, "Encrypted".into(), "Only you can open it"),
            (Icon::Shield, GREY, "Private".into(), "Stays on this PC"),
        ];
        let (top, wide) = (middle.y + 130.0, 148.0);
        let left = room.center().x - (3.0 * wide + 20.0) / 2.0;
        let line_at = |under: f32, high: f32| Rect::from_min_size(pos2(left, top + under), vec2(3.0 * wide + 20.0, high));
        if notice::has_card(&self.updates) {
            notice::card(ui, line_at(0.0, 104.0), &self.updates, NAME);
        } else {
            for (at, (icon, colour, first, then)) in tiles.into_iter().enumerate() {
                let rect = Rect::from_min_size(pos2(left + at as f32 * (wide + 10.0), top), vec2(wide, 104.0));
                card(painter, rect);
                badge(painter, rect.min + vec2(27.0, 27.0), icon, colour, 26.0);
                write(painter, rect.min + vec2(14.0, 62.0), &first, bold(17.0), wide - 28.0, TEXT);
                write(painter, rect.min + vec2(14.0, 83.0), then, medium(12.5), wide - 20.0, QUIET);
            }
        }
        if notice::switch(ui, line_at(114.0, notice::SWITCH), &self.updates) {
            self.sound(Sound::Switch);
        }
        let rect = line_at(124.0 + notice::SWITCH, LINE);
        card(painter, rect);
        if line(ui, rect, &Line { icon: Icon::Folder, colour: ORANGE, words: "Files", end: End::More, below: false }).clicked() {
            careful::show_folder(&self.engine.folder);
        }
    }

    // ------------------------------------------------------------ asking first

    fn draw_ask(&mut self, ui: &egui::Ui, all: Rect) {
        let ctx = ui.ctx().clone();
        let there = motion::turn(&ctx, Id::unique("asked"), self.asks().is_some(), motion::QUICK);
        let live = self.asks();
        self.asked = if there > 0.0 { live.or(self.asked) } else { live };
        let Some(ask) = self.asked else { return };
        // Nothing behind it can be pressed meanwhile.
        if live.is_some() {
            ui.interact(all, Id::unique("behind"), Sense::click_and_drag());
        }
        ui.painter().rect_filled(all, 0.0, Color32::from_black_alpha((150.0 * there) as u8));
        let go = |gone: usize| if gone == 0 { "Your copies stay.".to_owned() } else { format!("{} will be deleted.", copies(gone)) };
        let (question, words) = match ask {
            Ask::Fewer { gone, .. } => ("Keep fewer copies?", go(gone)),
            Ask::Clear { pinned_too: true } => ("Clear history?", "Everything goes, for good.".into()),
            Ask::Clear { .. } => ("Clear history?", "Pinned copies stay.".into()),
            Ask::Reset { gone } => ("Reset settings?", go(gone)),
        };
        let yes = ask.yes();
        let switch = matches!(ask, Ask::Clear { .. });
        let sheet = Rect::from_center_size(all.center(), vec2(320.0, if switch { 190.0 } else { 144.0 })).translate(vec2(0.0, motion::near(&ctx, 8.0 * (1.0 - there))));
        let part = &fade(ui, "asked", there);
        let painter = part.painter();
        painter.add(look::SHADOW.as_shape(sheet, round(16.0)));
        painter.rect(sheet, round(16.0), CARD, Stroke::new(1.0, white(26)), StrokeKind::Inside);
        write_mid(painter, pos2(sheet.center().x, sheet.top() + 32.0), question, bold(16.0), 290.0, TEXT);
        write_mid(painter, pos2(sheet.center().x, sheet.top() + 57.0), &words, medium(13.5), 290.0, QUIET);
        if let Ask::Clear { pinned_too } = ask {
            let rect = Rect::from_min_size(sheet.min + vec2(4.0, 78.0), vec2(sheet.width() - 8.0, LINE));
            if line(part, rect, &Line { icon: Icon::Bin, colour: RED, words: "Pinned ones too", end: End::Switch(pinned_too), below: false }).clicked() && live.is_some() {
                self.ask(Some(Ask::Clear { pinned_too: !pinned_too }));
            }
        }
        let wide = (sheet.width() - 40.0) / 2.0;
        let place = |at: f32| Rect::from_min_size(pos2(sheet.left() + 16.0 + at * (wide + 8.0), sheet.bottom() - 50.0), vec2(wide, 34.0));
        if button(part, place(0.0), "Cancel", Kind::Quiet) {
            self.ask(None);
        }
        // On its way out it's only something to look at.
        if !button(part, place(1.0), yes, Kind::Danger) || live.is_none() {
            return;
        }
        self.ask(None);
        match ask {
            Ask::Fewer { days, count, room, .. } => {
                self.set_limits(days, count, room);
                self.tidy();
            }
            Ask::Clear { pinned_too } => {
                let now = (self.clock)();
                self.attempt(|keeper| keeper.clear(pinned_too, now));
                self.sound(Sound::Delete);
            }
            Ask::Reset { .. } => {
                self.prefs = self.prefs.reset();
                self.updates.turn(false);
                self.place_keys();
                self.set_keys(self.prefs.keys);
                self.changed();
                self.tidy();
            }
        }
    }
}

// ------------------------------------------------------------ what the pages are made of

fn round(radius: f32) -> CornerRadius {
    CornerRadius::same(radius as u8)
}

/// That many lines of a card that starts at `top`, from this one on.
fn rows(room: Rect, top: f32, at: usize, many: f32) -> Rect {
    Rect::from_min_size(pos2(room.left(), top + at as f32 * LINE), vec2(room.width(), many * LINE))
}

/// The same place, showing through.
pub(super) fn fade(ui: &egui::Ui, name: &str, there: f32) -> egui::Ui {
    let area = ui.clip_rect();
    let mut part = egui::Ui::new(ui.ctx().clone(), ui.scope_id().with(("part", name)), UiBuilder::new().layer_id(ui.layer_id()).max_rect(area));
    part.set_clip_rect(area);
    part.set_opacity(ui.opacity() * there);
    part
}

/// The part of a card that opens and closes, only as far as the card goes.
fn opened(ui: &egui::Ui, name: &str, card: Rect, there: f32) -> egui::Ui {
    let mut part = fade(ui, name, there);
    part.set_clip_rect(card.intersect(ui.clip_rect()));
    part
}

/// One of the drawings, `size` high.
pub(super) fn draw(painter: &Painter, at: Pos2, icon: Icon, size: f32, width: f32, ink: Color32) {
    let corner = at - Vec2::splat(size / 2.0);
    let width = width * size / 16.0;
    for line in icon.lines() {
        let points: Vec<Pos2> = line.points.iter().map(|(x, y)| corner + vec2(*x, *y) * (size / 16.0)).collect();
        if line.filled {
            painter.add(egui::Shape::convex_polygon(points, ink, Stroke::NONE));
            continue;
        }
        // A sharp turn is where one stroke ends and the next begins.
        let many = points.len();
        let sharp = |i: usize| {
            let (a, b, c) = (points[(i + many - 1) % many], points[i], points[(i + 1) % many]);
            (b - a).normalized().dot((c - b).normalized()) < 0.75
        };
        let turns: Vec<usize> = if line.closed { (0..many).filter(|i| sharp(*i)).collect() } else { (1..many.saturating_sub(1)).filter(|i| sharp(*i)).collect() };
        if turns.is_empty() {
            paint::line(painter, &points, line.closed, width, ink);
        } else if line.closed {
            for (n, from) in turns.iter().enumerate() {
                let to = turns.get(n + 1).copied().unwrap_or(turns[0] + many);
                let part: Vec<Pos2> = (*from..=to).map(|i| points[i % many]).collect();
                paint::line(painter, &part, false, width, ink);
            }
        } else {
            let mut from = 0;
            for to in turns.into_iter().chain([many - 1]) {
                paint::line(painter, &points[from..=to], false, width, ink);
                from = to;
            }
        }
    }
}

/// A drawing on a coloured tile.
fn badge(painter: &Painter, middle: Pos2, icon: Icon, colour: Color32, size: f32) {
    painter.rect_filled(Rect::from_center_size(middle, Vec2::splat(size)), round(size * 0.27), colour);
    draw(painter, middle, icon, size * 0.62, 1.7, Color32::WHITE);
}

/// On one line, starting at `at` and centred on its height.
pub(super) fn write(painter: &Painter, at: Pos2, words: &str, font: egui::FontId, wide: f32, ink: Color32) {
    parts::write(painter, at, cut(painter, words, font, wide, ink));
}

/// The same, ending there.
pub(super) fn write_to(painter: &Painter, end: Pos2, words: &str, font: egui::FontId, wide: f32, ink: Color32) {
    let galley = cut(painter, words, font, wide, ink);
    parts::write(painter, end - vec2(galley.size().x, 0.0), galley);
}

/// Whether it's pointed at or has the keyboard, from 0 to 1.
pub(super) fn near(ctx: &egui::Context, answer: &Response) -> f32 {
    motion::turn(ctx, answer.id.with("near"), answer.hovered() || answer.has_focus(), motion::QUICK)
}

/// For whoever uses the keyboard.
pub(super) fn focused(painter: &Painter, rect: Rect, radius: f32, answer: &Response) {
    if answer.has_focus() {
        painter.rect_stroke(rect, round(radius), Stroke::new(1.5, BLUE), StrokeKind::Inside);
    }
}

pub(super) fn title(ui: &egui::Ui, room: Rect, words: &str) {
    write(ui.painter(), room.min + vec2(0.0, 13.0), words, bold(20.0), room.width() - 40.0, TEXT);
}

fn card(painter: &Painter, rect: Rect) {
    painter.rect_filled(rect, round(13.0), CARD);
}

fn icon_button(ui: &egui::Ui, middle: Pos2, icon: Icon, says: &str) -> Response {
    let rect = Rect::from_center_size(middle, Vec2::splat(30.0));
    let answer = press(ui, rect, Id::unique(("icon button", says)), says);
    let lit = near(ui.ctx(), &answer);
    glow(ui.painter(), rect, 8, white(20), lit);
    focused(ui.painter(), rect, 8.0, &answer);
    draw(ui.painter(), middle, icon, 16.0, 1.5, QUIET.lerp_to_gamma(TEXT, lit));
    answer
}

/// While something is asked, the Tab key stays with the question, as nothing behind it can be pressed.
fn keep_focus(ctx: &egui::Context, ask: Ask) {
    let (switch, buttons) = (line_id(Icon::Bin, RED), ["Cancel", ask.yes()].map(button_id));
    let first = if matches!(ask, Ask::Clear { .. }) { switch } else { buttons[0] };
    ctx.memory_mut(|m| {
        if m.focused().is_some_and(|on| on != first && !buttons.contains(&on)) {
            m.request_focus(first);
        }
    });
}

fn button_id(words: &str) -> Id {
    Id::unique(("settings button", words))
}

fn line_id(icon: Icon, colour: Color32) -> Id {
    Id::unique(("line", icon, colour.to_array()))
}

/// A button with round ends.
fn button(ui: &egui::Ui, rect: Rect, words: &str, kind: Kind) -> bool {
    let answer = press(ui, rect, button_id(words), words);
    let lit = near(ui.ctx(), &answer);
    let down = motion::turn(ui.ctx(), answer.id.with("down"), answer.is_pointer_button_down_on(), 0.08);
    let (fill, ink) = match kind {
        Kind::Main => (TEXT.lerp_to_gamma(Color32::from_rgb(0xD8, 0xDB, 0xDE), lit), PANEL),
        Kind::Quiet => (white((30.0 + 14.0 * lit) as u8), TEXT),
        Kind::Danger => (RED.lerp_to_gamma(Color32::from_rgb(0xF0, 0x6A, 0x61), lit), Color32::WHITE),
    };
    let rect = rect.shrink(down);
    ui.painter().rect_filled(rect, round(rect.height() / 2.0), fill);
    focused(ui.painter(), rect.expand(2.0), rect.height() / 2.0 + 2.0, &answer);
    write_mid(ui.painter(), rect.center(), words, bold(13.5), rect.width() - 16.0, ink);
    answer.clicked()
}

fn button_width(ui: &egui::Ui, words: &str) -> f32 {
    cut(ui.painter(), words, bold(13.5), f32::INFINITY, TEXT).size().x.ceil() + 34.0
}

/// The start of a line: its drawing and its words.
fn front(painter: &Painter, rect: Rect, icon: Icon, colour: Color32, words: &str, below: bool) {
    if below {
        painter.hline(rect.left() + 14.0..=rect.right(), rect.top(), Stroke::new(1.0, white(14)));
    }
    badge(painter, rect.left_center() + vec2(25.0, 0.0), icon, colour, 26.0);
    write(painter, rect.left_center() + vec2(50.0, 0.0), words, medium(14.0), rect.width() * 0.6, TEXT);
}

/// And its end.
fn ending(ui: &egui::Ui, rect: Rect, what: &End, id: Id, lit: f32) {
    let (painter, end) = (ui.painter(), rect.right_center() - vec2(13.0, 0.0));
    match what {
        End::Value(value) => write_to(painter, end, value, medium(13.5), rect.width() * 0.5, QUIET),
        End::Switch(on) => {
            let at = motion::turn(ui.ctx(), id.with("on"), *on, motion::QUICK);
            let track = Rect::from_center_size(end - vec2(17.0, 0.0), vec2(34.0, 20.0));
            painter.rect_filled(track, round(10.0), white(38).lerp_to_gamma(BLUE, at));
            painter.circle_filled(pos2(egui::lerp(track.min.x + 10.0..=track.max.x - 10.0, at), end.y), 8.0, Color32::WHITE);
        }
        End::More => draw(painter, end - vec2(5.0, 0.0), Icon::Right, 14.0, 1.6, QUIET.lerp_to_gamma(TEXT, lit)),
    }
}

/// One line of a card that can be pressed.
fn line(ui: &egui::Ui, rect: Rect, line: &Line) -> Response {
    let answer = press(ui, rect, line_id(line.icon, line.colour), line.words);
    let lit = near(ui.ctx(), &answer);
    glow(ui.painter(), rect.shrink(4.0), 9, white(12), lit);
    focused(ui.painter(), rect.shrink(4.0), 9.0, &answer);
    front(ui.painter(), rect, line.icon, line.colour, line.words, line.below);
    ending(ui, rect, &line.end, answer.id, lit);
    answer
}

/// A line with a few words next to each other at its end, one of which counts. Gives back another one that was pressed.
fn choice(ui: &egui::Ui, rect: Rect, start: (Icon, Color32, &str, bool), options: &[&str], on: usize) -> Option<usize> {
    segments(ui, rect, start, options, Some(on)).filter(|at| *at != on)
}

/// The same for things to do rather than to be.
fn choice_none(ui: &egui::Ui, rect: Rect, start: (Icon, Color32, &str, bool), options: &[&str]) -> Option<usize> {
    segments(ui, rect, start, options, None)
}

fn segments(ui: &egui::Ui, rect: Rect, (icon, colour, name, below): (Icon, Color32, &str, bool), options: &[&str], on: Option<usize>) -> Option<usize> {
    let painter = ui.painter();
    front(painter, rect, icon, colour, name, below);
    let end = rect.right_center() - vec2(13.0, 0.0);
    let sizes: Vec<f32> = options.iter().map(|w| cut(painter, w, bold(12.5), 200.0, TEXT).size().x.ceil() + 22.0).collect();
    let all = Rect::from_min_max(pos2(end.x - sizes.iter().sum::<f32>() - 6.0, end.y - 15.0), pos2(end.x, end.y + 15.0));
    painter.rect_filled(all, round(9.0), Color32::from_black_alpha(90));
    let (mut left, mut pressed) = (all.left() + 3.0, None);
    for (at, (word, wide)) in options.iter().zip(sizes).enumerate() {
        let rect = Rect::from_min_size(pos2(left, all.top() + 3.0), vec2(wide, 24.0));
        left += wide;
        let answer = ui.interact(rect, Id::unique((name, at)), Sense::click());
        answer.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on == Some(at), format!("{name}: {word}")));
        let there = motion::turn(ui.ctx(), answer.id.with("on"), on == Some(at), motion::QUICK);
        let lit = near(ui.ctx(), &answer);
        glow(painter, rect, 7, white(16), lit * (1.0 - there));
        if there > 0.0 {
            painter.rect_filled(Rect::from_center_size(rect.center(), rect.size() * (0.8 + 0.2 * there)), round(7.0), Color32::from_rgb(0x4A, 0x50, 0x54).gamma_multiply(there));
        }
        focused(painter, rect, 7.0, &answer);
        write_mid(painter, rect.center(), word, bold(12.5), wide, QUIET.lerp_to_gamma(TEXT, there.max(lit)));
        if answer.clicked() {
            pressed = Some(at);
        }
    }
    pressed
}

/// Several that can each be on or off, ending there. Gives back the one that was pressed.
fn chips(ui: &egui::Ui, end: Pos2, all: &[(&str, Icon, bool)]) -> Option<usize> {
    let painter = ui.painter();
    let sizes: Vec<f32> = all.iter().map(|(words, ..)| cut(painter, words, bold(12.5), 200.0, TEXT).size().x.ceil() + 41.0).collect();
    let mut left = end.x - sizes.iter().sum::<f32>() - 6.0 * (all.len() - 1) as f32;
    let mut pressed = None;
    for (at, ((words, icon, on), wide)) in all.iter().zip(sizes).enumerate() {
        let rect = Rect::from_min_size(pos2(left, end.y - 15.0), vec2(wide, 30.0));
        left += wide + 6.0;
        let answer = ui.interact(rect, Id::unique(("chip", at)), Sense::click());
        answer.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, format!("Save {words}")));
        let there = motion::turn(ui.ctx(), answer.id.with("on"), *on, motion::QUICK);
        let lit = near(ui.ctx(), &answer);
        painter.rect_filled(rect, round(9.0), Color32::from_black_alpha(90));
        glow(painter, rect, 9, white(16), lit * (1.0 - there));
        if there > 0.0 {
            painter.rect_filled(Rect::from_center_size(rect.center(), rect.size() * (0.8 + 0.2 * there)), round(9.0), BLUE.gamma_multiply(there * (1.0 - 0.12 * lit)));
        }
        focused(painter, rect, 9.0, &answer);
        let ink = QUIET.gamma_multiply(0.8).lerp_to_gamma(TEXT, there.max(lit * 0.6));
        draw(painter, rect.left_center() + vec2(18.0, 0.0), *icon, 14.0, 1.7, ink);
        write(painter, rect.left_center() + vec2(30.0, 0.0), words, bold(12.5), wide, ink);
        if answer.clicked() {
            pressed = Some(at);
        }
    }
    pressed
}

/// The popup as high as it would be, over a bar. Whether it was pressed.
fn height_tile(ui: &egui::Ui, rect: Rect, height: Height, on: bool) -> bool {
    let (words, high) = match height {
        Height::Short => ("Short", 28.0),
        Height::Normal => ("Normal", 41.0),
        Height::Tall => ("Tall", 54.0),
    };
    let ctx = ui.ctx();
    let answer = press(ui, rect, Id::unique(("height", words)), words);
    let on = motion::turn(ctx, answer.id.with("on"), on, motion::QUICK);
    let painter = ui.painter();
    painter.rect_filled(rect, round(14.0), CARD.lerp_to_gamma(Color32::from_rgb(0x1E, 0x2A, 0x3E), on));
    glow(painter, rect, 14, white(10), near(ctx, &answer) * (1.0 - on));
    painter.rect_stroke(rect, round(14.0), Stroke::new(1.5, BLUE.gamma_multiply(on)), StrokeKind::Inside);
    focused(painter, rect, 14.0, &answer);
    write_mid(painter, pos2(rect.center().x, rect.bottom() - 21.0), words, bold(13.0), rect.width(), TEXT);
    let ink = white(60).lerp_to_gamma(Color32::from_rgb(0x9C, 0xC2, 0xFF), on);
    let bar = Rect::from_center_size(pos2(rect.center().x, rect.top() + 72.0), vec2(96.0, 5.0));
    painter.rect_filled(bar, round(2.0), white(36));
    let sheet = Rect::from_min_max(pos2(rect.center().x - 19.0, bar.top() - 4.0 - high), pos2(rect.center().x + 19.0, bar.top() - 4.0));
    painter.rect(sheet, round(5.0), Color32::from_black_alpha(80), Stroke::new(1.0, ink.gamma_multiply(0.7)), StrokeKind::Inside);
    let mut y = sheet.top() + 6.0;
    let mut at = 0;
    while y + 3.0 <= sheet.bottom() - 4.0 {
        painter.rect_filled(Rect::from_min_size(pos2(sheet.left() + 6.0, y), vec2([26.0, 18.0, 23.0, 14.0][at % 4], 3.0)), round(1.0), ink);
        (y, at) = (y + 6.5, at + 1);
    }
    answer.clicked()
}

/// The big card at the top of a page.
fn hero_card(painter: &Painter, hero: Rect, colour: Color32, icon: Icon, first: &str, then: &str) {
    coloured(painter, hero, 14.0, colour);
    let tile = Rect::from_min_size(hero.min + vec2(18.0, 20.0), Vec2::splat(52.0));
    painter.rect_filled(tile, round(14.0), PANEL.lerp_to_gamma(colour, 0.18));
    draw(painter, tile.center(), icon, 27.0, 1.5, colour.lerp_to_gamma(Color32::WHITE, 0.45));
    let left = pos2(tile.right() + 15.0, hero.center().y);
    write(painter, left - vec2(0.0, 10.5), first, bold(17.0), 160.0, TEXT);
    write(painter, left + vec2(0.0, 11.5), then, medium(13.0), 160.0, white(176));
}

/// The app's own logo, this big.
pub(super) fn mark(painter: &Painter, at: Pos2, size: f32) {
    coloured(painter, Rect::from_center_size(at, Vec2::splat(size)), size / 4.0, BLUE);
    draw(painter, at, Icon::Sheets, size * 0.57, 1.5, Color32::WHITE);
}

/// A card lit up in this colour from one corner.
fn coloured(painter: &Painter, rect: Rect, radius: f32, colour: Color32) {
    const WIDE: usize = 96;
    const HIGH: usize = 48;
    let ctx = painter.ctx();
    let id = Id::unique(("tint", colour.to_array()));
    let texture = ctx.data(|d| d.get_temp::<TextureHandle>(id)).unwrap_or_else(|| {
        let dots = (0..WIDE * HIGH).map(|i| {
            let (x, y) = ((i % WIDE) as f32 / (WIDE - 1) as f32 / 1.2, (i / WIDE) as f32 / (HIGH - 1) as f32 / 1.7);
            let far = x.hypot(y);
            let strong = if far < 0.62 { egui::lerp(0.80..=0.28, far / 0.62) } else { egui::lerp(0.28..=0.17, ((far - 0.62) / 0.38).min(1.0)) };
            PANEL.lerp_to_gamma(colour, strong)
        });
        let made = ctx.load_texture("tint", egui::ColorImage::new([WIDE, HIGH], dots.collect()), egui::TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(id, made.clone()));
        made
    });
    painter.add(RectShape::filled(rect, round(radius), Color32::WHITE).with_texture(texture.id(), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))));
    painter.rect_stroke(rect, round(radius), Stroke::new(1.0, white(23)), StrokeKind::Inside);
}

#[cfg(test)]
pub(super) fn size_for_tests(bytes: u64) -> String {
    size(bytes)
}
