//! Draws the app's icon: two sheets on a dark tile, the front one blue. Writes assets/icon.png and assets/icon.ico.
use image::{ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;

fn inside(x: f32, y: f32, (left, top, right, bottom): (f32, f32, f32, f32), r: f32) -> bool {
    let (dx, dy) = ((left + r - x).max(x - right + r).max(0.0), (top + r - y).max(y - bottom + r).max(0.0));
    x >= left && x <= right && y >= top && y <= bottom && dx.hypot(dy) <= r
}

fn draw(size: usize) -> RgbaImage {
    RgbaImage::from_fn(size as u32, size as u32, |px, py| {
        let mut sum = [0f32; 4];
        for i in 0..64 {
            let (x, y) = ((px as f32 + (i % 8) as f32 / 8.0 + 0.0625) / size as f32, (py as f32 + (i / 8) as f32 / 8.0 + 0.0625) / size as f32);
            if !inside(x, y, (0.0, 0.0, 1.0, 1.0), 0.225) {
                continue;
            }
            let mut colour = [0, 1, 2].map(|c| [43.0, 47.0, 51.0][c] * (1.0 - y) + [23.0, 25.0, 27.0][c] * y);
            if inside(x, y, (0.2, 0.2, 0.62, 0.62), 0.09) {
                colour = [246.0; 3];
            }
            // A dark edge between the two.
            if inside(x, y, (0.325, 0.325, 0.845, 0.845), 0.135) {
                colour = [30.0, 33.0, 36.0];
            }
            if inside(x, y, (0.38, 0.38, 0.8, 0.8), 0.09) {
                colour = [75.0, 143.0, 245.0];
            }
            (0..3).for_each(|c| sum[c] += colour[c]);
            sum[3] += 1.0;
        }
        let whole = |c: usize| if sum[3] > 0.0 { (sum[c] / sum[3]).round() as u8 } else { 0 };
        Rgba([whole(0), whole(1), whole(2), (sum[3] * 255.0 / 64.0) as u8])
    })
}

fn main() {
    draw(256).save("assets/icon.png").unwrap();
    let sizes = [16usize, 24, 32, 48, 64, 128, 256];
    let pictures: Vec<Vec<u8>> = sizes.iter().map(|s| { let mut to = Cursor::new(Vec::new()); draw(*s).write_to(&mut to, ImageFormat::Png).unwrap(); to.into_inner() }).collect();
    let mut file = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut at = 6 + 16 * sizes.len();
    for (size, data) in sizes.iter().zip(&pictures) {
        file.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
        file.extend((data.len() as u32).to_le_bytes());
        file.extend((at as u32).to_le_bytes());
        at += data.len();
    }
    pictures.iter().for_each(|p| file.extend(p));
    std::fs::write("assets/icon.ico", file).unwrap();
}
