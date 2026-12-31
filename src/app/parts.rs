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
/// Words that could be chosen, and drawings that could be pressed.
const FAINT: Color32 = Color32::from_rgb(0x6A, 0x70, 0x75);
const SOFT: Color32 = Color32::from_rgb(0xB4, 0xB8, 0xBC);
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
pub fn focused(painter: &Painter, rect: Rect, radius: u8, answer: &Response) {
    if answer.has_focus() {
        painter.rect_stroke(rect, CornerRadius::same(radius), Stroke::new(1.5, BLUE), StrokeKind::Inside);
    }
}

pub fn press(ui: &egui::Ui, rect: Rect, id: Id, says: &str) -> Response {
    let answer = ui.interact(rect, id, Sense::click());
    answer.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, says));
    answer
}

pub fn near(ctx: &egui::Context, answer: &Response) -> f32 {
    motion::turn(ctx, answer.id.with("near"), answer.hovered() || answer.has_focus(), motion::QUICK)
}

/// Words side by side as the title, from the left edge, one of them chosen.
pub fn titles(ui: &egui::Ui, rect: Rect, words: &[&str], on: usize) -> Option<usize> {
    const GAP: f32 = 12.0;
    let painter = ui.painter();
    let mut left = rect.left();
    let mut clicked = None;
    for (at, word) in words.iter().enumerate() {
        let galley = cut(painter, word, bold(16.0), f32::INFINITY, TEXT);
        let part = Rect::from_min_size(pos2(left, rect.top()), vec2(galley.size().x, rect.height()));
        let answer = ui.interact(part.expand2(vec2(GAP / 2.0, 0.0)), Id::unique(("title", at)), Sense::click());
        answer.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, at == on, *word));
        let lit = motion::turn(ui.ctx(), answer.id.with("on"), at == on, motion::QUICK);
        let ink = FAINT.lerp_to_gamma(QUIET, near(ui.ctx(), &answer)).lerp_to_gamma(TEXT, lit);
        focused(painter, Rect::from_center_size(part.center(), vec2(part.width() + GAP - 1.0, 26.0)), 8, &answer);
        let start = pos2(motion::near(ui.ctx(), left), motion::near(ui.ctx(), rect.center().y - galley.size().y / 2.0));
        painter.galley_with_override_text_color(start, galley, ink);
        if answer.clicked() && at != on {
            clicked = Some(at);
        }
        left = part.right() + GAP;
    }
    clicked
}

/// Line drawings on a square of 24.
#[derive(Clone, Copy, PartialEq)]
pub enum Glyph {
    Search,
    Bin,
    Copy,
    /// Opens somewhere else.
    Out,
}

pub fn glyph(painter: &Painter, middle: Pos2, which: Glyph, size: f32, width: f32, ink: Color32) {
    let scale = size / 24.0;
    let at = |x: f32, y: f32| middle + scale * vec2(x - 12.0, y - 12.0);
    let line = |points: &[(f32, f32)], closed: bool| paint::line(painter, &points.iter().map(|(x, y)| at(*x, *y)).collect::<Vec<_>>(), closed, width * scale, ink);
    let round = |x: f32, y: f32, radius: f32, from: f32, to: f32| paint::arc(at(x, y), radius * scale, from, to);
    match which {
        Glyph::Search => {
            paint::circle(painter, at(10.6, 10.6), 6.4 * scale, width * scale, ink);
            line(&[(15.4, 15.4), (20.0, 20.0)], false);
        }
        Glyph::Bin => {
            line(&[(4.5, 6.5), (19.5, 6.5)], false);
            line(&[(9.0, 6.3), (9.0, 4.5), (15.0, 4.5), (15.0, 6.3)], false);
            line(&[(6.5, 6.8), (7.2, 19.5), (16.8, 19.5), (17.5, 6.8)], false);
            line(&[(10.2, 10.5), (10.2, 16.0)], false);
            line(&[(13.8, 10.5), (13.8, 16.0)], false);
        }
        Glyph::Copy => {
            paint::rounded(painter, Rect::from_min_max(at(9.0, 9.0), at(20.0, 20.0)), 3.0 * scale, width * scale, ink);
            let mut behind = vec![at(6.0, 15.0)];
            behind.extend(round(6.2, 12.8, 2.2, 0.55, 0.75));
            behind.extend(round(6.4, 6.4, 2.4, 0.75, 1.0));
            behind.extend(round(12.8, 6.2, 2.2, 0.0, 0.2));
            paint::line(painter, &behind[1..], false, width * scale, ink);
        }
        Glyph::Out => {
            let mut sheet = vec![at(10.5, 6.0)];
            sheet.extend(round(6.5, 8.5, 2.5, 1.0, 0.75));
            sheet.extend(round(6.5, 17.5, 2.5, 0.75, 0.5));
            sheet.extend(round(15.5, 17.5, 2.5, 0.5, 0.25));
            sheet.push(at(18.0, 13.5));
            paint::line(painter, &sheet, false, width * scale, ink);
            line(&[(14.5, 4.0), (20.0, 4.0), (20.0, 9.5)], false);
            line(&[(20.0, 4.0), (11.5, 12.5)], false);
        }
    }
}

/// Six teeth, so a sixth of a turn brings it back to where it was.
fn cog(painter: &Painter, middle: Pos2, scale: f32, width: f32, ink: Color32, turn: f32) {
    // Each tooth from its foot up, across and down again, with its corners taken off. In parts of a turn from its middle, and how far out.
    const TOOTH: [(f32, f32); 6] = [(-0.052, 7.2), (-0.040, 9.3), (-0.028, 9.9), (0.028, 9.9), (0.040, 9.3), (0.052, 7.2)];
    let points: Vec<Pos2> = (0..6)
        .flat_map(|tooth| TOOTH.map(|(aside, far)| (tooth as f32 / 6.0 + aside + turn, far)))
        .map(|(at, far)| middle + far * scale * vec2((at * std::f32::consts::TAU).sin(), -(at * std::f32::consts::TAU).cos()))
        .collect();
    paint::line(painter, &points, true, width, ink);
    paint::circle(painter, middle, 3.1 * scale, width, ink);
}

/// The way to the settings. It turns a little when it's pointed at.
pub fn gear(ui: &egui::Ui, middle: Pos2) -> bool {
    let turned = Id::unique("gear turns");
    let on = ui.rect_contains_pointer(Rect::from_center_size(middle, Vec2::splat(30.0)));
    let turn = motion::turn(ui.ctx(), turned, on, 0.4) / 6.0;
    tool(ui, middle, "Settings", |painter, middle, ink| cog(painter, middle, 0.75, 1.35, ink, turn)).clicked()
}

/// A drawing that can be pressed, without a box until it's pointed at.
pub fn tool(ui: &egui::Ui, middle: Pos2, says: &str, draw: impl FnOnce(&Painter, Pos2, Color32)) -> Response {
    let rect = Rect::from_center_size(middle, Vec2::splat(30.0));
    let answer = press(ui, rect, Id::unique(("tool", says)), says);
    let lit = near(ui.ctx(), &answer);
    glow(ui.painter(), rect, 9, white(18), lit);
    focused(ui.painter(), rect, 9, &answer);
    draw(ui.painter(), middle, SOFT.lerp_to_gamma(TEXT, lit));
    answer
}

/// From one colour at the top to another at the bottom.
pub fn fade(painter: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::Mesh::default();
    for (corner, ink) in [(rect.left_top(), top), (rect.right_top(), top), (rect.left_bottom(), bottom), (rect.right_bottom(), bottom)] {
        mesh.colored_vertex(corner, ink);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    painter.add(mesh);
}

/// What's seen through the glass: a shape without its edges.
pub struct Blur {
    pub rect: Rect,
    /// How far its edges run out, across and down.
    pub soft: Vec2,
    pub colour: Color32,
    pub strength: f32,
}

impl Blur {
    fn at(&self, at: Pos2) -> f32 {
        let step = |far: f32, soft: f32| motion::glide(far / soft + 0.5);
        self.strength * step(at.x - self.rect.min.x, self.soft.x) * step(self.rect.max.x - at.x, self.soft.x) * step(at.y - self.rect.min.y, self.soft.y) * step(self.rect.max.y - at.y, self.soft.y)
    }
}

/// A bar of glass with round ends, the same as in Stash. What's under it shines through without its edges, brightest at the top.
pub fn glass(painter: &Painter, bar: Rect, blurs: &[Blur]) {
    const ENDS: usize = 9;
    const DOWN: usize = 10;
    let round = bar.height() / 2.0;
    let mut across: Vec<(f32, f32)> = (0..=ENDS).map(|i| (i as f32 / ENDS as f32 * std::f32::consts::FRAC_PI_2).sin_cos()).map(|(sin, cos)| (bar.min.x + round * (1.0 - cos), sin * round)).collect();
    let steps = ((bar.width() - 2.0 * round) / 6.0) as usize;
    let far = |i: usize| bar.min.x + round + (bar.width() - 2.0 * round) * i as f32 / steps as f32;
    across.extend((1..steps).map(|i| (far(i), round)));
    let ends: Vec<_> = across[..=ENDS].iter().rev().map(|(x, high)| (bar.max.x - (x - bar.min.x), *high)).collect();
    across.extend(ends);
    let close: Vec<&Blur> = blurs.iter().filter(|blur| blur.rect.expand2(blur.soft).intersects(bar)).collect();
    let mut mesh = egui::Mesh::default();
    for (i, (x, high)) in across.iter().enumerate() {
        for j in 0..=DOWN {
            let down = j as f32 / DOWN as f32;
            let at = pos2(*x, bar.center().y + high * (2.0 * down - 1.0) * 0.98);
            let ink = close.iter().fold(PANEL, |ink, blur| ink.lerp_to_gamma(blur.colour, blur.at(at)));
            let light = 0.125 - 0.055 * (at.y - bar.min.y) / bar.height();
            mesh.colored_vertex(at, ink.lerp_to_gamma(Color32::from_rgb(0x1C, 0x1F, 0x21), 0.40).lerp_to_gamma(Color32::WHITE, light));
            if i > 0 && j > 0 {
                let here = (i * (DOWN + 1) + j) as u32;
                let before = here - (DOWN as u32 + 1);
                mesh.add_triangle(here, here - 1, before);
                mesh.add_triangle(here - 1, before, before - 1);
            }
        }
    }
    // It stands a little off what's under it.
    painter.add(egui::epaint::Shadow { offset: [0, 2], blur: 10, spread: 0, color: Color32::from_black_alpha(70) }.as_shape(bar, CornerRadius::same(round as u8)));
    painter.add(mesh);
    painter.rect_stroke(bar, CornerRadius::same(round as u8), Stroke::new(1.0, white(34)), StrokeKind::Inside);
    let mut light = egui::Mesh::default();
    for (i, (x, strong)) in [(bar.min.x + round * 0.7, 0), (bar.min.x + round * 2.2, 40), (bar.max.x - round * 2.2, 40), (bar.max.x - round * 0.7, 0)].into_iter().enumerate() {
        light.colored_vertex(pos2(x, bar.min.y), white(strong));
        light.colored_vertex(pos2(x, bar.min.y + 1.0), white(strong));
        if i > 0 {
            let v = i as u32 * 2;
            light.add_triangle(v - 2, v - 1, v);
            light.add_triangle(v - 1, v, v + 1);
        }
    }
    painter.add(light);
}

/// A button with round ends, with a drawing in front of its words if there's one.
pub fn pill(ui: &egui::Ui, rect: Rect, words: &str, drawing: Option<Glyph>, main: bool) -> bool {
    let answer = press(ui, rect, Id::unique(("pill", words)), words);
    let (ctx, painter) = (ui.ctx(), ui.painter());
    let lit = near(ctx, &answer);
    let down = motion::turn(ctx, answer.id.with("down"), answer.is_pointer_button_down_on(), 0.08);
    let fill = if main { BLUE.lerp_to_gamma(Color32::from_rgb(0x55, 0x93, 0xF5), lit) } else { white((20.0 + 12.0 * lit) as u8) };
    let round = (rect.height() / 2.0) as u8;
    painter.rect_filled(rect.shrink(down), CornerRadius::same(round), fill);
    if answer.has_focus() {
        painter.rect_stroke(rect.expand(2.0), CornerRadius::same(round + 2), Stroke::new(1.5, if main { TEXT } else { BLUE }), StrokeKind::Inside);
    }
    let ink = if main { Color32::WHITE } else { TEXT };
    let galley = cut(painter, words, bold(13.5), rect.width() - 24.0, ink);
    let front = if drawing.is_some() { 23.0 } else { 0.0 };
    let left = rect.center().x - (galley.size().x + front) / 2.0;
    if let Some(drawing) = drawing {
        glyph(painter, pos2(motion::near(ctx, left + 8.0), rect.center().y), drawing, 16.0, 1.9, ink);
    }
    write(painter, pos2(left + front, rect.center().y), galley);
    answer.clicked()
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
