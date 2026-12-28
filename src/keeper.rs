//! The history: what's added to it, what's found in it, and what has to go. Every change is on disk before it counts.

use crate::{
    clip::{Body, Clip, Filter, Source},
    disk,
    shapes::Shot,
    vault::{self, Broken, Contents, Guard, Vault},
    win,
};
use std::{collections::HashSet, fs, os::windows::fs::OpenOptionsExt, path::{Path, PathBuf}};
use zeroize::{Zeroize, Zeroizing};

pub const DAY: u64 = 86_400;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub count: usize,
    /// Nought is for always.
    pub days: u64,
    /// All text together, and all pictures.
    pub text: usize,
    pub pictures: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self { count: 500, days: 30, text: 8 * 1024 * 1024, pictures: 256 * 1024 * 1024 }
    }
}

/// What's pinned is never dropped, so it can only be this much, and half of any limit. There's always room for something new.
const PINS: usize = 200;

pub enum New {
    Text(String),
    Files(Vec<String>),
    Picture(Shot),
}

pub struct Keeper {
    folder: PathBuf,
    guard: Box<dyn Guard>,
    vault: Vault,
    contents: Contents,
    pub limits: Limits,
    /// What's copied again moves up.
    pub to_top: bool,
    /// What's too old goes when something new comes. Not while the clock may be wrong.
    pub ages: bool,
    /// Goes up with every change.
    pub version: u64,
    /// Held for as long as this is, so that two copies of the program don't save over each other.
    _only: fs::File,
}

impl Keeper {
    /// If it says no, everything's still as it was.
    pub fn open(folder: &Path, guard: Box<dyn Guard>) -> Result<Self, (Broken, Box<dyn Guard>)> {
        let hold = || -> std::io::Result<fs::File> {
            fs::create_dir_all(folder)?;
            fs::OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(folder.join("in use"))
        };
        let only = match disk::patiently(hold) {
            Ok(only) => only,
            Err(e) if e.raw_os_error() == Some(32) => return Err((Broken::InUse, guard)),
            Err(e) => return Err((Broken::Io(e.to_string()), guard)),
        };
        match vault::open(folder, &*guard) {
            Ok((contents, vault)) => {
                vault::drop_strays(folder, &contents);
                Ok(Self { folder: folder.to_owned(), guard, vault, contents, limits: Limits::default(), to_top: true, ages: true, version: 0, _only: only })
            }
            Err(why) => Err((why, guard)),
        }
    }

    /// Someone else may have the files from now on. What unlocks them is still good for later.
    pub fn let_go(self) -> Box<dyn Guard> {
        self.guard
    }

    /// The newest first.
    pub fn clips(&self) -> &[Clip] {
        &self.contents.clips
    }

    pub fn get(&self, id: &str) -> Option<&Clip> {
        self.contents.clips.iter().find(|clip| clip.id == id)
    }

    /// Those with every word of `search` in them, the newest first.
    pub fn find<'a>(&'a self, search: &str, filter: Filter) -> impl Iterator<Item = &'a Clip> + use<'a> {
        let words: Zeroizing<Vec<String>> = Zeroizing::new(win::plain(search).split_whitespace().map(str::to_owned).collect());
        self.contents.clips.iter().filter(move |clip| filter.fits(&clip.body) && clip.has(&words))
    }

    fn save(&mut self, next: Contents, now: u64) -> Result<(), String> {
        self.vault.save(&self.folder, &next, now)?;
        let before = std::mem::replace(&mut self.contents, next);
        self.version += 1;
        let copied = self.vault.save_copy(&self.folder);
        let stay: HashSet<&str> = self.contents.clips.iter().map(|clip| clip.id.as_str()).collect();
        let mut gone = before.clips.iter().filter(|clip| !stay.contains(clip.id.as_str())).peekable();
        if gone.peek().is_some() {
            // If something holds on to it, it goes with the next one.
            let _ = vault::drop_previous(&self.folder);
        }
        for clip in gone.filter(|clip| matches!(clip.body, Body::Picture { .. })) {
            vault::drop_picture(&self.folder, &clip.id);
        }
        copied
    }

    /// Puts it on top. If it's there already, that one moves up. Gives back its id.
    pub fn add(&mut self, new: New, source: Source, now: u64) -> Result<String, String> {
        let same = self.contents.clips.iter().position(|clip| match (&new, &clip.body) {
            (New::Text(text), body) => body.text() == Some(text),
            (New::Files(paths), Body::Files(there)) => paths == there,
            (New::Picture(shot), Body::Picture { hash, .. }) => shot.hash == *hash,
            _ => false,
        });
        let mut next = self.contents.clone();
        if let Some(at) = same {
            let mut clip = next.clips.remove(at);
            clip.fresh = now;
            if self.to_top {
                (clip.at, clip.source) = (now, source);
            }
            let id = clip.id.clone();
            // One whose file was lost or damaged is whole again.
            if let New::Picture(shot) = &new
                && (self.picture(&id, false).is_none_or(|png| *png != shot.png) || self.picture(&id, true).is_none_or(|png| *png != shot.small))
            {
                self.save_shot(&id, shot)?;
            }
            next.clips.insert(if self.to_top { 0 } else { at }, clip);
            match new {
                New::Text(mut text) => text.zeroize(),
                New::Files(mut paths) => paths.zeroize(),
                New::Picture(_) => {}
            }
            self.trim(&mut next, now);
            return self.save(next, now).map(|()| id);
        }
        let id = vault::new_id()?;
        let body = match new {
            New::Text(text) => Body::of_text(text),
            New::Files(paths) => Body::Files(paths),
            New::Picture(shot) => {
                if self.vault.seen().is_none() {
                    // A picture without any list looks like damage, should the PC stop before that's saved.
                    self.save(self.contents.clone(), now)?;
                }
                self.save_shot(&id, &shot)?;
                Body::Picture { wide: shot.wide, high: shot.high, bytes: (shot.png.len() + shot.small.len()) as u64, hash: shot.hash }
            }
        };
        let picture = matches!(body, Body::Picture { .. });
        next.clips.insert(0, Clip { id: id.clone(), at: now, fresh: now, source, pinned: false, body });
        self.trim(&mut next, now);
        let saved = self.save(next, now);
        // It wasn't saved, or there was no room for it.
        if picture && self.get(&id).is_none() {
            vault::drop_picture(&self.folder, &id);
        }
        saved.map(|()| id)
    }

    fn save_shot(&self, id: &str, shot: &Shot) -> Result<(), String> {
        let saved = self.vault.save_picture(&self.folder, id, false, &shot.png).and_then(|()| self.vault.save_picture(&self.folder, id, true, &shot.small));
        if saved.is_err() && self.get(id).is_none() {
            vault::drop_picture(&self.folder, id);
        }
        saved
    }

    /// Takes out what's too old, and from the oldest end what there's no room for. Pinned ones stay.
    fn trim(&self, contents: &mut Contents, now: u64) {
        Self::cut(Limits { days: if self.ages { self.limits.days } else { 0 }, ..self.limits }, contents, now);
    }

    fn cut(limits: Limits, contents: &mut Contents, now: u64) {
        let Limits { count, days, text, pictures } = limits;
        let pinned = |all: &Contents| all.clips.iter().filter(|clip| clip.pinned).fold((0, 0, 0), |sum, clip| add(sum, &clip.body));
        // They may be more than that if the limits were higher when they were pinned. The other half is still for the rest.
        let (many, words, shots) = pinned(contents);
        let mut used = (many.min(count / 2), words.min(text / 2), shots.min(pictures / 2));
        // Too many pictures are no reason to drop text, nor the other way round.
        let (mut full, mut no_text, mut no_pictures) = (false, false, false);
        contents.clips.retain(|clip| {
            if clip.pinned {
                return true;
            }
            if days > 0 && now.saturating_sub(clip.fresh) >= days * DAY {
                return false;
            }
            let with = add(used, &clip.body);
            let kind = if matches!(clip.body, Body::Picture { .. }) { &mut no_pictures } else { &mut no_text };
            full |= with.0 > count;
            *kind |= with.1 > text || with.2 > pictures;
            let stays = !full && !*kind;
            if stays {
                used = with;
            }
            stays
        });
    }

    /// How many would have to go by these limits.
    pub fn too_many(&self, limits: Limits, now: u64) -> usize {
        let mut next = self.contents.clone();
        Self::cut(limits, &mut next, now);
        self.contents.clips.len() - next.clips.len()
    }

    /// How many there are of each kind, colours counting as text, and how many bytes all of it takes.
    pub fn sums(&self) -> ([usize; 4], u64) {
        let mut sums = ([0; 4], 0);
        for clip in &self.contents.clips {
            let kind = [Filter::Text, Filter::Links, Filter::Images, Filter::Files].iter().position(|kind| kind.fits(&clip.body)).unwrap_or(0);
            sums.0[kind] += 1;
            sums.1 += clip.body.weight() as u64 + if let Body::Picture { bytes, .. } = clip.body { bytes } else { 0 };
        }
        sums
    }

    /// Takes out what's too old by now. True if anything went.
    pub fn tidy(&mut self, now: u64) -> Result<bool, String> {
        let mut next = self.contents.clone();
        Self::cut(self.limits, &mut next, now);
        if next.clips.len() == self.contents.clips.len() {
            return Ok(false);
        }
        self.save(next, now).map(|()| true)
    }

    /// When the next one will be too old, so nothing has to look before then.
    pub fn next_end(&self) -> Option<u64> {
        if self.limits.days == 0 {
            return None;
        }
        self.contents.clips.iter().filter(|clip| !clip.pinned).map(|clip| clip.fresh + self.limits.days * DAY).min()
    }

    /// The clock was wrong when these were copied, by this many seconds.
    pub fn shift(&mut self, ids: &[String], by: i64, now: u64) -> Result<(), String> {
        let mut next = self.contents.clone();
        for clip in next.clips.iter_mut().filter(|clip| ids.contains(&clip.id)) {
            (clip.at, clip.fresh) = (clip.at.saturating_add_signed(by), clip.fresh.saturating_add_signed(by));
        }
        if next == self.contents { Ok(()) } else { self.save(next, now) }
    }

    pub fn pin(&mut self, id: &str, on: bool, now: u64) -> Result<(), String> {
        let mut next = self.contents.clone();
        let Some(clip) = next.clips.iter_mut().find(|clip| clip.id == id && clip.pinned != on) else { return Ok(()) };
        clip.pinned = on;
        // Or one that's old would be gone the moment it's unpinned.
        clip.fresh = now;
        if on {
            let used = next.clips.iter().filter(|clip| clip.pinned).fold((0, 0, 0), |sum, clip| add(sum, &clip.body));
            if used.0 > PINS.min(self.limits.count / 2) || used.1 > self.limits.text / 2 || used.2 > self.limits.pictures / 2 {
                return Err("No room for more pins".into());
            }
        }
        self.save(next, now)
    }

    pub fn delete(&mut self, id: &str, now: u64) -> Result<(), String> {
        let mut next = self.contents.clone();
        next.clips.retain(|clip| clip.id != id);
        if next.clips.len() == self.contents.clips.len() { Ok(()) } else { self.save(next, now) }
    }

    /// Everything but what's pinned, or really everything. Then there's a new key as well, and nothing stays that was put aside or
    /// copied for a new version.
    pub fn clear(&mut self, pinned_too: bool, now: u64) -> Result<(), String> {
        let mut next = self.contents.clone();
        next.clips.retain(|clip| clip.pinned && !pinned_too);
        if pinned_too {
            let seen = self.vault.seen();
            let before = std::mem::replace(&mut self.vault, Vault::new(&*self.guard)?.after(seen));
            if let Err(why) = self.save(next, now) {
                // Still the old list on disk, or already the new one: whichever it is, its key is the one to go on with.
                if !self.contents.clips.is_empty() {
                    self.vault = before;
                }
                return Err(why);
            }
            let aside = match fs::remove_dir_all(vault::aside(&self.folder)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
            return aside.and(disk::patiently(|| vault::drop_previous(&self.folder))).map_err(|e| format!("Some old files couldn’t be deleted: {e}"));
        }
        self.save(next, now)
    }

    /// The whole picture or the small one, as a PNG. None if its file is gone or damaged.
    pub fn picture(&self, id: &str, small: bool) -> Option<Zeroizing<Vec<u8>>> {
        self.vault.picture(&self.folder, id, small)
    }
}

/// How many, how much text and how much in pictures.
fn add(sum: (usize, usize, u64), body: &Body) -> (usize, usize, u64) {
    let picture = if let Body::Picture { bytes, .. } = body { *bytes } else { 0 };
    (sum.0 + 1, sum.1 + body.weight(), sum.2 + picture)
}
