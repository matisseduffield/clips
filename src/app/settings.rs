//! The settings: an ordinary window with a sidebar, made like the other apps' own.

use super::{parts::{CARD, Kind, VIOLET, cut, press, write_mid}, *};
use clips::{
    board::NEVER,
    icons::Icon,
    prefs::{AFTER, COUNTS, DAYS, Height, LARGEST, ROOMS},
};
use eframe::egui::{Painter, PointerButton, Response, Sense, Stroke, StrokeKind, UiBuilder, epaint::RectShape};
use popup::{careful, look::{AMBER, PANEL}, paint};

mod panes;
mod parts;
use panes::{Panes, picture};
pub(super) use parts::*;

pub const SETTINGS: Vec2 = Vec2::new(860.0, 580.0);
const SIDE: f32 = 192.0;
const EDGE: f32 = 24.0;
const LINE: f32 = 46.0;
/// Between a page's top and what's on it, and where that begins if there's a title.
const INSET: f32 = 20.0;
const BELOW: f32 = panes::TOP - INSET;
/// How high a choice with a drawing is.
const PICTURE: f32 = 104.0;
const BAR: Color32 = Color32::from_rgb(0x1B, 0x1D, 0x1F);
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
        #[cfg(target_os = "linux")]
        if settings.section != Section::General {
            self.stop_listening();
        }
        let gone = motion::run(&ctx, page_turned(), motion::SMOOTH).map_or(1.0, |at| motion::glide(at / motion::SMOOTH));
        let room = Rect::from_min_max(pos2(SIDE, 0.0), all.max).shrink2(vec2(EDGE, INSET));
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
        if icon_button(ui, pos2(all.right() - 28.0, panes::TITLE), Icon::Cross, "Close").clicked() {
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
        mark(painter, pos2(33.0, panes::TITLE), 28.0);
        write(painter, pos2(56.0, panes::TITLE), NAME, bold(16.0), 100.0, TEXT);
        let place = |top: f32| Rect::from_min_size(pos2(10.0, top), vec2(SIDE - 21.0, 34.0));
        let now = self.settings.map(|s| s.section);
        let many = self.keep(|keeper| keeper.clips().len()).unwrap_or(0);
        for (section, top, icon, words) in [
            (Section::Copies, 61.0, Icon::Sheets, "Copies"),
            (Section::General, 97.0, Icon::Sliders, "General"),
            (Section::History, 133.0, Icon::Clock, "History"),
            (Section::Privacy, 169.0, Icon::Lock, "Privacy"),
            (Section::About, side.bottom() - 44.0, Icon::Info, "About"),
        ] {
            let rect = place(top);
            let answer = press(ui, rect, Id::unique(("section", section)), words);
            let on = motion::turn(&ctx, answer.id.with("on"), now == Some(section), motion::QUICK);
            glow(painter, rect, 9.0, 26, on.max(0.45 * near(&ctx, &answer)));
            focused(painter, rect, 9.0, &answer);
            sign(painter, rect.left_center() + vec2(20.0, 0.0), icon, 18.0, ICON.lerp_to_gamma(TEXT, on));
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

    /// A page under its title that may be longer than what's there on a small screen. How long it is shows once it's drawn.
    fn rolled(&mut self, ui: &egui::Ui, room: Rect, name: &str, inside: impl FnOnce(&mut Self, &egui::Ui, Rect) -> f32) {
        title(ui, room, name);
        let id = Id::unique(("how long", name));
        let long = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
        let list = room.with_min_y(room.top() + BELOW).expand2(vec2(4.0, 0.0));
        let scroll = self.roll(ui, list.expand2(vec2(8.0, 0.0)), list, long);
        let mut part = fade(ui, "scrolled", 1.0);
        part.set_clip_rect(list.intersect(ui.clip_rect()));
        let top = list.top() - motion::near(ui.ctx(), scroll);
        let now = inside(self, &part, room.with_min_y(top)) - top;
        if (now - long).abs() > 0.01 {
            ui.data_mut(|d| d.insert_temp(id, now));
            ui.request_repaint();
        }
    }

    // ------------------------------------------------------------ general

    fn general(&mut self, ui: &egui::Ui, room: Rect) {
        self.rolled(ui, room, "General", |app, ui, room| app.general_inside(ui, room));
    }

    fn general_inside(&mut self, ui: &egui::Ui, room: Rect) -> f32 {
        let mut panes = Panes::new(ui, room, room.top());
        panes.whole("Popup height", |rows| {
            let place = panes::across(rows.room(PICTURE + 8.0), 3);
            for (at, height) in Height::ALL.into_iter().enumerate() {
                if height_tile(ui, place(at).with_max_y(place(at).top() + PICTURE), height, self.prefs.height == height) && self.prefs.height != height {
                    self.prefs.height = height;
                    // It says how high the popup is from now on, whatever it was pulled to.
                    popup::pull::forget();
                    self.changed();
                }
            }
        });
        panes.left(if self.chooses { "Shortcut" } else { "Windows + V" }, |rows| {
            // Where others can be chosen, the row with the keys says what's wrong with them.
            let on = self.prefs.keys && (self.chooses || !self.keys_refused);
            let refused = (self.keys_refused && !self.chooses).then_some(("Windows won’t share it", AMBER));
            if rows.line(Icon::Sheets, if self.chooses { "Open with a shortcut" } else { "Open with Windows + V" }, refused, panes::End::Switch(on)).0.clicked() {
                #[cfg(target_os = "linux")]
                self.stop_listening();
                self.set_keys(!on);
            }
            rows.now_and_then("keys", on, |rows| {
                #[cfg(target_os = "linux")]
                if self.chooses {
                    self.shortcut_line(rows);
                }
                let on = usize::from(!self.prefs.paste);
                if let Some(at) = rows.choose(Icon::Tick, "When I pick a copy", &["Paste it", "Copy it"], Some(on)).filter(|at| *at != on) {
                    self.prefs.paste = at == 0;
                    self.changed();
                }
                let on = if self.prefs.at_mouse { 2 } else { usize::from(!self.prefs.at_text) };
                if let Some(at) = rows.choose(Icon::Mouse, "Open at", &["Text cursor", "Taskbar", "Mouse"], Some(on)).filter(|at| *at != on) {
                    (self.prefs.at_text, self.prefs.at_mouse) = (at == 0, at == 2);
                    self.place_keys();
                    self.changed();
                }
            });
        });
        panes.right(NAME, |rows| {
            let refused = self.refused.then_some((popup::here("Windows refused that", "That didn’t work"), AMBER));
            if rows.line(popup::here(Icon::Windows, Icon::Power), popup::here("Start with Windows", "Start when I sign in"), refused, panes::End::Switch(self.along)).0.clicked() {
                self.flip_along();
            }
            if rows.switch(Icon::Sound, "Sounds", &mut self.prefs.sounds) {
                self.changed();
            }
            rows.now_and_then("sounds", self.prefs.sounds, |rows| {
                let rect = rows.bare(Icon::Bars, "Volume");
                self.volume(rows.ui(), rect);
                if rows.switch(Icon::Sheets, "Sound for new copies", &mut self.prefs.sound_new) {
                    self.changed();
                }
            });
        });
        panes.right("", |rows| {
            if rows.more(Icon::Again, "Reset settings", "") {
                let gone = self.over(&self.prefs.reset());
                self.ask(Some(Ask::Reset { gone }));
            }
        });
        panes.bottom()
    }

    /// The keys that open it. Pressing it listens for others.
    #[cfg(target_os = "linux")]
    fn shortcut_line(&mut self, rows: &mut panes::Rows<'_>) {
        const PRESS: &str = "Press the keys";
        let (painter, ctx) = (rows.ui().painter(), rows.ui().ctx());
        let heard = self.listening.as_ref().map(|heard| heard.try_recv());
        match heard {
            None | Some(Err(mpsc::TryRecvError::Empty)) => {}
            Some(Ok(Some(keys))) => {
                if keys::allowed(keys) {
                    self.prefs.shortcut = Some(keys);
                    self.changed();
                } else {
                    self.note = Some("Use Super, or two of Ctrl, Alt and Shift".into());
                }
                self.stop_listening();
            }
            Some(_) => self.stop_listening(),
        }
        let says = keys::says(keys::wanted(self.prefs.shortcut));
        let wide = layout(painter, PRESS, bold(12.5), 200.0, TEXT).size().x + 22.0;
        let listening = self.listening.is_some();
        let end = if listening { panes::End::Own(PRESS, wide) } else { panes::End::Own(&says, panes::keys_width(painter, &says)) };
        let under = if self.keys_refused && !listening {
            Some(("Something else uses it", AMBER))
        } else if keys::only_by_hand() {
            Some(("Add it in the desktop’s settings", QUIET))
        } else {
            None
        };
        let (answer, rect) = rows.line_as(Id::unique("shortcut"), Icon::Keys, "Keys", under, end);
        let right = rect.right_center() - vec2(13.0, 0.0);
        if listening {
            let pill = Rect::from_min_max(right - vec2(wide, 13.0), right + vec2(0.0, 13.0));
            painter.rect(pill, round(8.0), BLUE.gamma_multiply(0.22), Stroke::new(1.0, BLUE), StrokeKind::Inside);
            write_mid(painter, pill.center(), PRESS, bold(12.5), wide, TEXT);
        } else {
            panes::keys(painter, right, &says, TEXT);
        }
        if answer.clicked() {
            if listening {
                self.stop_listening();
            } else {
                // Meanwhile the old ones are keys like any other.
                (self.keys)(false, keys::wanted(self.prefs.shortcut));
                self.listening = Some((self.listen)(ctx.clone()));
            }
            ctx.request_repaint();
        }
    }

    /// From here on the keys that were chosen count again.
    #[cfg(target_os = "linux")]
    pub(super) fn stop_listening(&mut self) {
        if self.listening.take().is_some() {
            keys::stop_asking();
            self.set_keys(self.prefs.keys);
        }
    }

    /// How loud, with a button to hear them all.
    fn volume(&mut self, ui: &egui::Ui, rect: Rect) {
        let ctx = ui.ctx();
        if icon_button(ui, rect.right_center() - vec2(26.0, 0.0), Icon::Play, "Play the sounds").clicked() && self.prefs.volume > 0 {
            (self.play)(sounds::all(self.prefs.volume));
        }
        let place = Rect::from_min_max(pos2(rect.left() + 104.0, rect.center().y - 14.0), pos2(rect.right() - 44.0, rect.center().y + 14.0));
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
        self.rolled(ui, room, "History", |app, ui, room| app.history_inside(ui, room));
    }

    fn history_inside(&mut self, ui: &egui::Ui, room: Rect) -> f32 {
        let hero = Rect::from_min_size(room.min, vec2(room.width(), 92.0));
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
        let mut panes = Panes::new(ui, room, hero.bottom() + panes::GAP);
        panes.left("Keep", |rows| {
            let on = DAYS.iter().position(|days| *days == self.prefs.days).unwrap_or(2);
            if let Some(at) = rows.choose(Icon::Clock, "Keep copies for", &["1 day", "7 days", "30 days", "90 days", "Always"], Some(on)).filter(|at| *at != on) {
                self.limit(DAYS[at], self.prefs.count, self.prefs.room);
            }
            let on = COUNTS.iter().position(|count| *count == self.prefs.count).unwrap_or(1);
            if let Some(at) = rows.choose(Icon::Bars, "Keep up to", &["100", "500", "1000", "2000"], Some(on)).filter(|at| *at != on) {
                self.limit(self.prefs.days, COUNTS[at], self.prefs.room);
            }
            let on = ROOMS.iter().position(|room| *room == self.prefs.room).unwrap_or(1);
            if let Some(at) = rows.choose(Icon::Image, "Room for images", &["256 MB", "1 GB", "5 GB", "20 GB"], Some(on)).filter(|at| *at != on) {
                self.limit(self.prefs.days, self.prefs.count, ROOMS[at]);
            }
            let on = LARGEST.iter().position(|most| *most == self.prefs.largest).unwrap_or(3);
            if let Some(at) = rows.choose(Icon::Image, "Largest image", &["5 MB", "10 MB", "20 MB", "40 MB"], Some(on)).filter(|at| *at != on) {
                self.prefs.largest = LARGEST[at];
                self.changed();
            }
        });
        panes.right("Save", |rows| {
            let all = [("Text", Icon::Letters, self.prefs.text), ("Links", Icon::Link, self.prefs.links), ("Images", Icon::Image, self.prefs.pictures), ("Files", Icon::File, self.prefs.files)];
            if let Some(at) = chips(ui, rows.room(2.0 * CHIP + 14.0), &all) {
                let which = [&mut self.prefs.text, &mut self.prefs.links, &mut self.prefs.pictures, &mut self.prefs.files];
                *which.into_iter().nth(at).expect("there are four") ^= true;
                self.changed();
            }
        });
        panes.right("Copies", |rows| {
            let mut changed = rows.switch(Icon::Pin, "Pinned on top", &mut self.prefs.pinned_top);
            changed |= rows.switch(Icon::Up, "Move repeats to the top", &mut self.prefs.to_top);
            changed |= rows.switch(Icon::Space, "Remove extra spaces", &mut self.prefs.trim);
            changed |= rows.switch(Icon::Letters, "Keep bold, colours and links", &mut self.prefs.style);
            if changed {
                self.changed();
            }
        });
        panes.level();
        panes.bottom()
    }

    // ------------------------------------------------------------ privacy

    fn privacy(&mut self, ui: &egui::Ui, room: Rect) {
        self.rolled(ui, room, "Privacy", |app, ui, room| app.privacy_inside(ui, room));
    }

    fn privacy_inside(&mut self, ui: &egui::Ui, room: Rect) -> f32 {
        let ctx = ui.ctx().clone();
        let hero = Rect::from_min_size(room.min, vec2(room.width(), 92.0));
        hero_card(ui.painter(), hero, LEAF, Icon::Lock, "Encrypted", "Kept on this PC");
        let mut panes = Panes::new(ui, room, hero.bottom() + panes::GAP);
        panes.left("Not saved", |rows| {
            if self.prefs.paused {
                let rect = rows.bare(Icon::Pause, "Paused");
                let wide = button_width(ui, "Resume");
                let place = Rect::from_min_size(pos2(rect.right() - 11.0 - wide, rect.center().y - 14.0), vec2(wide, 28.0));
                if let Some(until) = self.prefs.until {
                    let left = until.saturating_sub((self.clock)());
                    write_to(ui.painter(), pos2(place.left() - 10.0, rect.center().y), &format!("{} min left", left.div_ceil(60).max(1)), medium(13.0), 120.0, QUIET);
                    ctx.request_repaint_after(Duration::from_secs(left % 60 + 1));
                }
                if button(ui, place, "Resume", Kind::Main) {
                    self.sound(Sound::Switch);
                    self.pause(false);
                }
            } else if let Some(at) = rows.choose(Icon::Pause, "Pause", &["10 min", "1 hour", "Until I resume"], None) {
                self.sound(Sound::Switch);
                self.pause_for([Some(600), Some(3600), None][at]);
            }
            let many = (self.prefs.ignore.len() + NEVER.len()).to_string();
            if rows.more(Icon::Offline, "Ignored apps", &many) {
                self.find_programs();
                if let Some(settings) = &mut self.settings {
                    settings.ignored = true;
                }
                self.turn_page(&ctx);
            }
            let on = AFTER.iter().position(|after| *after == self.prefs.after).unwrap_or(0);
            if let Some(at) = rows.choose(Icon::Shield, "Skip copies after Stash or Swap", &["2 s", "5 s", "10 s", "30 s"], Some(on)).filter(|at| *at != on) {
                self.prefs.after = AFTER[at];
                self.changed();
            }
        });
        panes.right("On this PC", |rows| {
            // Shutting down is quitting too, so the last one does more than the one before it.
            let on = if self.prefs.clear_after { 2 } else { usize::from(self.prefs.clear_restart) };
            if let Some(at) = rows.choose(Icon::Bin, "Clear by itself", &["Never", "After a restart", "When I quit"], Some(on)).filter(|at| *at != on) {
                (self.prefs.clear_restart, self.prefs.clear_after) = (at == 1, at == 2);
                self.changed();
            }
            if rows.line(Icon::Eye, "Hide from screenshots", None, panes::End::Switch(self.prefs.hidden)).0.clicked() {
                if (self.hide)(self.window, !self.prefs.hidden) {
                    self.prefs.hidden ^= true;
                    self.changed();
                } else {
                    self.note = Some(popup::here("Windows wouldn’t do that", "That didn’t work").into());
                }
            }
        });
        panes.bottom()
    }

    /// Those that are ignored already, then everything that's open, then everyone something was copied from.
    pub(super) fn find_programs(&mut self) {
        let mut all = self.prefs.ignore.clone();
        let from: Vec<Source> = self.keep(|keeper| keeper.clips().iter().map(|clip| clip.source.clone()).collect()).unwrap_or_default();
        for source in (self.running)().into_iter().chain(from) {
            let exe = source.exe();
            let own = exe.is_empty() || source.name == NAME || NEVER.iter().any(|(file, _)| clips::board::is(&exe, file));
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
        if icon_button(ui, pos2(room.left() + 9.0, room.top() + panes::TITLE - INSET), Icon::Left, "Back").clicked() {
            return self.leave_ignored(&ctx);
        }
        title(ui, room.with_min_x(room.left() + 30.0), "Ignored apps");
        let many = NEVER.len() + self.programs.len();
        // Two next to each other.
        let long = many.div_ceil(2) as f32 * LINE;
        let list = room.with_min_y(room.top() + BELOW);
        let list = list.with_max_y(list.bottom().min(list.top() + long));
        let half = (list.width() - panes::GAP) / 2.0;
        let column = |at: usize| Rect::from_min_size(list.min + vec2(at as f32 * (half + panes::GAP), 0.0), vec2(half, list.height()));
        [0, 1].into_iter().for_each(|at| card(ui.painter(), column(at)));
        let scroll = self.roll(ui, list.expand2(vec2(10.0, 0.0)), list, long);
        let mut part = fade(ui, "list", 1.0);
        part.set_clip_rect(list.intersect(ui.clip_rect()));
        let mut flipped = None;
        for at in 0..many {
            let rect = Rect::from_min_size(column(at % 2).min + vec2(0.0, (at / 2) as f32 * LINE - motion::near(&ctx, scroll)), vec2(half, LINE));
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
            if at > 1 {
                painter.hline(rect.left() + 14.0..=rect.right(), rect.top(), Stroke::new(1.0, white(11)));
            }
            if !never {
                glow(painter, rect.shrink(4.0), 9.0, 12, near(&ctx, &answer));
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
            write(painter, rect.left_center() + vec2(50.0, 0.0), &name, medium(14.0), rect.width() - 112.0, TEXT);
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
        // The Store brings new versions, so there's no switch for them then.
        let switch = if notice::from_store() { 0.0 } else { notice::SWITCHES + 10.0 };
        let (buttons, spot, less) = popup::links::places(notice::has_card(&self.updates));
        let list = room.expand2(vec2(4.0, 0.0));
        let scroll = self.roll(ui, list.expand2(vec2(8.0, 0.0)), list, 348.0 - less * 0.375 + switch + LINE);
        let part = &mut fade(ui, "scrolled", 1.0);
        part.set_clip_rect(list.intersect(ui.clip_rect()));
        let ui = &*part;
        let top = list.top() - motion::near(ui.ctx(), scroll);
        let painter = ui.painter();
        let middle = pos2(room.center().x, top + 98.0 + less * 0.375);
        mark(painter, middle, 72.0);
        write_mid(painter, middle + vec2(0.0, 55.0), NAME, bold(22.0), 200.0, TEXT);
        write_mid(painter, middle + vec2(0.0, 77.0), &format!("Version {VERSION}"), medium(13.0), 200.0, QUIET);
        let mut pressed = popup::links::row(ui, middle + vec2(0.0, buttons), NAME, VERSION);
        let (top, wide) = (middle.y + spot, 148.0);
        let left = room.center().x - (3.0 * wide + 20.0) / 2.0;
        let line_at = |under: f32, high: f32| Rect::from_min_size(pos2(left, top + under), vec2(3.0 * wide + 20.0, high));
        if notice::has_card(&self.updates) {
            notice::card(ui, line_at(0.0, 104.0), &self.updates, NAME);
        } else {
            pressed = pressed.or(popup::links::news(ui, line_at(0.0, popup::links::NEWS), NAME, CHANGELOG));
        }
        if switch > 0.0 && notice::switches(ui, line_at(114.0 - less, notice::SWITCHES), &self.updates, "When you’re not using it") {
            self.sound(Sound::Switch);
        }
        let rect = line_at(114.0 - less + switch, LINE);
        card(painter, rect);
        if line(ui, rect, &Line { icon: Icon::Folder, words: "Show its files", end: End::More, below: false }).clicked() {
            careful::show_folder(&self.engine.folder);
        }
        if let Some(address) = pressed {
            // A test presses them too.
            if !cfg!(test) {
                popup::platform::open_page(&address);
            }
            self.sound(Sound::Switch);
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
            if line(part, rect, &Line { icon: Icon::Bin, words: "Pinned ones too", end: End::Switch(pinned_too), below: false }).clicked() && live.is_some() {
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
                self.updates.reset();
                self.place_keys();
                self.set_keys(self.prefs.keys);
                self.changed();
                self.tidy();
            }
        }
    }
}

// ------------------------------------------------------------ what the pages are made of

/// While something is asked, the Tab key stays with the question, as nothing behind it can be pressed.
fn keep_focus(ctx: &egui::Context, ask: Ask) {
    let (switch, buttons) = (line_id(Icon::Bin), ["Cancel", ask.yes()].map(button_id));
    let first = if matches!(ask, Ask::Clear { .. }) { switch } else { buttons[0] };
    ctx.memory_mut(|m| {
        if m.focused().is_some_and(|on| on != first && !buttons.contains(&on)) {
            m.request_focus(first);
        }
    });
}

fn line_id(icon: Icon) -> Id {
    Id::unique(("line", icon))
}

/// The start of a line: its drawing and its words.
fn front(painter: &Painter, rect: Rect, icon: Icon, words: &str, below: bool) {
    if below {
        painter.hline(rect.left() + 14.0..=rect.right(), rect.top(), Stroke::new(1.0, white(11)));
    }
    sign(painter, rect.left_center() + vec2(panes::IN + 9.0, 0.0), icon, 18.0, ICON);
    write(painter, rect.left_center() + vec2(panes::WORDS, 0.0), words, medium(14.0), rect.width() * 0.6, TEXT);
}

/// And its end.
fn ending(ui: &egui::Ui, rect: Rect, what: &End, id: Id, lit: f32) {
    let (painter, end) = (ui.painter(), rect.right_center() - vec2(13.0, 0.0));
    match what {
        End::Value(value) => _ = write_to(painter, end, value, medium(13.5), rect.width() * 0.5, QUIET),
        End::Switch(on) => toggle(ui, end - vec2(17.0, 0.0), id, *on),
        End::More => draw(painter, end - vec2(5.0, 0.0), Icon::Right, 14.0, 1.6, QUIET.lerp_to_gamma(TEXT, lit)),
    }
}

/// One line of a card that can be pressed.
fn line(ui: &egui::Ui, rect: Rect, line: &Line) -> Response {
    let answer = press(ui, rect, line_id(line.icon), line.words);
    let lit = near(ui.ctx(), &answer);
    glow(ui.painter(), rect.shrink(4.0), 9.0, 12, lit);
    focused(ui.painter(), rect.shrink(4.0), 9.0, &answer);
    front(ui.painter(), rect, line.icon, line.words, line.below);
    ending(ui, rect, &line.end, answer.id, lit);
    answer
}

/// How high a chip is.
const CHIP: f32 = 34.0;

/// Four that can each be on or off, two next to each other. Gives back the one that was pressed.
fn chips(ui: &egui::Ui, room: Rect, all: &[(&str, Icon, bool)]) -> Option<usize> {
    let painter = ui.painter();
    let mut pressed = None;
    for (at, (words, icon, on)) in all.iter().enumerate() {
        let rect = panes::across(room, 2)(at % 2);
        let rect = Rect::from_min_size(rect.min + vec2(0.0, (at / 2) as f32 * (CHIP + 7.0)), vec2(rect.width(), CHIP));
        let answer = ui.interact(rect, Id::unique(("chip", at)), Sense::click());
        answer.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, format!("Save {words}")));
        let there = motion::turn(ui.ctx(), answer.id.with("on"), *on, motion::QUICK);
        let lit = near(ui.ctx(), &answer);
        painter.rect_filled(rect, round(9.0), Color32::from_black_alpha(90));
        glow(painter, rect, 9.0, 16, lit * (1.0 - there));
        if there > 0.0 {
            painter.rect_filled(Rect::from_center_size(rect.center(), rect.size() * (0.8 + 0.2 * there)), round(9.0), BLUE.gamma_multiply(there * (1.0 - 0.12 * lit)));
        }
        focused(painter, rect, 9.0, &answer);
        let ink = QUIET.gamma_multiply(0.8).lerp_to_gamma(TEXT, there.max(lit * 0.6));
        let start = rect.center().x - (cut(painter, words, bold(12.5), 200.0, ink).size().x + 23.0) / 2.0;
        draw(painter, pos2(start + 8.0, rect.center().y), *icon, 15.0, 1.6, ink);
        write(painter, pos2(start + 23.0, rect.center().y), words, bold(12.5), 90.0, ink);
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
    let (pressed, on) = picture(ui, rect, words, on);
    let painter = ui.painter();
    let ink = white(60).lerp_to_gamma(Color32::from_rgb(0x9C, 0xC2, 0xFF), on);
    let bar = Rect::from_center_size(pos2(rect.center().x, rect.top() + 73.0), vec2(96.0, 5.0));
    painter.rect_filled(bar, round(2.0), white(36));
    let sheet = Rect::from_min_max(pos2(rect.center().x - 19.0, bar.top() - 4.0 - high), pos2(rect.center().x + 19.0, bar.top() - 4.0));
    painter.rect(sheet, round(5.0), Color32::from_black_alpha(80), Stroke::new(1.0, ink.gamma_multiply(0.7)), StrokeKind::Inside);
    let mut y = sheet.top() + 6.0;
    let mut at = 0;
    while y + 3.0 <= sheet.bottom() - 4.0 {
        painter.rect_filled(Rect::from_min_size(pos2(sheet.left() + 6.0, y), vec2([26.0, 18.0, 23.0, 14.0][at % 4], 3.0)), round(1.0), ink);
        (y, at) = (y + 6.5, at + 1);
    }
    pressed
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

#[cfg(test)]
pub(super) fn size_for_tests(bytes: u64) -> String {
    size(bytes)
}
