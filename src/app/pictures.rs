//! Pictures of the popup without a window: the triangles a frame is made of, filled in by hand the way the graphics card does it.
//! Taken from Mixer.
//!
//! `CLIPS_PICTURES=<folder> cargo test pictures -- --ignored` puts one of each scene in that folder. Everything in them is made up.

use super::tests::Screen;
use std::path::PathBuf;
use super::*;
use eframe::{
    egui::{ClippedPrimitive, Event as E, ImageData, Mesh, TextureId, epaint::Primitive, epaint::textures::TexturesDelta},
    epaint::ClippedShape,
};

/// What the last frame drew, and the pictures and letters it was drawn with.
#[derive(Default)]
pub struct Paper {
    textures: HashMap<TextureId, ([usize; 2], Vec<Color32>)>,
    pub shapes: Vec<ClippedShape>,
}

impl Paper {
    pub fn take(&mut self, mut delta: TexturesDelta, shapes: Vec<ClippedShape>) {
        for (id, changes) in delta.set.drain() {
            for change in changes {
                let ImageData::Color(image) = change.image;
                let Some([left, top]) = change.pos else {
                    self.textures.insert(id, (image.resolution(), image.pixels().to_vec()));
                    continue;
                };
                let (size, dots) = self.textures.get_mut(&id).expect("a part of a texture that isn't there");
                for (y, line) in image.pixels().chunks_exact(image.resolution()[0]).enumerate() {
                    let start = (top + y) * size[0] + left;
                    dots[start..start + line.len()].copy_from_slice(line);
                }
            }
        }
        for id in delta.free.drain() {
            self.textures.remove(&id);
        }
        self.shapes = shapes;
    }

    /// This many points of the frame from the top left, `scale` dots to a point, on a plain colour.
    pub fn draw(&self, ctx: &egui::Context, size: Vec2, scale: f32, back: Color32) -> image::RgbaImage {
        let wide = (size * scale).round();
        let mut out = Sheet { wide: wide.x as usize, high: wide.y as usize, dots: vec![floats(back); wide.x as usize * wide.y as usize] };
        for ClippedPrimitive { clip_rect, primitive } in ctx.tessellate(self.shapes.clone(), scale) {
            let Primitive::Mesh(mesh) = primitive else { continue };
            let clip = Rect::from_min_max((clip_rect.min.to_vec2() * scale).round().to_pos2(), (clip_rect.max.to_vec2() * scale).round().to_pos2());
            out.fill(&mesh, clip, scale, &self.textures[&mesh.texture_id]);
        }
        image::RgbaImage::from_fn(out.wide as u32, out.high as u32, |x, y| image::Rgba(out.dots[y as usize * out.wide + x as usize].map(|c| (c * 255.0).round().clamp(0.0, 255.0) as u8)))
    }
}

fn floats(colour: Color32) -> [f32; 4] {
    colour.to_array().map(|c| f32::from(c) / 255.0)
}

struct Sheet {
    wide: usize,
    high: usize,
    dots: Vec<[f32; 4]>,
}

impl Sheet {
    fn fill(&mut self, mesh: &Mesh, clip: Rect, scale: f32, texture: &([usize; 2], Vec<Color32>)) {
        let clip = clip.intersect(Rect::from_min_size(Pos2::ZERO, vec2(self.wide as f32, self.high as f32)));
        for three in mesh.indices.chunks_exact(3) {
            let mut corners = [0, 1, 2].map(|i| &mesh.vertices[three[i] as usize]);
            let mut at = corners.map(|corner| corner.pos * scale);
            let cross = |a: Pos2, b: Pos2, p: Pos2| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
            let mut area = cross(at[0], at[1], at[2]);
            if area == 0.0 {
                continue;
            }
            if area < 0.0 {
                corners.swap(1, 2);
                at.swap(1, 2);
                area = -area;
            }
            let colours = corners.map(|corner| floats(corner.color));
            let around = Rect::from_points(&at).intersect(clip);
            if !around.is_positive() {
                continue;
            }
            for y in around.top().floor() as usize..(around.bottom().ceil() as usize).min(self.high) {
                for x in around.left().floor() as usize..(around.right().ceil() as usize).min(self.wide) {
                    let middle = pos2(x as f32 + 0.5, y as f32 + 0.5);
                    if !clip.contains(middle) {
                        continue;
                    }
                    // How much each corner counts. A dot right on the edge of two triangles belongs to only one of them.
                    let part = [(1, 2), (2, 0), (0, 1)].map(|(a, b)| {
                        let (way, much) = (at[b] - at[a], cross(at[a], at[b], middle));
                        let mine = way.y < 0.0 || (way.y == 0.0 && way.x > 0.0);
                        if much > 0.0 || (much == 0.0 && mine) { much / area } else { -1.0 }
                    });
                    if part.iter().any(|part| *part < 0.0) {
                        continue;
                    }
                    let mix = |of: [f32; 3]| of[0] * part[0] + of[1] * part[1] + of[2] * part[2];
                    let dot = looked_up(texture, mix(corners.map(|c| c.uv.x)), mix(corners.map(|c| c.uv.y)));
                    let ink: [f32; 4] = std::array::from_fn(|i| dot[i] * mix([colours[0][i], colours[1][i], colours[2][i]]));
                    let under = &mut self.dots[y * self.wide + x];
                    *under = std::array::from_fn(|i| ink[i] + under[i] * (1.0 - ink[3]));
                }
            }
        }
    }
}

/// Between the four nearest dots of a texture.
fn looked_up((size, dots): &([usize; 2], Vec<Color32>), u: f32, v: f32) -> [f32; 4] {
    let (x, y) = (u * size[0] as f32 - 0.5, v * size[1] as f32 - 0.5);
    let dot = |x: f32, y: f32| floats(dots[(y.max(0.0) as usize).min(size[1] - 1) * size[0] + (x.max(0.0) as usize).min(size[0] - 1)]);
    let (left, top) = (x.floor(), y.floor());
    let (right, down) = (x - left, y - top);
    let four = [(dot(left, top), (1.0 - right) * (1.0 - down)), (dot(left + 1.0, top), right * (1.0 - down)), (dot(left, top + 1.0), (1.0 - right) * down), (dot(left + 1.0, top + 1.0), right * down)];
    std::array::from_fn(|i| four.iter().map(|(dot, part)| dot[i] * part).sum())
}

const WALL: Color32 = Color32::from_rgb(0x49, 0x69, 0x5F);

#[test]
#[ignore = "only when pictures are wanted"]
fn pictures() {
    let folder = PathBuf::from(std::env::var_os("CLIPS_PICTURES").expect("CLIPS_PICTURES says where they go"));
    std::fs::create_dir_all(&folder).unwrap();
    const SCALE: f32 = 2.0;
    let save = |name: &str, screen: &Screen| screen.paper.draw(&screen.ctx, screen.size(), SCALE, WALL).save(folder.join(format!("{name}.png"))).unwrap();
    let list = |at: usize, x: f32| pos2(ROOM + x, ROOM + 48.0 + OPTION * (at as f32 + 0.5));
    let full = || Screen::full(SCALE);
    std::thread::scope(|all| {
        all.spawn(|| {
            use renew::Stage;
            let mut s = full();
            for (name, stage) in [("found", Stage::Found), ("getting", Stage::Getting(62)), ("trouble", Stage::Trouble("No internet".into())), ("done", Stage::Done)] {
                tests::found(&s, stage);
                for page in [Page::History, Page::News] {
                    s.app.page = page;
                    s.wait(0.5);
                    save(&format!("update {name} {page:?}"), &s);
                }
            }
            tests::found(&s, Stage::Found);
            s.app.updates.not_now();
            s.open(true);
            save("update menu", &s);
            tests::found(&s, Stage::Found);
            s.settings(settings::Section::About);
            save("update about", &s);
        });
        all.spawn(|| {
            let mut s = full();
            save("01 history", &s);
            s.point(list(2, 100.0));
            save("02 pointed at", &s);
            s.click(list(2, 279.0));
            s.point(list(2, 279.0));
            save("03 pinned", &s);
            s.point(pos2(ROOM + 100.0, ROOM + 48.0 + 4.0 * OPTION + 50.0));
            save("04 image pointed at", &s);
            for _ in 0..20 {
                s.wheel(-1.0);
            }
            s.wait(0.5);
            save("05 scrolled to the end", &s);
            for (at, words, name) in [(0, "Thanks", "text"), (1, "maps", "link"), (2, "Harbour", "files"), (3, "#3F", "colour")] {
                for keys in [false, true] {
                    let mut s = full();
                    s.open(false);
                    if keys {
                        s.app.front = Some(Front::nobody());
                    }
                    s.write(words);
                    s.other_click(list(0, 100.0));
                    s.wait(0.5);
                    save(&format!("3{at} opened {name}{}", if keys { " by the keys" } else { "" }), &s);
                }
            }
            for at in 0..4 {
                let mut s = full();
                s.press("Images");
                s.other_click(pos2(ROOM + if at % 2 == 0 { 70.0 } else { 200.0 }, ROOM + if at < 2 { 90.0 } else { 200.0 }));
                s.sharp();
                save(&format!("35 opened image {at}"), &s);
            }
            let mut s = full();
            let long = "The lighthouse opens at ten, and the last boat back leaves at half past four. Bring warm clothes, as it’s windy up there even in July.\n\n".repeat(12);
            s.app.keep(|keeper| keeper.add(clips::keeper::New::Text(long), demo::source("Notes"), tests::NOW).map(drop));
            s.wait(0.5);
            s.other_click(list(0, 100.0));
            s.wait(0.5);
            save("36 opened long", &s);
            s.point(pos2(ROOM + 100.0, ROOM + 150.0));
            s.wheel(-2.0);
            s.wait(0.5);
            save("37 opened long, further down", &s);
        });
        all.spawn(|| {
            let mut s = full();
            for (at, name) in ["Text", "Links", "Images", "Files"].into_iter().enumerate() {
                s.press(name);
                s.point(pos2(5.0 + ROOM, ROOM + 5.0));
                save(&format!("{:02} {}", at + 6, name.to_lowercase()), &s);
            }
            s.press("Images");
            s.point(pos2(ROOM + 70.0, ROOM + 94.0));
            save("08b images pointed at", &s);
            s.press("All");
            s.write("lighthouse");
            save("10 search", &s);
            s.write("zzz");
            save("11 nothing found", &s);
        });
        all.spawn(|| {
            let mut s = Screen::empty(SCALE);
            save("12 empty", &s);
            s.press("Add an example");
            save("13 only one", &s);
            for (at, name) in ["Links", "Images", "Files"].into_iter().enumerate() {
                s.press(name);
                save(&format!("{} no {}", 14 + at, name.to_lowercase()), &s);
            }
            s.app.pause(true);
            s.app.keep(|keeper| keeper.clear(true, 1));
            s.open(false);
            save("17 empty and paused", &s);
        });
        all.spawn(|| {
            let mut s = full();
            s.open(true);
            save("18 menu", &s);
            s.point(s.at("Settings"));
            s.wait(0.5);
            save("19 menu, lit", &s);
            s.app.pause(true);
            s.wait(0.1);
            save("20 menu, paused", &s);
            s.open(false);
            save("24 paused", &s);
            s.app.note = Some("Another app is using the clipboard".into());
            s.wait(0.1);
            save("25 trouble", &s);
            s.app.pause(false);
            s.app.note = None;
            *s.app.engine.missed.lock().unwrap() = Some((clips::board::Skip::Near("Stash"), tests::NOW));
            s.open(false);
            save("26 left out", &s);
            *s.app.engine.missed.lock().unwrap() = None;
            s.app.prefs.paused = false;
            for day in 1..5 {
                s.app.keep(|keeper| keeper.add(clips::keeper::New::Picture(clips::shapes::shot_of(&demo::hills(700 + day, 500, day % 2 == 0)).unwrap()), demo::source("Paint"), tests::NOW - u64::from(day)).map(drop)).unwrap().unwrap();
            }
            for (name, part) in [("a few", 0.3), ("almost full", 0.94)] {
                s.app.keep(|keeper| keeper.limits.pictures = (keeper.room_used() as f64 / part) as u64).unwrap();
                s.open(false);
                s.press("Images");
                // As if they were large ones.
                s.app.room = Some(((1024.0 * part) as u64 * (1 << 20), 1 << 30));
                s.wait(0.5);
                save(&format!("28 meter, {name}"), &s);
            }
            s.point(s.at("More"));
            save("28 meter, pointed at", &s);
            s.press("More");
            save("28 meter, more", &s);
        });
        all.spawn(|| {
            let mut s = Screen::empty(SCALE);
            s.app.prefs.height = clips::prefs::Height::Short;
            s.app.keep(|keeper| demo::fill_at(keeper, tests::NOW));
            s.open(false);
            save("21 short", &s);
            s.app.prefs.height = clips::prefs::Height::Tall;
            s.app.prefs.pinned_top = true;
            s.open(false);
            save("22 tall, pinned on top", &s);
            let s = Screen::start(SCALE, |folder| {
                std::fs::write(clips::vault::file(folder), "nonsense").unwrap();
            });
            save("27 damaged", &s);
            // Half-way: another word is chosen, and it opens.
            let mut s = full();
            s.click(s.at("Links"));
            for at in 0..4 {
                save(&format!("y choose {at}"), &s);
                s.wait(0.034);
            }
            let mut s = full();
            s.frame(vec![E::PointerMoved(list(1, 100.0))]);
            for at in 0..4 {
                save(&format!("y point {at}"), &s);
                s.wait(0.034);
            }
        });
    });
}

#[test]
#[ignore = "only when pictures are wanted"]
fn settings_pictures() {
    let folder = PathBuf::from(std::env::var_os("CLIPS_PICTURES").expect("CLIPS_PICTURES says where they go"));
    std::fs::create_dir_all(&folder).unwrap();
    tests::all_settings(|s, name| s.paper.draw(&s.ctx, s.size(), 2.0, WALL).save(folder.join(format!("Settings, {}.png", name.to_lowercase()))).unwrap(), 2.0);
}

/// One picture of each frame through everything that moves, 60 a second, side by side.
#[test]
#[ignore = "only when pictures are wanted"]
fn moving_pictures() {
    let folder = PathBuf::from(std::env::var_os("CLIPS_PICTURES").expect("CLIPS_PICTURES says where they go"));
    std::fs::create_dir_all(&folder).unwrap();
    // This many pictures, one of every `each` frames, of this part of the window.
    let strip = |name: &str, s: &mut Screen, many: u32, each: usize, part: Rect| {
        let scale = s.ctx.pixels_per_point();
        let (wide, high) = ((part.width() * scale) as u32, (part.height() * scale) as u32);
        let mut all = image::RgbaImage::new(many * (wide + 8), high);
        for at in 0..many {
            let one = s.paper.draw(&s.ctx, part.max.to_vec2(), scale, WALL);
            let one = image::imageops::crop_imm(&one, (part.left() * scale) as u32, (part.top() * scale) as u32, wide, high).to_image();
            image::imageops::replace(&mut all, &one, i64::from(at * (wide + 8)), 0);
            for _ in 0..each {
                s.frame(Vec::new());
            }
        }
        all.save(folder.join(format!("Moving, {name}.png"))).unwrap();
    };
    let row = |at: usize, x: f32| pos2(ROOM + x, ROOM + 48.0 + OPTION * (at as f32 + 0.5));
    let popup = |s: &Screen| Rect::from_min_size(Pos2::ZERO, s.size());
    let copy = |s: &Screen, words: &str| s.app.keep(|keeper| keeper.add(clips::keeper::New::Text(words.into()), demo::source("Notes"), tests::NOW + 1).map(drop)).unwrap().unwrap();
    let press = |s: &mut Screen, key| s.frame(vec![E::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    std::thread::scope(|all| {
        all.spawn(|| {
            for (name, origin) in [("open", Origin::Below), ("open at the mouse", Origin::At(ROOM as i32, 420))] {
                let mut s = Screen::full(1.0);
                s.app.origin = origin;
                s.tell.send(Event::Closed).unwrap();
                s.wait(0.3);
                s.app.whence = if origin == Origin::Below { |_| Origin::Below } else { |_| Origin::At(ROOM as i32, 420) };
                s.tell.send(Event::Opened { menu: false, again: false }).unwrap();
                s.tell.send(Event::Shown).unwrap();
                s.frame(Vec::new());
                let part = popup(&s);
                strip(name, &mut s, 6, 3, part);
            }
            let mut s = Screen::full(1.0);
            s.point(row(1, 100.0));
            s.click(row(1, 100.0));
            let part = popup(&s);
            strip("pick and close", &mut s, 6, 1, part);
            let mut s = Screen::full(1.0);
            s.click(s.at("Images"));
            strip("another kind", &mut s, 6, 2, part);
        });
        all.spawn(|| {
            let mut s = Screen::full(1.0);
            let part = popup(&s);
            copy(&s, "Table for four at seven");
            s.frame(Vec::new());
            strip("a new copy", &mut s, 6, 3, part);
            s.wait(0.5);
            press(&mut s, Key::ArrowDown);
            press(&mut s, Key::ArrowDown);
            s.wait(0.3);
            press(&mut s, Key::Delete);
            strip("deleting", &mut s, 6, 3, part);
            s.wait(0.5);
            copy(&s, "#3F82EE");
            s.frame(Vec::new());
            strip("a repeat", &mut s, 6, 3, part);
            let mut s = Screen::full(3.0);
            s.point(row(2, 279.0));
            s.click(row(2, 279.0));
            strip("a pin", &mut s, 8, 2, Rect::from_center_size(row(2, 262.0), vec2(80.0, 60.0)));
        });
        all.spawn(|| {
            let mut s = Screen::full(1.0);
            s.settings(settings::Section::General);
            let all = popup(&s);
            s.click(s.at("Sounds"));
            strip("sounds open", &mut s, 5, 3, all.with_min_x(192.0));
            s.wait(0.5);
            s.point(pos2(500.0, 300.0));
            for _ in 0..5 {
                s.wheel(-1.0);
            }
            s.wait(0.3);
            strip("the end of a long page", &mut s, 1, 1, all);
            s.click(s.at("Privacy"));
            strip("another page", &mut s, 5, 3, all.with_min_x(192.0));
            s.click(s.at("History"));
            s.wait(0.5);
            s.click(s.at("Clear history"));
            strip("a question", &mut s, 5, 2, all.with_min_x(192.0));
            press(&mut s, Key::Escape);
            strip("a question, going", &mut s, 5, 2, all.with_min_x(192.0));
        });
    });
}

/// The big window's table.
#[test]
#[ignore = "only when pictures are wanted"]
fn copies_pictures() {
    use settings::Section;
    let folder = PathBuf::from(std::env::var_os("CLIPS_PICTURES").expect("CLIPS_PICTURES says where they go"));
    std::fs::create_dir_all(&folder).unwrap();
    let save = |name: &str, screen: &Screen| screen.paper.draw(&screen.ctx, screen.size(), 2.0, WALL).save(folder.join(format!("{name}.png"))).unwrap();
    let full = || {
        let mut s = Screen::empty(2.0);
        s.app.keep(|keeper| demo::fill_more_at(keeper, tests::NOW));
        s.settings(Section::Copies);
        s
    };
    std::thread::scope(|all| {
        all.spawn(|| {
            let mut s = full();
            save("t01 table", &s);
            s.point(s.at("Milk"));
            save("t02 pointed at", &s);
            for (at, words) in ["Picture", "https://maps", "#3F", "Milk", "Harbour.jpg"].into_iter().enumerate() {
                let mut s = full();
                let at_ = s.texts.iter().find(|(text, _)| text.contains(words.trim_start_matches("https://"))).unwrap().1.center();
                s.click(at_);
                s.wait(0.5);
                if at == 0 {
                    for _ in 0..200 {
                        s.wait(0.1);
                        if s.app.table.is_sharp() {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    s.wait(0.3);
                }
                save(&format!("t1{at} open"), &s);
            }
        });
        all.spawn(|| {
            let mut s = full();
            s.write("cabin robin alex");
            save("t20 nothing found", &s);
            s.key(Key::Escape);
            s.write("boat");
            s.key(Key::Enter);
            s.wait(0.5);
            save("t21 long text", &s);
            let at = s.texts.iter().rfind(|(text, _)| text == "Copy").unwrap().1.center();
            s.click(at);
            s.wait(0.4);
            save("t22 pressed", &s);
        });
        all.spawn(|| {
            let mut s = full();
            s.press("Kind");
            save("t30 by kind", &s);
            s.press("Images");
            save("t31 images", &s);
            s.press("Pinned");
            save("t32 pinned", &s);
            s.point(pos2(500.0, 300.0));
            s.press("All");
            s.press("Copied");
            s.point(pos2(500.0, 300.0));
            for _ in 0..8 {
                s.wheel(-1.0);
            }
            s.wait(0.5);
            save("t33 the end", &s);
            let mut s = Screen::empty(2.0);
            for (at, name) in ["Windows PowerShell", "Visual Studio Code", "Google Chrome", "Microsoft Edge", "Brave Browser", "Notepad"].into_iter().enumerate() {
                s.app.keep(|keeper| keeper.add(clips::keeper::New::Text(format!("Line {at}, and some more words that go on")), demo::source(name), tests::NOW).map(drop));
            }
            s.app.keep(|keeper| keeper.add(clips::keeper::New::Text("#3F82EE".into()), demo::source("Visual Studio Code"), tests::NOW - 80_000).map(drop));
            s.settings(Section::Copies);
            save("t36 long names", &s);
            let mut s = Screen::empty(2.0);
            s.settings(Section::Copies);
            save("t34 empty", &s);
            s.press("Links");
            save("t35 no links", &s);
        });
    });
}

/// Copies with letters that only Windows' own fonts have.
#[test]
#[ignore = "only when pictures are wanted"]
fn letters_from_windows() {
    let folder = PathBuf::from(std::env::var_os("CLIPS_PICTURES").expect("CLIPS_PICTURES says where they go"));
    let mut s = Screen::full(2.0);
    let copies = ["See you at 8 \u{1F600}", "\u{1F355} Pizza night \u{1F964}", "Great job \u{1F44F}\u{1F3FD}\u{2B50}", "Family \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} trip \u{2708}\u{FE0F}", "Melting \u{1FAE0} in the sun \u{2600}\u{FE0F}", "Love it \u{2764}\u{FE0F}"];
    s.app.keep(|keeper| copies.iter().zip(0..).for_each(|(words, at)| drop(keeper.add(clips::keeper::New::Text((*words).into()), demo::source("Notes"), tests::NOW + at).unwrap())));
    s.open(false);
    s.wait(0.5);
    s.paper.draw(&s.ctx, s.size(), 2.0, WALL).save(folder.join("letters.png")).unwrap();
}

/// The card that asks about new versions: `CLIPS_PICTURES=<folder> cargo test only_the_question -- --ignored`
#[test]
#[ignore = "only when pictures are wanted"]
fn only_the_question() {
    use settings::Section;
    let folder = std::path::PathBuf::from(std::env::var_os("CLIPS_PICTURES").expect("CLIPS_PICTURES says where they go"));
    std::fs::create_dir_all(&folder).unwrap();
    let save = |name: &str, screen: &Screen| screen.paper.draw(&screen.ctx, screen.size(), 2.0, WALL).save(folder.join(format!("{name}.png"))).unwrap();
    let mut s = Screen::full(2.0);
    s.app.updates.pretend_new();
    s.open(false);
    save("asks", &s);
    s.app.updates.answer(renew::Answer::Itself);
    s.settings(Section::About);
    save("asks about", &s);
}

/// Pulled to other sizes: `CLIPS_PULLED="304x0 480x0"`, in points without the shadow, where 0 is as it comes. With a clear background.
#[test]
#[ignore = "only when pictures are wanted"]
fn pulled_pictures() {
    let folder = PathBuf::from(std::env::var_os("CLIPS_PICTURES").expect("CLIPS_PICTURES says where they go"));
    let scale = std::env::var("CLIPS_SCALE").ok().and_then(|scale| scale.parse().ok()).unwrap_or(2.0);
    let mut screen = Screen::full(scale);
    if let Ok(x) = std::env::var("CLIPS_TAB") {
        screen.click(pos2(ROOM + x.parse::<f32>().unwrap(), ROOM + 24.0));
    }
    for (at, size) in std::env::var("CLIPS_PULLED").unwrap().split_whitespace().enumerate() {
        let some = |text: &str| text.parse::<f32>().ok().filter(|size| *size > 0.0);
        let (wide, high) = size.split_once('x').unwrap();
        pull::pull_to(some(wide), some(high));
        screen.app.settle_height();
        screen.wait(if at == 0 { 0.5 } else { 0.0 });
        for _ in 0..if at == 0 { 20 } else { 3 } {
            screen.app.settle_height();
            screen.frame(vec![]);
        }
        clear(&screen.paper, &screen.ctx, screen.size(), scale).save(folder.join(format!("p{at:03}.png"))).unwrap();
    }
}

/// On black and on white, and what's between them is how solid it is.
fn clear(paper: &Paper, ctx: &egui::Context, size: Vec2, scale: f32) -> image::RgbaImage {
    let (dark, light) = (paper.draw(ctx, size, scale, Color32::BLACK), paper.draw(ctx, size, scale, Color32::WHITE));
    image::RgbaImage::from_fn(dark.width(), dark.height(), |x, y| {
        let (on, off) = (dark.get_pixel(x, y).0, light.get_pixel(x, y).0);
        let solid = 255 - (off[1] - on[1].min(off[1]));
        let part = |at: usize| if solid == 0 { 0 } else { (u32::from(on[at]) * 255 / u32::from(solid)).min(255) as u8 };
        image::Rgba([part(0), part(1), part(2), solid])
    })
}
