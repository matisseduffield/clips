//! What's chosen in the settings, and where the popup was. Nothing that was copied is in here.

use crate::{board::{LATELY, Rules}, clip::Source, disk, keeper::Limits};
use serde::{Deserialize, Serialize};
use std::{io, path::{Path, PathBuf}};

/// Nought is for always.
pub const DAYS: [u64; 5] = [1, 7, 30, 90, 0];
pub const COUNTS: [usize; 4] = [100, 500, 1000, 2000];
/// How much all pictures together may take, in megabytes.
pub const ROOMS: [u64; 4] = [256, 1024, 5120, 20_480];
/// The largest picture that's saved, in megabytes.
pub const LARGEST: [usize; 4] = [5, 10, 20, 40];
/// How long copies are left alone after Stash or Swap, in seconds.
pub const AFTER: [u64; 4] = [2, 5, 10, 30];

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Height {
    Short,
    #[default]
    Normal,
    Tall,
}

impl Height {
    pub const ALL: [Self; 3] = [Self::Short, Self::Normal, Self::Tall];

    /// Rows in view.
    pub fn rows(self) -> f32 {
        match self {
            Self::Short => 5.0,
            Self::Normal => 8.0,
            Self::Tall => 12.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Prefs {
    pub days: u64,
    pub count: usize,
    pub room: u64,
    pub text: bool,
    pub links: bool,
    pub pictures: bool,
    pub files: bool,
    pub pinned_top: bool,
    /// Programs whose copies aren't kept.
    pub ignore: Vec<Source>,
    pub paused: bool,
    /// When that ends by itself.
    pub until: Option<u64>,
    /// All but what's pinned goes when the program ends.
    pub clear_after: bool,
    /// The same at the first start after Windows was restarted, or someone signed out.
    pub clear_restart: bool,
    /// From screenshots and recordings.
    pub hidden: bool,
    /// Windows and V.
    pub keys: bool,
    /// Other ones than those, on Linux.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shortcut: Option<(u32, u32)>,
    /// What's picked goes straight into the program that was in front.
    pub paste: bool,
    /// Those keys open it where someone is typing, if they are.
    pub at_text: bool,
    /// Or where the mouse is, whatever the other one says.
    pub at_mouse: bool,
    pub height: Height,
    pub sounds: bool,
    /// Up to 100.
    pub volume: u8,
    /// One for every new copy too, if there are sounds at all.
    pub sound_new: bool,
    pub largest: usize,
    pub after: u64,
    pub to_top: bool,
    pub trim: bool,
    /// Text keeps its bold, colours and links.
    pub style: bool,
    pub anchor: Option<(i32, i32)>,
    /// They're there, but couldn't be read yet. Until they are, these stand in for them and are never saved.
    #[serde(skip)]
    pub unread: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            days: 30,
            count: 500,
            room: 1024,
            text: true,
            links: true,
            pictures: true,
            files: true,
            pinned_top: false,
            ignore: Vec::new(),
            paused: false,
            until: None,
            clear_after: false,
            clear_restart: false,
            hidden: false,
            keys: true,
            shortcut: None,
            paste: true,
            at_text: true,
            at_mouse: false,
            height: Height::Normal,
            sounds: false,
            volume: 60,
            sound_new: false,
            largest: 40,
            after: 2,
            to_top: true,
            trim: false,
            style: true,
            anchor: None,
            unread: false,
        }
    }
}

fn file(folder: &Path) -> PathBuf {
    folder.join("settings.json")
}

impl Prefs {
    /// For when nobody knows what was chosen: nothing new is kept, and nothing that's there is too old or too much.
    fn lost() -> Self {
        Self { paused: true, days: 0, count: COUNTS[COUNTS.len() - 1], room: ROOMS[ROOMS.len() - 1], ..Self::default() }
    }

    /// The same until they can be read, and as careful as they may turn out to be.
    pub fn not_yet() -> Self {
        Self { unread: true, hidden: true, ..Self::lost() }
    }

    pub fn load(folder: &Path) -> Self {
        disk::patiently(|| Self::read(folder)).unwrap_or_else(|_| Self::not_yet())
    }

    /// What a later version wrote and this one can't read is left out. But if it can't be told which programs to ignore, it starts
    /// paused, as that may be the one thing that mattered. An error if something holds on to the file, so it isn't known what's in it.
    pub fn read(folder: &Path) -> io::Result<Self> {
        let bytes = match std::fs::read(file(folder)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            read => read?,
        };
        let Ok(serde_json::Value::Object(all)) = serde_json::from_slice(&bytes) else {
            // Never written over.
            std::fs::rename(file(folder), folder.join("settings damaged.json"))?;
            return Ok(Self::lost());
        };
        fn read<T: serde::de::DeserializeOwned>(all: &serde_json::Map<String, serde_json::Value>, name: &str) -> Option<T> {
            serde_json::from_value(all.get(name)?.clone()).ok()
        }
        let usual = Self::default();
        let switch = |name: &str, usual: bool| read(&all, name).unwrap_or(usual);
        let ignore: Option<Vec<Source>> = read(&all, "ignore");
        // Versions before 0.2 had other numbers. The next one up, so that nothing has to go.
        let count = read(&all, "count").map_or(usual.count, |count: usize| COUNTS.into_iter().find(|there| *there >= count).unwrap_or(usual.count));
        // Versions before 0.7 had no choice, and less. If it can't be told what was chosen, nothing has to go either.
        let room = match all.get("room") {
            None => usual.room,
            Some(room) => ROOMS.into_iter().find(|there| room.as_u64().is_some_and(|room| *there >= room)).unwrap_or(ROOMS[ROOMS.len() - 1]),
        };
        Ok(Self {
            days: read(&all, "days").filter(|days| DAYS.contains(days)).unwrap_or(usual.days),
            count,
            room,
            text: switch("text", true),
            links: switch("links", true),
            pictures: switch("pictures", true),
            files: switch("files", true),
            pinned_top: switch("pinned_top", false),
            paused: ignore.is_none() || switch("paused", true),
            until: if ignore.is_none() { None } else { read(&all, "until").flatten() },
            ignore: ignore.unwrap_or_default(),
            clear_after: switch("clear_after", false),
            clear_restart: switch("clear_restart", false),
            hidden: switch("hidden", false),
            keys: switch("keys", true),
            shortcut: read(&all, "shortcut").flatten(),
            paste: switch("paste", true),
            at_text: switch("at_text", true),
            at_mouse: switch("at_mouse", false),
            height: read(&all, "height").unwrap_or_default(),
            sounds: switch("sounds", false),
            volume: read(&all, "volume").filter(|volume| *volume <= 100).unwrap_or(usual.volume),
            sound_new: switch("sound_new", false),
            largest: read(&all, "largest").filter(|most| LARGEST.contains(most)).unwrap_or(usual.largest),
            // Never less than the least, whatever it says there.
            after: read(&all, "after").filter(|after| AFTER.contains(after)).unwrap_or(usual.after),
            to_top: switch("to_top", true),
            trim: switch("trim", false),
            style: switch("style", true),
            anchor: read(&all, "anchor").flatten(),
            unread: false,
        })
    }

    pub fn save(&self, folder: &Path) -> Result<(), String> {
        if self.unread {
            return Err("The settings can’t be read yet".into());
        }
        disk::write(&file(folder), &serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?)
    }

    pub fn rules(&self) -> Rules {
        Rules {
            ignore: self.ignore.iter().map(Source::exe).filter(|exe| !exe.is_empty()).collect(),
            text: self.text,
            links: self.links,
            pictures: self.pictures,
            files: self.files,
            paused: self.paused,
            until: self.until,
            trim: self.trim,
            style: self.style,
            most_picture: self.largest << 20,
            after: (self.after * 1000).max(LATELY),
        }
    }

    pub fn limits(&self) -> Limits {
        Limits { count: self.count, days: self.days, pictures: self.room << 20, ..Limits::default() }
    }

    /// Everything as it was at first, but for what protects something: the ignored programs, a pause, and what's kept out of pictures.
    pub fn reset(&self) -> Self {
        Self { ignore: self.ignore.clone(), paused: self.paused, until: self.until, hidden: self.hidden, after: self.after, anchor: self.anchor, unread: self.unread, ..Self::default() }
    }

    /// The next size up, if there is one.
    pub fn more_room(&self) -> Option<u64> {
        ROOMS.into_iter().find(|room| *room > self.room)
    }

    pub fn ignores(&self, source: &Source) -> bool {
        self.ignore.iter().any(|there| there.exe() == source.exe())
    }

    pub fn ignore(&mut self, source: &Source, on: bool) {
        self.ignore.retain(|there| there.exe() != source.exe());
        if on {
            self.ignore.push(source.clone());
        }
    }
}
