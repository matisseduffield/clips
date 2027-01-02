//! The history: its kinds as the title, everything that was copied, and a bar of glass to search with, which the list goes on under.

use super::{parts::*, settings::Section, *};
use clips::clip::ago;
use popup::look::{AMBER, GREEN, PANEL};

/// How many colours are kept of a picture, across and down, for what's seen of it through the bar.
const TONES: (usize, usize) = (9, 4);

/// The title, down to where the list starts.
const TITLE: f32 = 48.0;
/// The bar to search with, and how far it is from the popup's edges.
const SEARCH: f32 = 36.0;
const EDGE: f32 = 10.0;
/// Everything but the list.
const AROUND: f32 = TITLE + MARGIN + SEARCH + EDGE;
/// Pictures, in the list and in the grid.
const PICTURE: f32 = 96.0;
/// The list is never lower than what its empty page needs.
const LEAST: f32 = 4.0 * OPTION + 20.0;
/// The line under the list: paused, or something that went wrong.
const NOTE: f32 = 36.0;
/// Words to press. The usual blue is too dark for letters.
const LINK: Color32 = Color32::from_rgb(0x6F, 0xA3, 0xF5);
/// The page for a history that can't be opened.
const BROKEN: f32 = 212.0;

pub(super) fn search_box() -> Id {
    Id::unique("search")
}

fn shifted() -> Id {
    Id::unique("shifted")
}

/// A copy that was somewhere else, or partly there, when the list changed.
#[derive(Clone, Copy)]
struct From {
    /// In the list, wherever that is scrolled to.
    place: Rect,
    there: f32,
}

/// How the list goes from what it was to what it is.
#[derive(Default)]
pub(super) struct Shift {
    from: HashMap<String, From>,
    /// What was in view and isn't in the list any more, or has gone past others in it.
    gone: Vec<(Shown, From)>,
    /// Another kind was chosen, so nothing moves: one list turns into the other.
    kind: bool,
    fresh: bool,
    /// How far along it was when it was last drawn.
    at: f32,
}

impl Shift {
    fn place(&self, id: &str, to: Rect) -> (Rect, f32) {
        let Some(from) = self.from.get(id) else { return (to, 1.0) };
        let on = motion::glide(self.at);
        let corner = from.place.min + (to.min - from.place.min) * on;
        // What comes lets what goes get out of the way first.
        let there = if from.there < 1.0 { from.there + (1.0 - from.there) * ((self.at - 0.2) / 0.8).max(0.0) } else { 1.0 };
        (Rect::from_min_size(corner, to.size()), there)
    }

    #[cfg(test)]
    pub(super) fn gone_for_tests(&self) -> usize {
        self.gone.len() + self.from.len()
    }

    fn left(&self, from: From) -> f32 {
        from.there * (1.0 - self.at / 0.6).max(0.0)
    }
}

/// How high a picture is among the other copies. Wider it's higher too, or only a stripe of it could be seen.
fn strip() -> f32 {
    (PICTURE + 0.2 * (pull::wide() - WIDTH)).round()
}

/// How many images are side by side.
pub(super) fn columns() -> usize {
    ((inside() + MARGIN) / (140.0 + MARGIN)) as usize
}

/// Where everything goes, from the top of the list, and how high it is altogether. Text rows touch, as their highlight fills them.
/// Around pictures there's as much room as between everything else.
fn places(shown: &[Shown], grid: bool) -> (Vec<Rect>, f32) {
    places_with(shown, grid, strip())
}

/// The same with pictures this high.
fn places_with(shown: &[Shown], grid: bool, strip: f32) -> (Vec<Rect>, f32) {
    let (mut all, mut y) = (Vec::with_capacity(shown.len()), 0.0);
    if grid {
        let many = columns();
        let wide = (inside() - MARGIN * (many - 1) as f32) / many as f32;
        for at in 0..shown.len() {
            let corner = pos2((at % many) as f32 * (wide + MARGIN), (at / many) as f32 * (PICTURE + MARGIN));
            all.push(Rect::from_min_size(corner, vec2(wide, PICTURE)));
        }
        return (all.clone(), all.last().map_or(0.0, |last| last.bottom()));
    }
    let picture = |at: usize| matches!(shown[at].face, Face::Picture { .. });
    for at in 0..shown.len() {
        if at > 0 {
            y += match (picture(at - 1), picture(at)) {
                (true, true) => MARGIN,
                (false, false) => 0.0,
                _ => MARGIN / 2.0,
            };
        }
        let high = if picture(at) { strip } else { OPTION };
        all.push(Rect::from_min_size(pos2(0.0, y), vec2(inside(), high)));
        y += high;
    }
    (all, y)
}

/// The one under it, with that many side by side. The last row may have one image, and that one is under both of those above it.
pub(super) fn below(at: usize, last: usize, step: usize) -> usize {
    if at + step <= last { at + step } else if at / step < last / step { last } else { at }
}

/// The mouse may move this far before it counts.
const SHAKE: f32 = 6.0;

impl App {
    /// From the list as it's seen now to this one.
    pub(super) fn shift_to(&self, next: &[Shown], was: Filter, is: Filter) -> Shift {
        let kind = was != is;
        let view = Rect::from_min_size(pos2(0.0, self.scroll), vec2(inside(), self.high));
        let old = places(&self.shown, was == Filter::Images).0;
        let now: Vec<From> = self.shown.iter().zip(&old).map(|(shown, place)| self.shift.place(&shown.id, *place)).map(|(place, there)| From { place, there }).collect();
        let mut gone: Vec<(Shown, From)> = self.shift.gone.iter().map(|(shown, from)| (shown.clone(), From { there: self.shift.left(*from), ..*from })).filter(|(_, from)| from.there > 0.0).collect();
        let mut leave = |at: usize| {
            if now[at].place.intersects(view) {
                gone.push((self.shown[at].clone(), now[at]));
            }
        };
        let new = places(next, is == Filter::Images).0;
        let mut from = HashMap::new();
        if kind {
            (0..self.shown.len()).for_each(&mut leave);
            for (shown, place) in next.iter().zip(new) {
                from.insert(shown.id.clone(), From { place, there: 0.0 });
            }
        } else {
            let before: HashMap<&str, usize> = self.shown.iter().enumerate().map(|(at, shown)| (shown.id.as_str(), at)).collect();
            let after: std::collections::HashSet<&str> = next.iter().map(|shown| shown.id.as_str()).collect();
            // The order of those that are in both, before and after.
            let stay: HashMap<&str, usize> = self.shown.iter().map(|shown| shown.id.as_str()).filter(|id| after.contains(id)).enumerate().map(|(at, id)| (id, at)).collect();
            (0..self.shown.len()).filter(|at| !after.contains(self.shown[*at].id.as_str())).for_each(&mut leave);
            // One that moves up pushes the others down by one each, and the other way round. If only two change places, it's the one
            // that goes up.
            let up = next.iter().filter_map(|shown| stay.get(shown.id.as_str())).enumerate().filter(|(rank, was)| **was == rank + 1).count();
            let mut rank = 0;
            for (shown, place) in next.iter().zip(new) {
                let id = shown.id.as_str();
                let above = From { place: place.translate(vec2(0.0, -OPTION / 2.0)), there: 0.0 };
                let at = stay.get(id).map(|was| {
                    let jumped = was.abs_diff(rank) > 1 || *was == rank + 1 && up == 1;
                    rank += 1;
                    (before[id], jumped)
                });
                let start = match at {
                    Some((at, false)) => now[at],
                    // Going past the others it would be written over them, so it goes here and comes there.
                    Some((at, true)) => {
                        leave(at);
                        above
                    }
                    None => above,
                };
                from.insert(id.to_owned(), start);
            }
        }
        Shift { from, gone, kind, fresh: true, at: 0.0 }
    }

    /// The list is as high as the whole history needs, and stays so while it's searched.
    pub(super) fn settle_height(&mut self) {
        let rest = AROUND + MARGIN + NOTE;
        // Whatever it was pulled to: a side that's pulled changes nothing about how high it is.
        let (places, all) = places_with(&self.shown, false, PICTURE);
        let wish = all.clamp(LEAST, self.prefs.height.rows() * OPTION);
        self.high = wish.min((self.tall - rest).max(2.0 * OPTION));
        // A sliver of the next row says nothing and looks like a gap, so it ends with the last whole one. Half a picture is fine.
        if let Some(whole) = places.iter().map(Rect::bottom).filter(|end| *end <= self.high).last()
            && all > self.high
            && self.high - whole < OPTION
        {
            self.high = whole;
        }
        self.itself = self.high;
        let all = places_with(&self.shown, false, strip()).1;
        if pull::is_high() {
            // Another kind that's chosen may have less in it, and the popup stays as it is then.
            self.most = all.max(if pull::busy() { self.most } else { 0.0 }).max(self.high);
            self.high = pull::high(AROUND + self.itself, AROUND + self.most) - AROUND;
        } else if !pull::busy() || self.most < all {
            self.most = all.max(self.high);
        }
        platform::wish(AROUND + wish.max(self.high));
    }

    /// How small and how big the popup can be pulled: until all there is can be seen.
    pub(super) fn limits(&self) -> Limits {
        let more = if self.noted() { MARGIN + NOTE } else { 0.0 };
        Limits { least: vec2(WIDTH, AROUND + self.itself + more), most: vec2(WIDEST, AROUND + self.most + more) }
    }

    fn noted(&self) -> bool {
        // An empty history says it by itself.
        self.note.is_some() || self.missed.is_some() || self.prefs.paused && !(self.shown.is_empty() && self.search.is_empty() && self.filter == Filter::All)
    }

    /// Images have a meter under them, unless something has to be said there.
    fn metered(&self) -> bool {
        self.filter == Filter::Images && self.room.is_some() && !self.noted()
    }

    /// The meter takes its place from the list, so that the popup stays as it is when another kind is chosen.
    fn list_high(&self) -> f32 {
        self.high - if self.metered() { MARGIN + NOTE } else { 0.0 }
    }

    pub(super) fn history_high(&self) -> f32 {
        if self.broken.is_some() {
            return BROKEN;
        }
        AROUND + self.high + if self.noted() { MARGIN + NOTE } else { 0.0 }
    }

    pub(super) fn draw_history(&mut self, ui: &mut egui::Ui, sheet: Rect) {
        if let Some(why) = self.broken.clone() {
            return self.draw_broken(ui, sheet, &why);
        }
        let how = enter_as(ui.ctx());
        let enter = self.keys(ui.ctx());
        let on = Filter::ALL.iter().position(|filter| *filter == self.filter).unwrap_or(0);
        // The words start where those of the copies do, and the gear ends where their times do.
        let title = Rect::from_min_size(sheet.min + vec2(MARGIN + 10.0, 0.0), vec2(inside() - 20.0, TITLE));
        if let Some(at) = titles(ui, title, &Filter::ALL.map(Filter::name), on) {
            self.sort_by(ui.ctx(), Filter::ALL[at]);
        }
        if gear(ui, title.right_center() - vec2(8.0, 0.0)) {
            let tab = self.filter.into();
            self.open_settings(ui.ctx(), Section::Copies);
            self.table.tab = tab;
            return;
        }
        let bar = bar(sheet);
        self.refresh();
        let list = Rect::from_min_size(sheet.min + vec2(MARGIN, TITLE), vec2(inside(), self.list_high()));
        // Something lies between the list and the bar.
        let ends = self.noted() || self.metered();
        if std::mem::take(&mut self.shift.fresh) {
            motion::begin(ui.ctx(), shifted());
        }
        let long = if self.shift.kind { motion::QUICK } else { motion::SMOOTH };
        match motion::run(ui.ctx(), shifted(), long) {
            Some(gone) => self.shift.at = gone / long,
            None => self.shift = Shift::default(),
        }
        // Between the list and the bar the next row is on its way under it.
        let view = if ends { list } else { list.with_max_y(bar.top()) };
        self.leftovers(ui, view, list);
        if self.shown.is_empty() {
            let there = if self.shift.gone.is_empty() { 1.0 } else { motion::glide(self.shift.at) };
            ui.scope(|ui| {
                ui.multiply_opacity(there);
                self.nothing(ui, list);
            });
        } else {
            self.list(ui, sheet, view, list, how);
        }
        if !ends {
            let end = Rect::from_min_max(pos2(sheet.left() + 1.0, list.bottom() - 6.0), pos2(sheet.right() - 7.0, bar.top()));
            fade(ui.painter(), end, PANEL.gamma_multiply(0.0), PANEL);
        }
        if self.scroll > 0.0 {
            // Under the title it goes softly as well.
            fade(ui.painter(), Rect::from_min_size(list.min - vec2(0.0, 1.0), vec2(inside(), 16.0)), PANEL, PANEL.gamma_multiply(0.0));
        }
        let blurs = self.behind_glass(ui.ctx(), ui.painter(), bar, list);
        self.search_field(ui, bar, &blurs);
        // What was typed in the same moment has only got to the box now.
        if enter {
            self.refresh();
            return self.enter(how);
        }
        let under = Rect::from_min_size(list.left_bottom() + vec2(0.0, MARGIN), vec2(inside(), NOTE));
        if self.noted() {
            self.draw_note(ui, under);
        } else if self.metered() {
            self.draw_meter(ui, under);
        }
    }

    pub(super) fn sort_by(&mut self, ctx: &egui::Context, filter: Filter) {
        self.filter = filter;
        // What was in view fades where it is.
        self.refresh();
        for (_, from) in &mut self.shift.gone {
            from.place = from.place.translate(vec2(0.0, -self.scroll));
        }
        self.to_top(ctx);
    }

    /// With something typed, Enter takes the first that was found. Opened by keys it takes the first in any case, also once the mouse
    /// has moved.
    fn enter(&mut self, how: As) {
        let first = (!self.search.is_empty() || self.front.is_some()).then_some(0);
        if let Some(id) = self.chosen.or(first).and_then(|at| self.shown.get(at)).map(|shown| shown.id.clone()) {
            self.take(id, how);
        }
    }

    pub(super) fn bring_into_view(&mut self, at: usize) {
        let place = places(&self.shown, self.filter == Filter::Images).0[at];
        self.scroll = self.scroll.min(place.top()).max(place.bottom() - self.list_high()).max(0.0);
    }

    /// The arrows go through the list while the search box keeps the keyboard, and so do Page Up, Page Down, Home and End. Delete deletes
    /// the one they're on, and Enter takes it: whether that was pressed is given back, as what's typed in the same moment comes first. If
    /// the Tab key went somewhere else, both are for whatever is there.
    fn keys(&mut self, ctx: &egui::Context) -> bool {
        let key = |key| ctx.input_mut(|i| i.consume_key(Default::default(), key));
        let (down, up) = (key(Key::ArrowDown), key(Key::ArrowUp));
        let grid = self.filter == Filter::Images;
        // Until one is chosen, these two are for the letters.
        let (right, left) = if grid && self.chosen.is_some() { (key(Key::ArrowRight), key(Key::ArrowLeft)) } else { (false, false) };
        let typing = ctx.memory(|m| m.focused()).is_none_or(|on| on == search_box());
        let enter = typing && key(Key::Enter);
        // The other way they'd be for the letters.
        let open = typing && !grid && self.chosen.is_some() && key(Key::ArrowRight);
        // With letters marked in the search box it's for those.
        let marked = !self.search.is_empty() && egui::text_edit::TextEditState::load(ctx, search_box()).and_then(|box_| box_.cursor.char_range()).is_some_and(|range| !range.is_empty());
        let delete = typing && self.chosen.is_some() && !marked && deletes(ctx);
        let page = if key(Key::PageDown) { Some(true) } else if key(Key::PageUp) { Some(false) } else { None };
        // With something typed these two are for the letters.
        let end = if !self.search.is_empty() { None } else if key(Key::End) { Some(true) } else if key(Key::Home) { Some(false) } else { None };
        if self.shown.is_empty() {
            return enter;
        }
        let step = if grid && (down || up) { columns() } else { 1 };
        if down || up || right || left || page.is_some() || end.is_some() {
            let last = self.shown.len() - 1;
            let to = match (self.chosen, page, end) {
                (_, _, Some(far)) => if far { last } else { 0 },
                (at, Some(on), _) => self.page_from(at.unwrap_or(0), on),
                (None, ..) => 0,
                (Some(at), ..) if down => below(at, last, step),
                (Some(at), ..) if right => (at + 1).min(last),
                (Some(at), ..) => if at >= step { at - step } else { at },
            };
            (self.by_hand, self.still) = (true, None);
            self.chosen = Some(to);
            self.bring_into_view(to);
            // Or they'd take the keyboard somewhere else as well.
            ctx.memory_mut(|m| {
                m.move_focus(egui::FocusDirection::None);
                if !typing {
                    m.request_focus(search_box());
                }
            });
        }
        if open && let Some(at) = self.chosen {
            self.look_at(ctx, at);
            return false;
        }
        if delete && let Some(at) = self.chosen {
            let (id, now) = (self.shown[at].id.clone(), (self.clock)());
            self.attempt(|keeper| keeper.delete(&id, now));
            self.sound(Sound::Delete);
            self.refresh();
            // On to the next one, which has its place now.
            self.chosen = self.chosen.or(Some(at).filter(|at| *at < self.shown.len()));
        }
        // A table shakes while someone's typing on it, so the mouse only counts once it has really moved.
        if self.chosen.is_some()
            && let Some(at) = ctx.input(|i| i.pointer.latest_pos())
            && self.still.get_or_insert(at).distance(at) > SHAKE
        {
            (self.chosen, self.still) = (None, None);
        }
        enter
    }

    /// As far as what's in view goes, and always at least one row.
    fn page_from(&self, at: usize, on: bool) -> usize {
        let grid = self.filter == Filter::Images;
        let places = places(&self.shown, grid).0;
        let (last, step) = (places.len() - 1, if grid { columns() } else { 1 });
        let high = self.list_high();
        let fits = |to: &usize| if on { places[*to].bottom() - places[at].top() <= high } else { places[at].bottom() - places[*to].top() <= high };
        // In the same column of the images.
        if on {
            let far = (at..=last).step_by(step).take_while(fits).last().unwrap_or(at);
            far.max(below(at, last, step))
        } else {
            let far = (0..=at).rev().step_by(step).take_while(fits).last().unwrap_or(at);
            far.min(if at >= step { at - step } else { at })
        }
    }

    /// What the list has under the bar, without its edges.
    fn behind_glass(&self, ctx: &egui::Context, painter: &egui::Painter, bar: Rect, list: Rect) -> Vec<Blur> {
        const ROWS: usize = TONES.1;
        let mut all = Vec::new();
        if self.noted() || self.metered() || self.shown.is_empty() {
            return all;
        }
        let (places, high) = places(&self.shown, self.filter == Filter::Images);
        let scroll = motion::follow(ctx, scrolled(), self.scroll, motion::QUICK).min((high - list.height()).max(0.0));
        for (shown, place) in self.shown.iter().zip(places) {
            let (place, there) = self.shift.place(&shown.id, place);
            let rect = place.translate(list.min.to_vec2() - vec2(0.0, scroll));
            if !rect.expand(20.0).intersects(bar) {
                continue;
            }
            let mut add = |rect, soft, colour, strength: f32| all.push(Blur { rect, soft, colour, strength: strength * there });
            match &shown.face {
                Face::Line(first, then) => {
                    let wide = cut_two(painter, (first, then), 13.0, inside() - 60.0).size().x;
                    let line = |left: f32, wide: f32| Rect::from_min_size(pos2(left, rect.center().y - 4.0), vec2(wide, 8.0));
                    add(line(rect.left() + 10.0, wide), Vec2::splat(18.0), Color32::WHITE, 0.24);
                    add(line(rect.right() - 32.0, 22.0), Vec2::splat(18.0), Color32::WHITE, 0.14);
                }
                Face::Picture { .. } => {
                    add(rect, Vec2::splat(18.0), CARD, 1.0);
                    let Some(tones) = self.tones.get(&shown.id) else { continue };
                    let cell = rect.size() / vec2(TONES.0 as f32, ROWS as f32);
                    for (at, tone) in tones.iter().enumerate() {
                        let corner = rect.min + cell * vec2((at % TONES.0) as f32, (at / TONES.0) as f32);
                        add(Rect::from_min_size(corner, cell), cell, *tone, 1.0);
                    }
                }
            }
        }
        all
    }

    fn search_field(&mut self, ui: &mut egui::Ui, rect: Rect, blurs: &[Blur]) {
        glass(ui.painter(), rect, blurs);
        // Nothing under it gets what's meant for it.
        ui.interact(rect, Id::unique("bar"), egui::Sense::click());
        glyph(ui.painter(), pos2(rect.left() + 21.0, rect.center().y), Glyph::Search, 16.0, 2.0, QUIET.lerp_to_gamma(TEXT, 0.3));
        let typed = !self.search.is_empty();
        let room = Rect::from_min_max(rect.min + vec2(36.0, 0.0), rect.max - vec2(if typed { 34.0 } else { 14.0 }, 0.0));
        // The text cursor stands at the first part of the hint, and is as high as that. So with an empty one in front it keeps off the word.
        let hint = (egui::Atom::custom(egui::IdSalt::new("cursor"), vec2(0.0, 18.0)), egui::RichText::new("Search").font(medium(13.5)).color(QUIET));
        let edit = egui::TextEdit::singleline(&mut self.search).id(search_box()).frame(egui::Frame::NONE).font(medium(13.5)).hint_text(hint).align(egui::Align2::LEFT_CENTER).char_limit(200);
        // Whatever's typed goes here, unless the Tab key went somewhere else. Asked before it's drawn, so that it also gets what was typed
        // while the popup was only just opening.
        ui.memory_mut(|m| {
            if m.focused().is_none() {
                m.request_focus(search_box());
            }
        });
        let answer = ui.put(room, edit);
        if answer.changed() {
            self.to_top(ui.ctx());
            // The list was drawn before this.
            ui.ctx().request_repaint();
        }
        if typed && cross(ui, pos2(rect.right() - 18.0, rect.center().y), "Clear search") {
            self.search.zeroize();
            self.to_top(ui.ctx());
        }
    }

    /// What isn't in the list any more, on its way out.
    fn leftovers(&mut self, ui: &mut egui::Ui, view: Rect, list: Rect) {
        if self.shift.gone.is_empty() {
            return;
        }
        let now = (self.clock)();
        let gone: Vec<(Shown, Rect, f32)> = self.shift.gone.iter().map(|(shown, from)| (shown.clone(), from.place, self.shift.left(*from))).collect();
        let shift = list.min.to_vec2() - vec2(0.0, motion::near(ui.ctx(), self.scroll));
        ui.scope(|ui| {
            ui.set_clip_rect(view.intersect(ui.clip_rect()));
            for (shown, place, there) in gone.iter().filter(|(.., there)| *there > 0.0) {
                ui.scope(|ui| {
                    ui.multiply_opacity(*there);
                    self.item(ui, place.translate(shift), list, shown, None, now);
                });
            }
        });
    }

    /// `list` is what's clear of the bar, and `view` ends at it. `how` is for a copy that the Tab key went to and Enter takes.
    fn list(&mut self, ui: &mut egui::Ui, sheet: Rect, view: Rect, list: Rect, how: As) {
        let grid = self.filter == Filter::Images;
        let (places, all) = places(&self.shown, grid);
        let scroll = self.roll(ui, sheet, list, all);
        let now = (self.clock)();
        let (mut taken, mut pinned, mut opened) = (None, None, None);
        ui.scope(|ui| {
            ui.set_clip_rect(view.intersect(ui.clip_rect()));
            let shift = list.min.to_vec2() - vec2(0.0, motion::near(ui.ctx(), scroll));
            for (at, place) in places.iter().enumerate() {
                let (place, there) = self.shift.place(&self.shown[at].id, *place);
                let rect = place.translate(shift);
                if !rect.shrink(0.5).intersects(view) {
                    continue;
                }
                let shown = self.shown[at].clone();
                let pressed = ui.scope(|ui| {
                    ui.multiply_opacity(there);
                    self.item(ui, rect, list, &shown, Some(at), now)
                });
                match pressed.inner {
                    Some(Press::Take) => taken = Some(at),
                    Some(Press::Pin) => pinned = Some(at),
                    Some(Press::Open) => opened = Some(at),
                    None => {}
                }
            }
        });
        if let Some(at) = taken {
            self.take(self.shown[at].id.clone(), how);
        } else if let Some(at) = opened {
            self.look_at(ui.ctx(), at);
        } else if let Some(at) = pinned {
            let (id, on) = (self.shown[at].id.clone(), !self.shown[at].pinned);
            self.attempt(|keeper| keeper.pin(&id, on, now));
            if on {
                motion::begin(ui.ctx(), Id::unique(("copy", id.as_str())).with("pop"));
            }
            self.sound(Sound::Pin);
            // Back to typing.
            ui.ctx().memory_mut(|m| m.request_focus(search_box()));
        }
    }

    /// `at` is its number in the list. Without one it's only drawn.
    fn item(&mut self, ui: &egui::Ui, rect: Rect, list: Rect, shown: &Shown, at: Option<usize>, now: u64) -> Option<Press> {
        let Shown { id, at: when, pinned, face } = shown;
        let (when, pinned) = (ago(*when, now), *pinned);
        let own = Id::unique(("copy", id.as_str()));
        let says = match face {
            Face::Line(first, then) => format!("{first}{then}"),
            Face::Picture { wide, high } => format!("Image, {wide} x {high}"),
        };
        let Some(at) = at else {
            self.dress(ui, rect, shown, &when, Look { pop: 1.0, ..Look::default() }, own);
            return None;
        };
        // Only what can be seen of it can be pressed.
        let answer = press(ui, rect.intersect(list), own, &says);
        let spot = pin_spot(rect, matches!(face, Face::Picture { .. }));
        let button = press(ui, spot.intersect(list), own.with("pin"), if pinned { "Unpin" } else { "Pin" });
        let ctx = ui.ctx();
        let near = ui.rect_contains_pointer(rect.intersect(list)) && self.chosen.is_none() || self.chosen == Some(at) || answer.has_focus() || button.has_focus();
        let lit = motion::turn(ctx, own.with("lit"), near, motion::QUICK);
        let on = motion::turn(ctx, own.with("on"), button.hovered() || button.has_focus(), motion::QUICK);
        let pop = motion::run(ctx, own.with("pop"), motion::SMOOTH).map_or(1.0, |gone| 1.0 + 0.4 * (std::f32::consts::PI * motion::ease(gone / motion::SMOOTH)).sin());
        let flash = if self.picked.as_deref() == Some(id.as_str()) { 1.0 } else { 0.0 };
        self.dress(ui, rect, shown, &when, Look { lit, on, pop, flash, focus: answer.has_focus() }, own);
        if button.clicked() {
            Some(Press::Pin)
        } else if answer.clicked() {
            Some(Press::Take)
        } else if answer.secondary_clicked() || button.secondary_clicked() {
            Some(Press::Open)
        } else {
            None
        }
    }

    /// A copy as it looks: its picture or its words, and the time that turns into a pin.
    fn dress(&mut self, ui: &egui::Ui, rect: Rect, shown: &Shown, when: &str, Look { lit, on, pop, flash, focus }: Look, own: Id) {
        let (ctx, painter) = (ui.ctx(), ui.painter());
        let pinned = shown.pinned;
        let spot = pin_spot(rect, matches!(shown.face, Face::Picture { .. }));
        if let Face::Picture { wide, high } = &shown.face {
            let texture = self.texture(ctx, &shown.id);
            let there = motion::run(ctx, own.with("seen"), motion::QUICK).map_or(1.0, |gone| motion::glide(gone / motion::QUICK));
            draw_picture(painter, rect, texture.as_ref(), vec2(*wide as f32, *high as f32), there);
            if flash > 0.0 {
                painter.rect_filled(rect, CornerRadius::same(10), BLUE.gamma_multiply(0.45 * flash));
            }
            if lit > 0.0 {
                painter.rect_stroke(rect, CornerRadius::same(10), egui::Stroke::new(2.0, BLUE.gamma_multiply(lit)), egui::StrokeKind::Inside);
            }
            // The time in a small dark label, which turns into the pin.
            let galley = cut(painter, when, medium(12.0), 60.0, TEXT);
            let as_pin = if pinned { 1.0 } else { lit };
            let wide = egui::lerp(galley.size().x + 12.0..=28.0, as_pin);
            let label = Rect::from_min_max(rect.max - vec2(6.0 + wide, 6.0 + egui::lerp(20.0..=26.0, as_pin)), rect.max - vec2(6.0, 6.0));
            painter.rect_filled(label, CornerRadius::same(7), Color32::from_black_alpha(178).lerp_to_gamma(CHOSEN, on));
            if as_pin < 1.0 {
                let ink = galley.clone();
                let start = label.center() - ink.size() / 2.0;
                painter.with_clip_rect(label.intersect(painter.clip_rect())).galley_with_override_text_color(pos2(motion::near(ctx, start.x), motion::near(ctx, start.y)), ink, TEXT.gamma_multiply(1.0 - as_pin));
            }
            if as_pin > 0.0 {
                pin(painter, label.center(), pinned, if pinned { AMBER } else { TEXT.gamma_multiply(as_pin) }, pop);
            }
        } else if let Face::Line(first, then) = &shown.face {
            glow(painter, rect, 10, HOVER, lit);
            glow(painter, rect, 10, BLUE, 0.8 * flash);
            if focus {
                painter.rect_stroke(rect, CornerRadius::same(10), egui::Stroke::new(1.5, BLUE), egui::StrokeKind::Inside);
            }
            let y = rect.center().y;
            let time = cut(painter, when, medium(12.0), 60.0, QUIET);
            // As much room as the wider of the two needs, so the words don't move when one turns into the other.
            let end = time.size().x.max(14.0) + 12.0;
            write(painter, pos2(rect.left() + 10.0, y), cut_two(painter, (first, then), 13.0, inside() - 20.0 - end));
            let as_pin = if pinned { 1.0 } else { lit };
            if as_pin < 1.0 {
                let start = pos2(motion::near(ctx, rect.right() - 10.0 - time.size().x), motion::near(ctx, y - time.size().y / 2.0));
                painter.galley_with_override_text_color(start, time, QUIET.gamma_multiply(1.0 - as_pin));
            }
            if as_pin > 0.0 {
                glow(painter, spot, 8, white(22), on);
                pin(painter, spot.center(), pinned, if pinned { AMBER } else { QUIET.lerp_to_gamma(TEXT, on).gamma_multiply(as_pin) }, pop);
            }
        }
    }

    /// Read when it first comes into view.
    pub(super) fn texture(&mut self, ctx: &egui::Context, id: &str) -> Option<TextureHandle> {
        if let Some(there) = self.textures.get(id) {
            return there.clone();
        }
        let small = self.keep(|keeper| keeper.picture(id, true)).flatten().and_then(|png| shapes::picture(&png));
        let made = small.map(|small| {
            let (wide, high) = small.dimensions();
            // The strip of it that's in the list.
            let seen = (wide * strip() as u32 / inside() as u32).clamp(1, high.max(1));
            let tones = shapes::smaller(&small, (0, (high - seen.min(high)) / 2, wide, seen.min(high)), (TONES.0 as u32, TONES.1 as u32));
            self.tones.insert(id.to_owned(), tones.pixels().map(|dot| Color32::from_rgba_unmultiplied(dot[0], dot[1], dot[2], dot[3])).collect());
            let dots = egui::ColorImage::from_rgba_unmultiplied([small.width() as usize, small.height() as usize], small.as_raw());
            ctx.load_texture(id, dots, egui::TextureOptions::LINEAR)
        });
        motion::begin(ctx, Id::unique(("copy", id)).with("seen"));
        self.textures.insert(id.to_owned(), made.clone());
        made
    }

    /// Something friendly instead of an empty list, and something to press.
    fn nothing(&mut self, ui: &egui::Ui, list: Rect) {
        let searched = !self.search.is_empty();
        let (words, press, colour) = match self.filter {
            _ if searched => ("Nothing found", "Clear search", CHOSEN),
            Filter::All if self.prefs.paused => ("Paused", "Resume", ORANGE),
            Filter::All => (NOTHING, "Add an example", BLUE),
            Filter::Text => ("No text yet", "Show all", BLUE),
            Filter::Links => ("No links yet", "Show all", VIOLET),
            Filter::Images => ("No images yet", "Show all", GREEN),
            Filter::Files => ("No files yet", "Show all", ORANGE),
        };
        let under = if words == NOTHING { HERE } else { "" };
        if empty_page(ui, list, words, under, colour, !searched, &[(press, Kind::Quiet)]).is_none() {
            return;
        }
        if searched {
            self.search.zeroize();
        } else if self.filter != Filter::All {
            self.sort_by(ui.ctx(), Filter::All);
        } else if self.prefs.paused {
            self.pause(false);
        } else {
            self.add_example();
        }
        self.to_top(ui.ctx());
    }

    pub(super) fn add_example(&mut self) {
        let now = (self.clock)();
        let own = Source { name: NAME.into(), path: String::new() };
        self.attempt(|keeper| keeper.add(clips::keeper::New::Text("Click me to copy me".into()), own, now).map(drop));
    }

    fn draw_note(&mut self, ui: &egui::Ui, rect: Rect) {
        let told = self.note.as_ref().or(self.missed.as_ref());
        let colour = if told.is_some() { AMBER } else { QUIET };
        let (words, press) = match told {
            Some(note) => (note.clone(), "OK"),
            None => ("Paused".to_owned(), "Resume"),
        };
        ui.painter().rect_filled(rect, CornerRadius::same(10), CARD);
        let wide = button_width(ui.painter(), press) - 8.0;
        write(ui.painter(), pos2(rect.left() + 12.0, rect.center().y), cut(ui.painter(), &words, medium(13.0), inside() - wide - 28.0, colour));
        if button(ui, Rect::from_min_size(rect.right_top() + vec2(-4.0 - wide, 4.0), vec2(wide, NOTE - 8.0)), press, Kind::Quiet) {
            if self.note.take().or_else(|| self.missed.take()).is_none() {
                self.pause(false);
            }
        }
    }

    /// How full the room for images is. Once the oldest will soon have to go it's amber, and one press gives more.
    fn draw_meter(&mut self, ui: &egui::Ui, rect: Rect) {
        let Some((used, room)) = self.room else { return };
        let (ctx, painter) = (ui.ctx(), ui.painter());
        painter.rect_filled(rect, CornerRadius::same(10), CARD);
        let nearly = used >= room - room / 8;
        let more = self.prefs.more_room().filter(|_| nearly);
        let mut end = rect.right() - 12.0;
        if let Some(more) = more {
            let words = cut(painter, "More", bold(13.0), 60.0, LINK);
            let place = Rect::from_min_max(pos2(rect.right() - words.size().x - 24.0, rect.top() + 4.0), rect.max - Vec2::splat(4.0));
            let answer = press(ui, place, Id::unique("more room"), "More room for images");
            let lit = near(ctx, &answer);
            glow(painter, place, 8, white(16), lit);
            focused(painter, place, 8, &answer);
            write_mid(painter, place.center(), "More", bold(13.0), 60.0, LINK.lerp_to_gamma(TEXT, 0.35 * lit));
            end = place.left() - 6.0;
            if answer.clicked() {
                self.give_room(more);
            }
        }
        let says = format!("{} of {}", settings::size(used), settings::room(room >> 20));
        let galley = cut(painter, &says, medium(12.0), 150.0, QUIET);
        let left = motion::near(ctx, end - galley.size().x);
        write(painter, pos2(left, rect.center().y), galley);
        let track = Rect::from_min_max(pos2(rect.left() + 12.0, rect.center().y - 2.5), pos2(left - 12.0, rect.center().y + 2.5));
        let full = motion::travel(ctx, Id::unique("room"), (used as f32 / room.max(1) as f32).min(1.0), motion::SMOOTH);
        let amber = motion::turn(ctx, Id::unique("room nearly full"), nearly, motion::SMOOTH);
        painter.rect_filled(track, CornerRadius::same(3), white(30));
        // Never less than a dot, as there's something.
        painter.rect_filled(track.with_max_x(track.left() + (track.width() * full).max(track.height())), CornerRadius::same(3), BLUE.lerp_to_gamma(AMBER, amber));
    }

    /// Nothing is thrown away here: whatever is chosen, the old files are put aside.
    pub(super) fn draw_broken(&mut self, ui: &egui::Ui, sheet: Rect, why: &Broken) {
        let buttons: &[(&str, Kind)] = match why {
            Broken::Damaged { spare: true } => &[("Go back to last save", Kind::Main), ("Start new", Kind::Quiet)],
            Broken::Damaged { .. } | Broken::Key => &[("Set it aside, start new", Kind::Main)],
            _ => &[("Close", Kind::Quiet)],
        };
        let words = self.note.clone().unwrap_or_else(|| why.to_string());
        // On Linux the key is in the desktop's keyring, which not every desktop has.
        let (words, under) = if self.note.is_none() && matches!(why, Broken::Io(why) if why.contains("keyring")) { ("Clips needs a keyring", "Your desktop has none, or it’s closed") } else { (words.as_str(), "") };
        let Some(at) = empty_page(ui, sheet.shrink(MARGIN), words, under, ORANGE, false, buttons) else { return };
        match buttons[at].0 {
            "Close" => {
                self.give_back();
                self.close();
            }
            press => {
                self.note = self.engine.repair(press == "Go back to last save", &self.prefs).err();
                self.refresh();
                self.settle_height();
            }
        }
    }
}

/// How much a copy is pointed at, how much its pin is, how big that is, how much it's lit up, and whether it has the keyboard.
#[derive(Clone, Copy, Default)]
struct Look {
    lit: f32,
    on: f32,
    pop: f32,
    flash: f32,
    focus: bool,
}

fn pin_spot(rect: Rect, picture: bool) -> Rect {
    if picture { Rect::from_min_size(rect.max - vec2(34.0, 32.0), vec2(28.0, 26.0)) } else { Rect::from_center_size(pos2(rect.right() - 17.0, rect.center().y), vec2(28.0, 28.0)) }
}

enum Press {
    Take,
    Pin,
    /// To see all of it.
    Open,
}

/// Where the bar to search with is.
pub(super) fn bar(sheet: Rect) -> Rect {
    Rect::from_min_max(pos2(sheet.left() + EDGE, sheet.bottom() - EDGE - SEARCH), sheet.max - Vec2::splat(EDGE))
}

pub(super) const NOTHING: &str = "Nothing copied yet";
/// For someone who opens it before they copied anything.
pub(super) const HERE: &str = "What you copy shows up here";

/// A drawing, a few words and buttons, all in the middle. Gives back which was pressed.
pub(super) fn empty_page(ui: &egui::Ui, area: Rect, words: &str, under: &str, colour: Color32, glad: bool, buttons: &[(&str, Kind)]) -> Option<usize> {
    let (drawing, gap, line, high) = (50.0, 14.0, if under.is_empty() { 18.0 } else { 38.0 }, 32.0);
    let all = drawing + gap + line + gap + high;
    let (x, top) = (area.center().x, motion::near(ui.ctx(), area.center().y - all / 2.0));
    friend(ui.painter(), pos2(x, top + drawing / 2.0), colour, glad);
    write_mid(ui.painter(), pos2(x, top + drawing + gap + 9.0), words, bold(14.0), area.width() - 16.0, TEXT);
    write_mid(ui.painter(), pos2(x, top + drawing + gap + 29.0), under, medium(13.0), area.width() - 16.0, QUIET);
    let wide: Vec<f32> = buttons.iter().map(|(words, _)| button_width(ui.painter(), words)).collect();
    let mut left = motion::near(ui.ctx(), x - (wide.iter().sum::<f32>() + MARGIN * (buttons.len() - 1) as f32) / 2.0);
    let mut pressed = None;
    for (at, (words, kind)) in buttons.iter().enumerate() {
        if button(ui, Rect::from_min_size(pos2(left, top + all - high), vec2(wide[at], high)), words, *kind) {
            pressed = Some(at);
        }
        left += wide[at] + MARGIN;
    }
    pressed
}

/// Fills its place, with the middle of the picture in view. One that's smaller than its place isn't blown up.
fn draw_picture(painter: &egui::Painter, rect: Rect, texture: Option<&TextureHandle>, real: Vec2, there: f32) {
    let ink = Color32::WHITE.gamma_multiply(there);
    let round = CornerRadius::same(10);
    painter.rect_filled(rect, round, CARD);
    let Some(texture) = texture else {
        write_mid(painter, rect.center(), "Can’t be read", medium(12.0), rect.width() - 16.0, QUIET);
        return;
    };
    if real.x < rect.width() || real.y < rect.height() {
        // Shown whole, and never bigger than it is.
        let room = rect.size() - Vec2::splat(12.0);
        let place = Rect::from_center_size(rect.center(), real * (room.x / real.x).min(room.y / real.y).min(1.0));
        painter.add(egui::epaint::RectShape::filled(place, CornerRadius::same(3), ink).with_texture(texture.id(), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))));
        return;
    }
    let (have, want) = (texture.resolution_vec2(), rect.size());
    let part = want / (have * (want.x / have.x).max(want.y / have.y));
    painter.add(egui::epaint::RectShape::filled(rect, round, ink).with_texture(texture.id(), Rect::from_center_size(pos2(0.5, 0.5), part)));
}

#[cfg(test)]
pub(super) fn places_for_tests(shown: &[Shown], grid: bool) -> Vec<Rect> {
    places(shown, grid).0
}
