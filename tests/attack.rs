//! What someone with a copy of the files could try. Made-up copies only.
mod common;

use clips::{keeper::{Keeper, New}, shapes, vault, win::Dpapi};
use common::{Folder, Pretend, app};
use image::{Rgba, RgbaImage};
use std::{collections::HashSet, fs};

const T: u64 = 1_800_000_000;
const WORDS: [&str; 4] = ["Zq7#mossy-Password-19", "https://lantern.example.com/river", "C:\\Made up\\Garden plan.pdf", "Lantern Notes"];

fn filled(folder: &Folder, guard: Box<dyn vault::Guard>) -> (Keeper, String) {
    let mut keeper = Keeper::open(&folder.0, guard).map_err(|(why, _)| why).unwrap();
    keeper.add(New::Text(WORDS[0].into()), app(WORDS[3]), T).unwrap();
    keeper.add(New::Text(WORDS[1].into()), app(WORDS[3]), T + 1).unwrap();
    keeper.add(New::Files(vec![WORDS[2].into()]), app(WORDS[3]), T + 2).unwrap();
    let shot = shapes::shot_of(&RgbaImage::from_fn(60, 40, |x, y| Rgba([9, x as u8, y as u8, 255]))).unwrap();
    let id = keeper.add(New::Picture(shot), app(WORDS[3]), T + 3).unwrap();
    (keeper, id)
}

fn shows(bytes: &[u8], word: &str) -> bool {
    let wide: Vec<u8> = word.encode_utf16().flat_map(u16::to_le_bytes).collect();
    word.as_bytes().windows(8).chain(wide.windows(16)).any(|piece| bytes.windows(piece.len()).any(|w| w == piece))
}

#[test]
fn nothing_readable_is_in_any_file() {
    let folder = Folder::new();
    drop(filled(&folder, Box::new(Dpapi)));
    let files: Vec<_> = folder.files().into_iter().filter(|path| fs::metadata(path).unwrap().len() > 0).collect();
    assert!(files.len() >= 4, "{files:?}");
    for path in files {
        let bytes = fs::read(&path).unwrap();
        for word in WORDS {
            assert!(!shows(&bytes, word), "{word} in {}", path.display());
        }
        for word in [&b"\x89PNG"[..], b"IHDR", b"IDAT", b"clips\":"] {
            assert!(!bytes.windows(word.len()).any(|w| w == word), "{}", path.display());
        }
    }
}

/// Every byte of the list and of both pictures' files.
#[test]
fn any_changed_byte_is_noticed() {
    let folder = Folder::new();
    let (keeper, id) = filled(&folder, Box::new(Pretend(1)));
    let pictures: Vec<_> = fs::read_dir(vault::pictures(&folder.0)).unwrap().map(|e| e.unwrap().path()).collect();
    assert_eq!(pictures.len(), 2);
    for path in pictures {
        let (good, small) = (fs::read(&path).unwrap(), path.to_string_lossy().ends_with(" small.dat"));
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 1 << (at % 8);
            fs::write(&path, &bad).unwrap();
            assert!(keeper.picture(&id, small).is_none(), "byte {at} of {}", path.display());
        }
        fs::write(&path, &good).unwrap();
        assert!(keeper.picture(&id, small).is_some());
    }
    drop(keeper);
    let list = vault::file(&folder.0);
    let good = fs::read(&list).unwrap();
    for at in 0..good.len() {
        let mut bad = good.clone();
        bad[at] ^= 1 << (at % 8);
        fs::write(&list, &bad).unwrap();
        assert!(vault::open(&folder.0, &Pretend(1)).is_err(), "byte {at}");
    }
    fs::write(&list, &good).unwrap();
    assert!(vault::open(&folder.0, &Pretend(1)).is_ok());
    assert!(vault::open(&folder.0, &Pretend(2)).is_err(), "someone else");
}

#[test]
fn no_random_number_comes_twice() {
    let folder = Folder::new();
    let (mut keeper, id) = filled(&folder, Box::new(Pretend(1)));
    let (mut nonces, mut starts) = (HashSet::new(), HashSet::new());
    // The locked key is 33 bytes with this guard, after 12 of the head.
    for round in 0..300 {
        keeper.pin(&id, round % 2 == 0, T + round).unwrap();
        let bytes = fs::read(vault::file(&folder.0)).unwrap();
        assert!(nonces.insert(bytes[45..69].to_vec()) && starts.insert(bytes[69..85].to_vec()));
    }
    // Two histories, two keys, and a new one once everything is cleared.
    let key = || fs::read(vault::file(&folder.0)).unwrap()[12..45].to_vec();
    let before = key();
    keeper.clear(true, T + 999).unwrap();
    let other = Folder::new();
    drop(filled(&other, Box::new(Pretend(1))));
    let elsewhere = fs::read(vault::file(&other.0)).unwrap()[12..45].to_vec();
    assert_eq!(HashSet::from([before, key(), elsewhere]).len(), 3);
}

/// For other people's code to read. `ATTACK_SAMPLE=<folder>` turns it on.
#[test]
fn files_for_others() {
    let Some(to) = std::env::var_os("ATTACK_SAMPLE") else { return };
    let folder = Folder::new();
    drop(filled(&folder, Box::new(Pretend(1))));
    for path in folder.files() {
        fs::copy(&path, std::path::Path::new(&to).join(path.file_name().unwrap())).unwrap();
    }
}
