//! Everything that was copied, as a table in the settings' window: for what was copied days ago. A line opens to all of that copy. The
//! popup stays what's quick.

use super::{
    opened::words_job,
    parts::{CARD, Glyph, VIOLET, cut, fade as fade_out, glow, glyph, pin, press},
    settings::*,
    *,
};
use clips::{clip::{Whole, rgb}, icons::Icon, win::Local};
use eframe::egui::{Painter, Sense, Stroke, StrokeKind, epaint::RectShape};
use popup::look::{AMBER, GREEN};

/// The lines of the table, and its two ends.
const ROW: f32 = 34.0;
const HEAD: f32 = 32.0;
const SUM: f32 = 36.0;
/// Where the words of a line start, from the left, and the other columns, from the right.
const WORDS: f32 = 33.0;
const KIND: f32 = 354.0;
const FROM: f32 = 292.0;
const WHEN: f32 = 146.0;
const END: f32 = 14.0;
/// Under a line that's open: what it's in, beside what's known about it.
const BESIDE: f32 = 200.0;
const GAP: f32 = 12.0;
const FACT: f32 = 36.0;
const BUTTON: f32 = 34.0;
const LEAST: f32 = 3.0 * FACT + 6.0 + GAP + BUTTON;
const MOST: f32 = 250.0;
const ABOVE: f32 = 5.0;
const BELOW: f32 = 14.0;
const PAD: f32 = 14.0;
const PAPER: Color32 = Color32::from_rgb(0x19, 0x1B, 0x1D);
const SPOT: Color32 = Color32::from_rgb(0x2C, 0x30, 0x33);
const WARM: Color32 = Color32::from_rgb(0xFF, 0xB0, 0xA4);
const DAY: u64 = 86_400;

/// What the table is sorted by, in the order of its columns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    Words,
    Kind,
    From,
    #[default]
    Newest,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    All,
    Text,
    Links,
    Images,
    Files,
    Pinned,
}

impl Tab {
    const ALL: [(Self, &str); 6] = [(Self::All, "All"), (Self::Text, "Text"), (Self::Links, "Links"), (Self::Images, "Images"), (Self::Files, "Files"), (Self::Pinned, "Pinned")];

    fn has(self, row: &Row) -> bool {
        match self {
            Self::All => true,
            Self::Text => matches!(row.kind, "Text" | "Colour"),
            Self::Links => row.kind == "Link",
            Self::Images => row.kind == "Image",
            Self::Files => row.kind == "Files",
            Self::Pinned => row.pinned,
        }
    }
}

impl From<Filter> for Tab {
    fn from(filter: Filter) -> Self {
        match filter {
            Filter::All => Self::All,
            Filter::Text => Self::Text,
            Filter::Links => Self::Links,
            Filter::Images => Self::Images,
            Filter::Files => Self::Files,
        }
    }
}

#[derive(Clone)]
struct Row {
    id: String,
    /// In white, and in grey after it.
    words: (String, String),
    kind: &'static str,
    colour: Option<Color32>,
    from: String,
    at: u64,
    fresh: u64,
    pinned: bool,
    bytes: u64,
}

impl Drop for Row {
    fn drop(&mut self) {
        self.words.zeroize();
    }
}

/// What the rows were made for.
#[derive(Clone, PartialEq)]
struct Made {
    version: u64,
    typed: String,
    tab: Tab,
    order: Order,
    flipped: bool,
}

impl Drop for Made {
    fn drop(&mut self) {
        self.typed.zeroize();
    }
}

/// All of a copy that's open.
struct Details {
    id: String,
    words: Whole,
    colour: Option<Color32>,
    /// How big a picture is, really.
    picture: Option<Vec2>,
    sharp: Option<mpsc::Receiver<image::RgbaImage>>,
    texture: Option<TextureHandle>,
    address: Option<String>,
    facts: Vec<(&'static str, String)>,
    /// How high its words are, and what they're in.
    tall: f32,
    /// A few words, in the middle and larger.
    few: bool,
    card: f32,
    scroll: f32,
}

impl Drop for Details {
    fn drop(&mut self) {
        self.address.zeroize();
    }
}

#[derive(Default)]
pub(super) struct Table {
    pub tab: Tab,
    pub order: Order,
    /// The other way round.
    pub flipped: bool,
    pub typed: String,
    rows: Vec<Row>,
    /// How many each tab has.
    many: [usize; 6],
    made: Option<Made>,
    /// The one that's open.
    pub open: Option<String>,
    /// That one, and the one that's closing.
    details: Vec<Details>,
    /// The one the arrow keys are on.
    lit: Option<String>,
    /// The search was cleared: the one that's open has to be found again among all of them.
    find: bool,
    /// Where the one was that has just gone, and how high.
    gap: Option<(usize, f32)>,
    thumbs: HashMap<String, Option<TextureHandle>>,
}

impl Table {
    pub fn put_away(&mut self) {
        self.typed.zeroize();
        *self = Self::default();
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.details.is_empty() && self.typed.is_empty() && self.thumbs.is_empty() && self.open.is_none() && self.made.is_none()
    }

    #[cfg(test)]
    pub fn ids(&self) -> Vec<String> {
        self.rows.iter().map(|row| row.id.clone()).collect()
    }

    #[cfg(test)]
    pub fn lit(&self) -> Option<&str> {
        self.lit.as_deref()
    }

    #[cfg(test)]
    pub fn is_sharp(&self) -> bool {
        self.details.iter().any(|details| details.texture.is_some())
    }
}

pub(super) fn typed_box() -> Id {
    Id::unique("copies typed")
}

fn gone() -> Id {
    Id::unique("copies gap")
}

fn turned() -> Id {
    Id::unique("copies turned")
}

fn opening_of(id: &str) -> Id {
    Id::unique(("copy open", id))
}

fn copied_of(id: &str) -> Id {
    Id::unique(("copy taken", id))
}

fn round(radius: f32) -> CornerRadius {
    CornerRadius::same(radius as u8)
}

fn ink_of(kind: &str) -> Color32 {
    match kind {
        "Text" => VIOLET.lerp_to_gamma(Color32::WHITE, 0.35),
        "Link" => Color32::from_rgb(0x8D, 0xB7, 0xF8),
        "Image" => Color32::from_rgb(0x7F, 0xD8, 0xD1),
        "Colour" => Color32::from_rgb(0xFF, 0x9E, 0x84),
        _ => AMBER,
    }
}

/// A small label, from its left middle.
fn label(painter: &Painter, at: Pos2, words: &str, ink: Color32, fill: Color32) {
    let galley = cut(painter, words, medium(11.5), 90.0, ink);
    let rect = Rect::from_min_size(at - vec2(0.0, 10.0), vec2(galley.size().x + 14.0, 20.0));
    painter.rect_filled(rect, round(6.0), fill);
    parts::write(painter, at + vec2(7.0, 0.0), galley);
}

/// Points right, and down once it's turned.
fn chevron(painter: &Painter, at: Pos2, turn: f32, ink: Color32) {
    let turn = egui::emath::Rot2::from_angle(turn * std::f32::consts::FRAC_PI_2);
    paint::line(painter, &[vec2(-1.8, -3.6), vec2(1.8, 0.0), vec2(-1.8, 3.6)].map(|point| at + turn * point), false, 1.5, ink);
}

/// `Today`, `Yesterday` or `28 Dec`.
fn day(local: &Local, now: u64, zone: fn(u64) -> Local) -> String {
    let same = |other: Local| (other.year, other.month, other.day) == (local.year, local.month, local.day);
    if same(zone(now)) {
        "Today".into()
    } else if same(zone(now.saturating_sub(DAY))) {
        "Yesterday".into()
    } else {
        date(local)
    }
}

fn date(local: &Local) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{} {}", local.day, MONTHS[usize::from(local.month).clamp(1, 12) - 1])
}

/// What's worth knowing about it that the line doesn't say.
fn facts_of(body: &Body, bytes: u64) -> Vec<(&'static str, String)> {
    match body {
        Body::Picture { wide, high, .. } => vec![("Size", format!("{wide} × {high}")), ("On disk", size(bytes))],
        Body::Files(paths) => vec![("Files", paths.len().to_string())],
        Body::Link(text) => vec![("Letters", text.trim().chars().count().to_string())],
        Body::Colour(text) => rgb(text).map(|[r, g, b, _]| {
            let (h, s, l) = clips::clip::hsl([r, g, b]);
            vec![("RGB", format!("{r}, {g}, {b}")), ("HSL", format!("{h}°, {s}%, {l}%"))]
        }).unwrap_or_default(),
        Body::Text(text) => vec![("Words", text.split_whitespace().count().to_string()), ("Letters", text.chars().count().to_string())],
    }
}

/// Beside the copy that's open.
enum Button {
    Take,
    Pin,
    Bin,
}

impl App {
    /// Brings the table up to date, if anything about it has changed.
    fn refresh_copies(&mut self) {
        if let Some(why) = self.engine.trouble.lock().unwrap().take() {
            self.note = Some(why);
        }
        let table = &mut self.table;
        let state = self.engine.state.lock().unwrap();
        let keeper = match &*state {
            State::Open(keeper) => keeper,
            State::Broken(why, _) => {
                self.broken = Some(why.clone());
                (table.rows, table.details, table.open, table.made) = (Vec::new(), Vec::new(), None, None);
                return;
            }
        };
        self.broken = None;
        let made = Made { version: keeper.version, typed: table.typed.clone(), tab: table.tab, order: table.order, flipped: table.flipped };
        if table.made.as_ref() == Some(&made) {
            return;
        }
        let all: Vec<Row> = keeper
            .find(&table.typed, Filter::All)
            .map(|clip| Row {
                id: clip.id.clone(),
                words: if let Body::Picture { wide, high, .. } = clip.body { ("Picture".into(), format!("  {wide} × {high}")) } else { clip.line() },
                kind: clip.kind(),
                colour: if let Body::Colour(text) = &clip.body { rgb(text).map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a)) } else { None },
                from: clip.source.name.clone(),
                at: clip.at,
                fresh: clip.fresh,
                pinned: clip.pinned,
                bytes: clip.bytes(),
            })
            .collect();
        table.many = Tab::ALL.map(|(tab, _)| all.iter().filter(|row| tab.has(row)).count());
        let mut rows: Vec<Row> = all.into_iter().filter(|row| table.tab.has(row)).collect();
        // They come with the newest first, and that's kept among those that are the same.
        match table.order {
            Order::Words => rows.sort_by_cached_key(|row| format!("{}{}", row.words.0, row.words.1).to_lowercase()),
            Order::Kind => rows.sort_by_key(|row| row.kind),
            Order::From => rows.sort_by_cached_key(|row| (row.from.is_empty(), row.from.to_lowercase())),
            Order::Newest => {}
        }
        if table.flipped {
            rows.reverse();
        }
        let there = |id: &String| rows.iter().any(|row| row.id == *id);
        table.open.take_if(|id| !there(id));
        table.lit.take_if(|id| !there(id));
        table.details.retain(|details| there(&details.id));
        (table.rows, table.made) = (rows, Some(made));
    }

    /// What's needed to show all of it.
    fn detail(&mut self, ctx: &egui::Context, id: &str, wide: f32) {
        if self.table.details.iter().any(|details| details.id == id) {
            return;
        }
        let of = |clip: &clips::clip::Clip| Details {
            id: clip.id.clone(),
            words: clip.whole(),
            colour: if let Body::Colour(text) = &clip.body { rgb(text).map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a)) } else { None },
            picture: if let Body::Picture { wide, high, .. } = clip.body { Some(vec2(wide as f32, high as f32)) } else { None },
            sharp: None,
            texture: None,
            address: clip.address(),
            facts: facts_of(&clip.body, clip.bytes()),
            tall: 0.0,
            few: false,
            card: LEAST,
            scroll: 0.0,
        };
        let Some(mut details) = self.keep(|keeper| keeper.get(id).map(of)).flatten() else { return };
        if let Some(real) = details.picture {
            details.card = (real.y * (wide / real.x).min(1.0)).clamp(LEAST, MOST).round();
            details.sharp = self.sharpen(ctx, id, vec2(wide, MOST));
        } else if details.colour.is_none() {
            let high = |job| ctx.fonts_mut(|fonts| fonts.layout_job(job)).size().y.ceil();
            details.few = !details.facts.iter().any(|(what, _)| *what == "Files") && high(few_words(&details.words, wide - 2.0 * PAD)) <= 3.0 * FEW;
            details.tall = high(if details.few { few_words(&details.words, wide - 2.0 * PAD) } else { words_job(&details.words, wide - 2.0 * PAD) });
            details.card = (details.tall + 2.0 * PAD).clamp(LEAST, MOST);
        }
        self.table.details.push(details);
    }

    /// Opens a line or closes it, and makes room for what comes under it.
    fn open_copy(&mut self, ctx: &egui::Context, id: &str, area: Rect) {
        // One that was never open has to know that it's closed, or it would be open at once.
        motion::turn(ctx, opening_of(id), self.table.open.as_deref() == Some(id), motion::SMOOTH);
        if self.table.open.as_deref() == Some(id) {
            self.table.open = None;
        } else {
            self.detail(ctx, id, inside_width(area));
            let Some(high) = self.table.details.iter().find(|details| details.id == id).map(|details| details.card + ABOVE + BELOW) else { return };
            self.table.open = Some(id.to_owned());
            self.show_copy(id, high, area);
        }
        self.sound(Sound::Switch);
    }

    /// Scrolls no further than it has to. Any other one closes, so this is where it will be.
    fn show_copy(&mut self, id: &str, high: f32, area: Rect) {
        let above = self.table.rows.iter().position(|row| row.id == id).unwrap_or(0) as f32 * ROW;
        self.scroll = self.scroll.max(above + ROW + high - area.height()).min(above).max(0.0);
    }

    /// Everything's there again, and the one that's open stays in view.
    fn clear_typed(&mut self, ctx: &egui::Context) {
        self.table.typed.zeroize();
        self.table.find = true;
        self.to_top(ctx);
    }

    /// Escape: what's typed goes first, then what's open. False if there was neither.
    pub(super) fn leave_copy(&mut self, ctx: &egui::Context) -> bool {
        if !self.table.typed.is_empty() {
            self.clear_typed(ctx);
            return true;
        }
        self.table.open.take().is_some()
    }

    fn take_copy(&mut self, ctx: &egui::Context, id: &str) {
        self.engine.ask(Job::Copy(id.to_owned(), As::Copied, None));
        motion::begin(ctx, copied_of(id));
        self.sound(Sound::Pick);
    }

    fn drop_copy(&mut self, ctx: &egui::Context, id: &str) {
        let Some(nth) = self.table.rows.iter().position(|row| row.id == id) else { return };
        let open = self.table.details.iter().find(|details| details.id == id).map_or(0.0, |details| details.card + ABOVE + BELOW);
        let high = ROW + if self.table.open.as_deref() == Some(id) { open } else { 0.0 };
        // The arrow keys go on from there.
        let next = self.table.lit.is_some().then(|| self.table.rows.get(nth + 1).or(nth.checked_sub(1).and_then(|before| self.table.rows.get(before))).map(|row| row.id.clone())).flatten();
        let now = (self.clock)();
        self.note = None;
        self.attempt(|keeper| keeper.delete(id, now));
        if self.note.is_some() {
            return;
        }
        self.sound(Sound::Delete);
        self.table.lit = next;
        self.table.gap = Some((nth, high));
        motion::begin(ctx, gone());
        self.refresh_copies();
    }

    fn pin_copy(&mut self, ctx: &egui::Context, id: &str, on: bool) {
        let now = (self.clock)();
        self.note = None;
        self.attempt(|keeper| keeper.pin(id, on, now));
        if on && self.note.is_none() {
            motion::begin(ctx, Id::unique(("copy pinned", id)));
        }
        self.sound(Sound::Pin);
    }

    // ------------------------------------------------------------ what's seen

    pub(super) fn copies_page(&mut self, ui: &mut egui::Ui, room: Rect) {
        let ctx = ui.ctx().clone();
        self.refresh_copies();
        title(ui, room, "Copies");
        if let Some(why) = self.broken.clone() {
            return self.draw_broken(ui, room, &why);
        }
        let table = Rect::from_min_max(room.min + vec2(0.0, 78.0), room.max - vec2(0.0, 6.0));
        let area = Rect::from_min_max(table.min + vec2(0.0, HEAD), table.max - vec2(0.0, SUM));
        self.copy_keys(&ctx, area);
        self.copy_search(ui, Rect::from_min_max(pos2(room.right() - 222.0, room.top() - 5.0), pos2(room.right() - 32.0, room.top() + 25.0)));
        self.refresh_copies();
        if std::mem::take(&mut self.table.find)
            && let Some(id) = self.table.open.clone()
        {
            self.show_copy(&id, self.open_height(), area);
            motion::jump(&ctx, scrolled(), self.scroll);
        }
        self.copy_tabs(ui, room.min + vec2(0.0, 36.0));
        self.copy_paper(ui.painter(), table, area);
        self.copy_heads(ui, table);
        // Another tab or order may have been pressed.
        self.refresh_copies();
        if self.table.rows.is_empty() {
            return self.no_copies(ui, table.with_min_y(area.top()));
        }
        self.copy_rows(ui, area);
        self.copy_sum(ui.painter(), table);
    }

    /// While the search has the keyboard, the arrows go through the lines, Enter opens one and Delete deletes it.
    fn copy_keys(&mut self, ctx: &egui::Context, area: Rect) {
        if ctx.memory(|m| m.focused()).is_some_and(|on| on != typed_box()) || self.table.rows.is_empty() {
            return;
        }
        let marked = !self.table.typed.is_empty() && egui::text_edit::TextEditState::load(ctx, typed_box()).and_then(|box_| box_.cursor.char_range()).is_some_and(|range| !range.is_empty());
        let key = |key| ctx.input_mut(|i| i.consume_key(Default::default(), key));
        let last = self.table.rows.len() - 1;
        let at = self.table.lit.as_ref().and_then(|id| self.table.rows.iter().position(|row| row.id == *id));
        let page = (area.height() / ROW) as usize;
        let empty = self.table.typed.is_empty();
        let to = if key(Key::ArrowDown) {
            Some(at.map_or(0, |at| (at + 1).min(last)))
        } else if key(Key::ArrowUp) {
            Some(at.map_or(0, |at| at.saturating_sub(1)))
        } else if key(Key::PageDown) {
            Some((at.unwrap_or(0) + page).min(last))
        } else if key(Key::PageUp) {
            Some(at.unwrap_or(0).saturating_sub(page))
        } else if empty && key(Key::Home) {
            Some(0)
        } else if empty && key(Key::End) {
            Some(last)
        } else {
            None
        };
        if let Some(to) = to {
            self.table.lit = Some(self.table.rows[to].id.clone());
            self.still = None;
            let open = self.table.open.as_ref().and_then(|id| self.table.rows.iter().position(|row| row.id == *id)).filter(|open| *open < to);
            let above = to as f32 * ROW + open.map_or(0.0, |_| self.open_height());
            self.scroll = self.scroll.min(above).max(above + ROW - area.height()).max(0.0);
            // Or they'd take the keyboard somewhere else as well.
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            return;
        }
        // A table shakes while someone's typing on it, so the mouse only counts once it has really moved.
        if self.table.lit.is_some()
            && let Some(at) = ctx.input(|i| i.pointer.latest_pos())
            && self.still.get_or_insert(at).distance(at) > 6.0
        {
            (self.table.lit, self.still) = (None, None);
        }
        let is_open = |table: &Table, id: &str| table.open.as_deref() == Some(id);
        if let Some(id) = self.table.lit.clone() {
            // The other way they'd be for the letters.
            let (right, left) = (key(Key::ArrowRight), key(Key::ArrowLeft));
            let turn = key(Key::Enter) || right && !is_open(&self.table, &id) || left && is_open(&self.table, &id);
            if turn {
                return self.open_copy(ctx, &id, area);
            }
        } else if !empty && key(Key::Enter) {
            let id = self.table.rows[0].id.clone();
            if !is_open(&self.table, &id) {
                self.open_copy(ctx, &id, area);
            }
            return;
        }
        let Some(id) = self.table.lit.clone().or_else(|| self.table.open.clone()) else { return };
        if marked {
            return;
        }
        let copy = ctx.input_mut(|i| {
            let before = i.events.len();
            i.events.retain(|event| !matches!(event, egui::Event::Copy));
            i.events.len() < before
        });
        if copy {
            self.take_copy(ctx, &id);
        }
        // With something typed and no line lit it's for the letters.
        if (empty || self.table.lit.is_some()) && deletes(ctx) {
            self.drop_copy(ctx, &id);
        }
    }

    fn open_height(&self) -> f32 {
        self.table.details.iter().find(|details| Some(&details.id) == self.table.open.as_ref()).map_or(0.0, |details| details.card + ABOVE + BELOW)
    }

    fn copy_search(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        ui.painter().rect_filled(rect, round(9.0), CARD);
        glyph(ui.painter(), pos2(rect.left() + 17.0, rect.center().y), Glyph::Search, 15.0, 2.0, QUIET);
        let some = !self.table.typed.is_empty();
        let room = Rect::from_min_max(rect.min + vec2(31.0, 0.0), rect.max - vec2(if some { 28.0 } else { 10.0 }, 0.0));
        let hint = (egui::Atom::custom(egui::IdSalt::new("cursor"), vec2(0.0, 18.0)), egui::RichText::new("Search").font(medium(13.0)).color(QUIET));
        let edit = egui::TextEdit::singleline(&mut self.table.typed).id(typed_box()).frame(egui::Frame::NONE).font(medium(13.0)).hint_text(hint).align(egui::Align2::LEFT_CENTER).char_limit(200);
        // Whatever's typed goes here, unless the Tab key went somewhere else.
        ui.memory_mut(|m| {
            if m.focused().is_none() {
                m.request_focus(typed_box());
            }
        });
        let answer = ui.put(room, edit);
        if answer.changed() {
            self.table.lit = None;
            self.to_top(&ctx);
        }
        if some && parts::cross(ui, pos2(rect.right() - 15.0, rect.center().y), "Clear search") {
            self.clear_typed(&ctx);
        }
    }

    /// Which kind to show, and how many there are of each.
    fn copy_tabs(&mut self, ui: &egui::Ui, corner: Pos2) {
        let (ctx, painter) = (ui.ctx().clone(), ui.painter());
        let many = self.table.many.map(|many| many.to_string());
        let wide = |words: &str, font| cut(painter, words, font, 200.0, TEXT).size().x.ceil();
        let sizes: Vec<(f32, f32)> = Tab::ALL.iter().zip(&many).map(|((_, name), many)| (wide(name, bold(12.5)), wide(many, medium(11.0)) + 10.0)).collect();
        let all: f32 = sizes.iter().map(|(name, many)| name + many + 25.0).sum();
        painter.rect_filled(Rect::from_min_size(corner, vec2(all + 6.0, 30.0)), round(9.0), CARD);
        let mut x = corner.x + 3.0;
        for (((tab, name), many), (long, badge)) in Tab::ALL.into_iter().zip(&many).zip(sizes) {
            let rect = Rect::from_min_size(pos2(x, corner.y + 3.0), vec2(long + badge + 25.0, 24.0));
            x = rect.right();
            let answer = ui.interact(rect, Id::unique(("copies tab", name)), Sense::click());
            answer.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, tab == self.table.tab, name));
            let there = motion::turn(&ctx, answer.id.with("on"), tab == self.table.tab, motion::QUICK);
            if there > 0.0 {
                painter.rect_filled(Rect::from_center_size(rect.center(), rect.size() * (0.8 + 0.2 * there)), round(7.0), Color32::from_rgb(0x3A, 0x3F, 0x43).gamma_multiply(there));
            }
            focused(painter, rect, 7.0, &answer);
            let ink = QUIET.lerp_to_gamma(TEXT, there.max(near(&ctx, &answer)));
            write(painter, pos2(rect.left() + 9.0, rect.center().y), name, bold(12.5), long + 2.0, ink);
            let badge = Rect::from_min_size(pos2(rect.right() - 9.0 - badge, rect.center().y - 8.0), vec2(badge, 16.0));
            painter.rect_filled(badge, round(5.0), white(20));
            parts::write_mid(painter, badge.center(), many, medium(11.0), 60.0, ink);
            if answer.clicked() && tab != self.table.tab {
                self.table.tab = tab;
                self.start_over(&ctx);
            }
        }
    }

    /// Another tab or order: from the top, and none of it moves.
    fn start_over(&mut self, ctx: &egui::Context) {
        (self.table.open, self.table.lit, self.table.gap) = (None, None, None);
        self.table.details.clear();
        self.to_top(ctx);
        motion::begin(ctx, turned());
        self.sound(Sound::Switch);
    }

    /// What the table is on, with a lighter line at its top and bottom.
    fn copy_paper(&self, painter: &Painter, table: Rect, area: Rect) {
        let ends = |top: u8, bottom: u8| CornerRadius { nw: top, ne: top, sw: bottom, se: bottom };
        painter.rect_filled(table, round(13.0), PAPER);
        painter.rect_filled(table.with_max_y(area.top()), ends(13, 0), CARD);
        if !self.table.rows.is_empty() {
            painter.rect_filled(table.with_min_y(area.bottom()), ends(0, 13), CARD);
            painter.hline(table.x_range(), area.bottom(), Stroke::new(1.0, white(18)));
        }
        painter.hline(table.x_range(), area.top(), Stroke::new(1.0, white(18)));
        painter.rect_stroke(table, round(13.0), Stroke::new(1.0, white(18)), StrokeKind::Inside);
    }

    /// The names of the columns. Pressing one sorts by it, and once more turns it round.
    fn copy_heads(&mut self, ui: &egui::Ui, table: Rect) {
        let (ctx, painter) = (ui.ctx().clone(), ui.painter());
        let (y, right) = (table.top() + HEAD / 2.0, table.right());
        for (order, name, from, to) in [(Order::Words, "Copy", table.left() + 14.0, right - KIND), (Order::Kind, "Kind", right - KIND, right - FROM), (Order::From, "From", right - FROM, right - WHEN), (Order::Newest, "Copied", right - WHEN, right - 4.0)] {
            let rect = Rect::from_min_max(pos2(from, table.top()), pos2(to, table.top() + HEAD));
            let answer = press(ui, rect, Id::unique(("copies head", name)), &format!("Sort by {}", name.to_lowercase()));
            let on = order == self.table.order;
            let there = motion::turn(&ctx, answer.id.with("on"), on, motion::QUICK);
            let ink = QUIET.lerp_to_gamma(TEXT, there.max(near(&ctx, &answer)));
            let words = cut(painter, name, medium(12.0), 90.0, ink);
            let end = from + words.size().x;
            parts::write(painter, pos2(from, y), words);
            focused(painter, Rect::from_min_max(pos2(from - 7.0, rect.top() + 4.0), pos2(end + 22.0, rect.bottom() - 4.0)), 6.0, &answer);
            if there > 0.0 {
                let round = motion::turn(&ctx, answer.id.with("round"), self.table.flipped, motion::SMOOTH);
                chevron(painter, pos2(end + 11.0, y), 1.0 - 2.0 * round, ink.gamma_multiply(there));
            }
            if answer.clicked() {
                (self.table.order, self.table.flipped) = (order, on && !self.table.flipped);
                self.start_over(&ctx);
            }
        }
    }

    fn copy_rows(&mut self, ui: &mut egui::Ui, area: Rect) {
        let ctx = ui.ctx().clone();
        // Two can be on the move: one that opens and one that closes.
        let mut opened: Vec<(usize, f32, f32)> = Vec::new();
        let chosen = self.table.open.clone();
        let rows = &self.table.rows;
        self.table.details.retain(|details| {
            let there = motion::turn(&ctx, opening_of(&details.id), chosen.as_ref() == Some(&details.id), motion::SMOOTH);
            let nth = rows.iter().position(|row| row.id == details.id);
            if let Some(nth) = nth.filter(|_| there > 0.0) {
                opened.push((nth, there, details.card + ABOVE + BELOW));
            }
            there > 0.0 || chosen.as_ref() == Some(&details.id)
        });
        let gap = self.table.gap.and_then(|(nth, high)| motion::run(&ctx, gone(), motion::SMOOTH).map(|at| (nth, high * (1.0 - motion::glide(at / motion::SMOOTH)))));
        if gap.is_none() {
            self.table.gap = None;
        }
        let above = |nth: usize| nth as f32 * ROW + opened.iter().filter(|(at, ..)| *at < nth).map(|(_, there, high)| there * high).sum::<f32>() + gap.filter(|(at, _)| *at <= nth).map_or(0.0, |(_, high)| high);
        let all = above(self.table.rows.len());
        let more = (all - area.height()).max(0.0);
        // What it's settling to, or the end couldn't be scrolled to before it's there.
        let rest = (self.table.rows.len() as f32 * ROW + self.open_height() - area.height()).max(0.0);
        let turned_by = if ui.rect_contains_pointer(area) { notches(&ctx) } else { 0.0 };
        let mut turn = turned_by;
        let under = |nth: usize, there: f32, high: f32, scroll: f32| Rect::from_min_size(pos2(area.left(), area.top() + above(nth) + ROW - scroll), vec2(area.width(), high * there));
        let scroll = motion::follow(&ctx, scrolled(), self.scroll, motion::QUICK).min(more);
        // Over a long text the wheel is for that, until its end.
        if turn != 0.0
            && let Some((nth, there, high)) = opened.iter().find(|(nth, ..)| chosen.as_ref() == Some(&self.table.rows[*nth].id)).copied()
            && let Some(details) = self.table.details.iter_mut().find(|details| Some(&details.id) == chosen.as_ref())
            && ui.rect_contains_pointer(card_of(under(nth, there, high, scroll), details.card).intersect(area))
        {
            let long = (details.tall + 2.0 * PAD - details.card).max(0.0);
            let next = (details.scroll - turn * 2.0 * ROW).clamp(0.0, long);
            if next != details.scroll {
                details.scroll = next;
                turn = 0.0;
            }
        }
        self.scroll = (self.scroll - turn * 2.0 * ROW).clamp(0.0, rest.max(if opened.is_empty() { 0.0 } else { more.min(rest) }));
        let faded = motion::run(&ctx, turned(), motion::QUICK).map_or(1.0, |at| motion::glide(at / motion::QUICK));
        let mut part = fade(ui, "copies rows", faded);
        part.set_clip_rect(area.shrink2(vec2(1.0, 0.0)).intersect(ui.clip_rect()));
        let first = (0..self.table.rows.len()).find(|nth| above(nth + 1) > scroll).unwrap_or(0);
        let now = (self.clock)();
        let (mut pressed, mut wanted) = (None, None);
        for nth in first..self.table.rows.len() {
            let top = motion::near(&ctx, area.top() + above(nth) - scroll);
            if top > area.bottom() {
                break;
            }
            let row = self.table.rows[nth].clone();
            let line = Rect::from_min_size(pos2(area.left(), top), vec2(area.width(), ROW));
            let (there, high) = opened.iter().find(|(at, ..)| *at == nth).map_or((0.0, 0.0), |(_, there, high)| (*there, *high));
            // Only what can be seen of it can be pressed.
            let answer = press(&part, line.intersect(area), Id::unique(("copies row", &row.id)), &format!("{}{}", row.words.0, row.words.1));
            let below = Rect::from_min_size(line.left_bottom(), vec2(line.width(), high * there));
            let painter = part.painter().clone();
            if there > 0.0 {
                painter.rect_filled(line.union(below), 0.0, white(11).gamma_multiply(there));
            }
            let lit = motion::turn(&ctx, answer.id.with("lit"), self.table.lit.as_ref() == Some(&row.id) || self.table.lit.is_none() && answer.hovered() || answer.has_focus(), motion::QUICK);
            self.copy_line(&painter, line, &row, there, lit, now);
            focused(&painter, line.shrink(2.0), 7.0, &answer);
            if there > 0.0 {
                let mut inside = fade(&part, &format!("under {}", row.id), there);
                inside.set_clip_rect(below.intersect(part.clip_rect()));
                let button = self.copy_details(&mut inside, Rect::from_min_size(below.min, vec2(below.width(), high)), &row, chosen.as_ref() == Some(&row.id), now);
                wanted = wanted.or(button.map(|button| (button, row.clone())));
            }
            painter.hline(line.x_range(), below.bottom() - 0.5, Stroke::new(1.0, white(13)));
            if answer.clicked() {
                pressed = Some(row.id.clone());
            }
        }
        self.copy_bar(ui, area, all, more, scroll);
        // Not before they're all drawn: without this one the list is shorter.
        match wanted {
            Some((Button::Take, row)) => self.take_copy(&ctx, &row.id),
            Some((Button::Pin, row)) => self.pin_copy(&ctx, &row.id, !row.pinned),
            Some((Button::Bin, row)) => self.drop_copy(&ctx, &row.id),
            None => {}
        }
        if let Some(id) = pressed {
            self.table.lit = None;
            self.open_copy(&ctx, &id, area);
            // Back to typing, if it was the mouse.
            if ctx.input(|i| i.pointer.any_released()) {
                ctx.memory_mut(|m| m.request_focus(typed_box()));
            }
        }
    }

    /// Where in the list it is. It can be dragged, as this list may be long.
    fn copy_bar(&mut self, ui: &egui::Ui, area: Rect, all: f32, more: f32, scroll: f32) {
        if more <= 0.0 {
            return;
        }
        let ctx = ui.ctx();
        let track = Rect::from_min_max(pos2(area.right() - 7.0, area.top() + 5.0), pos2(area.right() - 3.0, area.bottom() - 5.0));
        let long = (track.height() * area.height() / all).max(28.0);
        let room = track.height() - long;
        let answer = ui.interact(track.expand2(vec2(3.0, 0.0)), Id::unique("copies bar"), Sense::click_and_drag());
        let held = Id::unique("copies bar held");
        if let Some(at) = answer.interact_pointer_pos().filter(|_| answer.is_pointer_button_down_on()) {
            let top = track.top() + room * scroll / more;
            // By where it was taken hold of, or by its middle if that was beside it.
            let grip = ctx.data(|d| d.get_temp::<f32>(held)).unwrap_or(if (top..top + long).contains(&at.y) { at.y - top } else { long / 2.0 });
            ctx.data_mut(|d| d.insert_temp(held, grip));
            self.scroll = ((at.y - grip - track.top()) / room.max(1.0) * more).clamp(0.0, more);
            motion::jump(ctx, scrolled(), self.scroll);
        } else {
            ctx.data_mut(|d| d.remove::<f32>(held));
        }
        let lit = motion::turn(ctx, answer.id.with("near"), answer.hovered() || answer.is_pointer_button_down_on(), motion::QUICK);
        let wide = 3.0 + lit;
        let bar = Rect::from_min_size(pos2(track.right() - wide, track.top() + room * (scroll / more).min(1.0)), vec2(wide, long));
        ui.painter().rect_filled(bar, round(2.0), white((46.0 + 44.0 * lit) as u8));
    }

    fn copy_line(&mut self, painter: &Painter, line: Rect, row: &Row, open: f32, lit: f32, now: u64) {
        let y = line.center().y;
        painter.rect_filled(line, 0.0, white(12).gamma_multiply(lit * (1.0 - open)));
        chevron(painter, pos2(line.left() + 17.0, y), open, QUIET.lerp_to_gamma(TEXT, lit.max(open)));
        let mut x = line.left() + WORDS;
        // A picture or a colour is itself. Nothing else gets a drawing.
        let spot = Rect::from_center_size(pos2(x + 13.0, y), vec2(26.0, 20.0));
        if row.kind == "Image" {
            match self.thumb(painter.ctx(), &row.id) {
                Some(thumb) => drop(painter.add(RectShape::filled(spot, round(5.0), Color32::WHITE).with_texture(thumb.id(), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))))),
                None => drop(painter.rect_filled(spot, round(5.0), white(20))),
            }
            x = spot.right() + 9.0;
        } else if let Some(colour) = row.colour {
            painter.rect(spot, round(5.0), colour, Stroke::new(1.0, white(30)), StrokeKind::Inside);
            x = spot.right() + 9.0;
        }
        let end = line.right() - KIND - 12.0 - if row.pinned { 20.0 } else { 0.0 };
        let mut job = egui::text::LayoutJob::default();
        for (words, font, ink) in [(&row.words.0, bold(13.0), TEXT), (&row.words.1, medium(13.0), QUIET)] {
            job.append(words, 0.0, egui::TextFormat::simple(font, ink));
        }
        job.break_on_newline = false;
        job.wrap = egui::text::TextWrapping::truncate_at_width(end - x);
        let words = painter.layout_job(job);
        let after = x + words.size().x;
        parts::write(painter, pos2(x, y), words);
        if row.pinned {
            let pop = motion::run(painter.ctx(), Id::unique(("copy pinned", row.id.as_str())), motion::SMOOTH).map_or(1.0, |gone| 1.0 + 0.4 * (std::f32::consts::PI * motion::ease(gone / motion::SMOOTH)).sin());
            pin(painter, pos2(after + 13.0, y), true, AMBER, 0.85 * pop);
        }
        let ink = ink_of(row.kind);
        label(painter, pos2(line.right() - KIND, y), row.kind, ink, ink.gamma_multiply(0.14));
        write(painter, pos2(line.right() - FROM, y), &row.from, medium(13.0), FROM - WHEN - 12.0, TEXT.gamma_multiply(0.8));
        let local = (self.local)(row.at);
        label(painter, pos2(line.right() - WHEN, y), &day(&local, now, self.local), TEXT.gamma_multiply(0.88), white(18));
        // The hour says nothing about long ago, and the day alone could be this year's.
        let then = if now.saturating_sub(row.at) < 300 * DAY { local.time } else { local.year.to_string() };
        write_to(painter, pos2(line.right() - END, y), &then, medium(12.0), 60.0, QUIET);
    }

    /// The very small one in front of a picture's line.
    fn thumb(&mut self, ctx: &egui::Context, id: &str) -> Option<TextureHandle> {
        if let Some(there) = self.table.thumbs.get(id) {
            return there.clone();
        }
        let small = self.keep(|keeper| keeper.picture(id, true)).flatten().and_then(|png| shapes::picture(&png));
        let made = small.map(|small| {
            let (wide, high) = small.dimensions();
            // As much of its middle as fills that shape.
            let part = (wide.min(high * 13 / 10).max(1), high.min(wide * 10 / 13).max(1));
            let to = (vec2(26.0, 20.0) * ctx.pixels_per_point()).round();
            let tiny = shapes::smaller(&small, ((wide - part.0) / 2, (high - part.1) / 2, part.0, part.1), (to.x as u32, to.y as u32));
            ctx.load_texture("thumb", egui::ColorImage::from_rgba_unmultiplied([to.x as usize, to.y as usize], tiny.as_raw()), egui::TextureOptions::LINEAR)
        });
        self.table.thumbs.insert(id.to_owned(), made.clone());
        made
    }

    /// What's under a line that's open. While it closes nothing in it can be pressed.
    fn copy_details(&mut self, ui: &mut egui::Ui, room: Rect, row: &Row, live: bool, now: u64) -> Option<Button> {
        let ctx = ui.ctx().clone();
        let at = self.table.details.iter().position(|details| details.id == row.id)?;
        let mut details = self.table.details.swap_remove(at);
        if let Some(sharp) = details.sharp.as_ref().and_then(|sharp| sharp.try_recv().ok()) {
            let dots = egui::ColorImage::from_rgba_unmultiplied([sharp.width() as usize, sharp.height() as usize], sharp.as_raw());
            details.texture = Some(ctx.load_texture("copy", dots, egui::TextureOptions::LINEAR));
            details.sharp = None;
        }
        let card = card_of(room, details.card);
        let beside = Rect::from_min_max(pos2(card.right() + GAP, card.top()), pos2(room.right() - END, card.bottom()));
        self.copy_whole(ui, card, &mut details);
        let button = |id: &str, rect: Rect, says: &str| ui.interact(rect, Id::unique(("copies", id, row.id.as_str())), if live { Sense::click() } else { Sense::hover() }).tap(says);

        let kept = if row.pinned || self.prefs.days == 0 && !self.prefs.clear_restart && !self.prefs.clear_after {
            ("Kept", "Always".to_owned())
        } else if self.prefs.clear_after {
            ("Kept until", "Clips quits".into())
        } else if self.prefs.clear_restart {
            ("Kept until", "Next restart".into())
        } else {
            ("Kept until", day(&(self.local)(row.fresh + self.prefs.days * DAY), now, self.local))
        };
        let facts: Vec<(&str, String)> = details.facts.iter().cloned().chain([kept]).collect();
        let many = facts.len() + usize::from(details.address.is_some());
        let sheet = Rect::from_min_size(beside.min, vec2(beside.width(), many as f32 * FACT + 6.0));
        ui.painter().rect_filled(sheet, round(11.0), SPOT);
        let line = |nth: usize| Rect::from_min_size(sheet.min + vec2(0.0, 3.0 + nth as f32 * FACT), vec2(sheet.width(), FACT));
        for nth in 1..many {
            ui.painter().hline(sheet.left() + 13.0..=sheet.right() - 13.0, line(nth).top(), Stroke::new(1.0, white(15)));
        }
        for (nth, (what, value)) in facts.iter().enumerate() {
            write(ui.painter(), line(nth).left_center() + vec2(13.0, 0.0), what, medium(13.0), 90.0, TEXT.gamma_multiply(0.8));
            write_to(ui.painter(), line(nth).right_center() - vec2(13.0, 0.0), value, medium(13.0), 110.0, TEXT);
        }
        if let Some(address) = &details.address {
            let rect = line(facts.len());
            let answer = button("browse", rect, "Open in browser");
            let lit = near(&ctx, &answer);
            glow(ui.painter(), rect.shrink2(vec2(3.0, 1.5)), 9, white(14), lit);
            focused(ui.painter(), rect.shrink2(vec2(3.0, 1.5)), 9.0, &answer);
            write(ui.painter(), rect.left_center() + vec2(13.0, 0.0), "Open in browser", medium(13.0), 140.0, TEXT);
            glyph(ui.painter(), rect.right_center() - vec2(20.0, 0.0), Glyph::Out, 15.0, 1.9, QUIET.lerp_to_gamma(TEXT, lit));
            if answer.clicked() {
                (self.browse)(address);
                self.sound(Sound::Pick);
            }
        }

        // Copy, pin and bin.
        let place = Rect::from_min_max(pos2(beside.left(), beside.bottom() - BUTTON), beside.max);
        let take = place.with_max_x(place.right() - 2.0 * (BUTTON + 8.0));
        let answer = button("take", take, "Copy");
        let lit = near(&ctx, &answer);
        let down = motion::turn(&ctx, answer.id.with("down"), answer.is_pointer_button_down_on(), 0.08);
        let done = motion::turn(&ctx, answer.id.with("done"), motion::run(&ctx, copied_of(&row.id), 1.4).is_some(), motion::QUICK);
        let painter = ui.painter().clone();
        painter.rect_filled(take.shrink(down), round(BUTTON / 2.0), BLUE.lerp_to_gamma(Color32::from_rgb(0x55, 0x93, 0xF5), lit).lerp_to_gamma(GREEN, done));
        if answer.has_focus() {
            painter.rect_stroke(take.expand(2.0), round(BUTTON / 2.0 + 2.0), Stroke::new(1.5, TEXT), StrokeKind::Inside);
        }
        for (words, tick, there) in [("Copy", false, 1.0 - done), ("Copied", true, done)].into_iter().filter(|(.., there)| *there > 0.0) {
            let ink = Color32::WHITE.gamma_multiply(there);
            let words = cut(&painter, words, bold(13.0), take.width(), ink);
            let left = motion::near(&ctx, take.center().x - (words.size().x + 21.0) / 2.0);
            if tick {
                draw(&painter, pos2(left + 7.0, take.center().y), Icon::Tick, 15.0, 2.0, ink);
            } else {
                glyph(&painter, pos2(left + 7.0, take.center().y), Glyph::Copy, 15.0, 1.9, ink);
            }
            parts::write(&painter, pos2(left + 21.0, take.center().y), words);
        }
        let ring = |answer: &egui::Response, rect: Rect| {
            let lit = near(&ctx, answer);
            painter.circle_filled(rect.center(), BUTTON / 2.0, white((28.0 + 14.0 * lit) as u8));
            focused(&painter, rect, BUTTON / 2.0, answer);
            lit
        };
        let bin = Rect::from_min_size(pos2(place.right() - BUTTON, place.top()), Vec2::splat(BUTTON));
        let tack = bin.translate(vec2(-BUTTON - 8.0, 0.0));
        let pinned = button("pin", tack, if row.pinned { "Unpin" } else { "Pin" });
        ring(&pinned, tack);
        pin(&painter, tack.center(), row.pinned, if row.pinned { AMBER } else { TEXT }, 1.0);
        let dropped = button("bin", bin, "Delete");
        ring(&dropped, bin);
        glyph(&painter, bin.center(), Glyph::Bin, 17.0, 1.8, WARM);

        self.table.details.push(details);
        [(answer, Button::Take), (pinned, Button::Pin), (dropped, Button::Bin)].into_iter().find_map(|(answer, button)| answer.clicked().then_some(button))
    }

    /// The copy itself: its picture, its colour or all of its words.
    fn copy_whole(&mut self, ui: &mut egui::Ui, card: Rect, details: &mut Details) {
        let ctx = ui.ctx().clone();
        if let Some(real) = details.picture {
            ui.painter().rect_filled(card, round(11.0), SPOT);
            let texture = details.texture.clone().or_else(|| self.texture(&ctx, &details.id));
            return opened::whole_picture(ui.painter(), card, 11, texture.as_ref(), real);
        }
        if let Some(colour) = details.colour {
            ui.painter().rect_filled(card, round(11.0), SPOT);
            ui.painter().rect(card, round(11.0), colour, Stroke::new(1.0, white(30)), StrokeKind::Inside);
            return;
        }
        ui.painter().rect_filled(card, round(11.0), SPOT);
        if details.few {
            let galley = ui.painter().layout_job(few_words(&details.words, card.width() - 2.0 * PAD));
            let top = motion::near(&ctx, card.center().y - galley.size().y / 2.0);
            ui.painter().galley(pos2(card.center().x, top), galley, TEXT);
            return;
        }
        let more = (details.tall + 2.0 * PAD - card.height()).max(0.0);
        details.scroll = details.scroll.clamp(0.0, more);
        let scroll = motion::near(&ctx, motion::follow(&ctx, Id::unique(("copy scroll", details.id.as_str())), details.scroll, motion::QUICK).min(more));
        let painter = ui.painter().with_clip_rect(card.shrink2(vec2(0.0, 1.0)).intersect(ui.clip_rect()));
        let galley = painter.layout_job(words_job(&details.words, card.width() - 2.0 * PAD));
        painter.galley(pos2(card.left() + PAD, card.top() + PAD - scroll), galley, TEXT);
        if more <= 0.0 {
            return;
        }
        let clear = SPOT.gamma_multiply(0.0);
        for (part, on, inks) in [(card.with_max_y(card.top() + 18.0), scroll, (SPOT, clear)), (card.with_min_y(card.bottom() - 18.0), more - scroll, (clear, SPOT))] {
            let there = (on / 12.0).clamp(0.0, 1.0);
            fade_out(&painter, part.shrink2(vec2(9.0, 0.0)), inks.0.gamma_multiply(there), inks.1.gamma_multiply(there));
        }
        let (room, long) = (card.height() - 16.0, ((card.height() - 16.0) * card.height() / (card.height() + more)).max(20.0));
        ui.painter().rect_filled(Rect::from_min_size(pos2(card.right() - 6.5, card.top() + 8.0 + (room - long) * scroll / more), vec2(3.0, long)), round(2.0), white(46));
    }

    /// How many are shown, and what they take.
    fn copy_sum(&self, painter: &Painter, table: Rect) {
        let y = table.bottom() - SUM / 2.0;
        write(painter, pos2(table.left() + 14.0, y), &copies(self.table.rows.len()), bold(13.0), 200.0, TEXT);
        write_to(painter, pos2(table.right() - END, y), &size(self.table.rows.iter().map(|row| row.bytes).sum::<u64>().max(1)), bold(13.0), 100.0, TEXT);
    }

    /// Nothing in the table: there's always something to press.
    fn no_copies(&mut self, ui: &egui::Ui, area: Rect) {
        let searched = !self.table.typed.is_empty();
        let words = match self.table.tab {
            _ if searched => "Nothing found",
            Tab::All => history::NOTHING,
            Tab::Text => "No text yet",
            Tab::Links => "No links yet",
            Tab::Images => "No images yet",
            Tab::Files => "No files yet",
            Tab::Pinned => "Nothing pinned yet",
        };
        let (what, colour) = if searched { ("Clear search", parts::CHOSEN) } else if self.table.tab != Tab::All { ("Show all", BLUE) } else if self.prefs.paused { ("Resume", parts::ORANGE) } else { ("Add an example", BLUE) };
        if history::empty_page(ui, area, words, if words == history::NOTHING { history::HERE } else { "" }, colour, !searched, &[(what, parts::Kind::Quiet)]).is_none() {
            return;
        }
        match what {
            "Clear search" => self.table.typed.zeroize(),
            "Show all" => self.table.tab = Tab::All,
            "Resume" => self.pause(false),
            _ => self.add_example(),
        }
        self.start_over(ui.ctx());
    }
}

/// How high a line of only a few words is.
const FEW: f32 = 25.0;

/// The same words, larger and in the middle.
fn few_words(whole: &Whole, wide: f32) -> egui::text::LayoutJob {
    let mut job = words_job(whole, wide);
    for section in &mut job.sections {
        section.format.font_id = medium(17.0);
        section.format.line_height = Some(FEW);
    }
    job.halign = egui::Align::Center;
    job
}

/// Where the copy itself is, in what's under its line.
fn card_of(under: Rect, high: f32) -> Rect {
    Rect::from_min_size(under.min + vec2(WORDS, ABOVE), vec2(inside_width(under), high))
}

fn inside_width(area: Rect) -> f32 {
    area.width() - WORDS - GAP - BESIDE - END
}

/// Says what it is to whoever can't see it.
trait Says {
    fn tap(self, says: &str) -> Self;
}

impl Says for egui::Response {
    fn tap(self, says: &str) -> Self {
        self.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, says));
        self
    }
}
