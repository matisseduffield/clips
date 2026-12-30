//! Made-up copies for the demo, the tests and the pictures. None of these people, places or programs exist.

use clips::{clip::Source, keeper::{Keeper, New}, shapes};
use image::{Rgba, RgbaImage};

pub fn source(name: &str) -> Source {
    Source { name: name.into(), path: format!("C:\\Made up\\{}.exe", name.to_lowercase()) }
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0))
}

fn dot(colour: [f32; 3]) -> Rgba<u8> {
    let [r, g, b] = colour.map(|c| c.clamp(0.0, 255.0) as u8);
    Rgba([r, g, b, 255])
}

/// Hills under a low sun.
pub fn hills(wide: u32, high: u32, day: bool) -> RgbaImage {
    let (above, low, near, far) = if day { ([92.0, 160.0, 226.0], [214.0, 234.0, 246.0], [38.0, 108.0, 84.0], [116.0, 176.0, 160.0]) } else { ([50.0, 44.0, 104.0], [255.0, 158.0, 112.0], [34.0, 26.0, 60.0], [142.0, 78.0, 122.0]) };
    RgbaImage::from_fn(wide, high, |px, py| {
        let (x, y) = (px as f32 / high as f32, py as f32 / high as f32);
        let mut colour = mix(above, low, y * 1.45);
        let sun = (x - 1.15).hypot(y - 0.42);
        colour = mix(colour, [255.0, 238.0, 200.0], ((0.115 - sun) * high as f32).clamp(0.0, 1.0));
        for (i, (base, tall, wave)) in [(0.62, 0.07, 3.1), (0.72, 0.06, 4.7), (0.84, 0.05, 2.3)].into_iter().enumerate() {
            let edge = base + tall * (x * wave + i as f32 * 1.7).sin() + 0.02 * (x * wave * 2.7).sin();
            colour = mix(colour, mix(far, near, i as f32 / 2.0), ((y - edge) * high as f32).clamp(0.0, 1.0));
        }
        dot(colour)
    })
}

/// A chart, as copied from a page.
pub fn chart(wide: u32, high: u32) -> RgbaImage {
    const BARS: [f32; 9] = [0.35, 0.5, 0.42, 0.63, 0.58, 0.74, 0.66, 0.82, 0.9];
    RgbaImage::from_fn(wide, high, |px, py| {
        let (x, y) = (px as f32 / wide as f32, py as f32 / high as f32);
        let at = (x - 0.06) / 0.88 * BARS.len() as f32;
        let bar = at >= 0.0 && (at as usize) < BARS.len() && (0.18..0.82).contains(&at.fract()) && y < 0.9 && 1.0 - y < BARS[at as usize] * 0.8 + 0.1;
        if bar {
            dot(if at as usize == 8 { [63.0, 130.0, 238.0] } else { [170.0, 198.0, 240.0] })
        } else {
            dot(if (0.9..0.905).contains(&y) { [190.0; 3] } else { [246.0, 247.0, 249.0] })
        }
    })
}

/// Something small, see-through around it.
pub fn badge() -> RgbaImage {
    RgbaImage::from_fn(48, 48, |x, y| {
        let far = (x as f32 - 23.5).hypot(y as f32 - 23.5);
        let Rgba([r, g, b, _]) = dot(mix([255.0, 199.0, 92.0], [255.0, 138.0, 92.0], y as f32 / 48.0));
        Rgba([r, g, b, ((23.0 - far).clamp(0.0, 1.0) * 255.0) as u8])
    })
}

/// The oldest first: seconds ago, from which program, and what.
pub fn all() -> Vec<(u64, &'static str, New)> {
    let text = |words: &str| New::Text(words.into());
    let files = |paths: &[&str]| New::Files(paths.iter().map(|path| (*path).to_owned()).collect());
    let picture = |picture: RgbaImage| New::Picture(shapes::shot_of(&picture).unwrap());
    vec![
        (9 * 86_400, "Paint", picture(badge())),
        (6 * 86_400, "Notes", text("12 Harbour Lane, Eastbridge")),
        (4 * 86_400, "Files", files(&["C:\\Made up\\Invoice 0042.pdf"])),
        (3 * 86_400, "Browser", picture(hills(1200, 800, true))),
        (2 * 86_400, "Browser", text("https://www.birchandbloom.example/recipes/lemon-tart?serves=6")),
        (30 * 3600, "Editor", text("rgb(139, 123, 255)")),
        (26 * 3600, "Browser", picture(chart(900, 600))),
        (9 * 3600, "Mail", text("Thanks Robin, see you all on Thursday at six. I’ll bring the projector and the long cable.")),
        (5 * 3600, "Files", files(&["C:\\Made up\\Trip\\Harbour.jpg", "C:\\Made up\\Trip\\Lighthouse.jpg", "C:\\Made up\\Trip\\Map.pdf"])),
        (3 * 3600, "Browser", text("https://maps.example.com/eastbridge/old-lighthouse")),
        (48 * 60, "Browser", picture(hills(1920, 1080, false))),
        (22 * 60, "Editor", text("#3F82EE")),
        (6 * 60, "Notes", text("Milk, eggs, sourdough, two lemons")),
        (60, "Browser", text("https://example.com/tickets/spring-concert")),
        (8, "Mail", text("Let’s meet at the old lighthouse at 10")),
    ]
}

/// What was copied before all of that, for the big window.
#[cfg(any(test, feature = "demo"))]
fn older() -> Vec<(u64, &'static str, New)> {
    let text = |words: &str| New::Text(words.into());
    let picture = |picture: RgbaImage| New::Picture(shapes::shot_of(&picture).unwrap());
    let day = 86_400;
    vec![
        (27 * day, "Notes", text("Wi-Fi at the cabin: ask Robin")),
        (26 * day, "Browser", text("https://www.example.com/walks/eastbridge-to-the-old-mill")),
        (25 * day + 7200, "Editor", text("hsl(152, 56%, 48%)")),
        (25 * day, "Mail", text("Hi Alex,\n\nThe boat leaves at ten from the small pier, so let’s meet at half past nine. The café next to it opens at eight if you’d like breakfast first.\n\nThings to bring:\n• a warm jumper, it’s always windy on the water\n• the tickets, printed or on your phone\n• something for lunch, as there’s no shop on the island\n\nThe last boat back is at half past four. If the weather turns they put up a sign at the pier in the morning, and we’ll go to the museum instead.\n\nSee you there,\nRobin")),
        (22 * day, "Paint", picture(hills(1600, 600, true))),
        (21 * day, "Files", New::Files(vec!["C:\\Made up\\Budget 2027.xlsx".into(), "C:\\Made up\\Notes.txt".into()])),
        (20 * day, "Browser", text("https://library.example.org/opening-hours")),
        (18 * day, "Notes", text("Paint for the hallway: warm white, two tins")),
        (17 * day, "Editor", text("#FF9E84")),
        (15 * day, "Mail", text("Your parcel is at the corner shop, bring the card")),
        (14 * day, "Browser", picture(chart(1200, 900))),
        (12 * day, "Browser", text("https://www.birchandbloom.example/recipes/sourdough")),
        (11 * day, "Notes", text("Dentist, Tuesday at 9:40")),
        (10 * day, "Files", New::Files(vec!["C:\\Made up\\Tickets.pdf".into()])),
    ]
}

#[cfg(any(test, feature = "demo"))]
pub fn fill_more_at(keeper: &mut Keeper, now: u64) {
    for (ago, name, new) in older() {
        keeper.add(new, source(name), now - ago).unwrap();
    }
    fill_all(keeper, now);
}

/// Which of them is pinned.
const PINNED: &str = "12 Harbour Lane, Eastbridge";

pub fn fill_at(keeper: &mut Keeper, now: u64) {
    if keeper.clips().is_empty() {
        fill_all(keeper, now);
    }
}

fn fill_all(keeper: &mut Keeper, now: u64) {
    for (ago, name, new) in all() {
        let id = keeper.add(new, source(name), now - ago).unwrap();
        if keeper.get(&id).and_then(|clip| clip.body.text()) == Some(PINNED) {
            keeper.pin(&id, true, now - ago).unwrap();
        }
    }
}

/// What gets copied while someone's watching, one after the other.
#[cfg(any(test, feature = "demo"))]
pub fn next(at: usize) -> (&'static str, clips::board::Raw) {
    let all = [("Mail", "Table for four at seven, by the window"), ("Browser", "https://www.example.com/harbour-walks"), ("Notes", "Sunscreen, water, the good camera"), ("Editor", "#34C16B")];
    let (from, words) = all[at % all.len()];
    (from, clips::board::Raw::Text(words.into()))
}

/// What another start of the demo can ask of the one that's running.
#[cfg(any(test, feature = "demo"))]
pub mod ask {
    pub const NEW: usize = 1;
    pub const SETTINGS: usize = 2;
}

/// `--new` and `--settings`. Opening the popup is what every start does, and `--quit` is every program's.
#[cfg(any(test, feature = "demo"))]
pub fn asked(args: impl Iterator<Item = String>) -> Option<usize> {
    args.skip(1).find_map(|arg| match arg.as_str() {
        "--new" => Some(ask::NEW),
        "--settings" => Some(ask::SETTINGS),
        _ => None,
    })
}

/// Beside the program, so it's in nobody's way.
#[cfg(feature = "demo")]
pub fn folder() -> std::path::PathBuf {
    if std::env::var_os("CLIPSDEMO_DIR").is_some() {
        return popup::platform::data_folder();
    }
    std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("Made-up copies"))).unwrap_or_else(popup::platform::data_folder)
}

/// The same from the start every time.
#[cfg(feature = "demo")]
pub fn fill(keeper: &mut Keeper) {
    let now = clips::engine::now();
    let _ = keeper.clear(true, now);
    fill_more_at(keeper, now);
}
