//! One copy, all of it: the other mouse button opens it, or the right arrow key.

use super::{parts::*, *};
use clips::clip::{Clip, ago_in_words};
use popup::look::AMBER;

/// Who it's from and what can be done with it, down to where the card starts.
const HEAD: f32 = 52.0;
const EDGE: f32 = 10.0;
const BUTTON: f32 = 38.0;
/// As wide as the bar that was at the bottom.
fn card_wide() -> f32 {
    pull::wide() - 2.0 * EDGE
}
const PAD: f32 = 14.0;
/// The card is never higher than this.
const MOST: f32 = 300.0;

pub(super) struct Opened {
    pub id: String,
    from: String,
    at: u64,
    pinned: bool,
    /// Where a link goes.
    address: Option<String>,
    words: clips::clip::Whole,
    /// How big a picture is, really.
    picture: Option<Vec2>,
    /// The picture as sharp as the card needs it, once that's worked out.
    sharp: Option<mpsc::Receiver<image::RgbaImage>>,
    texture: Option<TextureHandle>,
    /// How high the words are, and the card.
    tall: f32,
    card: f32,
    /// Where the list was.
    scroll: f32,
}

impl Drop for Opened {
    fn drop(&mut self) {
        self.address.zeroize();
    }
}

impl Opened {
    pub fn high(&self) -> f32 {
        HEAD + self.card + EDGE + BUTTON + EDGE
    }

    fn job(&self) -> egui::text::LayoutJob {
        words_job(&self.words, card_wide() - 2.0 * PAD)
    }
}

/// All of a copy's words, this wide.
pub(super) fn words_job(whole: &clips::clip::Whole, wide: f32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let line = |ink| egui::TextFormat { line_height: Some(20.0), ..egui::TextFormat::simple(medium(14.0), ink) };
    for (words, grey) in &whole.parts {
        job.append(words, 0.0, line(if *grey { QUIET } else { TEXT }));
    }
    if !whole.all {
        job.append("\n\nOnly the start is shown", 0.0, line(QUIET));
    }
    job.wrap.max_width = wide;
    job
}

/// All of a picture on its card, and never bigger than it is.
pub(super) fn whole_picture(painter: &egui::Painter, card: Rect, radius: u8, texture: Option<&TextureHandle>, real: Vec2) {
    let Some(texture) = texture else {
        return write_mid(painter, card.center(), "Can’t be read", medium(13.0), card.width() - 2.0 * PAD, QUIET);
    };
    let size = real * (card.width() / real.x).min(card.height() / real.y).min(1.0);
    let fills = card.size() - size;
    let place = Rect::from_center_size(card.center(), size);
    // The small one from the list has only the middle of the picture, so it's shown the same way until the sharp one is there.
    let part = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    let have = texture.resolution_vec2();
    let same = (have.x / have.y - real.x / real.y).abs() < 0.05 * real.x / real.y;
    let place = if same { place } else { Rect::from_center_size(place.center(), have * (place.width() / have.x).min(place.height() / have.y)) };
    let corners = CornerRadius::same(if fills.x < 1.0 && fills.y < 1.0 && same { radius } else { 3 });
    painter.add(egui::epaint::RectShape::filled(place, corners, Color32::WHITE).with_texture(texture.id(), part));
}

impl App {
    /// The copy at this place in the list.
    pub(super) fn look_at(&mut self, ctx: &egui::Context, at: usize) {
        let Some(id) = self.shown.get(at).map(|shown| shown.id.clone()) else { return };
        let of = |clip: &Clip| Opened {
            id: clip.id.clone(),
            from: if clip.source.name.is_empty() { clip.kind().to_owned() } else { clip.source.name.clone() },
            at: clip.at,
            pinned: clip.pinned,
            address: clip.address(),
            words: clip.whole(),
            picture: match clip.body {
                Body::Picture { wide, high, .. } => Some(vec2(wide as f32, high as f32)),
                _ => None,
            },
            sharp: None,
            texture: None,
            tall: 0.0,
            card: 0.0,
            scroll: self.scroll,
        };
        let Some(mut opened) = self.keep(|keeper| keeper.get(&id).map(of)).flatten() else { return };
        let most = MOST.min(self.tall - HEAD - BUTTON - 2.0 * EDGE).max(2.0 * OPTION);
        if let Some(real) = opened.picture {
            opened.card = (real.y * (card_wide() / real.x).min(1.0)).clamp(96.0, most.max(96.0)).round();
            opened.sharp = self.sharpen(ctx, &id, vec2(card_wide(), MOST));
        } else {
            opened.tall = ctx.fonts_mut(|fonts| fonts.layout_job(opened.job())).size().y.ceil();
            opened.card = (opened.tall + 2.0 * PAD).min(most);
        }
        self.note = None;
        self.opened = Some(opened);
        self.turn_to(ctx, Page::Copy);
        // Whatever's typed isn't for the search box here.
        ctx.memory_mut(|m| m.stop_text_input());
    }

    /// The whole picture, made as small as it's shown. That can take a moment, so it's done beside, and the small one is there first.
    pub(super) fn sharpen(&self, ctx: &egui::Context, id: &str, room: Vec2) -> Option<mpsc::Receiver<image::RgbaImage>> {
        let png = self.keep(|keeper| keeper.picture(id, false)).flatten()?;
        let room = room * ctx.pixels_per_point();
        let (send, sharp) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let Some(whole) = shapes::picture(&png) else { return };
            let size = vec2(whole.width() as f32, whole.height() as f32);
            let scale = (room.x / size.x).min(room.y / size.y);
            let small = if scale < 1.0 { shapes::smaller(&whole, (0, 0, whole.width(), whole.height()), (((size.x * scale) as u32).max(1), ((size.y * scale) as u32).max(1))) } else { whole };
            let _ = send.send(small);
            ctx.request_repaint();
        });
        Some(sharp)
    }

    /// To the list as it was, with the keyboard on the copy that was looked at.
    pub(super) fn back_to_list(&mut self, ctx: &egui::Context) {
        let before = self.opened.take();
        self.turn_to(ctx, Page::History);
        if let Some(before) = before {
            self.scroll = before.scroll;
            motion::jump(ctx, scrolled(), self.scroll);
        }
        ctx.memory_mut(|m| m.request_focus(history::search_box()));
    }

    pub(super) fn draw_opened(&mut self, ui: &mut egui::Ui, sheet: Rect) {
        let ctx = ui.ctx().clone();
        // It may have become too old, or gone with the rest.
        let there = self.opened.as_ref().and_then(|opened| self.keep(|keeper| keeper.get(&opened.id).map(|clip| (clip.pinned, clip.at)))).flatten();
        let (Some((pinned, at)), Some(opened)) = (there, &mut self.opened) else { return self.back_to_list(&ctx) };
        (opened.pinned, opened.at) = (pinned, at);
        if let Some(sharp) = opened.sharp.as_ref().and_then(|sharp| sharp.try_recv().ok()) {
            let dots = egui::ColorImage::from_rgba_unmultiplied([sharp.width() as usize, sharp.height() as usize], sharp.as_raw());
            opened.texture = Some(ctx.load_texture("opened", dots, egui::TextureOptions::LINEAR));
            opened.sharp = None;
        }
        let (id, card) = (opened.id.clone(), Rect::from_min_size(sheet.min + vec2(EDGE, HEAD), vec2(card_wide(), opened.card)));
        let key = |key| ctx.input_mut(|i| i.consume_key(Default::default(), key));
        let (left, delete) = (key(Key::ArrowLeft), deletes(&ctx));
        let how = enter_as(&ctx);
        // With the Tab key somewhere, Enter is for whatever is there.
        let enter = ctx.memory(|m| m.focused()).is_none() && key(Key::Enter);
        if self.head(ui, sheet, &ctx) || left {
            return self.back_to_list(&ctx);
        }
        if self.page != Page::Copy {
            return;
        }
        if delete {
            return self.drop_opened(&ctx);
        }
        self.card(ui, sheet, card);
        let row = Rect::from_min_size(card.left_bottom() + vec2(0.0, EDGE), vec2(card_wide(), BUTTON));
        let address = self.opened.as_ref().and_then(|opened| opened.address.clone());
        // Only the window that Windows + V was pressed in ever gets a paste.
        let into = self.front.is_some();
        let second = match (&address, into) {
            (Some(_), _) => Some(("Open", Glyph::Out)),
            (None, true) => Some(("Copy", Glyph::Copy)),
            (None, false) => None,
        };
        let wide = if second.is_some() { (card_wide() - MARGIN) / 2.0 } else { card_wide() };
        let first = if into { ("Paste", None) } else { ("Copy", Some(Glyph::Copy)) };
        if pill(ui, row.with_max_x(row.left() + wide), first.0, first.1, true) || enter {
            return self.take_and(id, how, true);
        }
        if let Some((words, drawing)) = second
            && pill(ui, row.with_min_x(row.right() - wide), words, Some(drawing), false)
        {
            match address {
                Some(address) => {
                    (self.browse)(&address);
                    self.sound(Sound::Pick);
                    // The browser comes to the front, so nobody gets the keyboard back.
                    self.front = None;
                    self.close();
                }
                None => self.take_and(id, how, false),
            }
        }
    }

    #[cfg(test)]
    pub(super) fn has_sharp(&self) -> bool {
        self.opened.as_ref().is_some_and(|opened| opened.texture.is_some())
    }

    fn drop_opened(&mut self, ctx: &egui::Context) {
        let Some(id) = self.opened.as_ref().map(|opened| opened.id.clone()) else { return };
        let now = (self.clock)();
        self.attempt(|keeper| keeper.delete(&id, now));
        self.sound(Sound::Delete);
        self.back_to_list(ctx);
        self.refresh();
    }

    /// The way back, where it's from and when, a pin and a bin. True for the way back.
    fn head(&mut self, ui: &egui::Ui, sheet: Rect, ctx: &egui::Context) -> bool {
        let Some(opened) = &self.opened else { return false };
        let (id, pinned) = (opened.id.clone(), opened.pinned);
        let y = sheet.top() + HEAD / 2.0;
        let back = tool(ui, pos2(sheet.left() + 21.0, y), "Back", |painter, middle, ink| {
            paint::line(painter, &[middle + vec2(2.0, -5.0), middle + vec2(-3.0, 0.0), middle + vec2(2.0, 5.0)], false, 1.7, ink);
        });
        let painter = ui.painter();
        let room = card_wide() - 30.0 - 2.0 * 32.0;
        let x = sheet.left() + 40.0;
        write(painter, pos2(x, y - 8.0), cut(painter, &opened.from, bold(14.0), room, TEXT));
        let (second, ink) = self.note.as_ref().map_or_else(|| (ago_in_words(opened.at, (self.clock)()), QUIET), |note| (note.clone(), AMBER));
        write(painter, pos2(x, y + 9.0), cut(painter, &second, medium(12.0), room, ink));
        let right = sheet.right() - EDGE - 15.0;
        let pop = motion::run(ctx, Id::unique("opened pin"), motion::SMOOTH).map_or(1.0, |gone| 1.0 + 0.4 * (std::f32::consts::PI * motion::ease(gone / motion::SMOOTH)).sin());
        if tool(ui, pos2(right - 32.0, y), if pinned { "Unpin" } else { "Pin" }, |painter, middle, ink| pin(painter, middle, pinned, if pinned { AMBER } else { ink }, 1.1 * pop)).clicked() {
            let now = (self.clock)();
            self.note = None;
            self.attempt(|keeper| keeper.pin(&id, !pinned, now));
            if !pinned && self.note.is_none() {
                motion::begin(ctx, Id::unique("opened pin"));
            }
            self.sound(Sound::Pin);
        }
        if tool(ui, pos2(right, y), "Delete", |painter, middle, ink| glyph(painter, middle, Glyph::Bin, 18.0, 1.8, ink)).clicked() {
            self.drop_opened(ctx);
            return false;
        }
        back.clicked()
    }

    fn card(&mut self, ui: &mut egui::Ui, sheet: Rect, card: Rect) {
        let round = CornerRadius::same(13);
        ui.painter().rect_filled(card, round, CARD);
        let Some(opened) = &self.opened else { return };
        if let Some(real) = opened.picture {
            let id = opened.id.clone();
            let texture = opened.texture.clone().or_else(|| self.texture(ui.ctx(), &id));
            return whole_picture(ui.painter(), card, 13, texture.as_ref(), real);
        }
        let (job, tall) = (opened.job(), opened.tall);
        let list = card.shrink2(vec2(0.0, 1.0));
        let scroll = self.roll(ui, sheet, list, tall + 2.0 * PAD - 2.0);
        let painter = ui.painter().with_clip_rect(list.intersect(ui.clip_rect()));
        let galley = painter.layout_job(job);
        let top = motion::near(ui.ctx(), card.top() + PAD - scroll);
        painter.galley(pos2(card.left() + PAD, top), galley, TEXT);
        // It goes on, that way.
        let more = tall + 2.0 * PAD - card.height();
        let clear = CARD.gamma_multiply(0.0);
        for (part, on, inks) in [(card.with_max_y(card.top() + 18.0), scroll, (CARD, clear)), (card.with_min_y(card.bottom() - 18.0), more - scroll, (clear, CARD))] {
            let there = (on / 12.0).clamp(0.0, 1.0);
            if there > 0.0 {
                fade(&painter, part.shrink2(vec2(6.0, 0.0)), inks.0.gamma_multiply(there), inks.1.gamma_multiply(there));
            }
        }
    }
}
