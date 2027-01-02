//! The clipboard as this program sees it, and the rules for which copies it leaves alone. The real one is in `win`. The one in here
//! is made up, for tests and the demo.

use crate::clip::Source;
use std::{collections::HashSet, sync::{Arc, Mutex}};
use zeroize::Zeroizing;

/// More of these than this is left alone.
pub const MOST_TEXT: usize = 1024 * 1024;
/// Of what text looks like. With more than that it's kept as plain text.
pub const MOST_STYLE: usize = 4 * 1024 * 1024;
pub const MOST_FILES: usize = 1000;
/// As it lies on the clipboard, four bytes a dot.
pub const MOST_PICTURE: usize = 200 * 1024 * 1024;

/// Programs that hold passwords. Nothing from them is ever kept, and no setting changes that.
pub const NEVER: [(&str, &str); 2] = [("stash.exe", "Stash"), ("swap.exe", "Swap")];

/// Programs have no ending on Linux.
pub fn is(exe: &str, file: &str) -> bool {
    exe.trim_end_matches(".exe") == file.trim_end_matches(".exe")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Text,
    Files,
    Png,
    Dib,
    DibV5,
    /// The same text once more with its bold, colours and links, as a piece of a web page.
    Html,
    /// "Leave this out of what programs that watch the clipboard do."
    NoMonitor,
    /// The same, from before Windows had a word for it.
    NoViewer,
    /// Four bytes: nought says to keep it out of any history.
    MayKeep,
    /// Put there by this program.
    Ours,
    Other(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Who {
    Nobody,
    App(Source),
    /// There is someone, but Windows won't say who.
    Unknown,
}

pub enum Read {
    Bytes(Zeroizing<Vec<u8>>),
    TooBig,
    Gone,
}

/// The clipboard, held so that nobody can change it meanwhile.
pub trait Held {
    /// In the order they were put there. None if they couldn't all be listed.
    fn formats(&mut self) -> Option<Vec<Format>>;
    fn owner(&mut self) -> Who;
    fn read(&mut self, format: Format, most: usize) -> Read;
    /// Replaces everything that's there.
    fn put(&mut self, all: &[(Format, &[u8])]) -> bool;
}

pub trait Board: Send {
    /// None if another program is using it.
    fn hold(&mut self) -> Option<Box<dyn Held + '_>>;

    /// Before something of this program's own goes on it: what was copied a moment ago may not have been read yet, and would be lost.
    fn read_first(&mut self) {}
}

#[derive(Debug, PartialEq)]
pub enum Raw {
    Text(String),
    /// With what it looks like, just as it lay on the clipboard.
    Styled(String, Zeroizing<Vec<u8>>),
    Files(Vec<String>),
    /// A whole PNG file.
    Png(Zeroizing<Vec<u8>>),
    Dib(Zeroizing<Vec<u8>>),
}

#[derive(Debug, PartialEq)]
pub struct Taken {
    pub raw: Raw,
    pub source: Source,
}

/// Why a copy was left alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    /// It says itself that it's not for a history.
    Private,
    /// From a program that's ignored.
    Ignored,
    /// From another program, but this one, which keeps secrets, was in front just before. It could still be a secret that was passed on.
    Near(&'static str),
    /// Something about it couldn't be found out, so it may be private.
    Unsure,
    Ours,
    Busy,
    TooBig,
    /// Nothing there, or nothing of a kind that's kept.
    Nothing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    /// Files' names in small letters, besides those in `NEVER`.
    pub ignore: HashSet<String>,
    pub text: bool,
    pub links: bool,
    pub pictures: bool,
    pub files: bool,
    pub paused: bool,
    /// When a pause ends by itself, in seconds.
    pub until: Option<u64>,
    /// Text is kept without the spaces and empty lines around it.
    pub trim: bool,
    /// Text is kept with its bold, colours and links, and pasted with them.
    pub style: bool,
    /// A saved picture may be this many bytes.
    pub most_picture: usize,
    /// For how many milliseconds copies are left alone after a secret keeper was in front.
    pub after: u64,
}

impl Default for Rules {
    fn default() -> Self {
        Self { ignore: HashSet::new(), text: true, links: true, pictures: true, files: true, paused: false, until: None, trim: false, style: true, most_picture: 40 << 20, after: LATELY }
    }
}

impl Rules {
    /// As they are at this time, in seconds: a pause may be over.
    pub fn at(mut self, now: u64) -> Self {
        self.paused &= self.until.is_none_or(|until| now < until);
        self
    }

    /// The secret keepers also go by the name in their file's details, in case the file was called something else.
    fn ignores(&self, source: &Source) -> bool {
        let exe = source.exe();
        self.ignore.contains(&exe) || NEVER.iter().any(|(file, name)| is(&exe, file) || source.name.eq_ignore_ascii_case(name))
    }
}

/// Which of those whose copies are never kept this is.
fn keeper(who: &Who) -> Option<&'static str> {
    let Who::App(source) = who else { return None };
    NEVER.iter().find(|(file, name)| is(&source.exe(), file) || source.name.eq_ignore_ascii_case(name)).map(|(_, name)| *name)
}

fn secret(who: &Who) -> bool {
    keeper(who).is_some()
}

impl Skip {
    /// What to tell about a copy that someone may be waiting for. None if they'd expect it to be left alone.
    pub fn news(self) -> Option<String> {
        match self {
            Self::Near(name) => Some(format!("Not kept, as {name} was open")),
            Self::Unsure | Self::Busy => Some("Missed one. Copy it again".into()),
            Self::TooBig => Some("One copy was too big".into()),
            Self::Private | Self::Ignored | Self::Ours | Self::Nothing => None,
        }
    }
}

/// Who was in front, and since when. Only what may still matter is kept.
#[derive(Default)]
pub struct Fronts(Vec<(Who, u64)>);

/// Someone who was in front this many milliseconds ago may still be who copied it: a popup closes as soon as it has.
pub const LATELY: u64 = 2000;
/// For those with secrets it can be set to more than that, up to this. Never to less.
pub const LONGEST: u64 = 30_000;

impl Fronts {
    pub fn came(&mut self, who: Who, now: u64) {
        if self.0.last().is_none_or(|last| last.0 != who) {
            self.0.push((who, now));
        }
        self.forget(now);
    }

    /// Everyone who has been in front lately, the last of them last. Those with secrets count for `after` milliseconds.
    pub fn lately(&mut self, now: u64, after: u64) -> Vec<Who> {
        self.forget(now);
        let left = |at: usize| self.0.get(at + 1).map(|next| next.1);
        let counts = |at: usize, who: &Who| left(at).is_none_or(|left| left + if secret(who) { after.max(LATELY) } else { LATELY } >= now);
        self.0.iter().enumerate().filter(|(at, (who, _))| counts(*at, who)).map(|(_, (who, _))| who.clone()).collect()
    }

    /// One goes when the next has been there for long enough.
    fn forget(&mut self, now: u64) {
        while self.0.len() > 1 && self.0[1].1 + LONGEST < now {
            self.0.remove(0);
        }
    }
}

/// Everyone who counts for one copy, however long it takes until it can be looked at.
#[derive(Default)]
pub struct Around {
    all: Vec<Who>,
    /// Who was in front when it was copied, as far as is known.
    front: Option<Who>,
}

impl Around {
    /// With every look. Whoever has counted once still does, and whoever comes later counts too, but it isn't their copy.
    pub fn look(&mut self, lately: Vec<Who>, front: Who) -> Vec<Who> {
        for who in lately.into_iter().chain([front.clone()]) {
            if !self.all.contains(&who) {
                self.all.push(who);
            }
        }
        let first = self.front.get_or_insert(front).clone();
        self.all.iter().filter(|who| **who != Who::Nobody).cloned().chain([first]).collect()
    }
}

/// How many milliseconds to wait when another program is using the clipboard, after so many looks and this long after the copy. None
/// if it's been too long.
pub fn wait(tries: u32, gone: u64) -> Option<u32> {
    // Soon at first: whoever copies and opens Clips right away wants to see it there.
    match [30, 60, 110, 200, 350].get(tries as usize) {
        Some(short) => Some(*short),
        None => (gone < 30_000).then_some(1000),
    }
}

/// Looks at who and what first. The copy itself is only read once it's sure that it may be. `lately` is who has been in front, and
/// the last of them is there now. `me` is this program's own file.
pub fn take(board: &mut dyn Board, rules: &Rules, lately: &[Who], me: &str) -> Result<Taken, Skip> {
    if rules.paused {
        return Err(Skip::Ignored);
    }
    let mut held = board.hold().ok_or(Skip::Busy)?;
    let formats = held.formats().ok_or(Skip::Unsure)?;
    if formats.is_empty() {
        return Err(Skip::Nothing);
    }
    if formats.contains(&Format::Ours) {
        return Err(Skip::Ours);
    }
    if formats.iter().any(|format| matches!(format, Format::NoMonitor | Format::NoViewer)) {
        return Err(Skip::Private);
    }
    if formats.contains(&Format::MayKeep) {
        let Read::Bytes(bytes) = held.read(Format::MayKeep, 64) else { return Err(Skip::Unsure) };
        let number = bytes.first_chunk().map(|four| u32::from_le_bytes(*four)).ok_or(Skip::Unsure)?;
        if number == 0 {
            return Err(Skip::Private);
        }
    }
    let owner = held.owner();
    let front = lately.last().ok_or(Skip::Unsure)?;
    // Programs may copy without saying who they are, which Stash does with names, so whoever was in front always counts too.
    if *front == Who::Nobody || owner == Who::Unknown || lately.contains(&Who::Unknown) {
        return Err(Skip::Unsure);
    }
    let ignored = |who: &Who| matches!(who, Who::App(source) if rules.ignores(source));
    if ignored(&owner) || lately.iter().any(ignored) {
        // Whoever put it there said so, and it's none of those.
        let other = matches!(owner, Who::App(_)) && !ignored(&owner) && !ignored(front);
        return Err(lately.iter().find_map(keeper).filter(|_| other).map_or(Skip::Ignored, Skip::Near));
    }
    let source = match (&owner, front) {
        (Who::App(source), _) | (_, Who::App(source)) => source.clone(),
        _ => return Err(Skip::Unsure),
    };
    if source.exe() == me {
        return Err(Skip::Ours);
    }
    let raw = read(&mut *held, &formats, rules)?;
    Ok(Taken { raw, source })
}

/// Files before text before pictures: a file's name and a cell's picture are only there for programs that can't do better.
/// A copy is what it is first: files aren't kept as their names just because files aren't wanted.
fn read(held: &mut dyn Held, formats: &[Format], rules: &Rules) -> Result<Raw, Skip> {
    let mut get = |format, most| match held.read(format, most) {
        Read::Bytes(bytes) => Ok(Some(bytes)),
        Read::TooBig => Err(Skip::TooBig),
        Read::Gone => Ok(None),
    };
    if formats.contains(&Format::Files)
        && let Some(bytes) = get(Format::Files, 4 * MOST_TEXT)?
    {
        let paths = crate::shapes::files(&bytes);
        if paths.len() > MOST_FILES {
            return Err(Skip::TooBig);
        }
        if !paths.is_empty() {
            return if rules.files { Ok(Raw::Files(paths)) } else { Err(Skip::Nothing) };
        }
    }
    if formats.contains(&Format::Text)
        && let Some(bytes) = get(Format::Text, 2 * MOST_TEXT + 2)?
    {
        let mut text = Zeroizing::new(crate::shapes::text(&bytes));
        if text.len() > MOST_TEXT {
            return Err(Skip::TooBig);
        }
        if !text.trim().is_empty() {
            let wanted = if crate::clip::is_link(&text) { rules.links } else { rules.text };
            if !wanted {
                return Err(Skip::Nothing);
            }
            // What it looks like still has the spaces that are to go.
            let whole = !rules.trim || text.trim().len() == text.len();
            let text = if whole { std::mem::take(&mut *text) } else { text.trim().to_owned() };
            if rules.style
                && whole
                && formats.contains(&Format::Html)
                && let Read::Bytes(style) = held.read(Format::Html, MOST_STYLE)
                && let Some(style) = crate::shapes::style(&style)
            {
                return Ok(Raw::Styled(text, style));
            }
            return Ok(Raw::Text(text));
        }
    }
    if rules.pictures {
        if formats.contains(&Format::Png)
            && let Some(bytes) = get(Format::Png, MOST_PICTURE)?
        {
            return Ok(Raw::Png(bytes));
        }
        // Windows makes one of these from the other. What was really put there comes first.
        if let Some(format) = formats.iter().find(|format| matches!(format, Format::Dib | Format::DibV5))
            && let Some(bytes) = get(*format, MOST_PICTURE)?
        {
            return Ok(Raw::Dib(bytes));
        }
    }
    Err(Skip::Nothing)
}

/// A made-up clipboard.
#[derive(Clone, Default)]
pub struct Memory(pub Arc<Mutex<Inside>>);

pub struct Inside {
    pub all: Vec<(Format, Vec<u8>)>,
    pub owner: Who,
    pub busy: bool,
    /// Pretends that Windows couldn't list what's there.
    pub broken: bool,
    /// What was read of it, in order.
    pub read: Vec<Format>,
}

impl Default for Inside {
    fn default() -> Self {
        Self { all: Vec::new(), owner: Who::Nobody, busy: false, broken: false, read: Vec::new() }
    }
}

impl Board for Memory {
    fn hold(&mut self) -> Option<Box<dyn Held + '_>> {
        let inside = self.0.lock().unwrap();
        if inside.busy { None } else { Some(Box::new(inside)) }
    }
}

impl Held for std::sync::MutexGuard<'_, Inside> {
    fn formats(&mut self) -> Option<Vec<Format>> {
        (!self.broken).then(|| self.all.iter().map(|(format, _)| *format).collect())
    }

    fn owner(&mut self) -> Who {
        self.owner.clone()
    }

    fn read(&mut self, format: Format, most: usize) -> Read {
        self.read.push(format);
        match self.all.iter().find(|(there, _)| *there == format) {
            Some((_, bytes)) if bytes.len() > most => Read::TooBig,
            Some((_, bytes)) => Read::Bytes(Zeroizing::new(bytes.clone())),
            None => Read::Gone,
        }
    }

    fn put(&mut self, all: &[(Format, &[u8])]) -> bool {
        self.all = all.iter().map(|(format, bytes)| (*format, bytes.to_vec())).collect();
        self.owner = Who::Nobody;
        true
    }
}
