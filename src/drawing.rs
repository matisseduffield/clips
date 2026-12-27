//! The small line drawings, as lines on a square of 20 around the middle, for the popup, the taskbar and the app's own icon.

use std::f32::consts::TAU;

pub struct Line {
    pub points: Vec<(f32, f32)>,
    pub closed: bool,
}

pub fn open(points: Vec<(f32, f32)>) -> Line {
    Line { points, closed: false }
}

/// Points along part of a circle, clockwise from the top, a whole turn being 1.
pub fn arc((x, y): (f32, f32), radius: f32, from: f32, to: f32) -> Vec<(f32, f32)> {
    let steps = (((to - from).abs() * 60.0).ceil() as usize).max(2);
    (0..=steps)
        .map(|i| {
            let turn = (from + (to - from) * i as f32 / steps as f32) * TAU;
            (x + radius * turn.sin(), y - radius * turn.cos())
        })
        .collect()
}

pub fn boxed((x, y): (f32, f32), (w, h): (f32, f32), round: f32) -> Line {
    let (w, h) = (w / 2.0 - round, h / 2.0 - round);
    let points = [((x + w, y - h), 0.0), ((x + w, y + h), 0.25), ((x - w, y + h), 0.5), ((x - w, y - h), 0.75)];
    Line { points: points.into_iter().flat_map(|(corner, from)| arc(corner, round, from, from + 0.25)).collect(), closed: true }
}

/// Two sheets, one behind the other: a copy.
pub fn sheets() -> Vec<Line> {
    let mut behind = vec![(-3.6, 4.6), (-5.6, 4.6)];
    behind.extend(arc((-5.6, 2.2), 2.4, 0.5, 0.75));
    behind.extend(arc((-5.6, -5.6), 2.4, 0.75, 1.0));
    behind.extend(arc((2.2, -5.6), 2.4, 0.0, 0.25));
    behind.push((4.6, -3.6));
    vec![boxed((2.6, 2.6), (11.6, 11.6), 2.6), open(behind)]
}

/// Red, green, blue and how solid, from the top: these lines in one colour, `part` of the square high.
pub fn dots(lines: &[Line], size: usize, part: f32, thick: f32, colour: [u8; 3]) -> Vec<u8> {
    const FINE: usize = 5;
    let scale = 20.0 / (size as f32 * part);
    let pieces: Vec<_> = lines
        .iter()
        .flat_map(|line| {
            let last = if line.closed { Some((line.points[line.points.len() - 1], line.points[0])) } else { None };
            line.points.windows(2).map(|two| (two[0], two[1])).chain(last)
        })
        .collect();
    let covered = |x: f32, y: f32| {
        pieces.iter().any(|(a, b)| {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let long = dx * dx + dy * dy;
            let at = if long > 0.0 { (((x - a.0) * dx + (y - a.1) * dy) / long).clamp(0.0, 1.0) } else { 0.0 };
            (x - a.0 - at * dx).hypot(y - a.1 - at * dy) <= thick / 2.0
        })
    };
    let mut dots = Vec::with_capacity(size * size * 4);
    for i in 0..size * size {
        let middle = size as f32 / 2.0;
        let full = (0..FINE * FINE).filter(|j| {
            let x = (i % size) as f32 + ((j % FINE) as f32 + 0.5) / FINE as f32 - middle;
            let y = (i / size) as f32 + ((j / FINE) as f32 + 0.5) / FINE as f32 - middle;
            covered(x * scale, y * scale)
        });
        dots.extend(colour);
        dots.push((full.count() * 255 / (FINE * FINE)) as u8);
    }
    dots
}
