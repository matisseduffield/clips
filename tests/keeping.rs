//! The history and its files.
mod common;

use clips::{
    board::{Board, Format, Held, Memory, Raw, Skip, Taken, Who, take},
    clip::{Body, Filter},
    engine::{As, Engine, Job, State},
    keeper::{DAY, Keeper, Limits, New},
    prefs::Prefs,
    shapes,
    vault::{self, Broken, Guard},
    win::Dpapi,
};
use common::{Folder, Pretend, app};
use image::{Rgba, RgbaImage};
use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering::Relaxed}},
    time::Duration,
};
use zeroize::Zeroizing;

const T: u64 = 1_800_000_000;

fn open(folder: &Folder) -> Keeper {
    Keeper::open(&folder.0, Box::new(Pretend(1))).map_err(|(why, _)| why).unwrap()
}

fn why(folder: &Folder, user: u8) -> Broken {
    Keeper::open(&folder.0, Box::new(Pretend(user))).err().expect("it should refuse").0
}

fn text(words: &str) -> New {
    New::Text(words.into())
}

fn picture(colour: u8) -> New {
    New::Picture(shapes::shot_of(&RgbaImage::from_fn(60, 40, |x, y| Rgba([colour, x as u8, y as u8, 255]))).unwrap())
}

fn lines(keeper: &Keeper) -> Vec<String> {
    keeper.clips().iter().map(|clip| clip.line().0).collect()
}

fn found(keeper: &Keeper, search: &str, filter: Filter) -> Vec<String> {
    keeper.find(search, filter).map(|clip| clip.line().0).collect()
}

#[test]
fn it_is_all_there_the_next_time() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    keeper.add(text("one"), app("Notes"), T).unwrap();
    keeper.add(New::Files(vec!["C:\\Made up\\Plan.pdf".into(), "C:\\b".into()]), app("Files"), T + 1).unwrap();
    let id = keeper.add(picture(9), app("Paint"), T + 2).unwrap();
    keeper.pin(&id, true, T + 3).unwrap();
    let (before, whole) = (keeper.clips().to_vec(), keeper.picture(&id, false).unwrap());
    drop(keeper);
    let keeper = open(&folder);
    assert_eq!(keeper.clips(), before);
    assert_eq!(*keeper.picture(&id, false).unwrap(), *whole);
    assert!(keeper.picture(&id, true).is_some());
    assert_eq!(keeper.clips()[0].source, app("Paint"));
}

#[test]
fn a_repeat_moves_up_and_stays_one() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    let first = keeper.add(text("one"), app("Notes"), T).unwrap();
    keeper.pin(&first, true, T).unwrap();
    keeper.add(picture(1), app("Paint"), T + 1).unwrap();
    keeper.add(New::Files(vec!["C:\\a".into()]), app("Files"), T + 2).unwrap();
    assert_eq!(keeper.add(text("one"), app("Browser"), T + 9).unwrap(), first);
    assert_eq!(keeper.clips().len(), 3);
    let top = &keeper.clips()[0];
    assert_eq!((top.at, top.pinned, &top.source), (T + 9, true, &app("Browser")));
    keeper.add(picture(1), app("Paint"), T + 10).unwrap();
    keeper.add(New::Files(vec!["C:\\a".into()]), app("Files"), T + 11).unwrap();
    assert_eq!(keeper.clips().len(), 3);
    keeper.add(text("One"), app("Notes"), T + 12).unwrap();
    assert_eq!(keeper.clips().len(), 4, "another letter is another copy");
}

#[test]
fn nothing_on_disk_can_be_read() {
    let folder = Folder::new();
    let secret = "xylophone-marmalade";
    let mut keeper = open(&folder);
    let shot = shapes::shot_of(&RgbaImage::from_pixel(700, 300, Rgba([1, 2, 3, 255]))).unwrap();
    keeper.add(text(secret), app("Kaleidoscope"), T).unwrap();
    keeper.add(New::Files(vec![format!("C:\\{secret}\\x.txt")]), app("Kaleidoscope"), T).unwrap();
    keeper.add(New::Picture(shot), app("Kaleidoscope"), T).unwrap();
    // A list that something else has changed is put aside, and that must be sealed too.
    let bytes = fs::read(vault::file(&folder.0)).unwrap();
    fs::write(vault::file(&folder.0), &bytes[..bytes.len() - 5]).unwrap();
    keeper.add(text("more"), app("Kaleidoscope"), T).unwrap();
    drop(keeper);
    let wide: Vec<u8> = secret.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let files = folder.files();
    assert!(files.len() >= 6, "{files:?}");
    for file in files {
        let bytes = fs::read(&file).unwrap();
        let has = |what: &[u8]| bytes.windows(what.len()).any(|part| part == what);
        // Three letters alone turn up by chance in sealed bytes, about once in a few thousand runs.
        assert!(!has(secret.as_bytes()) && !has(&wide) && !has(b"Kaleidoscope") && !has(b"\x89PNG\r\n") && !has(b"IHDR") && !has(b"clips\""), "{file:?}");
        let name = file.to_string_lossy().into_owned();
        assert!(!name.contains(secret) && !name.ends_with(".tmp"), "{name}");
    }
}

#[test]
fn a_damaged_list_is_never_written_over() {
    for how in 0..5 {
        let folder = Folder::new();
        let mut keeper = open(&folder);
        keeper.add(text("one"), app("Notes"), T).unwrap();
        keeper.add(text("two"), app("Notes"), T).unwrap();
        drop(keeper);
        let path = vault::file(&folder.0);
        let good = fs::read(&path).unwrap();
        let mut bad = good.clone();
        match how {
            0 => bad.truncate(good.len() / 2),
            1 => bad.clear(),
            2 => bad = vec![0; good.len()],
            3 => *bad.last_mut().unwrap() ^= 1,
            _ => bad[60] ^= 1, // in the nonce or the locked key
        }
        fs::write(&path, &bad).unwrap();
        assert_eq!(why(&folder, 1), Broken::Damaged { spare: true }, "{how}");
        assert_eq!(fs::read(&path).unwrap(), bad, "opening changed it");
        vault::go_back(&folder.0, &Pretend(1), T).unwrap();
        assert_eq!(lines(&open(&folder)), ["two", "one"]);
        let kept = vault::aside(&folder.0).join(T.to_string()).join("clips.dat");
        assert_eq!(fs::read(kept).unwrap(), bad);
    }
}

#[test]
fn starting_again_keeps_everything_that_was_there() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    let id = keeper.add(picture(3), app("Paint"), T).unwrap();
    drop(keeper);
    let picture_file = vault::pictures(&folder.0).join(format!("{id}.dat"));
    let whole = fs::read(&picture_file).unwrap();
    fs::write(vault::file(&folder.0), b"nonsense").unwrap();
    fs::write(vault::latest(&folder.0), b"nonsense too").unwrap();
    assert_eq!(why(&folder, 1), Broken::Damaged { spare: false });
    assert!(picture_file.exists(), "nothing is tidied away while it's broken");
    assert!(vault::go_back(&folder.0, &Pretend(1), T).is_err());
    assert_eq!(fs::read(vault::file(&folder.0)).unwrap(), b"nonsense");
    vault::start_again(&folder.0, T).unwrap();
    let mut keeper = open(&folder);
    assert!(keeper.clips().is_empty());
    keeper.add(text("new"), app("Notes"), T).unwrap();
    let aside = vault::aside(&folder.0).join(T.to_string());
    assert_eq!(fs::read(aside.join("clips.dat")).unwrap(), b"nonsense");
    assert_eq!(fs::read(aside.join("pictures").join(format!("{id}.dat"))).unwrap(), whole);
}

#[test]
fn a_missing_list_is_not_a_new_start_while_the_rest_is_there() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    keeper.add(picture(3), app("Paint"), T).unwrap();
    drop(keeper);
    fs::remove_file(vault::file(&folder.0)).unwrap();
    assert_eq!(why(&folder, 1), Broken::Damaged { spare: true });
    fs::remove_file(vault::latest(&folder.0)).unwrap();
    assert_eq!(why(&folder, 1), Broken::Damaged { spare: false });
}

#[test]
fn a_first_picture_that_is_cut_short_is_no_damage() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    // Something in the way of the pictures: that's as far as it gets.
    let way = vault::pictures(&folder.0);
    fs::write(&way, b"").unwrap();
    assert!(keeper.add(picture(3), app("Paint"), T).is_err());
    drop(keeper);
    fs::remove_file(&way).unwrap();
    fs::create_dir(&way).unwrap();
    fs::write(way.join(format!("{}.dat", "0".repeat(32))), b"half of it").unwrap();
    assert!(open(&folder).clips().is_empty());
    assert_eq!(fs::read_dir(&way).unwrap().count(), 0);
}

#[test]
fn another_user_or_a_later_version_is_told_apart_from_damage() {
    let folder = Folder::new();
    open(&folder).add(text("one"), app("Notes"), T).unwrap();
    assert_eq!(why(&folder, 2), Broken::Key);
    let path = vault::file(&folder.0);
    let mut bytes = fs::read(&path).unwrap();
    bytes[7] = 2;
    fs::write(&path, &bytes).unwrap();
    assert_eq!(why(&folder, 1), Broken::Newer);
}

#[test]
fn only_one_copy_of_the_program_has_it_open() {
    let folder = Folder::new();
    let keeper = open(&folder);
    assert_eq!(why(&folder, 1), Broken::InUse);
    drop(keeper);
    open(&folder);
}

#[cfg(windows)]
#[test]
fn something_that_looks_at_its_files_for_a_moment_is_waited_for() {
    use std::os::windows::fs::OpenOptionsExt;
    let folder = Folder::new();
    open(&folder).add(text("one"), app("Notes"), T).unwrap();
    let scan = |path: &Path| {
        let scanner = fs::OpenOptions::new().read(true).share_mode(0).open(path).unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(80));
            drop(scanner);
        })
    };
    let scanner = scan(&folder.0.join("in use"));
    assert_eq!(lines(&open(&folder)), ["one"]);
    scanner.join().unwrap();
    fs::write(vault::file(&folder.0), b"nonsense").unwrap();
    let scanner = scan(&vault::latest(&folder.0));
    assert_eq!(why(&folder, 1), Broken::Damaged { spare: true });
    scanner.join().unwrap();
    let scanner = scan(&vault::latest(&folder.0));
    vault::go_back(&folder.0, &Pretend(1), T).unwrap();
    scanner.join().unwrap();
}

#[test]
fn a_list_that_something_else_changed_is_put_aside_before_saving() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    keeper.add(text("one"), app("Notes"), T).unwrap();
    fs::write(vault::file(&folder.0), b"from elsewhere").unwrap();
    keeper.add(text("two"), app("Notes"), T + 5).unwrap();
    assert_eq!(fs::read(vault::aside(&folder.0).join((T + 5).to_string()).join("clips.dat")).unwrap(), b"from elsewhere");
    drop(keeper);
    assert_eq!(lines(&open(&folder)), ["two", "one"]);
}

#[test]
fn a_save_that_fails_changes_nothing() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    keeper.add(text("one"), app("Notes"), T).unwrap();
    // A folder in the way of the file that's written first.
    let way = folder.0.join("clips.dat.tmp");
    fs::create_dir(&way).unwrap();
    assert!(keeper.add(text("two"), app("Notes"), T).is_err());
    assert!(keeper.add(picture(1), app("Paint"), T).is_err());
    assert!(keeper.clear(true, T).is_err());
    assert_eq!(lines(&keeper), ["one"]);
    assert_eq!(fs::read_dir(vault::pictures(&folder.0)).unwrap().count(), 0, "a picture without a place on the list");
    fs::remove_dir(&way).unwrap();
    keeper.add(text("three"), app("Notes"), T).unwrap();
    drop(keeper);
    assert_eq!(lines(&open(&folder)), ["three", "one"]);
}

#[test]
fn the_oldest_go_when_there_are_too_many_and_pinned_ones_stay() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    keeper.limits.count = 6;
    let first = keeper.add(text("0"), app("Notes"), T).unwrap();
    keeper.pin(&first, true, T).unwrap();
    for n in 1..10 {
        keeper.add(text(&n.to_string()), app("Notes"), T + n).unwrap();
    }
    assert_eq!(lines(&keeper), ["9", "8", "7", "6", "5", "0"]);
    assert_eq!(Limits::default(), Limits { count: 500, days: 30, text: 8 << 20, pictures: 1 << 30 });
}

#[test]
fn text_and_pictures_have_only_so_much_room() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    keeper.limits.text = 100;
    for letter in ["a", "b", "c"] {
        keeper.add(text(&letter.repeat(40)), app("Notes"), T).unwrap();
    }
    assert_eq!(keeper.clips().len(), 2);
    let first = keeper.add(picture(1), app("Paint"), T).unwrap();
    let Body::Picture { bytes, .. } = keeper.get(&first).unwrap().body else { panic!() };
    keeper.limits.pictures = bytes * 2 + bytes / 2;
    keeper.add(picture(2), app("Paint"), T).unwrap();
    keeper.add(picture(3), app("Paint"), T).unwrap();
    assert!(keeper.get(&first).is_none());
    assert_eq!(fs::read_dir(vault::pictures(&folder.0)).unwrap().count(), 4, "its files went along");
    assert_eq!(keeper.room_used(), bytes * 2);
    // Pinned ones never count for more than half of it, as the other half is for new ones.
    keeper.limits.pictures = bytes * 9;
    for id in keeper.clips().iter().filter(|clip| clip.body.text().is_none()).map(|clip| clip.id.clone()).collect::<Vec<_>>() {
        keeper.pin(&id, true, T).unwrap();
    }
    assert_eq!(keeper.room_used(), bytes * 2);
    keeper.limits.pictures = bytes * 2;
    assert_eq!(keeper.room_used(), bytes);
}

#[test]
fn many_pictures_do_not_push_out_text() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    keeper.add(text("words"), app("Notes"), T).unwrap();
    let first = keeper.add(picture(1), app("Paint"), T).unwrap();
    let Body::Picture { bytes, .. } = keeper.get(&first).unwrap().body else { panic!() };
    keeper.limits.pictures = bytes + bytes / 2;
    keeper.add(picture(2), app("Paint"), T).unwrap();
    assert_eq!(lines(&keeper), ["Image, 60 x 40", "words"]);
    // Nor the other way round.
    keeper.limits.text = 12;
    keeper.add(text("other words"), app("Notes"), T).unwrap();
    assert_eq!(lines(&keeper), ["other words", "Image, 60 x 40"]);
}

#[test]
fn after_thirty_days_they_go_unless_pinned() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    let pinned = keeper.add(text("pinned"), app("Notes"), T).unwrap();
    keeper.pin(&pinned, true, T).unwrap();
    keeper.add(text("old"), app("Notes"), T).unwrap();
    keeper.add(text("newer"), app("Notes"), T + DAY).unwrap();
    assert_eq!(keeper.next_end(), Some(T + 30 * DAY));
    assert!(!keeper.tidy(T + 30 * DAY - 1).unwrap());
    assert!(keeper.tidy(T + 30 * DAY).unwrap());
    assert_eq!(lines(&keeper), ["newer", "pinned"]);
    // Unpinned after a year, it doesn't vanish at once.
    let later = T + 365 * DAY;
    keeper.pin(&pinned, false, later).unwrap();
    keeper.tidy(later + 1).unwrap();
    assert_eq!(lines(&keeper), ["pinned"]);
    // Neither does everything when the clock goes back.
    keeper.tidy(T - 400 * DAY).unwrap();
    assert_eq!(lines(&keeper), ["pinned"]);
}

#[test]
fn pins_leave_room_for_what_is_new() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    keeper.limits.count = 4;
    let ids: Vec<String> = ["a", "b", "c"].iter().map(|words| keeper.add(text(words), app("Notes"), T).unwrap()).collect();
    keeper.pin(&ids[0], true, T).unwrap();
    keeper.pin(&ids[1], true, T).unwrap();
    assert!(keeper.pin(&ids[2], true, T).is_err());
    assert!(!keeper.get(&ids[2]).unwrap().pinned);
    keeper.add(text("new"), app("Notes"), T).unwrap();
    assert_eq!(lines(&keeper)[0], "new");
}

#[test]
fn more_pins_than_a_lower_limit_leave_room_too() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    keeper.limits.count = 12;
    for words in ["a", "b", "c", "d", "e"] {
        let id = keeper.add(text(words), app("Notes"), T).unwrap();
        keeper.pin(&id, true, T).unwrap();
    }
    keeper.limits.count = 4;
    keeper.add(text("new"), app("Notes"), T).unwrap();
    keeper.add(picture(1), app("Paint"), T).unwrap();
    assert_eq!(lines(&keeper), ["Image, 60 x 40", "new", "e", "d", "c", "b", "a"]);
    // One that's bigger than all the room there is leaves no files behind.
    keeper.limits.pictures = 10;
    keeper.add(picture(2), app("Paint"), T).unwrap();
    assert_eq!(lines(&keeper), ["new", "e", "d", "c", "b", "a"]);
    assert_eq!(fs::read_dir(vault::pictures(&folder.0)).unwrap().count(), 0);
}

#[test]
fn search_and_kinds_go_together() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    keeper.add(text("Meet at the Café on Friday"), app("Mail"), T).unwrap();
    keeper.add(text("https://user:made-up@www.example.com/menu?day=friday"), app("Browser"), T).unwrap();
    keeper.add(text("#3F82EE"), app("Paint"), T).unwrap();
    keeper.add(New::Files(vec!["C:\\Friday\\Plan.pdf".into(), "C:\\b.txt".into()]), app("Files"), T).unwrap();
    keeper.add(picture(1), app("Paint"), T).unwrap();
    let (cafe, menu, plan, image) = ("Meet at the Café on Friday", "example.com", "Plan.pdf", "Image, 60 x 40");
    assert_eq!(found(&keeper, "", Filter::All), [image, plan, "#3F82EE", menu, cafe]);
    assert_eq!(found(&keeper, " FRIDAY ", Filter::All), [plan, menu, cafe]);
    assert_eq!(found(&keeper, "friday café", Filter::All), [cafe]);
    for typed in ["cafe", "CAFÉ", "cafe\u{301}"] {
        assert_eq!(found(&keeper, typed, Filter::All), [cafe], "{typed}");
    }
    assert_eq!(found(&keeper, "friday", Filter::Links), [menu]);
    assert_eq!(found(&keeper, "", Filter::Text), ["#3F82EE", cafe], "colours count as text");
    assert_eq!(found(&keeper, "", Filter::Images), [image]);
    assert_eq!(found(&keeper, "b.txt", Filter::Files), [plan]);
    assert_eq!(found(&keeper, "paint", Filter::All), [image, "#3F82EE"], "the program counts too");
    assert!(found(&keeper, "nowhere", Filter::All).is_empty());
    let line = keeper.find("menu", Filter::Links).next().unwrap().line();
    assert_eq!(line, ("example.com".into(), "/menu?day=friday".into()), "and no password is shown");
}

#[test]
fn what_is_deleted_is_gone_from_every_file() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    let gone = keeper.add(picture(1), app("Paint"), T).unwrap();
    keeper.add(text("stays"), app("Notes"), T).unwrap();
    keeper.delete(&gone, T).unwrap();
    assert_eq!(fs::read(vault::file(&folder.0)).unwrap(), fs::read(vault::latest(&folder.0)).unwrap(), "the copy still has it");
    assert_eq!(fs::read_dir(vault::pictures(&folder.0)).unwrap().count(), 0);
    keeper.delete("no such one", T).unwrap();
    assert_eq!(lines(&keeper), ["stays"]);
}

#[test]
fn what_is_deleted_is_gone_from_the_copy_for_a_new_version_too() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    let copy = folder.0.join("previous");
    let update = || {
        // As `renew` does it.
        fs::create_dir_all(&copy).unwrap();
        for name in ["clips.dat", "clips latest.dat"] {
            fs::copy(folder.0.join(name), copy.join(name)).unwrap();
        }
        fs::write(copy.join("settings.json"), "{}").unwrap();
    };
    let left = || fs::read_dir(&copy).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap()).collect::<Vec<_>>();
    let id = keeper.add(text("one"), app("Notes"), T).unwrap();
    update();
    keeper.add(text("two"), app("Notes"), T).unwrap();
    assert_eq!(left().len(), 3, "nothing in it has gone yet");
    keeper.delete(&id, T).unwrap();
    assert_eq!(left(), ["settings.json"], "deleted");
    update();
    keeper.tidy(T + 40 * DAY).unwrap();
    assert_eq!(left(), ["settings.json"], "too old");
    // Also with nothing left to delete.
    update();
    keeper.clear(true, T).unwrap();
    assert_eq!(left(), ["settings.json"], "cleared");
}

#[test]
fn clearing_leaves_pinned_ones_unless_they_should_go_too() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    let pinned = keeper.add(picture(1), app("Paint"), T).unwrap();
    keeper.pin(&pinned, true, T).unwrap();
    keeper.add(text("one"), app("Notes"), T).unwrap();
    keeper.clear(false, T).unwrap();
    assert_eq!(keeper.clips().len(), 1);
    assert!(keeper.picture(&pinned, false).is_some());
    // Something put aside from earlier.
    fs::create_dir_all(vault::aside(&folder.0).join("1")).unwrap();
    let old = fs::read(vault::file(&folder.0)).unwrap();
    keeper.clear(true, T).unwrap();
    assert!(keeper.clips().is_empty() && !vault::aside(&folder.0).exists());
    assert_eq!(fs::read_dir(vault::pictures(&folder.0)).unwrap().count(), 0);
    let new = fs::read(vault::file(&folder.0)).unwrap();
    assert_ne!(old[12..45], new[12..45], "there's a new key");
    keeper.add(text("after"), app("Notes"), T).unwrap();
    drop(keeper);
    assert_eq!(lines(&open(&folder)), ["after"]);
}

#[test]
fn a_lost_or_swapped_picture_is_noticed_and_a_repeat_mends_it() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    let (a, b) = (keeper.add(picture(1), app("Paint"), T).unwrap(), keeper.add(picture(2), app("Paint"), T).unwrap());
    let file = |id: &str| vault::pictures(&folder.0).join(format!("{id}.dat"));
    fs::copy(file(&b), file(&a)).unwrap();
    assert!(keeper.picture(&a, false).is_none(), "another picture in its place");
    keeper.add(picture(1), app("Paint"), T).unwrap();
    assert!(keeper.picture(&a, false).is_some());
}

#[test]
fn accents_are_never_missed_when_searching() {
    use clips::win::plain;
    for (text, same) in [("İSTANBUL", "istanbul"), ("Nguye\u{302}\u{303}n Tiếng Việt", "nguyen tieng viet"), ("Ærø, Łódź, straße", "ærø, łodz, straße"), ("日本 が 한글 🔥", "日本 が 한글 🔥"), ("", "")] {
        assert_eq!(*plain(text), *plain(same), "{text}");
    }
    assert_eq!(*plain("Crème Brûlée"), "creme brulee");
}

#[test]
fn a_lost_small_picture_is_mended_too() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    let id = keeper.add(picture(1), app("Paint"), T).unwrap();
    fs::remove_file(vault::pictures(&folder.0).join(format!("{id} small.dat"))).unwrap();
    keeper.add(picture(1), app("Paint"), T).unwrap();
    assert!(keeper.picture(&id, true).is_some());
}

#[test]
fn strays_go_and_other_files_stay() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    let id = keeper.add(picture(1), app("Paint"), T).unwrap();
    drop(keeper);
    let pictures = vault::pictures(&folder.0);
    let stray = pictures.join(format!("{}.dat", "0".repeat(32)));
    let half = pictures.join(format!("{id}.dat.tmp"));
    let theirs = pictures.join("my own notes.dat");
    for path in [&stray, &half, &theirs] {
        fs::write(path, b"x").unwrap();
    }
    let keeper = open(&folder);
    assert!(!stray.exists() && !half.exists() && theirs.exists());
    assert!(keeper.picture(&id, false).is_some());
}

#[test]
fn windows_own_lock_works_for_a_made_up_key() {
    let (key, locked) = ([7u8; 32], Dpapi.lock(&[7u8; 32]).unwrap());
    assert!(!locked.windows(32).any(|part| part == key));
    assert_eq!(*Dpapi.unlock(&locked).unwrap(), key);
    let mut bad = locked.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert!(Dpapi.unlock(&bad).is_err() && Dpapi.unlock(b"").is_err());
    let folder = Folder::new();
    let real = |folder: &Path| Keeper::open(folder, Box::new(Dpapi)).map_err(|(why, _)| why).unwrap();
    real(&folder.0).add(text("one"), app("Notes"), T).unwrap();
    assert_eq!(lines(&real(&folder.0)), ["one"]);
}

#[test]
fn a_running_program_has_a_name() {
    let me = clips::win::program(std::process::id()).unwrap();
    // The name is from the file's details, which are the same for everything built here.
    assert!(me.exe().starts_with("keeping") && (me.name == "Clips" || cfg!(target_os = "linux") && me.name.starts_with("Keeping")), "{me:?}");
    assert!(clips::win::program(0).is_none());
}

// ------------------------------------------------------------ the threads

fn engine(folder: &Folder, board: &Memory) -> (Engine, std::sync::mpsc::Receiver<()>) {
    let (send, receive) = std::sync::mpsc::channel();
    let engine = Engine::start(folder.0.clone(), &Prefs::default(), Box::new(Pretend(1)), Box::new(board.clone()), move || {
        let _ = send.send(());
    });
    (engine, receive)
}

/// A clock that's set by hand: what it says, and how long the PC has been on.
#[derive(Clone)]
struct Hands(Arc<Mutex<(u64, u64)>>);

impl Default for Hands {
    fn default() -> Self {
        Self(Arc::new(Mutex::new((clips::engine::now(), 5))))
    }
}

impl Hands {
    fn pass(&self, seconds: u64) {
        let mut at = self.0.lock().unwrap();
        *at = (at.0 + seconds, at.1 + seconds);
    }
    fn set(&self, to: u64) {
        self.0.lock().unwrap().0 = to;
    }
}

fn engine_by(clock: &Hands, folder: &Folder, board: &Memory) -> (Engine, std::sync::mpsc::Receiver<()>) {
    let (send, receive) = std::sync::mpsc::channel();
    let hands = clock.0.clone();
    let look = move || {
        let (now, on) = *hands.lock().unwrap();
        (now, Duration::from_secs(on))
    };
    let engine = Engine::start_by(Box::new(look), folder.0.clone(), &Prefs::default(), Box::new(Pretend(1)), Box::new(board.clone()), move || {
        let _ = send.send(());
    });
    (engine, receive)
}

fn copied(engine: &Engine, woken: &std::sync::mpsc::Receiver<()>, words: &str) {
    engine.ask(Job::New(Taken { raw: Raw::Text(words.into()), source: app("Notes") }));
    done(woken);
}

#[test]
fn a_clock_that_is_wrong_for_a_moment_costs_nothing() {
    let real = clips::engine::now();
    let folder = Folder::new();
    open(&folder).add(text("one"), app("Notes"), real - 60).unwrap();
    // The PC starts a year ahead.
    let clock = Hands::default();
    clock.set(real + 365 * DAY);
    let (engine, woken) = engine_by(&clock, &folder, &Memory::default());
    copied(&engine, &woken, "two");
    engine.ask(Job::Tidy);
    done(&woken);
    clock.pass(60);
    copied(&engine, &woken, "three");
    assert_eq!(with(&engine, |keeper| lines(keeper)), ["three", "two", "one"]);
    // It's put right, and so is what was copied by it. Then it's believed, and what's a month old goes.
    clock.set(real);
    engine.ask(Job::Tidy);
    done(&woken);
    assert_eq!(with(&engine, |keeper| keeper.clips().iter().map(|clip| (clip.at, clip.fresh)).collect::<Vec<_>>()), [(real, real), (real - 60, real - 60), (real - 60, real - 60)]);
    clock.pass(30 * DAY - 60);
    engine.ask(Job::Tidy);
    done(&woken);
    assert_eq!(with(&engine, |keeper| lines(keeper)), ["three"]);
    // Changed again while it runs.
    clock.set(real + 700 * DAY);
    copied(&engine, &woken, "four");
    assert_eq!(with(&engine, |keeper| lines(keeper)), ["four", "three"]);
    clock.pass(600);
    copied(&engine, &woken, "five");
    assert_eq!(with(&engine, |keeper| lines(keeper)), ["five", "four"], "by now it's meant");
}

#[test]
fn what_is_copied_by_a_clock_that_is_years_behind_stays() {
    let real = clips::engine::now();
    let folder = Folder::new();
    let clock = Hands::default();
    clock.set(real - 3000 * DAY);
    let (engine, woken) = engine_by(&clock, &folder, &Memory::default());
    copied(&engine, &woken, "one");
    clock.pass(30);
    clock.set(real);
    engine.ask(Job::Tidy);
    done(&woken);
    clock.pass(3600 * 24);
    copied(&engine, &woken, "two");
    assert_eq!(with(&engine, |keeper| lines(keeper)), ["two", "one"]);
}

fn done(woken: &std::sync::mpsc::Receiver<()>) {
    woken.recv_timeout(Duration::from_secs(20)).expect("nothing happened");
}

fn with<T>(engine: &Engine, what: impl FnOnce(&mut Keeper) -> T) -> T {
    match &mut *engine.state.lock().unwrap() {
        State::Open(keeper) => what(keeper),
        State::Broken(why, _) => panic!("{why}"),
    }
}

#[test]
fn putting_one_back_does_not_record_it_again() {
    let (folder, board) = (Folder::new(), Memory::default());
    let (engine, woken) = engine(&folder, &board);
    let paths = vec!["C:\\Made up\\Plan.pdf".to_owned()];
    for raw in [Raw::Text("Grüße\r\n✓".into()), Raw::Files(paths.clone())] {
        engine.ask(Job::New(Taken { raw, source: app("Notes") }));
        done(&woken);
    }
    let ids: Vec<String> = with(&engine, |keeper| keeper.clips().iter().map(|clip| clip.id.clone()).collect());
    let version = with(&engine, |keeper| keeper.version);
    let look = |format| board.0.lock().unwrap().all.iter().find(|(there, _)| *there == format).map(|(_, bytes)| bytes.clone()).unwrap();
    engine.ask(Job::Copy(ids[1].clone(), As::Copied, None));
    done(&woken);
    assert_eq!(shapes::text(&look(Format::Text)), "Grüße\r\n✓");
    assert_eq!(board.0.lock().unwrap().all[0].0, Format::Ours, "the mark goes first");
    assert_eq!(take(&mut board.clone(), &Default::default(), &[Who::App(app("Notes"))], "clips.exe"), Err(Skip::Ours));
    engine.ask(Job::Copy(ids[0].clone(), As::Copied, None));
    done(&woken);
    assert_eq!(shapes::files(&look(Format::Files)), paths);
    assert_eq!(with(&engine, |keeper| keeper.version), version, "nothing moved");
}

/// Copied a moment before something else was picked: it has to be read before that goes over it.
#[test]
fn a_copy_nobody_read_yet_is_read_before_a_pick_goes_over_it() {
    struct Late(Memory, Arc<Mutex<Vec<Vec<Format>>>>);
    impl Board for Late {
        fn hold(&mut self) -> Option<Box<dyn Held + '_>> {
            self.0.hold()
        }
        fn read_first(&mut self) {
            let there = self.0.0.lock().unwrap().all.iter().map(|(format, _)| *format).collect();
            self.1.lock().unwrap().push(there);
        }
    }
    let (folder, board, seen) = (Folder::new(), Memory::default(), Arc::default());
    let id = open(&folder).add(text("older"), app("Notes"), clips::engine::now()).unwrap();
    board.0.lock().unwrap().all = vec![(Format::Text, shapes::text_bytes("newest").to_vec())];
    let (send, woken) = std::sync::mpsc::channel();
    let engine = Engine::start(folder.0.clone(), &Default::default(), Box::new(Pretend(1)), Box::new(Late(board.clone(), Arc::clone(&seen))), move || {
        let _ = send.send(());
    });
    engine.ask(Job::Copy(id, As::Copied, None));
    done(&woken);
    assert_eq!(*seen.lock().unwrap(), [vec![Format::Text]], "once, and with the newest still there");
    assert_eq!(board.0.lock().unwrap().all[0].0, Format::Ours);
}

#[test]
fn a_picture_goes_there_and_back_and_trouble_is_told() {
    let (folder, board) = (Folder::new(), Memory::default());
    let (engine, woken) = engine(&folder, &board);
    let own = RgbaImage::from_fn(31, 17, |x, y| Rgba([x as u8, y as u8, 77, 255]));
    engine.ask(Job::New(Taken { raw: Raw::Dib(shapes::dib_v5(&own).into()), source: app("Paint") }));
    done(&woken);
    let id = with(&engine, |keeper| keeper.clips()[0].id.clone());
    engine.ask(Job::Copy(id.clone(), As::Copied, None));
    done(&woken);
    let there = board.0.lock().unwrap().all.clone();
    assert_eq!(there.iter().map(|(format, _)| *format).collect::<Vec<_>>(), [Format::Ours, Format::DibV5, Format::Png]);
    assert_eq!(shapes::picture(&there[2].1).unwrap(), own);
    assert_eq!(there[1].1, shapes::dib_v5(&own));
    assert_eq!(*engine.trouble.lock().unwrap(), None);
    board.0.lock().unwrap().busy = true;
    engine.ask(Job::Copy(id, As::Copied, None));
    done(&woken);
    assert!(engine.aloud.lock().unwrap().is_some());
}

#[test]
fn what_cannot_be_tidied_is_not_tried_all_the_time() {
    let (folder, board) = (Folder::new(), Memory::default());
    open(&folder).add(text("old"), app("Notes"), clips::engine::now() - 31 * DAY).unwrap();
    let way = folder.0.join("clips.dat.tmp");
    fs::create_dir(&way).unwrap();
    let clock = Hands::default();
    let (engine, woken) = engine_by(&clock, &folder, &board);
    clock.pass(600);
    engine.ask(Job::Tidy);
    done(&woken);
    assert!(engine.trouble.lock().unwrap().take().is_some());
    assert!(woken.recv_timeout(Duration::from_secs(5)).is_err(), "it goes on and on");
    fs::remove_dir(&way).unwrap();
    engine.ask(Job::Tidy);
    done(&woken);
    assert_eq!(with(&engine, |keeper| keeper.clips().len()), 0);
}

#[test]
fn one_copy_that_goes_wrong_is_not_the_end_of_all_copies() {
    struct Bad;
    impl Board for Bad {
        fn hold(&mut self) -> Option<Box<dyn Held + '_>> {
            panic!("made up")
        }
    }
    let folder = Folder::new();
    let id = open(&folder).add(text("one"), app("Notes"), clips::engine::now()).unwrap();
    let (send, woken) = std::sync::mpsc::channel();
    let engine = Engine::start(folder.0.clone(), &Prefs::default(), Box::new(Pretend(1)), Box::new(Bad), move || {
        let _ = send.send(());
    });
    engine.ask(Job::Copy(id, As::Copied, None));
    done(&woken);
    assert!(engine.trouble.lock().unwrap().is_some());
    engine.ask(Job::New(Taken { raw: Raw::Text("two".into()), source: app("Notes") }));
    done(&woken);
    assert_eq!(with(&engine, |keeper| lines(keeper)), ["two", "one"]);
}

#[test]
fn a_broken_history_takes_nothing_until_it_is_mended() {
    let (folder, board) = (Folder::new(), Memory::default());
    open(&folder).add(text("one"), app("Notes"), T).unwrap();
    fs::write(vault::file(&folder.0), b"nonsense").unwrap();
    let (engine, woken) = engine(&folder, &board);
    engine.ask(Job::New(Taken { raw: Raw::Text("two".into()), source: app("Notes") }));
    done(&woken);
    assert_eq!(fs::read(vault::file(&folder.0)).unwrap(), b"nonsense");
    engine.repair(true, &Prefs::default()).unwrap();
    assert_eq!(with(&engine, |keeper| lines(keeper)), ["one"]);
}

/// Not ready to open a key until it's told to be.
struct Late(Arc<AtomicBool>);

impl Guard for Late {
    fn lock(&self, key: &[u8]) -> Result<Vec<u8>, String> {
        Pretend(1).lock(key)
    }
    fn unlock(&self, locked: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
        if self.0.load(Relaxed) { Pretend(1).unlock(locked) } else { Err("not yet".into()) }
    }
}

fn state_of(engine: &Engine) -> Result<Vec<String>, Broken> {
    match &*engine.state.lock().unwrap() {
        State::Open(keeper) => Ok(lines(keeper)),
        State::Broken(why, _) => Err(why.clone()),
    }
}

/// An engine that couldn't open its history at the start, and what lets it.
#[cfg(windows)]
fn held_up(folder: &Folder, what: &str, prefs: &Prefs) -> (Engine, std::sync::mpsc::Receiver<()>, impl FnOnce() + use<>) {
    use std::os::windows::fs::OpenOptionsExt;
    let mut keeper = open(folder);
    keeper.add(text("one"), app("Notes"), clips::engine::now()).unwrap();
    drop(keeper);
    let ready = Arc::new(AtomicBool::new(what != "key"));
    let held = (what != "key").then(|| fs::OpenOptions::new().read(true).share_mode(if what == "in use" { 7 } else { 0 }).open(folder.0.join(what)).unwrap());
    let (send, woken) = std::sync::mpsc::channel();
    let engine = Engine::start(folder.0.clone(), prefs, Box::new(Late(ready.clone())), Box::new(Memory::default()), move || {
        let _ = send.send(());
    });
    assert!(state_of(&engine).unwrap_err().may_pass(), "{what}");
    (engine, woken, move || {
        drop(held);
        ready.store(true, Relaxed);
    })
}

#[cfg(windows)]
#[test]
fn a_history_that_is_held_up_at_the_start_is_tried_again() {
    for what in ["in use", "clips.dat", "key"] {
        let folder = Folder::new();
        let (engine, woken, let_it) = held_up(&folder, what, &Prefs::default());
        let_it();
        // By itself, and nothing that's copied before that is lost.
        if what == "key" {
            done(&woken);
        } else {
            engine.ask(Job::New(Taken { raw: Raw::Text("two".into()), source: app("Notes") }));
            done(&woken);
        }
        assert_eq!(state_of(&engine), Ok(if what == "key" { vec!["one".to_owned()] } else { vec!["two".into(), "one".into()] }), "{what}");
    }
}

#[cfg(windows)]
#[test]
fn starting_new_does_not_put_a_good_history_aside() {
    let folder = Folder::new();
    let (engine, _woken, let_it) = held_up(&folder, "key", &Prefs::default());
    let_it();
    engine.repair(false, &Prefs::default()).unwrap();
    assert_eq!(state_of(&engine), Ok(vec!["one".into()]));
    assert!(!vault::aside(&folder.0).exists());
}

#[cfg(windows)]
#[test]
fn a_history_that_opens_late_is_still_cleared_if_that_was_chosen() {
    let folder = Folder::new();
    let (engine, woken, let_it) = held_up(&folder, "in use", &Prefs { clear_after: true, ..Prefs::default() });
    let_it();
    engine.ask(Job::New(Taken { raw: Raw::Text("two".into()), source: app("Notes") }));
    done(&woken);
    assert_eq!(state_of(&engine), Ok(vec!["two".into()]));
    // Only once: what a new version gave back is from this time.
    engine.let_go();
    engine.take_back(&Prefs { clear_after: true, ..Prefs::default() });
    done(&woken);
    assert_eq!(state_of(&engine), Ok(vec!["two".into()]));
}

#[test]
fn a_history_that_was_let_go_is_not_taken_back_by_itself() {
    let (folder, board) = (Folder::new(), Memory::default());
    let (engine, woken) = engine(&folder, &board);
    let stays = |how: &str| {
        engine.ask(Job::New(Taken { raw: Raw::Text("two".into()), source: app("Notes") }));
        done(&woken);
        assert_eq!(state_of(&engine), Err(Broken::LetGo), "{how}");
        drop(open(&folder));
    };
    engine.let_go();
    stays("for a new version");
    engine.take_back(&Prefs::default());
    done(&woken);
    assert_eq!(state_of(&engine), Ok(vec![]));
    Engine::last_clear(&engine.state);
    stays("at the end");
}

#[test]
fn settings_survive_and_when_in_doubt_it_is_paused() {
    let folder = Folder::new();
    assert_eq!(Prefs::load(&folder.0), Prefs::default());
    let mut prefs = Prefs { days: 7, count: 100, anchor: Some((5, 6)), ..Default::default() };
    prefs.ignore(&app("Notes"), true);
    prefs.save(&folder.0).unwrap();
    assert_eq!(Prefs::load(&folder.0), prefs);
    assert!(prefs.rules().ignore.contains("notes.exe"));
    let file = folder.0.join("settings.json");
    fs::write(&file, r#"{"days": 12, "count": "many", "ignore": [], "paused": false, "later": 1}"#).unwrap();
    assert_eq!(Prefs::load(&folder.0), Prefs::default());
    fs::write(&file, r#"{"ignore": 5, "paused": false}"#).unwrap();
    assert!(Prefs::load(&folder.0).paused);
    fs::write(&file, "nonsense").unwrap();
    assert!(Prefs::load(&folder.0).paused);
    assert_eq!(fs::read(folder.0.join("settings damaged.json")).unwrap(), b"nonsense");
}

#[cfg(windows)]
#[test]
fn settings_that_something_holds_on_to_are_not_taken_for_none() {
    use std::os::windows::fs::OpenOptionsExt;
    let folder = Folder::new();
    let file = folder.0.join("settings.json");
    Prefs { count: 100, ..Prefs::default() }.save(&folder.0).unwrap();
    let hold = || fs::OpenOptions::new().read(true).share_mode(0).open(&file).unwrap();
    let held = hold();
    let prefs = Prefs::load(&folder.0);
    assert!(prefs.unread && prefs.paused && prefs.save(&folder.0).is_err() && prefs.reset().save(&folder.0).is_err());
    // Until it's known what was chosen, nothing is too old or too much.
    assert_eq!((prefs.limits().days, prefs.limits().count, prefs.limits().pictures), (0, 2000, 20 << 30));
    drop(held);
    assert_eq!(Prefs::load(&folder.0).count, 100);
    // Damaged, but it can't be put aside just now: it isn't written over either.
    fs::write(&file, "nonsense").unwrap();
    let held = fs::OpenOptions::new().read(true).share_mode(1).open(&file).unwrap();
    assert!(Prefs::read(&folder.0).is_err() && Prefs::load(&folder.0).unread);
    drop(held);
    let lost = Prefs::load(&folder.0);
    assert!(lost.paused && !lost.unread && lost.days == 0);
    assert_eq!(fs::read(folder.0.join("settings damaged.json")).unwrap(), b"nonsense");
}

#[test]
fn settings_of_the_first_version_carry_over() {
    let folder = Folder::new();
    // As 0.1.0 wrote them.
    let old = r#"{"days":7,"count":250,"pictures":false,"ignore":[{"name":"Notes","path":"C:\\Made up\\notes.exe"}],"paused":true,"advanced":true,"anchor":[100,1390]}"#;
    fs::write(folder.0.join("settings.json"), old).unwrap();
    let prefs = Prefs::load(&folder.0);
    // There's no 250 any more, and the next one up loses nothing.
    let same = Prefs { days: 7, count: 500, pictures: false, ignore: vec![app("Notes")], paused: true, anchor: Some((100, 1390)), ..Prefs::default() };
    assert_eq!(prefs, same);
    assert!(prefs.keys && prefs.paste && !prefs.sounds && !prefs.hidden && !prefs.clear_after);
    prefs.save(&folder.0).unwrap();
    assert_eq!(Prefs::load(&folder.0), same);
}

#[test]
fn strange_numbers_in_the_settings_never_make_it_less_careful() {
    let folder = Folder::new();
    fs::write(folder.0.join("settings.json"), r#"{"ignore":[],"paused":false,"after":0,"days":-4,"count":99999,"largest":"all","height":"Huge","until":"soon"}"#).unwrap();
    let prefs = Prefs::load(&folder.0);
    assert_eq!(prefs, Prefs::default());
    assert_eq!(Prefs { after: 0, ..Prefs::default() }.rules().after, clips::board::LATELY);
}

#[test]
fn room_for_images_that_nobody_can_read_is_never_less() {
    let folder = Folder::new();
    let room = |says: &str| {
        fs::write(folder.0.join("settings.json"), format!(r#"{{"ignore":[],"paused":false{says}}}"#)).unwrap();
        Prefs::load(&folder.0).room
    };
    // Versions before 0.7 had 256 MB and said nothing about it.
    assert_eq!(room(""), 1024);
    for (says, is) in [("256", 256), ("5120", 5120), ("300", 1024), ("99999", 20_480), ("\"all\"", 20_480), ("-1", 20_480), ("null", 20_480)] {
        assert_eq!(room(&format!(r#","room":{says}"#)), is, "{says}");
    }
    let chosen = Prefs { room: 5120, ..Prefs::default() };
    chosen.save(&folder.0).unwrap();
    assert_eq!(Prefs::load(&folder.0), chosen);
    assert_eq!((chosen.limits().pictures, chosen.more_room(), Prefs { room: 20_480, ..chosen }.more_room()), (5 << 30, Some(20_480), None));
}

#[test]
fn always_is_always() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    keeper.limits.days = 0;
    keeper.add(text("old"), app("Notes"), T).unwrap();
    assert_eq!(keeper.next_end(), None);
    keeper.tidy(T + 5000 * DAY).unwrap();
    assert_eq!(lines(&keeper), ["old"]);
}

#[test]
fn how_many_would_go_is_known_before_they_do() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    keeper.limits.days = 0;
    let first = keeper.add(text("0"), app("Notes"), T).unwrap();
    keeper.pin(&first, true, T).unwrap();
    for n in 1..9 {
        keeper.add(text(&n.to_string()), app("Notes"), T + n * DAY).unwrap();
    }
    let now = T + 9 * DAY;
    assert_eq!(keeper.too_many(Limits { days: 7, ..Limits::default() }, now), 2);
    assert_eq!(keeper.too_many(Limits { count: 4, days: 0, ..Limits::default() }, now), 5);
    assert_eq!(keeper.too_many(Limits::default(), now), 0);
    assert_eq!(keeper.clips().len(), 9, "it was only a question");
    keeper.limits.days = 7;
    keeper.tidy(now).unwrap();
    assert_eq!(keeper.clips().len(), 7);
}

#[test]
fn what_is_copied_again_can_stay_where_it_is() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    keeper.to_top = false;
    keeper.add(text("one"), app("Notes"), T).unwrap();
    keeper.add(text("two"), app("Notes"), T + 1).unwrap();
    keeper.add(text("one"), app("Mail"), T + 20 * DAY).unwrap();
    assert_eq!(lines(&keeper), ["two", "one"]);
    // It still counts as used, so it isn't the next to go.
    keeper.tidy(T + 40 * DAY).unwrap();
    assert_eq!(lines(&keeper), ["one"]);
}

#[test]
fn the_sums_are_right() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    assert_eq!(keeper.sums(), ([0; 4], 0));
    keeper.add(text("Hello"), app("Notes"), T).unwrap();
    assert_eq!(keeper.sums(), ([1, 0, 0, 0], 5));
    keeper.add(text("#3F82EE"), app("Notes"), T).unwrap();
    keeper.add(text("https://example.com/a"), app("Notes"), T).unwrap();
    keeper.add(picture(1), app("Paint"), T).unwrap();
    let (kinds, bytes) = keeper.sums();
    assert_eq!(kinds, [2, 1, 1, 0]);
    assert!(bytes > 100);
}

#[test]
fn clearing_at_the_end_leaves_only_pinned_ones() {
    let folder = Folder::new();
    let fill = || {
        let mut keeper = open(&folder);
        let first = keeper.add(text("pinned"), app("Notes"), clips::engine::now()).unwrap();
        keeper.pin(&first, true, T).unwrap();
        keeper.add(text("secret plan"), app("Notes"), clips::engine::now()).unwrap();
    };
    let start = |prefs: &Prefs| Engine::start(folder.0.clone(), prefs, Box::new(Pretend(1)), Box::new(Memory::default()), || {});
    fill();
    let engine = start(&Prefs::default());
    Engine::last_clear(&engine.state);
    assert!(matches!(*engine.state.lock().unwrap(), State::Broken(..)), "something could still be added");
    drop(engine);
    assert_eq!(lines(&open(&folder)), ["pinned"]);
    // The power went before it could. The next start does it.
    fill();
    assert_eq!(open(&folder).clips().len(), 2);
    let engine = start(&Prefs { clear_after: true, ..Prefs::default() });
    let State::Open(keeper) = &*engine.state.lock().unwrap() else { panic!() };
    assert_eq!(lines(keeper), ["pinned"]);
}

#[test]
fn what_is_copied_just_before_the_end_is_still_kept() {
    let (folder, board) = (Folder::new(), Memory::default());
    let (engine, _woken) = engine(&folder, &board);
    let own = |n: u32| RgbaImage::from_fn(900, 700, |x, y| Rgba([(x * 37 + y * 91) as u8, (x * y) as u8, (x ^ y) as u8, n as u8]));
    for n in 1..4 {
        engine.ask(Job::New(Taken { raw: Raw::Dib(shapes::dib_v5(&own(n)).into()), source: app("Paint") }));
    }
    let copied = |engine: &Engine| with(engine, |keeper| keeper.clips().len());
    Engine::finish(&engine.jobs, &engine.state, false);
    assert_eq!(copied(&engine), 3);
    // Nothing comes after it, and nobody waits for that.
    engine.ask(Job::Tidy);
    let start = std::time::Instant::now();
    Engine::finish(&engine.jobs, &engine.state, true);
    assert!(start.elapsed() < Duration::from_secs(2));
    drop(engine);
    assert!(open(&folder).clips().is_empty(), "cleared");
}

#[test]
fn pictures_over_the_largest_size_are_left_out() {
    let (folder, board) = (Folder::new(), Memory::default());
    let (engine, woken) = engine(&folder, &board);
    let own = RgbaImage::from_fn(64, 64, |x, y| Rgba([(x * 37 + y * 91) as u8, (x * y) as u8, (x ^ y) as u8, 255]));
    let new = || Job::New(Taken { raw: Raw::Dib(shapes::dib_v5(&own).into()), source: app("Paint") });
    engine.rules.lock().unwrap().most_picture = 100;
    engine.ask(new());
    done(&woken);
    assert_eq!(with(&engine, |keeper| keeper.clips().len()), 0);
    engine.rules.lock().unwrap().most_picture = 5 << 20;
    engine.ask(new());
    done(&woken);
    assert_eq!(with(&engine, |keeper| keeper.clips().len()), 1);
}

#[test]
fn settings_of_0_2_0_carry_over_and_the_new_ones_start_quiet() {
    let folder = Folder::new();
    let old = r#"{"days":90,"count":1000,"text":true,"links":true,"pictures":false,"files":true,"pinned_top":true,"ignore":[{"name":"Notes","path":"C:\\Made up\\notes.exe"}],"paused":false,"until":null,"clear_after":false,"hidden":true,"keys":false,"paste":false,"at_mouse":true,"height":"Tall","sounds":true,"largest":10,"after":30,"to_top":false,"trim":true,"advanced":true,"anchor":[100,200]}"#;
    fs::write(folder.0.join("settings.json"), old).unwrap();
    let prefs = Prefs::load(&folder.0);
    assert!(prefs.sounds && !prefs.sound_new && prefs.volume == 60);
    // Everything else is as it was: written out again, only the new ones are added.
    prefs.save(&folder.0).unwrap();
    let mut now: serde_json::Value = serde_json::from_slice(&fs::read(folder.0.join("settings.json")).unwrap()).unwrap();
    assert!(now.as_object_mut().unwrap().remove("clear_restart") == Some(false.into()));
    assert!(now.as_object_mut().unwrap().remove("volume").is_some() && now.as_object_mut().unwrap().remove("sound_new").is_some());
    assert!(now.as_object_mut().unwrap().remove("style") == Some(true.into()));
    // There's more room for images than that version had.
    assert!(now.as_object_mut().unwrap().remove("room") == Some(1024.into()));
    // Whoever chose the mouse keeps it.
    assert!(now.as_object_mut().unwrap().remove("at_text") == Some(true.into()) && prefs.at_mouse);
    // Nothing is behind that switch any more.
    let mut then: serde_json::Value = serde_json::from_str(old).unwrap();
    assert!(then.as_object_mut().unwrap().remove("advanced").is_some());
    assert_eq!(now, then);
    fs::write(folder.0.join("settings.json"), old.replace("\"sounds\":true", "\"sounds\":true,\"volume\":250")).unwrap();
    assert_eq!(Prefs::load(&folder.0).volume, 60);
}

/// Nothing can be heard: it's all noughts. With the program's own protection on, as that decides what Windows may load for it.
#[test]
#[ignore = "opens the speakers for a moment"]
fn windows_plays_what_it_is_given() {
    popup::careful::harden();
    let start = std::time::Instant::now();
    assert!(popup::platform::play_through(&clips::sounds::silence(200)));
    assert!(start.elapsed() >= Duration::from_millis(150), "it can't have been played: {:?}", start.elapsed());
}

/// `CLIPS_SOUNDS=<folder> cargo test sounds_as_files -- --ignored` writes each one there. Nothing is played.
#[test]
#[ignore = "only when the files are wanted"]
fn sounds_as_files() {
    let folder = std::path::PathBuf::from(std::env::var_os("CLIPS_SOUNDS").expect("CLIPS_SOUNDS says where they go"));
    fs::create_dir_all(&folder).unwrap();
    for which in clips::sounds::Sound::ALL {
        fs::write(folder.join(format!("{which:?}.wav")), clips::sounds::wav(which, 60)).unwrap();
    }
}

/// A made-up time since signing in.
#[derive(Clone, Default)]
struct Since(Arc<AtomicBool>);

impl clips::engine::Session for Since {
    fn is_new(&self) -> bool {
        !self.0.load(Relaxed)
    }
    fn seen(&self) {
        self.0.store(true, Relaxed);
    }
}

#[test]
fn after_a_restart_only_pinned_ones_are_left_if_that_was_chosen() {
    let folder = Folder::new();
    let restart = Prefs { clear_restart: true, ..Prefs::default() };
    let fill = || {
        let mut keeper = open(&folder);
        let first = keeper.add(text("pinned"), app("Notes"), clips::engine::now()).unwrap();
        keeper.pin(&first, true, T).unwrap();
        keeper.add(text("secret plan"), app("Notes"), clips::engine::now()).unwrap();
    };
    let start = |since: &Since, prefs: &Prefs| Engine::start_in(Box::new(since.clone()), folder.0.clone(), prefs, Box::new(Pretend(1)), Box::new(Memory::default()), || {});
    let left = |engine: &Engine| state_of(engine).unwrap().len();
    // Not chosen: a restart changes nothing.
    fill();
    let day = Since::default();
    assert_eq!(left(&start(&day, &Prefs::default())), 2);
    // Chosen on the same day: quitting and starting Clips again, or a new version of it, isn't a restart.
    assert_eq!(left(&start(&day, &restart)), 2);
    let next = Since::default();
    assert_eq!(left(&start(&next, &restart)), 1);
    fill();
    assert_eq!(left(&start(&next, &restart)), 2, "once is enough");
    // The settings couldn't be read at first. Then nothing goes until they have been.
    let late = Since::default();
    let engine = start(&late, &Prefs::not_yet());
    assert_eq!(left(&engine), 2);
    engine.follow(&restart);
    engine.begin().unwrap();
    assert_eq!(left(&engine), 1);
    engine.ask(Job::New(Taken { raw: Raw::Text("new".into()), source: app("Notes") }));
    drop(engine);
}

#[test]
fn windows_forgets_the_session_itself() {
    use clips::engine::Session;
    let one = clips::win::Session(r"Software\Clips test, until signing out");
    one.seen();
    one.seen();
    assert!(!one.is_new());
    assert!(clips::win::Session(r"Software\Clips test that nobody made").is_new());
}

#[cfg(windows)]
#[test]
fn copies_that_cannot_be_kept_are_told_of_once() {
    let folder = Folder::new();
    drop(open(&folder).add(text("one"), app("Notes"), T).unwrap());
    fs::write(vault::file(&folder.0), "nonsense").unwrap();
    let (engine, woken) = engine(&folder, &Memory::default());
    assert!(engine.aloud.lock().unwrap().is_none(), "nothing was lost yet");
    let copy = || {
        engine.ask(Job::New(Taken { raw: Raw::Text("two".into()), source: app("Notes") }));
        done(&woken);
        engine.aloud.lock().unwrap().take()
    };
    assert_eq!(copy(), Some(("New copies aren’t kept", "The history is damaged".to_owned())));
    assert_eq!(copy(), None);
    // Held up for a moment, or handed to a new version: nobody has to know.
    let folder = Folder::new();
    let (engine, woken, let_it) = held_up(&folder, "in use", &Prefs::default());
    engine.ask(Job::New(Taken { raw: Raw::Text("two".into()), source: app("Notes") }));
    done(&woken);
    assert!(engine.aloud.lock().unwrap().is_none());
    let_it();
}

fn styled(words: &str, look: &str) -> New {
    New::Styled(words.into(), common::bold(look).into())
}

fn files_of(folder: &Folder) -> usize {
    fs::read_dir(vault::pictures(&folder.0)).map_or(0, |all| all.count())
}

#[test]
fn what_text_looks_like_is_kept_locked_and_goes_with_it() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    let id = keeper.add(styled("harbour", "harbour"), app("Notes"), T).unwrap();
    keeper.pin(&id, true, T).unwrap();
    assert_eq!((files_of(&folder), keeper.sums().0), (1, [1, 0, 0, 0]));
    drop(keeper);
    let mut keeper = open(&folder);
    assert_eq!(**keeper.style(&id).as_ref().unwrap(), common::bold("harbour"));
    for path in folder.files() {
        let bytes = fs::read(&path).unwrap_or_default();
        assert!(!bytes.windows(7).any(|there| there == b"harbour" || there == b"3f82ee\""), "{path:?}");
    }
    // The same again changes nothing. With another look it's a file of another name, as one that's there never changes.
    assert_eq!(keeper.add(styled("harbour", "harbour"), app("Notes"), T + 1).unwrap(), id);
    let next = keeper.add(styled("harbour", "Harbour"), app("Notes"), T + 2).unwrap();
    assert!(next != id && keeper.clips().len() == 1 && keeper.clips()[0].pinned);
    assert_eq!((files_of(&folder), &**keeper.style(&next).as_ref().unwrap()), (1, &common::bold("Harbour")));
    // Copied as plain text it's plain.
    assert_eq!(keeper.add(text("harbour"), app("Notes"), T + 3).unwrap(), next);
    assert!(keeper.style(&next).is_none() && files_of(&folder) == 0 && keeper.clips().len() == 1);
    let again = keeper.add(styled("harbour", "harbour"), app("Notes"), T + 4).unwrap();
    assert_eq!(files_of(&folder), 1);
    // Damaged or gone it's still the words.
    fs::write(vault::pictures(&folder.0).join(format!("{again}.dat")), b"nonsense").unwrap();
    assert!(keeper.style(&again).is_none() && lines(&keeper) == ["harbour"]);
    keeper.delete(&again, T + 5).unwrap();
    assert_eq!(files_of(&folder), 0);
    keeper.add(styled("a", "a"), app("Notes"), T + 6).unwrap();
    keeper.add(styled("b", "b"), app("Notes"), T + 7).unwrap();
    keeper.clear(false, T + 8).unwrap();
    assert_eq!((files_of(&folder), keeper.clips().len()), (0, 0));
}

#[test]
fn too_many_looks_cost_no_words() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    let big = |at: usize| New::Styled(format!("number {at}"), [&b"Version:0.9 StartFragment: EndFragment:"[..], &vec![b'x'; 4_000_000], &[0]].concat().into());
    let first = keeper.add(big(0), app("Notes"), T).unwrap();
    keeper.pin(&first, true, T).unwrap();
    for at in 1..20 {
        keeper.add(big(at), app("Notes"), T + at as u64).unwrap();
    }
    assert_eq!(keeper.clips().len(), 20);
    let with: Vec<bool> = keeper.clips().iter().map(|clip| keeper.style(&clip.id).is_some()).collect();
    assert_eq!(with, (0..20).map(|at| at < 15 || at == 19).collect::<Vec<_>>());
    assert_eq!(files_of(&folder), 16);
}

#[test]
fn it_is_put_back_as_it_looked() {
    let (folder, board) = (Folder::new(), Memory::default());
    let (engine, woken) = engine(&folder, &board);
    engine.ask(Job::New(Taken { raw: Raw::Styled("Grüße".into(), common::bold("Grüße").into()), source: app("Notes") }));
    done(&woken);
    let id = with(&engine, |keeper| keeper.clips()[0].id.clone());
    let there = || board.0.lock().unwrap().all.clone();
    engine.ask(Job::Copy(id.clone(), As::Copied, None));
    done(&woken);
    assert_eq!(there(), [(Format::Ours, vec![1]), (Format::Text, shapes::text_bytes("Grüße").to_vec()), (Format::Html, common::bold("Grüße"))]);
    // Only the words, for once.
    engine.ask(Job::Copy(id.clone(), As::Plain, None));
    done(&woken);
    assert_eq!(there(), [(Format::Ours, vec![1]), (Format::Text, shapes::text_bytes("Grüße").to_vec())]);
    engine.ask(Job::Copy(id.clone(), As::Copied, None));
    done(&woken);
    assert_eq!(there().len(), 3);
    // Switched off, also what was kept before is pasted plain.
    engine.rules.lock().unwrap().style = false;
    engine.ask(Job::Copy(id, As::Copied, None));
    done(&woken);
    assert_eq!(there().len(), 2);
}

/// Written by 0.4.0, and read by it: the new number is only there if it says something.
#[test]
fn a_list_without_looks_is_as_it_was() {
    let folder = Folder::new();
    let mut keeper = open(&folder);
    keeper.add(text("one"), app("Notes"), T).unwrap();
    let mut clip = serde_json::to_value(&keeper.clips()[0]).unwrap();
    assert_eq!(clip.as_object().unwrap().len(), 6);
    clip["later"] = 5.into();
    assert_eq!(serde_json::from_value::<clips::clip::Clip>(clip).unwrap(), keeper.clips()[0]);
}
