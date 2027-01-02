//! The clipboard on Linux, who copied, being told of copies, and the key that only this user can open. It's called `win` as well, so
//! that nothing else has to know where it runs.

use crate::{
    board::{self, Around, Board, Format, Fronts, Held, Read, Rules, Skip, Who},
    clip::Source,
    engine::Job,
    shapes,
    vault::Guard,
};
use popup::around;
use std::{
    path::Path,
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, atomic::{AtomicU32, Ordering::Relaxed}, mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel}},
    time::{Duration, Instant},
};
use zeroize::{Zeroize, Zeroizing};

#[path = "linux/line.rs"]
mod line;
#[path = "linux/way.rs"]
mod way;
use line::{COPIED, COPIES, Line, clock};

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

fn is_wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
}

// ------------------------------------------------------------ the clock

/// A time as this computer shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Local {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    /// The way the rest of the desktop writes it.
    pub time: String,
}

/// Whether it's written with am and pm here.
fn halves() -> bool {
    static HALVES: OnceLock<bool> = OnceLock::new();
    *HALVES.get_or_init(|| unsafe {
        let own = libc::newlocale(libc::LC_TIME_MASK, c"".as_ptr(), std::ptr::null_mut());
        if own.is_null() {
            return false;
        }
        let said = std::ffi::CStr::from_ptr(libc::nl_langinfo_l(libc::T_FMT, own)).to_string_lossy().into_owned();
        libc::freelocale(own);
        said.contains("%r") || said.contains("%I") || said.contains("%l")
    })
}

pub fn local(at: u64) -> Local {
    let Ok(at) = i64::try_from(at) else { return Local::default() };
    let mut here: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&at, &mut here) }.is_null() {
        return Local::default();
    }
    let time = if halves() { format!("{}:{:02} {}", (here.tm_hour + 11) % 12 + 1, here.tm_min, if here.tm_hour < 12 { "AM" } else { "PM" }) } else { format!("{:02}:{:02}", here.tm_hour, here.tm_min) };
    Local { year: (here.tm_year + 1900) as u16, month: here.tm_mon as u16 + 1, day: here.tm_mday as u16, time }
}

// ------------------------------------------------------------ the key

/// The key is locked by the desktop's own keyring, which opens when its user signs in. Without one there's no history: it would lie
/// there for everyone to read.
pub struct Dpapi;

const WORD: &[u8] = b"Clips history, version 1";

impl Guard for Dpapi {
    fn lock(&self, key: &[u8]) -> Result<Vec<u8>, String> {
        popup::guard::lock(WORD, key).ok_or_else(|| "Your desktop has no keyring, or it’s closed, so the history couldn’t be locked.".into())
    }

    fn unlock(&self, locked: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
        popup::guard::unlock(WORD, locked).ok_or_else(|| "Your desktop’s keyring wouldn’t unlock the history.".into())
    }
}

// ------------------------------------------------------------ the clipboard

const OURS: &str = "application/x-clips-put-back";
/// What password keepers say on the desktops of Linux.
const SECRET: &str = "x-kde-passwordManagerHint";

pub struct Real;

/// The line for reading. One at a time.
static READS: Mutex<Option<Line>> = Mutex::new(None);

/// The line, what it can be asked for as, and whether it's asked for the Wayland way.
struct Hold(MutexGuard<'static, Option<Line>>, Vec<String>, bool);

impl Hold {
    fn new() -> Option<Self> {
        let mut line = lock(&READS);
        if line.is_none() {
            *line = Line::new();
        }
        line.is_some().then(|| Self(line, Vec::new(), line::BY_WAY.load(Relaxed) && way::is_on()))
    }

    fn line(&self) -> &Line {
        self.0.as_ref().expect("it was there when this was made")
    }

    fn has(&self, target: &str) -> bool {
        self.1.iter().any(|one| one == target)
    }
}

impl Board for Real {
    fn hold(&mut self) -> Option<Box<dyn Held + '_>> {
        Some(Box::new(Hold::new()?))
    }

    fn read_first(&mut self) {
        let until = Instant::now() + Duration::from_millis(600);
        if let Some(look) = LOOK.get() {
            while SEEN.load(Relaxed) != COPIES.load(Relaxed) && Instant::now() < until {
                let _ = look.try_send(true);
                std::thread::sleep(Duration::from_millis(15));
            }
        }
    }
}

/// The clipboard as it was at one moment: gone if something else has been copied since.
struct Unchanged(u32);

impl Board for Unchanged {
    fn hold(&mut self) -> Option<Box<dyn Held + '_>> {
        let hold = Hold::new()?;
        if COPIES.load(Relaxed) == self.0 { Some(Box::new(hold)) } else { None }
    }
}

/// A piece of a web page the way Windows keeps them: first where everything is, in ten letters each.
fn to_page(bytes: &[u8]) -> Zeroizing<Vec<u8>> {
    // Firefox sends it in two bytes a letter.
    let text = Zeroizing::new(if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        String::from_utf16_lossy(&rest.chunks_exact(2).map(|two| u16::from_le_bytes([two[0], two[1]])).collect::<Vec<_>>())
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    });
    let text = text.trim_matches('\0');
    const A: &str = "<!--StartFragment-->";
    const Z: &str = "<!--EndFragment-->";
    let head = |at: [usize; 4]| format!("Version:0.9\r\nStartHTML:{:010}\r\nEndHTML:{:010}\r\nStartFragment:{:010}\r\nEndFragment:{:010}\r\n", at[0], at[1], at[2], at[3]);
    let long = head([0; 4]).len();
    let marked = text.find(A).zip(text.find(Z)).filter(|(from, to)| from < to);
    let (whole, from, to) = match marked {
        Some((from, to)) => (Zeroizing::new(text.to_owned()), from + A.len(), to),
        None => (Zeroizing::new(format!("{A}{text}{Z}")), A.len(), A.len() + text.len()),
    };
    let mut out = Zeroizing::new(Vec::with_capacity(long + whole.len() + 1));
    out.extend_from_slice(head([long, long + whole.len(), long + from, long + to]).as_bytes());
    out.extend_from_slice(whole.as_bytes());
    out.push(0);
    out
}

/// And back: only the page.
fn from_page(bytes: &[u8]) -> Option<&[u8]> {
    let bytes = &bytes[..bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len())];
    let number = |name: &[u8]| -> Option<usize> {
        let at = bytes.windows(name.len()).take(400).position(|there| there == name)? + name.len();
        let digits: Vec<u8> = bytes[at..].iter().copied().skip_while(|c| *c == b' ').take_while(u8::is_ascii_digit).collect();
        String::from_utf8(digits).ok()?.parse().ok()
    };
    let (from, to) = (number(b"StartHTML:").or_else(|| number(b"StartFragment:"))?, number(b"EndHTML:").or_else(|| number(b"EndFragment:"))?);
    bytes.get(from..to.min(bytes.len()))
}

/// The paths in a list of files. None if any of it isn't a file here.
fn paths(list: &[u8]) -> Option<Vec<String>> {
    let text = String::from_utf8_lossy(list);
    let lines = text.split(['\n', '\r', '\0']).map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#'));
    let all: Option<Vec<String>> = lines.map(|line| around::from_address(line).map(|path| path.to_string_lossy().into_owned())).collect();
    all.filter(|all| !all.is_empty())
}

impl Held for Hold {
    fn formats(&mut self) -> Option<Vec<Format>> {
        self.1 = if self.2 { way::names() } else { self.line().targets()? };
        let mut all: Vec<Format> = Vec::new();
        for target in &self.1 {
            let format = match target.as_str() {
                OURS => Format::Ours,
                SECRET => Format::NoMonitor,
                "text/uri-list" | "x-special/gnome-copied-files" => Format::Files,
                "UTF8_STRING" | "text/plain;charset=utf-8" | "STRING" | "TEXT" | "text/plain" => Format::Text,
                "text/html" => Format::Html,
                "image/png" => Format::Png,
                "TARGETS" | "TIMESTAMP" | "MULTIPLE" | "SAVE_TARGETS" => continue,
                _ => Format::Other(0),
            };
            if !all.contains(&format) {
                all.push(format);
            }
        }
        // `pass` hands its passwords to one of those, and only what it starts right after shows that it did.
        if (self.2 || self.line().has_left()) && !all.contains(&Format::NoMonitor) {
            std::thread::sleep(Duration::from_millis(150));
            if password_store() {
                all.push(Format::NoMonitor);
            }
        }
        Some(all)
    }

    fn owner(&mut self) -> Who {
        // Wayland tells nobody who copied.
        if self.2 { Who::Nobody } else { self.line().owner() }
    }

    fn read(&mut self, format: Format, most: usize) -> Read {
        let first = |names: &[&'static str]| names.iter().copied().find(|name| self.has(name));
        let target = match format {
            Format::Text => first(&["UTF8_STRING", "text/plain;charset=utf-8", "text/plain", "TEXT", "STRING"]),
            Format::Files => first(&["text/uri-list", "x-special/gnome-copied-files"]),
            Format::Html => first(&["text/html"]),
            Format::Png => first(&["image/png"]),
            _ => None,
        };
        let Some(target) = target else { return Read::Gone };
        let asked = if self.2 { way::ask(target, most) } else { self.line().ask(target, most) };
        let bytes = match asked {
            Ok(Some(bytes)) if !bytes.is_empty() => bytes,
            Err(()) => return Read::TooBig,
            _ => return Read::Gone,
        };
        let bytes = match format {
            // The old one has a byte for each letter.
            Format::Text if target == "STRING" => shapes::text_bytes(&Zeroizing::new(bytes.iter().map(|byte| char::from(*byte)).collect::<String>())),
            Format::Text => shapes::text_bytes(&Zeroizing::new(String::from_utf8_lossy(&bytes).into_owned())),
            Format::Html => to_page(&bytes),
            Format::Files => match paths(bytes.strip_prefix(b"copy\n").or(bytes.strip_prefix(b"cut\n")).unwrap_or(&bytes)) {
                Some(all) => Zeroizing::new(shapes::files_bytes(&all)),
                None => return Read::Gone,
            },
            _ => bytes,
        };
        if bytes.len() > most { Read::TooBig } else { Read::Bytes(bytes) }
    }

    fn put(&mut self, all: &[(Format, &[u8])]) -> bool {
        let mut given = Vec::new();
        for (format, bytes) in all {
            match format {
                Format::Text => {
                    let text = Zeroizing::new(shapes::text(bytes));
                    given.extend(["UTF8_STRING", "text/plain;charset=utf-8", "text/plain", "TEXT", "STRING"].map(|name| (name, Zeroizing::new(text.as_bytes().to_vec()))));
                }
                Format::Html => given.extend(from_page(bytes).map(|page| ("text/html", Zeroizing::new(page.to_vec())))),
                Format::Files => {
                    let list: Vec<String> = shapes::files(bytes).iter().map(|path| around::address(Path::new(path))).collect();
                    given.push(("text/uri-list", Zeroizing::new((list.join("\r\n") + "\r\n").into_bytes())));
                    given.push(("x-special/gnome-copied-files", Zeroizing::new(format!("copy\n{}", list.join("\n")).into_bytes())));
                }
                Format::Png => given.push(("image/png", Zeroizing::new(bytes.to_vec()))),
                Format::Ours => given.push((OURS, Zeroizing::new(bytes.to_vec()))),
                Format::NoMonitor | Format::NoViewer | Format::MayKeep => given.push((SECRET, Zeroizing::new(b"secret".to_vec()))),
                _ => {}
            }
        }
        line::give(given)
    }
}

// ------------------------------------------------------------ letters

/// Small letters without their accents, as both what's searched and what's searched for are compared.
pub fn plain(text: &str) -> Zeroizing<String> {
    use unicode_normalization::UnicodeNormalization;
    let small = Zeroizing::new(text.to_lowercase());
    if small.is_ascii() {
        return small;
    }
    let mut out = Zeroizing::new(String::with_capacity(3 * small.len()));
    out.extend(small.nfd().filter(|letter| !matches!(letter, '\u{300}'..='\u{36F}')));
    out
}

/// Text that's being searched. Plain letters are looked through where they are.
pub enum Searched<'a> {
    Easy(&'a str),
    Plain(Zeroizing<String>),
}

impl<'a> Searched<'a> {
    pub fn new(text: &'a str) -> Self {
        if text.is_ascii() { Self::Easy(text) } else { Self::Plain(plain(text)) }
    }

    /// `word` has been through `plain`.
    pub fn has(&self, word: &str) -> bool {
        let (text, word) = match self {
            Self::Easy(text) => (text.as_bytes(), word.as_bytes()),
            Self::Plain(text) => return text.contains(word),
        };
        let Some(first) = word.first() else { return true };
        let Some(last) = text.len().checked_sub(word.len()) else { return false };
        memchr::memchr2_iter(*first, first.to_ascii_uppercase(), &text[..=last]).any(|at| text[at..at + word.len()].eq_ignore_ascii_case(word))
    }
}

// ------------------------------------------------------------ who it was

/// The launcher of the program at this path, which knows its real name and its logo.
fn launcher_of(path: &str) -> Option<around::Launcher> {
    static ALL: Mutex<Option<(Instant, Vec<around::Launcher>)>> = Mutex::new(None);
    let mut all = lock(&ALL);
    if all.as_ref().is_none_or(|(then, _)| then.elapsed() > Duration::from_secs(60)) {
        *all = Some((Instant::now(), around::launchers()));
    }
    let file = Path::new(path).file_name()?;
    let all = &all.as_ref()?.1;
    let program = |one: &&around::Launcher| around::program(&one.exec).and_then(|found| found.canonicalize().ok());
    all.iter().find(|one| program(one).is_some_and(|found| found == Path::new(path))).or_else(|| all.iter().find(|one| around::program(&one.exec).is_some_and(|found| found.file_name() == Some(file)))).cloned()
}

pub fn program(id: u32) -> Option<Source> {
    static NAMES: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
    if id == 0 {
        return None;
    }
    let path = std::fs::read_link(format!("/proc/{id}/exe")).ok()?.to_string_lossy().trim_end_matches(" (deleted)").to_owned();
    // What runs inside another program, such as a script, is called what it says itself.
    let own = std::fs::read_to_string(format!("/proc/{id}/comm")).unwrap_or_default().trim().to_owned();
    let stem = path.rsplit('/').next().unwrap_or_default();
    let runs = ["python", "perl", "node", "java", "electron", "gjs", "bash"].iter().any(|name| stem.starts_with(name));
    let path = if runs && !own.is_empty() { format!("{}/{own}", path.rsplit_once('/').map_or("", |(folder, _)| folder)) } else { path };
    let mut names = lock(&NAMES);
    if let Some((_, name)) = names.iter().find(|(had, _)| *had == path) {
        return Some(Source { name: name.clone(), path });
    }
    let desktop = ["xfdesktop", "plasmashell", "gnome-shell", "cinnamon", "caja-desktop", "nemo-desktop", "pcmanfm-desktop"].contains(&path.rsplit('/').next().unwrap_or_default());
    let name = desktop.then(|| "Desktop".to_owned()).or_else(|| launcher_of(&path).map(|one| one.name).filter(|name| !name.is_empty() && name.chars().count() <= 60)).unwrap_or_else(|| {
        let stem = path.rsplit('/').next().unwrap_or_default();
        let mut letters = stem.chars();
        letters.next().map(|first| first.to_uppercase().collect::<String>() + letters.as_str()).unwrap_or_default()
    });
    names.push((path.clone(), name.clone()));
    Some(Source { name, path })
}

/// The programs with a window open, each once.
pub fn running() -> Vec<Source> {
    let mut all: Vec<Source> = Vec::new();
    for source in Line::new().map(|line| line.open()).unwrap_or_default() {
        if !all.iter().any(|there| there.exe() == source.exe()) {
            all.push(source);
        }
    }
    all.sort_by_key(|source| source.name.to_lowercase());
    all
}

/// A program's own icon.
pub fn icon(path: &str) -> Option<image::RgbaImage> {
    let name = launcher_of(path).map(|one| one.icon).filter(|name| !name.is_empty()).or_else(|| Some(Path::new(path).file_name()?.to_string_lossy().into_owned()))?;
    let (wide, high, dots) = around::picture(&name, 64)?;
    image::RgbaImage::from_raw(wide, high, dots)
}

pub fn been_on() -> Duration {
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now) };
    Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
}

/// Whether `pass` has just copied something. It waits under this name until it takes it away again.
fn password_store() -> bool {
    let all = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    all.filter(|one| one.file_name().to_string_lossy().bytes().all(|letter| letter.is_ascii_digit())).any(|one| std::fs::read(one.path().join("cmdline")).is_ok_and(|said| said.starts_with(b"password store sleep")))
}

/// A file that's gone as soon as its user signs out, as everything in that folder is.
pub struct Session(pub &'static str);

impl Session {
    fn file(&self) -> Option<std::path::PathBuf> {
        let folder = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).filter(|folder| folder.is_dir())?;
        Some(folder.join(self.0.replace(['\\', '/', ' ', ','], "-").to_lowercase()))
    }
}

impl crate::engine::Session for Session {
    fn is_new(&self) -> bool {
        // If nobody knows, it isn't: nothing goes unless it's sure.
        self.file().is_some_and(|file| matches!(file.try_exists(), Ok(false)))
    }

    fn seen(&self) {
        if let Some(file) = self.file() {
            let _ = std::fs::write(file, []);
        }
    }
}

// ------------------------------------------------------------ hearing of copies

struct Watch {
    jobs: SyncSender<Job>,
    rules: Arc<Mutex<Rules>>,
    missed: Arc<Mutex<Option<(Skip, u64)>>>,
    me: String,
    seen: u32,
    tries: u32,
    around: (u32, Around),
    line: Line,
}

static FRONTS: Mutex<Option<Fronts>> = Mutex::new(None);
/// The copy that was looked at last, and how to ask for the next to be looked at right away.
static SEEN: AtomicU32 = AtomicU32::new(0);
static LOOK: OnceLock<SyncSender<bool>> = OnceLock::new();
/// Most programs say several things when something's copied.
const SOON: Duration = Duration::from_millis(40);

/// Hears of every copy from now on. False if that can't be.
pub fn watch(jobs: SyncSender<Job>, rules: Arc<Mutex<Rules>>, missed: Arc<Mutex<Option<(Skip, u64)>>>) -> bool {
    let (ready, works) = sync_channel(1);
    let (look, asked) = sync_channel(64);
    let _ = LOOK.set(look.clone());
    std::thread::spawn(move || {
        let came = |who| lock(&FRONTS).get_or_insert_default().came(who, clock());
        line::live(&ready, came, Arc::new(move || _ = look.try_send(false)));
    });
    if !works.recv().unwrap_or(false) {
        return false;
    }
    let Some(line) = Line::new() else { return false };
    let me = std::env::current_exe().ok().and_then(|path| Some(path.file_name()?.to_string_lossy().to_lowercase())).unwrap_or_default();
    let watch = Watch { jobs, rules, missed, me, seen: COPIES.load(Relaxed), tries: 0, around: Default::default(), line };
    SEEN.store(watch.seen, Relaxed);
    std::thread::spawn(move || watch.live(&asked));
    true
}

impl Watch {
    fn live(mut self, asked: &Receiver<bool>) {
        let mut wait: Option<Duration> = None;
        loop {
            let early = match wait {
                None => asked.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(wait) => asked.recv_timeout(wait),
            };
            let early = match early {
                Ok(true) => true,
                Ok(false) => {
                    (self.tries, wait) = (0, Some(SOON));
                    continue;
                }
                Err(RecvTimeoutError::Timeout) => false,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            wait = self.look(early).map(|long| Duration::from_millis(long.into()));
        }
    }

    /// Looks at what was copied. Says when to look again, if it has to.
    fn look(&mut self, early: bool) -> Option<u32> {
        let number = COPIES.load(Relaxed);
        if number == self.seen {
            return None;
        }
        let at = COPIED.load(Relaxed);
        let rules = lock(&self.rules).clone().at(crate::engine::now());
        let lately = lock(&FRONTS).get_or_insert_default().lately(at, rules.after);
        let front = self.line.in_front();
        // For a moment in between two windows there's nobody.
        let gone = clock().saturating_sub(at);
        if front == Who::Nobody && gone < 750 {
            return Some(25);
        }
        // Still nobody: no window is open, or the desktop itself is in front. Whoever copied is known all the same, or it isn't kept.
        let front = if front == Who::Nobody { Who::App(Source { name: "Desktop".into(), path: "desktop".into() }) } else { front };
        if self.around.0 != number {
            self.around = (number, Around::default());
        }
        let lately = self.around.1.look(lately, front);
        match board::take(&mut Unchanged(number), &rules, &lately, &self.me) {
            Err(Skip::Busy) if let Some(wait) = board::wait(self.tries, gone) => {
                self.tries += u32::from(!early);
                return Some(wait);
            }
            Ok(taken) => {
                // If there's no room, something copies faster than anyone could read.
                let _ = self.jobs.try_send(Job::New(taken));
                *lock(&self.missed) = None;
            }
            Err(why) if why.news().is_some() => *lock(&self.missed) = Some((why, crate::engine::now())),
            Err(_) => {}
        }
        self.seen = number;
        SEEN.store(number, Relaxed);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_lose_their_accents_and_words_are_found_in_them() {
        assert_eq!(*plain("Ünïted ŻÓŁĆ, Straße"), "united zołc, straße");
        for text in ["", "a", "The Old LIGHTHOUSE opens @ ten [now] {Later}", "Crème Brûlée, KREM", "ll lla llama"] {
            for word in ["", "a", "light", "[now]", "{now}", "{later}", "@", "creme", "krem", "llama", "llamas", "ten"] {
                assert_eq!(Searched::new(text).has(word), plain(text).contains(word), "{word:?} in {text:?}");
            }
        }
    }

    #[test]
    fn the_clock_on_the_wall_is_this_computers() {
        let there = local(1_800_000_000);
        assert!((there.year, there.month) == (2027, 1) && (14..=16).contains(&there.day) && there.time.contains(':'), "{there:?}");
        assert_eq!(local(u64::MAX), Local::default());
    }

    #[test]
    fn a_piece_of_a_page_is_kept_the_way_windows_does_it_and_comes_back_whole() {
        for page in ["<b>Old</b> lighthouse", "<html><body><!--StartFragment--><i>Żółw</i><!--EndFragment--></body></html>"] {
            let kept = to_page(page.as_bytes());
            assert!(shapes::style(&kept).is_some());
            let back = String::from_utf8(from_page(&kept).unwrap().to_vec()).unwrap();
            assert!(back.contains(page), "{back}");
        }
        let firefox: Vec<u8> = [0xFF, 0xFE].into_iter().chain("<u>a</u>".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert!(String::from_utf8_lossy(from_page(&to_page(&firefox)).unwrap()).contains("<u>a</u>"));
        assert_eq!(from_page(b"nothing of the kind"), None);
    }

    #[test]
    fn files_are_told_from_other_addresses() {
        assert_eq!(paths(b"file:///home/me/My%20boat.png\r\nfile:///tmp/a\r\n"), Some(vec!["/home/me/My boat.png".into(), "/tmp/a".into()]));
        assert_eq!(paths(b"https://example.com/\r\n"), None);
        assert_eq!(paths(b"# nothing\r\n"), None);
    }
}
