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
        Self { count: 500, days: 30, text: 8 * 1024 * 1024, pictures: 1024 * 1024 * 1024 }
    }
}

/// What's pinned is never dropped, so it can only be this much, and half of any limit. There's always room for something new.
const PINS: usize = 200;

/// All that's kept of what text looks like. Over that, the oldest are plain text from then on.
const STYLES: u64 = 64 * 1024 * 1024;

pub enum New {
    Text(String),
    Styled(String, Zeroizing<Vec<u8>>),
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
        let files: HashSet<&str> = self.contents.clips.iter().filter(|clip| clip.has_file()).map(|clip| clip.id.as_str()).collect();
        for clip in before.clips.iter().filter(|clip| clip.has_file() && !files.contains(clip.id.as_str())) {
            vault::drop_picture(&self.folder, &clip.id);
        }
        copied
    }

    /// Puts it on top. If it's there already, that one moves up. Gives back its id.
    pub fn add(&mut self, new: New, source: Source, now: u64) -> Result<String, String> {
        let (new, style) = match new {
            New::Styled(text, style) => (New::Text(text), Some(style)),
            other => (other, None),
        };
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
            if matches!(new, New::Text(_)) && !self.looks_like(&clip, style.as_deref()) {
                clip.styled = 0;
                // A file never changes, as backups count on that, so with another look it's another one.
                if let Some(style) = &style
                    && let Some((id, long)) = self.save_style(style, now)
                {
                    (clip.id, clip.styled) = (id, long);
                }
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
                New::Picture(_) | New::Styled(..) => {}
            }
            self.trim(&mut next, now);
            let saved = self.save(next, now);
            if self.get(&id).is_none() {
                vault::drop_picture(&self.folder, &id);
            }
            return saved.map(|()| id);
        }
        let (id, styled) = match style.and_then(|style| self.save_style(&style, now)) {
            Some(both) => both,
            None => (vault::new_id()?, 0),
        };
        let body = match new {
            New::Text(text) | New::Styled(text, _) => Body::of_text(text),
            New::Files(paths) => Body::Files(paths),
            New::Picture(shot) => {
                self.begin(now)?;
                self.save_shot(&id, &shot)?;
                Body::Picture { wide: shot.wide, high: shot.high, bytes: (shot.png.len() + shot.small.len()) as u64, hash: shot.hash }
            }
        };
        let clip = Clip { id: id.clone(), at: now, fresh: now, source, pinned: false, body, styled };
        let has_file = clip.has_file();
        next.clips.insert(0, clip);
        self.trim(&mut next, now);
        let saved = self.save(next, now);
        // It wasn't saved, or there was no room for it.
        if has_file && self.get(&id).is_none() {
            vault::drop_picture(&self.folder, &id);
        }
        saved.map(|()| id)
    }

    /// A picture without any list looks like damage, should the PC stop before that's saved.
    fn begin(&mut self, now: u64) -> Result<(), String> {
        if self.vault.seen().is_none() { self.save(self.contents.clone(), now) } else { Ok(()) }
    }

    fn looks_like(&self, clip: &Clip, style: Option<&Vec<u8>>) -> bool {
        match style {
            None => clip.styled == 0,
            Some(style) => clip.styled == style.len() as u64 && self.picture(&clip.id, false).is_some_and(|there| *there == *style),
        }
    }

    /// Into a file of its own, whose name and size this gives back. If that can't be saved, the words are still worth keeping.
    fn save_style(&mut self, style: &[u8], now: u64) -> Option<(String, u64)> {
        self.begin(now).ok()?;
        let id = vault::new_id().ok()?;
        if self.vault.save_picture(&self.folder, &id, false, style).is_err() {
            vault::drop_picture(&self.folder, &id);
            return None;
        }
        Some((id, style.len() as u64))
    }

    /// What this one's text looks like, as it lay on the clipboard. None if it's plain, or its file is gone or damaged.
    pub fn style(&self, id: &str) -> Option<Zeroizing<Vec<u8>>> {
        self.get(id).filter(|clip| clip.styled > 0).and_then(|_| self.picture(id, false))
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
        let mut used = Self::pinned_room(limits, contents);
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
        let mut left = STYLES;
        // The pinned ones first, and the rest from the newest on.
        for pinned in [true, false] {
            for clip in contents.clips.iter_mut().filter(|clip| clip.pinned == pinned) {
                match left.checked_sub(clip.styled) {
                    Some(rest) => left = rest,
                    None => clip.styled = 0,
                }
            }
        }
    }

    /// What the pinned ones take of these limits. They may be more than half of it if the limits were higher when they were pinned. The
    /// other half is still for the rest.
    fn pinned_room(limits: Limits, contents: &Contents) -> (usize, usize, u64) {
        let (many, words, shots) = contents.clips.iter().filter(|clip| clip.pinned).fold((0, 0, 0), |sum, clip| add(sum, &clip.body));
        (many.min(limits.count / 2), words.min(limits.text / 2), shots.min(limits.pictures / 2))
    }

    /// How much of the room for pictures is taken, by the same count that decides when the oldest has to go.
    pub fn room_used(&self) -> u64 {
        let rest = self.contents.clips.iter().filter(|clip| !clip.pinned).fold((0, 0, 0), |sum, clip| add(sum, &clip.body)).2;
        Self::pinned_room(self.limits, &self.contents).2 + rest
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
            sums.1 += clip.bytes();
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
