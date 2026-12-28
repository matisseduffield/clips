//! What the pages are made of. Nothing here knows about copies.

use eframe::egui::{self, Color32, CornerRadius, Id, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};
use popup::{
    look::{BLUE, GREEN, PANEL, QUIET, RED, TEXT, bold, medium, white},
    motion, paint,
};
use std::sync::Arc;

pub const CARD: Color32 = Color32::from_rgb(0x20, 0x23, 0x25);
pub const HOVER: Color32 = Color32::from_rgb(0x28, 0x2B, 0x2E);
pub const CHOSEN: Color32 = Color32::from_rgb(0x3A, 0x3E, 0x42);
pub const VIOLET: Color32 = Color32::from_rgb(0x8B, 0x7B, 0xFF);
pub const ORANGE: Color32 = Color32::from_rgb(0xFF, 0x8A, 0x5C);
const WARM: Color32 = Color32::from_rgb(0xFF, 0xB0, 0xA4);

/// On one line, with dots at the end if it's too long.
pub fn cut(painter: &Painter, words: &str, font: egui::FontId, wide: f32, ink: Color32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(words.to_owned(), font, ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(wide);
    painter.layout_job(job)
}

/// The same in white and then grey.
pub fn cut_two(painter: &Painter, (first, then): (&str, &str), size: f32, wide: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    for (words, ink) in [(first, TEXT), (then, QUIET)] {
        job.append(words, 0.0, egui::TextFormat::simple(medium(size), ink));
    }
    job.break_on_newline = false;
    job.wrap = egui::text::TextWrapping::truncate_at_width(wide);
    painter.layout_job(job)
}

/// From this point to the right, its middle on that height.
pub fn write(painter: &Painter, at: Pos2, galley: Arc<egui::Galley>) {
    let y = motion::near(painter.ctx(), at.y - galley.size().y / 2.0);
    painter.galley(pos2(motion::near(painter.ctx(), at.x), y), galley, TEXT);
}

pub fn write_mid(painter: &Painter, middle: Pos2, words: &str, font: egui::FontId, wide: f32, ink: Color32) {
    let galley = cut(painter, words, font, wide, ink);
    write(painter, middle - vec2(galley.size().x / 2.0, 0.0), galley);
}

/// The highlight behind something, growing from its middle.
pub fn glow(painter: &Painter, rect: Rect, radius: u8, colour: Color32, at: f32) {
    if at > 0.0 {
        let grown = Rect::from_center_size(rect.center(), rect.size() * vec2(0.94 + 0.06 * at, 0.84 + 0.16 * at));
        painter.rect_filled(grown, CornerRadius::same(radius), colour.gamma_multiply(at));
    }
}

/// For whoever uses the keyboard.
fn focused(painter: &Painter, rect: Rect, radius: u8, answer: &Response) {
    if answer.has_focus() {
        painter.rect_stroke(rect, CornerRadius::same(radius), Stroke::new(1.5, BLUE), StrokeKind::Inside);
    }
}

pub fn press(ui: &egui::Ui, rect: Rect, id: Id, says: &str) -> Response {
    let answer = ui.interact(rect, id, Sense::click());
    answer.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, says));
    answer
}

fn near(ctx: &egui::Context, answer: &Response) -> f32 {
    motion::turn(ctx, answer.id.with("near"), answer.hovered() || answer.has_focus(), motion::QUICK)
}

/// Words side by side, one of them chosen.
pub fn segments(ui: &egui::Ui, rect: Rect, key: &str, words: &[&str], on: usize) -> Option<usize> {
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(10), CARD);
    let inner = rect.shrink(3.0);
    let wide = inner.width() / words.len() as f32;
    let mut clicked = None;
    for (at, word) in words.iter().enumerate() {
        let part = Rect::from_min_size(inner.min + vec2(at as f32 * wide, 0.0), vec2(wide, inner.height()));
        let answer = ui.interact(part, Id::unique(("segment", key, at)), Sense::click());
        answer.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, at == on, *word));
        let lit = motion::turn(ui.ctx(), answer.id.with("on"), at == on, motion::QUICK);
        let near = near(ui.ctx(), &answer) * (1.0 - lit);
        glow(painter, part, 8, white(12), near);
        glow(painter, part, 8, CHOSEN, lit);
        focused(painter, part, 8, &answer);
        let font = if at == on { bold(13.0) } else { medium(13.0) };
        write_mid(painter, part.center(), word, font, part.width(), QUIET.lerp_to_gamma(TEXT, lit.max(near * 0.6)));
        if answer.clicked() && at != on {
            clicked = Some(at);
        }
    }
    clicked
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// The one that's meant to be pressed.
    Main,
    Quiet,
    /// It takes something away.
    Danger,
}

pub fn button(ui: &egui::Ui, rect: Rect, words: &str, kind: Kind) -> bool {
    let answer = press(ui, rect, Id::unique(("button", words)), words);
    let (ctx, painter) = (ui.ctx(), ui.painter());
    let lit = near(ctx, &answer);
    let down = motion::turn(ctx, answer.id.with("down"), answer.is_pointer_button_down_on(), 0.08);
    let (fill, ink) = match kind {
        Kind::Main => (BLUE.lerp_to_gamma(Color32::from_rgb(0x55, 0x93, 0xF5), lit), Color32::WHITE),
        Kind::Quiet => (white((20.0 + 12.0 * lit) as u8), TEXT),
        Kind::Danger => (RED.gamma_multiply(0.18 + 0.1 * lit), WARM),
    };
    painter.rect_filled(rect.shrink(down), CornerRadius::same(10), fill);
    if answer.has_focus() {
        painter.rect_stroke(rect.expand(2.0), CornerRadius::same(12), Stroke::new(1.5, if kind == Kind::Main { TEXT } else { BLUE }), StrokeKind::Inside);
    }
    write_mid(painter, rect.center(), words, bold(13.0), rect.width() - 16.0, ink);
    answer.clicked()
}

/// How wide a button has to be for these words.
pub fn button_width(painter: &Painter, words: &str) -> f32 {
    cut(painter, words, bold(13.0), f32::INFINITY, TEXT).size().x + 32.0
}

/// Upright, 13 high at its usual size. Filled in once something is pinned.
pub fn pin(painter: &Painter, middle: Pos2, full: bool, ink: Color32, size: f32) {
    let at = |points: &[(f32, f32)]| points.iter().map(|(x, y)| middle + size * vec2(*x, *y)).collect::<Vec<_>>();
    if full {
        painter.add(egui::Shape::convex_polygon(at(&[(-2.0, -5.5), (2.0, -5.5), (2.2, -1.2), (4.2, 1.6), (-4.2, 1.6), (-2.2, -1.2)]), ink, Stroke::NONE));
    }
    paint::line(painter, &at(&[(-3.2, -5.8), (3.2, -5.8)]), false, 1.5 * size, ink);
    paint::line(painter, &at(&[(-2.1, -5.4), (-2.1, -1.4), (-4.3, 1.6), (4.3, 1.6), (2.1, -1.4), (2.1, -5.4)]), false, 1.4 * size, ink);
    paint::line(painter, &at(&[(0.0, 2.2), (0.0, 6.0)]), false, 1.4 * size, ink);
}

/// A small cross that empties something.
pub fn cross(ui: &egui::Ui, middle: Pos2, says: &str) -> bool {
    let rect = Rect::from_center_size(middle, Vec2::splat(26.0));
    let answer = press(ui, rect, Id::unique(("cross", says)), says);
    let lit = near(ui.ctx(), &answer);
    glow(ui.painter(), rect, 8, white(16), lit);
    focused(ui.painter(), rect, 8, &answer);
    let ink = QUIET.lerp_to_gamma(TEXT, lit);
    for side in [-1.0, 1.0] {
        paint::line(ui.painter(), &[middle + vec2(-3.75, -3.75 * side), middle + vec2(3.75, 3.75 * side)], false, 1.6, ink);
    }
    answer.clicked()
}

/// The top of a page: the way back, and what it's called.
pub fn header(ui: &egui::Ui, rect: Rect, words: &str) -> bool {
    let spot = Rect::from_min_size(rect.min, Vec2::splat(rect.height()));
    let answer = press(ui, spot, Id::unique("back"), "Back");
    let lit = near(ui.ctx(), &answer);
    glow(ui.painter(), spot.shrink(3.0), 9, white(18), lit);
    focused(ui.painter(), spot.shrink(3.0), 9, &answer);
    let middle = spot.center();
    paint::line(ui.painter(), &[middle + vec2(2.4, -5.0), middle + vec2(-2.6, 0.0), middle + vec2(2.4, 5.0)], false, 1.8, QUIET.lerp_to_gamma(TEXT, lit));
    write_mid(ui.painter(), rect.center(), words, bold(15.0), rect.width() - 2.0 * spot.width(), TEXT);
    answer.clicked()
}

/// What's drawn on a row's tile.
#[derive(Clone, Copy, PartialEq)]
pub enum Tile {
    Pause,
    Play,
    Bin,
    Sliders,
    Windows,
    Power,
    /// A new version.
    Get,
}

impl Tile {
    fn colour(self) -> Color32 {
        match self {
            Self::Pause => ORANGE,
            Self::Play => GREEN,
            Self::Bin | Self::Power => RED,
            Self::Sliders => VIOLET,
            Self::Windows | Self::Get => BLUE,
        }
    }

    fn draw(self, painter: &Painter, middle: Pos2) {
        let ink = Color32::WHITE;
        let stroke = |points: &[(f32, f32)], wide: f32| {
            let points: Vec<Pos2> = points.iter().map(|(x, y)| middle + vec2(*x, *y)).collect();
            paint::line(painter, &points, false, wide, ink);
        };
        match self {
            Self::Pause => [-2.75, 2.75].iter().for_each(|x| stroke(&[(*x, -4.0), (*x, 4.0)], 2.4)),
            Self::Play => {
                let points = [(-2.75, -4.5), (4.5, 0.0), (-2.75, 4.5)].map(|(x, y)| middle + vec2(x, y));
                painter.add(egui::Shape::convex_polygon(points.to_vec(), ink, Stroke::NONE));
                paint::line(painter, &points, true, 1.4, ink);
            }
            Self::Bin => {
                stroke(&[(-6.0, -3.75), (6.0, -3.75)], 1.6);
                stroke(&[(-2.0, -6.25), (2.0, -6.25)], 1.6);
                stroke(&[(-4.5, -3.5), (-3.9, 6.25), (3.9, 6.25), (4.5, -3.5)], 1.6);
            }
            Self::Sliders => {
                for (y, x) in [(-3.5, 2.5), (3.5, -2.5)] {
                    stroke(&[(-6.5, y), (6.5, y)], 1.6);
                    painter.circle_filled(middle + vec2(x, y), 2.9, ink);
                }
            }
            Self::Windows => {
                for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    painter.rect_filled(Rect::from_center_size(middle + 3.25 * vec2(x, y), Vec2::splat(5.5)), CornerRadius::same(1), ink);
                }
            }
            Self::Get => {
                stroke(&[(0.0, -5.6), (0.0, 1.6)], 1.75);
                stroke(&[(-3.4, -1.2), (0.0, 2.2), (3.4, -1.2)], 1.75);
                stroke(&[(-5.0, 5.6), (5.0, 5.6)], 1.75);
            }
            Self::Power => {
                let centre = middle + vec2(0.0, 0.5);
                paint::line(painter, &paint::arc(centre, 5.75, 0.12, 0.88), false, 1.75, ink);
                paint::line(painter, &[centre + vec2(0.0, -6.75), centre + vec2(0.0, -1.5)], false, 1.75, ink);
            }
        }
    }
}

/// What's at the end of a row.
#[derive(Clone, Copy)]
pub enum End<'a> {
    Nothing,
    Switch(bool),
    /// Leads to another page, with a word in front.
    Page(&'a str),
}

/// A coloured tile with a drawing, words, and a switch or something else at the end.
pub fn option(ui: &egui::Ui, rect: Rect, key: &str, words: &str, tile: Tile, end: End) -> bool {
    let id = Id::unique(("option", key));
    let answer = ui.interact(rect, id, Sense::click());
    answer.widget_info(|| match end {
        End::Switch(on) => egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, words),
        _ => egui::WidgetInfo::labeled(egui::Role::Button, true, words),
    });
    let (ctx, painter) = (ui.ctx(), ui.painter());
    glow(painter, rect, 10, white(16), near(ctx, &answer));
    focused(painter, rect, 10, &answer);
    let square = Rect::from_center_size(rect.left_center() + vec2(6.0 + 13.0, 0.0), Vec2::splat(26.0));
    painter.rect_filled(square, CornerRadius::same(7), tile.colour());
    tile.draw(painter, square.center());
    let edge = rect.right() - 6.0;
    let y = rect.center().y;
    let room = match end {
        End::Nothing => 0.0,
        End::Switch(on) => {
            let at = motion::turn(ctx, id.with("on"), on, motion::QUICK);
            let track = Rect::from_center_size(pos2(edge - 17.0, y), vec2(34.0, 20.0));
            painter.rect_filled(track, CornerRadius::same(10), white(38).lerp_to_gamma(BLUE, at));
            painter.circle_filled(pos2(egui::lerp(track.min.x + 10.0..=track.max.x - 10.0, at), y), 8.0, Color32::WHITE);
            42.0
        }
        End::Page(word) => {
            let tip = pos2(edge - 5.0, y);
            paint::line(painter, &[tip + vec2(-4.0, -4.0), tip, tip + vec2(-4.0, 4.0)], false, 1.6, QUIET);
            let galley = cut(painter, word, medium(13.0), 90.0, QUIET);
            let wide = galley.size().x;
            write(painter, pos2(tip.x - 12.0 - wide, y), galley);
            wide + 26.0
        }
    };
    let start = square.max.x + 11.0;
    write(painter, pos2(start, y), cut(painter, words, medium(14.0), edge - start - room, TEXT));
    answer.clicked()
}

/// Two sheets, the front one with a face: glad, or not so sure.
pub fn friend(painter: &Painter, middle: Pos2, colour: Color32, glad: bool) {
    let sheet = Vec2::splat(38.0);
    let (behind, front) = (Rect::from_center_size(middle - Vec2::splat(6.0), sheet), Rect::from_center_size(middle + Vec2::splat(6.0), sheet));
    painter.rect_filled(behind, CornerRadius::same(10), CHOSEN);
    painter.rect_filled(front.expand(3.0), CornerRadius::same(13), PANEL);
    painter.rect_filled(front, CornerRadius::same(10), colour);
    let face = front.center();
    let ink = Color32::WHITE;
    for side in [-1.0, 1.0] {
        painter.circle_filled(face + vec2(5.5 * side, -3.5), 2.0, ink);
    }
    if glad {
        paint::line(painter, &paint::arc(face + vec2(0.0, 0.5), 6.5, 0.35, 0.65), false, 2.0, ink);
    } else {
        paint::line(painter, &[face + vec2(-3.5, 6.0), face + vec2(3.5, 6.0)], false, 2.0, ink);
    }
}
