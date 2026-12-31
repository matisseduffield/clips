//! What the settings' pages are made of. The popup has its own in the other `parts`.

use super::*;

/// What stands in front of a row: a drawing without a tile.
pub type Sign = Icon;

/// The one colour of every icon. Only logos have their own, and what says how something is.
pub const ICON: Color32 = QUIET;

pub fn sign(painter: &Painter, middle: Pos2, icon: Icon, size: f32, ink: Color32) {
    draw(painter, middle, icon, size, 1.5, ink);
}

pub fn round(radius: f32) -> CornerRadius {
    CornerRadius::same(radius as u8)
}

/// The highlight behind something, growing from its middle.
pub fn glow(painter: &Painter, rect: Rect, radius: f32, strong: u8, at: f32) {
    super::super::parts::glow(painter, rect, radius as u8, white(strong), at);
}

/// A piece of a page that can fade by itself.
pub fn part(ui: &egui::Ui, area: Rect) -> egui::Ui {
    let mut part = fade(ui, "rows", 1.0);
    part.set_clip_rect(area.intersect(ui.clip_rect()));
    part
}

pub fn toggle(ui: &egui::Ui, middle: Pos2, id: Id, on: bool) {
    let at = motion::turn(ui.ctx(), id.with("on"), on, motion::QUICK);
    let track = Rect::from_center_size(middle, vec2(34.0, 20.0));
    ui.painter().rect_filled(track, round(10.0), white(38).lerp_to_gamma(BLUE, at));
    ui.painter().circle_filled(pos2(egui::lerp(track.min.x + 10.0..=track.max.x - 10.0, at), middle.y), 8.0, Color32::WHITE);
}

/// The same place, showing through.
pub fn fade(ui: &egui::Ui, name: &str, there: f32) -> egui::Ui {
    let area = ui.clip_rect();
    let mut part = egui::Ui::new(ui.ctx().clone(), ui.scope_id().with(("part", name)), UiBuilder::new().layer_id(ui.layer_id()).max_rect(area));
    part.set_clip_rect(area);
    part.set_opacity(ui.opacity() * there);
    part
}

/// One of the drawings, `size` high.
pub fn draw(painter: &Painter, at: Pos2, icon: Icon, size: f32, width: f32, ink: Color32) {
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

/// On one line, starting at `at` and centred on its height.
pub fn write(painter: &Painter, at: Pos2, words: &str, font: egui::FontId, wide: f32, ink: Color32) {
    super::super::parts::write(painter, at, cut(painter, words, font, wide, ink));
}

pub fn layout(painter: &Painter, words: &str, font: egui::FontId, wide: f32, ink: Color32) -> Arc<egui::Galley> {
    cut(painter, words, font, wide.max(1.0), ink)
}

/// The same, ending there. Gives back how much it takes.
pub fn write_to(painter: &Painter, end: Pos2, words: &str, font: egui::FontId, wide: f32, ink: Color32) -> Rect {
    let galley = cut(painter, words, font, wide, ink);
    let size = galley.size();
    super::super::parts::write(painter, end - vec2(size.x, 0.0), galley);
    Rect::from_min_size(end - vec2(size.x, size.y / 2.0), size)
}

/// Whether it's pointed at or has the keyboard, from 0 to 1.
pub fn near(ctx: &egui::Context, answer: &Response) -> f32 {
    motion::turn(ctx, answer.id.with("near"), answer.hovered() || answer.has_focus(), motion::QUICK)
}

/// For whoever uses the keyboard.
pub fn focused(painter: &Painter, rect: Rect, radius: f32, answer: &Response) {
    if answer.has_focus() {
        painter.rect_stroke(rect, round(radius), Stroke::new(1.5, BLUE), StrokeKind::Inside);
    }
}

pub fn title(ui: &egui::Ui, room: Rect, words: &str) {
    write(ui.painter(), pos2(room.left(), room.top() + panes::TITLE - INSET), words, bold(20.0), room.width() - 40.0, TEXT);
}

pub fn card(painter: &Painter, rect: Rect) {
    painter.rect_filled(rect, round(14.0), CARD);
}

pub fn icon_button(ui: &egui::Ui, middle: Pos2, icon: Icon, says: &str) -> Response {
    let rect = Rect::from_center_size(middle, Vec2::splat(30.0));
    let answer = press(ui, rect, Id::unique(("icon button", says)), says);
    let lit = near(ui.ctx(), &answer);
    glow(ui.painter(), rect, 8.0, 20, lit);
    focused(ui.painter(), rect, 8.0, &answer);
    draw(ui.painter(), middle, icon, 16.0, 1.5, QUIET.lerp_to_gamma(TEXT, lit));
    answer
}

/// The app's own logo, this big.
pub fn mark(painter: &Painter, at: Pos2, size: f32) {
    coloured(painter, Rect::from_center_size(at, Vec2::splat(size)), size / 4.0, BLUE);
    draw(painter, at, Icon::Sheets, size * 0.57, 1.5, Color32::WHITE);
}

/// A card lit up in this colour from one corner.
pub fn coloured(painter: &Painter, rect: Rect, radius: f32, colour: Color32) {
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

pub fn button_id(words: &str) -> Id {
    Id::unique(("settings button", words))
}

/// A button with round ends.
pub fn button(ui: &egui::Ui, rect: Rect, words: &str, kind: Kind) -> bool {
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

pub fn button_width(ui: &egui::Ui, words: &str) -> f32 {
    cut(ui.painter(), words, bold(13.5), f32::INFINITY, TEXT).size().x.ceil() + 34.0
}
