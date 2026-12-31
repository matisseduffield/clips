//! Windows' own clipboard, who copied, being told of copies, and the key that only this user can open.

use crate::{
    board::{self, Around, Board, Format, Fronts, Held, Read, Rules, Skip, Who},
    clip::Source,
    engine::Job,
    vault::Guard,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ptr,
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, atomic::{AtomicPtr, AtomicU32, Ordering::Relaxed}, mpsc::SyncSender},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, GetLastError, GlobalFree, HWND, LPARAM, LRESULT, LocalFree, SetLastError, WPARAM},
    Foundation::{FILETIME, SYSTEMTIME},
    Globalization::{GetTimeFormatEx, NormalizationD, NormalizeString, TIME_NOSECONDS},
    Graphics::{Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute}, Gdi::*},
    Security::Cryptography::*,
    Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
    System::{DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*, Ole::*, Registry::*, SystemInformation::GetTickCount64, Threading::*, Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime}},
    UI::{Accessibility::*, WindowsAndMessaging::*},
};
use zeroize::{Zeroize, Zeroizing};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

// ------------------------------------------------------------ the clock

/// What the clock on the wall says, and its time the way Windows is set to write it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Local {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub time: String,
}

/// Seconds since 1970, here.
pub fn local(at: u64) -> Local {
    // Windows counts in tenths of a microsecond, from 1601.
    let ticks = at.saturating_add(11_644_473_600).saturating_mul(10_000_000);
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut world, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        if FileTimeToSystemTime(&file, &mut world) == 0 || SystemTimeToTzSpecificLocalTime(ptr::null(), &world, &mut here) == 0 {
            return Local::default();
        }
        let mut letters = [0u16; 40];
        let long = GetTimeFormatEx(ptr::null(), TIME_NOSECONDS, &here, ptr::null(), letters.as_mut_ptr(), letters.len() as i32);
        let time = String::from_utf16_lossy(&letters[..usize::try_from(long - 1).unwrap_or(0)]);
        Local { year: here.wYear, month: here.wMonth, day: here.wDay, time }
    }
}

// ------------------------------------------------------------ the key

pub struct Dpapi;

/// Goes into the lock along with the key, so that what other programs lock isn't taken for one of these.
const ENTROPY: &[u8] = b"Clips history, version 1";

fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr().cast_mut() }
}

/// Copies what Windows made, and wipes and gives back its own.
unsafe fn taken(out: CRYPT_INTEGER_BLOB) -> Zeroizing<Vec<u8>> {
    unsafe {
        let theirs = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let ours = Zeroizing::new(theirs.to_vec());
        theirs.zeroize();
        LocalFree(out.pbData.cast());
        ours
    }
}

impl Guard for Dpapi {
    fn lock(&self, key: &[u8]) -> Result<Vec<u8>, String> {
        let mut out = CRYPT_INTEGER_BLOB::default();
        unsafe {
            if CryptProtectData(&blob(key), ptr::null(), &blob(ENTROPY), ptr::null(), ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out) == 0 {
                return Err(format!("Windows couldn’t lock the key (error {}).", GetLastError()));
            }
            Ok(taken(out).to_vec())
        }
    }

    fn unlock(&self, locked: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
        let mut out = CRYPT_INTEGER_BLOB::default();
        unsafe {
            if CryptUnprotectData(&blob(locked), ptr::null_mut(), &blob(ENTROPY), ptr::null(), ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out) == 0 {
                return Err(format!("Windows couldn’t unlock the key (error {}).", GetLastError()));
            }
            Ok(taken(out))
        }
    }
}

// ------------------------------------------------------------ the clipboard

const NAMED: [(&str, Format); 6] = [
    ("HTML Format", Format::Html),
    ("PNG", Format::Png),
    ("ExcludeClipboardContentFromMonitorProcessing", Format::NoMonitor),
    ("Clipboard Viewer Ignore", Format::NoViewer),
    ("CanIncludeInClipboardHistory", Format::MayKeep),
    ("Clips.PutBack", Format::Ours),
];

/// Windows' numbers for formats with names. None if it wouldn't give them all: then a private copy couldn't be told from others.
fn named() -> Option<&'static [(u32, Format)]> {
    static NUMBERS: OnceLock<Option<Vec<(u32, Format)>>> = OnceLock::new();
    NUMBERS
        .get_or_init(|| NAMED.iter().map(|(name, format)| Some((unsafe { RegisterClipboardFormatW(wide(name).as_ptr()) }, *format)).filter(|(number, _)| *number != 0)).collect())
        .as_deref()
}

fn number(format: Format) -> Option<u32> {
    match format {
        Format::Text => Some(CF_UNICODETEXT.into()),
        Format::Files => Some(CF_HDROP.into()),
        Format::Dib => Some(CF_DIB.into()),
        Format::DibV5 => Some(CF_DIBV5.into()),
        Format::Other(number) => Some(number),
        named_one => named()?.iter().find(|(_, format)| *format == named_one).map(|(number, _)| *number),
    }
}

pub struct Real;

/// This program's own window, once there is one. With its name on it nothing else opens the clipboard
/// meanwhile, so that it can be read to the end.
static EAR: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(ptr::null_mut());
/// The same goes for two that name the same window, so in here it's one at a time.
static ONE: Mutex<()> = Mutex::new(());

struct Hold(#[allow(dead_code)] MutexGuard<'static, ()>);

impl Hold {
    fn new() -> Option<Self> {
        let mut one = Some(ONE.lock().unwrap_or_else(PoisonError::into_inner));
        // Another program may be using it for a moment.
        (0..10).find_map(|attempt| {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(10));
            }
            if unsafe { OpenClipboard(EAR.load(Relaxed)) } != 0 { one.take().map(Self) } else { None }
        })
    }
}

impl Board for Real {
    fn hold(&mut self) -> Option<Box<dyn Held + '_>> {
        Some(Box::new(Hold::new()?))
    }

    fn read_first(&mut self) {
        // Hardly ever takes a second try. If something else holds on to it, that isn't waited for: someone is waiting for this.
        let until = Instant::now() + Duration::from_millis(600);
        while !read_now() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(15));
        }
    }
}

/// Has the thread that listens look at the clipboard right away. True if there's nothing left on it that hasn't been read.
fn read_now() -> bool {
    let ear = EAR.load(Relaxed);
    if ear.is_null() || unsafe { GetClipboardSequenceNumber() } == SEEN.load(Relaxed) {
        return true;
    }
    // Posted, not sent: whoever came to the front before this has to be heard of first.
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    *ASKED.lock().unwrap() = Some(send);
    unsafe { PostMessageW(ear, READ_NOW, 0, 0) };
    receive.recv_timeout(Duration::from_millis(300)).unwrap_or(false)
}

/// The real one, but only while Windows' count of its changes is still this. Another copy may come in while this waits for its turn,
/// from someone who wasn't in front when that was looked at. Then it counts as busy, and everything's looked at again.
struct Unchanged(u32);

impl Board for Unchanged {
    fn hold(&mut self) -> Option<Box<dyn Held + '_>> {
        let hold = Hold::new()?;
        if unsafe { GetClipboardSequenceNumber() } == self.0 { Some(Box::new(hold)) } else { None }
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        unsafe { CloseClipboard() };
    }
}

impl Held for Hold {
    fn formats(&mut self) -> Option<Vec<Format>> {
        let named = named()?;
        let (mut all, mut last) = (Vec::new(), 0);
        loop {
            unsafe {
                SetLastError(0);
                last = EnumClipboardFormats(last);
                if last == 0 {
                    return (GetLastError() == 0).then_some(all);
                }
            }
            all.push(match last as u16 {
                CF_UNICODETEXT if last < 0xC000 => Format::Text,
                CF_HDROP if last < 0xC000 => Format::Files,
                CF_DIB if last < 0xC000 => Format::Dib,
                CF_DIBV5 if last < 0xC000 => Format::DibV5,
                _ => named.iter().find(|(number, _)| *number == last).map_or(Format::Other(last), |(_, format)| *format),
            });
        }
    }

    fn owner(&mut self) -> Who {
        unsafe {
            SetLastError(0);
            let owner = GetClipboardOwner();
            if !owner.is_null() {
                who(owner)
            } else if GetLastError() == 0 {
                Who::Nobody
            } else {
                Who::Unknown
            }
        }
    }

    fn read(&mut self, format: Format, most: usize) -> Read {
        let Some(number) = number(format) else { return Read::Gone };
        unsafe {
            let memory = GetClipboardData(number);
            if memory.is_null() {
                return Read::Gone;
            }
            let size = GlobalSize(memory);
            if size > most {
                return Read::TooBig;
            }
            let spot = GlobalLock(memory).cast::<u8>();
            if spot.is_null() || size == 0 {
                return Read::Gone;
            }
            let bytes = Zeroizing::new(std::slice::from_raw_parts(spot, size).to_vec());
            GlobalUnlock(memory);
            Read::Bytes(bytes)
        }
    }

    fn put(&mut self, all: &[(Format, &[u8])]) -> bool {
        unsafe { EmptyClipboard() };
        // The mark that it's from here goes first. Without it nothing else goes on, or it would be taken for something new.
        let done = all.iter().all(|(format, bytes)| unsafe {
            let Some(number) = number(*format) else { return false };
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
            let spot = GlobalLock(memory);
            if spot.is_null() {
                return false;
            }
            ptr::copy_nonoverlapping(bytes.as_ptr(), spot.cast(), bytes.len());
            GlobalUnlock(memory);
            let taken = !SetClipboardData(number, memory).is_null();
            if !taken {
                GlobalFree(memory);
            }
            taken
        });
        if !done {
            unsafe { EmptyClipboard() };
        }
        done
    }
}

// ------------------------------------------------------------ letters

/// In small letters and without accents, for searching: however someone types it, it's found. Windows knows which letters have them.
pub fn plain(text: &str) -> Zeroizing<String> {
    let small = Zeroizing::new(text.to_lowercase());
    if small.is_ascii() {
        return small;
    }
    let mut out = Zeroizing::new(String::with_capacity(small.len()));
    for letter in small.chars() {
        match letter {
            '\0'..='\x7F' => out.push(letter),
            '\u{80}'..EUROPE if let Some(plain) = known()[letter as usize - 0x80] => out.push(plain),
            // Asking for each of these would take longer than for all of it.
            _ => return bare(&small),
        }
    }
    out
}

/// The end of the letters that European languages are written with, up to where the accents start that stand by themselves.
const EUROPE: char = '\u{250}';

/// What becomes of each of those. They're asked for once. None if that isn't one letter.
fn known() -> &'static [Option<char>] {
    static KNOWN: OnceLock<Vec<Option<char>>> = OnceLock::new();
    KNOWN.get_or_init(|| {
        let ask = |letter: char| {
            let found = bare(letter.encode_utf8(&mut [0; 4]));
            let mut letters = found.chars();
            letters.next().filter(|_| letters.next().is_none())
        };
        ('\u{80}'..EUROPE).map(ask).collect()
    })
}

/// Without accents, by asking Windows.
fn bare(small: &str) -> Zeroizing<String> {
    let mut units = Zeroizing::new(Vec::with_capacity(small.len()));
    units.extend(small.encode_utf16());
    // An accent becomes a letter of its own. Asked without room for them, Windows says how much is enough.
    let apart = |to: &mut [u16]| unsafe { NormalizeString(NormalizationD, units.as_ptr(), units.len() as i32, if to.is_empty() { ptr::null_mut() } else { to.as_mut_ptr() }, to.len() as i32) };
    let mut letters = Zeroizing::new(vec![0; apart(&mut []).max(0) as usize]);
    let many = apart(&mut letters).max(0) as usize;
    if many == 0 {
        return Zeroizing::new(small.to_owned());
    }
    let mut out = Zeroizing::new(String::with_capacity(3 * many));
    out.extend(char::decode_utf16(letters[..many].iter().copied()).flatten().filter(|letter| !matches!(letter, '\u{300}'..='\u{36F}')));
    out
}

/// Text to look for words in, as if it were plain.
pub enum Searched<'a> {
    /// Most text has no accents, and then it needn't be written out again.
    Easy(&'a str),
    Plain(Zeroizing<String>),
}

impl<'a> Searched<'a> {
    pub fn new(text: &'a str) -> Self {
        if text.is_ascii() { Self::Easy(text) } else { Self::Plain(plain(text)) }
    }

    /// Whether this is somewhere in it. The word is plain already.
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

/// The program a window belongs to. Store apps are all shown by one of Windows' own programs, so then it's whose window is inside.
fn who(window: HWND) -> Who {
    let process = |window| {
        let mut id = 0;
        unsafe { GetWindowThreadProcessId(window, &mut id) };
        id
    };
    let id = process(window);
    let Some(source) = program(id) else { return Who::Unknown };
    if source.exe() != "applicationframehost.exe" {
        return Who::App(source);
    }
    unsafe extern "system" fn look(child: HWND, found: LPARAM) -> i32 {
        unsafe {
            let found = &mut *(found as *mut (u32, u32));
            let mut id = 0;
            GetWindowThreadProcessId(child, &mut id);
            if id != 0 && id != found.0 {
                found.1 = id;
            }
            i32::from(found.1 == 0)
        }
    }
    let mut found = (id, 0u32);
    unsafe { EnumChildWindows(window, Some(look), (&raw mut found) as LPARAM) };
    // Nothing inside is Windows itself, such as while an app is still starting.
    if found.1 == 0 { Who::App(source) } else { program(found.1).map_or(Who::Unknown, Who::App) }
}

/// What a running program is called, and where it is.
pub fn program(id: u32) -> Option<Source> {
    if id == 0 {
        return None;
    }
    let mut path = [0u16; 1024];
    let mut long = path.len() as u32;
    let asked = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
        if process.is_null() {
            return None;
        }
        let asked = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut long);
        CloseHandle(process);
        asked
    };
    if asked == 0 || long == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&path[..long as usize]);
    thread_local! {
        static NAMES: RefCell<HashMap<String, String>> = RefCell::default();
    }
    let name = NAMES.with_borrow_mut(|names| names.entry(path.clone()).or_insert_with(|| called(&path)).clone());
    Some(Source { name, path })
}

/// What it says in the file's details, or else the file's own name.
fn called(path: &str) -> String {
    let own = path.rsplit('\\').next().unwrap_or(path);
    let own = own.rsplit_once('.').map_or(own, |(name, _)| name).to_owned();
    let file = wide(path);
    let said = unsafe {
        let mut unused = 0;
        let size = GetFileVersionInfoSizeW(file.as_ptr(), &mut unused);
        let mut data = vec![0u8; size as usize];
        if size == 0 || GetFileVersionInfoW(file.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
            return own;
        }
        let ask = |what: &str| {
            let (mut spot, mut long) = (ptr::null_mut(), 0u32);
            (VerQueryValueW(data.as_ptr().cast(), wide(what).as_ptr(), &mut spot, &mut long) != 0 && !spot.is_null() && long > 0).then_some((spot, long))
        };
        // Which language the details are in: two numbers.
        ask("\\VarFileInfo\\Translation").filter(|(_, long)| *long >= 4).and_then(|(spot, _)| {
            let [language, page] = spot.cast::<[u16; 2]>().read_unaligned();
            let (spot, long) = ask(&format!("\\StringFileInfo\\{language:04x}{page:04x}\\FileDescription"))?;
            let units = std::slice::from_raw_parts(spot.cast::<u16>(), long as usize);
            Some(String::from_utf16_lossy(units).trim_end_matches('\0').trim().to_owned())
        })
    };
    said.filter(|name| !name.is_empty() && name.chars().count() <= 60).unwrap_or(own)
}

/// Everything with a window that can be seen, by name and once each.
pub fn running() -> Vec<Source> {
    unsafe extern "system" fn look(window: HWND, all: LPARAM) -> i32 {
        unsafe {
            let all = &mut *(all as *mut Vec<Source>);
            let mut cloaked = 0u32;
            DwmGetWindowAttribute(window, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast(), 4);
            // Some have a window that's only there for themselves: it has no title, or belongs to no bar.
            let shown = IsWindowVisible(window) != 0 && cloaked == 0 && GetWindowTextLengthW(window) > 0 && GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW == 0;
            if shown
                && let Who::App(source) = who(window)
                && !all.iter().any(|there| there.exe() == source.exe())
            {
                all.push(source);
            }
            1
        }
    }
    let mut all: Vec<Source> = Vec::new();
    unsafe { EnumWindows(Some(look), (&raw mut all) as LPARAM) };
    all.sort_by_key(|source| source.name.to_lowercase());
    all
}

/// A program's own icon, without the empty edges around it.
pub fn icon(path: &str) -> Option<image::RgbaImage> {
    const SIZE: i32 = 64;
    let mut file = [0u16; 260];
    if path.encode_utf16().count() >= file.len() {
        return None;
    }
    file.iter_mut().zip(path.encode_utf16()).for_each(|(to, from)| *to = from);
    unsafe {
        let mut icon = ptr::null_mut();
        let found = PrivateExtractIconsW(file.as_ptr(), 0, SIZE, SIZE, &mut icon, ptr::null_mut(), 1, 0);
        if found == 0 || found == u32::MAX || icon.is_null() {
            return None;
        }
        let mut info: ICONINFO = std::mem::zeroed();
        let asked = GetIconInfo(icon, &mut info);
        DestroyIcon(icon);
        if asked == 0 {
            return None;
        }
        let read = |bitmap: HBITMAP| {
            let mut dots = vec![0u8; (SIZE * SIZE * 4) as usize];
            let mut about: BITMAPINFO = std::mem::zeroed();
            about.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: SIZE, biHeight: -SIZE, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
            let screen = GetDC(ptr::null_mut());
            let lines = GetDIBits(screen, bitmap, 0, SIZE as u32, dots.as_mut_ptr().cast(), &mut about, DIB_RGB_COLORS);
            ReleaseDC(ptr::null_mut(), screen);
            (lines == SIZE).then_some(dots)
        };
        let (colour, mask) = (read(info.hbmColor), read(info.hbmMask));
        DeleteObject(info.hbmColor);
        DeleteObject(info.hbmMask);
        let mut dots = colour?;
        // Old icons don't say how solid each dot is, only which are there.
        if dots.chunks_exact(4).all(|dot| dot[3] == 0) {
            dots.chunks_exact_mut(4).zip(mask?.chunks_exact(4)).for_each(|(dot, mask)| dot[3] = if mask[0] == 0 { 255 } else { 0 });
        }
        dots.chunks_exact_mut(4).for_each(|dot| dot.swap(0, 2));
        let picture = image::RgbaImage::from_raw(SIZE as u32, SIZE as u32, dots)?;
        let solid = || picture.enumerate_pixels().filter(|(.., dot)| dot[3] > 20);
        let (left, right) = (solid().map(|(x, ..)| x).min()?, solid().map(|(x, ..)| x).max()?);
        let (top, bottom) = (solid().map(|(_, y, _)| y).min()?, solid().map(|(_, y, _)| y).max()?);
        let (w, h) = (right - left + 1, bottom - top + 1);
        let size = w.max(h);
        let mut out = image::RgbaImage::new(size, size);
        image::imageops::replace(&mut out, &image::imageops::crop_imm(&picture, left, top, w, h).to_image(), i64::from((size - w) / 2), i64::from((size - h) / 2));
        Some(out)
    }
}

/// How long the PC has been on, also while it was asleep.
pub fn been_on() -> Duration {
    Duration::from_millis(unsafe { GetTickCount64() })
}

/// A key that Windows itself forgets when someone signs out, restarts or shuts down. How long the PC has been on doesn't tell: shut down
/// the usual way, Windows only sleeps, and goes on counting. A copy from the Store only has a registry of its own, and what's in there may
/// stay. So for that one it's a word on the list that Windows keeps for whoever is signed in, and drops when they sign out.
pub struct Session(pub &'static str);

impl crate::engine::Session for Session {
    fn is_new(&self) -> bool {
        if popup::store::from_store() {
            return unsafe { GlobalFindAtomW(wide(self.0).as_ptr()) == 0 && GetLastError() == ERROR_FILE_NOT_FOUND };
        }
        let mut key = ptr::null_mut();
        let there = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wide(self.0).as_ptr(), 0, KEY_READ, &mut key) };
        if there == 0 {
            unsafe { RegCloseKey(key) };
        }
        // If Windows won't say, it isn't: nothing goes unless it's sure.
        there == ERROR_FILE_NOT_FOUND
    }

    fn seen(&self) {
        if popup::store::from_store() {
            let word = wide(self.0);
            if unsafe { GlobalFindAtomW(word.as_ptr()) } == 0 {
                unsafe { GlobalAddAtomW(word.as_ptr()) };
            }
            return;
        }
        let mut key = ptr::null_mut();
        let made = unsafe { RegCreateKeyExW(HKEY_CURRENT_USER, wide(self.0).as_ptr(), 0, ptr::null(), REG_OPTION_VOLATILE, KEY_READ, ptr::null(), &mut key, ptr::null_mut()) };
        if made == 0 {
            unsafe { RegCloseKey(key) };
        }
    }
}

// ------------------------------------------------------------ hearing of copies

struct Watch {
    jobs: SyncSender<Job>,
    rules: Arc<Mutex<Rules>>,
    missed: Arc<Mutex<Option<(Skip, u64)>>>,
    me: String,
    /// Windows counts every change of the clipboard. This is the last one looked at.
    seen: u32,
    /// When the last change was heard of. Who was in front counts from then, however long it takes to get a look.
    at: u64,
    tries: u32,
    /// Who counts for that change, and which one it is.
    around: (u32, Around),
}

thread_local! {
    static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) };
    /// Apart from the rest, which is taken out during a look: whoever comes to the front then mustn't be missed.
    static FRONTS: RefCell<Fronts> = RefCell::default();
    static FOLLOWED: Cell<Followed> = const { Cell::new(Followed { window: ptr::null_mut(), hook: ptr::null_mut(), ear: ptr::null_mut() }) };
}

/// The window Windows named last as the one in front, and what hears of it being shown and hidden.
#[derive(Clone, Copy)]
struct Followed {
    window: HWND,
    hook: HWINEVENTHOOK,
    /// This program's own, for the timer.
    ear: HWND,
}

/// Windows' number for the last change of the clipboard that was looked at.
static SEEN: AtomicU32 = AtomicU32::new(0);
/// Who waits for an answer to `READ_NOW`.
static ASKED: Mutex<Option<SyncSender<bool>>> = Mutex::new(None);
const READ_NOW: u32 = WM_APP + 1;

const LOOK: usize = 1;
/// A hidden window was still in front, so it's looked at again.
const SETTLE: usize = 2;
/// Everyone in front has been heard of by then, and programs that write in several steps are done.
const SOON: u32 = 40;

/// Listens from now on, for as long as the program runs. What's on the clipboard already isn't looked at. Windows says when there's
/// something, so nothing runs in between. False if Windows wouldn't have it: without knowing who's in front, nothing may be kept.
pub fn watch(jobs: SyncSender<Job>, rules: Arc<Mutex<Rules>>, missed: Arc<Mutex<Option<(Skip, u64)>>>) -> bool {
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let me = std::env::current_exe().ok().and_then(|path| Some(path.file_name()?.to_string_lossy().to_lowercase())).unwrap_or_default();
        came(in_front());
        WATCH.set(Some(Watch { jobs, rules, missed, me, seen: GetClipboardSequenceNumber(), at: 0, tries: 0, around: Default::default() }));
        let class = wide("ClipsListener");
        let mut kind: WNDCLASSW = std::mem::zeroed();
        kind.lpfnWndProc = Some(heard);
        kind.hInstance = GetModuleHandleW(ptr::null());
        kind.lpszClassName = class.as_ptr();
        RegisterClassW(&kind);
        let window = CreateWindowExW(0, class.as_ptr(), ptr::null(), 0, 0, 0, 0, 0, HWND_MESSAGE, ptr::null_mut(), kind.hInstance, ptr::null());
        SEEN.store(WATCH.with_borrow(|watch| watch.as_ref().map_or(0, |watch| watch.seen)), Relaxed);
        EAR.store(window, Relaxed);
        FOLLOWED.set(Followed { ear: window, ..FOLLOWED.get() });
        let hook = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, ptr::null_mut(), Some(came_to_front), 0, 0, WINEVENT_OUTOFCONTEXT);
        let works = !window.is_null() && !hook.is_null() && named().is_some() && AddClipboardFormatListener(window) != 0;
        let _ = send.send(works);
        if !works {
            return;
        }
        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    });
    receive.recv().unwrap_or(false)
}

fn in_front() -> Who {
    let window = unsafe { GetForegroundWindow() };
    if window.is_null() { Who::Nobody } else { who(window) }
}

fn came(who: Who) {
    FRONTS.with_borrow_mut(|fronts| fronts.came(who, unsafe { GetTickCount64() }));
}

unsafe extern "system" fn came_to_front(_: HWINEVENTHOOK, _: u32, window: HWND, _: i32, _: i32, _: u32, _: u32) {
    came(if window.is_null() { Who::Nobody } else { who(window) });
    follow(window);
}

/// Windows says that a window comes to the front as soon as it asks to, even if it's then refused, and never takes that back. Nor does
/// it say so twice in a row for the same one, also if it has been hidden in between. So the one it named last is followed: it counts as
/// in front for as long as it can be seen, and again whenever it's shown.
fn follow(window: HWND) {
    let before = FOLLOWED.get();
    if before.window == window {
        return settle();
    }
    unsafe {
        if !before.hook.is_null() {
            UnhookWinEvent(before.hook);
        }
        let mut process = 0;
        let thread = if window.is_null() { 0 } else { GetWindowThreadProcessId(window, &mut process) };
        // Nought would be for every program there is.
        let hook = if thread == 0 || process == 0 { ptr::null_mut() } else { SetWinEventHook(EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, ptr::null_mut(), Some(came_or_went), process, thread, WINEVENT_OUTOFCONTEXT) };
        FOLLOWED.set(Followed { window, hook, ..before });
    }
    // It may have gone before that.
    settle();
}

unsafe extern "system" fn came_or_went(_: HWINEVENTHOOK, event: u32, window: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW || child != 0 || window != FOLLOWED.get().window {
        return;
    }
    if event == EVENT_OBJECT_SHOW {
        came(who(window));
    } else {
        settle();
    }
}

/// If the one that's followed can't be seen, whoever is really in front is, from now on.
fn settle() {
    let Followed { window, hook, ear } = FOLLOWED.get();
    unsafe {
        let there = !window.is_null() && IsWindow(window) != 0;
        // One that can't be heard of could be shown again without a word, so then it goes on counting.
        if there && (hook.is_null() || IsWindowVisible(window) != 0) {
            return;
        }
        if there && GetForegroundWindow() == window {
            SetTimer(ear, SETTLE, 100, None);
        } else {
            came(in_front());
        }
    }
}

unsafe extern "system" fn heard(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_CLIPBOARDUPDATE => {
            WATCH.with_borrow_mut(|watch| watch.as_mut().map(|watch| (watch.at, watch.tries) = (unsafe { GetTickCount64() }, 0)));
            unsafe { SetTimer(window, LOOK, SOON, None) };
        }
        WM_TIMER if w == SETTLE => {
            unsafe { KillTimer(window, SETTLE) };
            settle();
        }
        WM_TIMER if w == LOOK => {
            unsafe { KillTimer(window, LOOK) };
            // Taken out meanwhile, as reading may let other messages in.
            let Some(mut watch) = WATCH.take() else { return 0 };
            if let Some(wait) = watch.look(false) {
                unsafe { SetTimer(window, LOOK, wait, None) };
            }
            WATCH.set(Some(watch));
        }
        READ_NOW => {
            let asked = ASKED.lock().unwrap().take();
            // If it's being looked at already, that's as good.
            let done = WATCH.take().is_some_and(|mut watch| {
                let wait = watch.look(true);
                WATCH.set(Some(watch));
                wait.is_none()
            });
            if let Some(asked) = asked {
                let _ = asked.try_send(done);
            }
        }
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    0
}

impl Watch {
    /// If it should be tried again, in how many milliseconds. One that comes `early`, in between, doesn't count as a try.
    fn look(&mut self, early: bool) -> Option<u32> {
        let number = unsafe { GetClipboardSequenceNumber() };
        if number == self.seen {
            return None;
        }
        let rules = self.rules.lock().unwrap().clone().at(crate::engine::now());
        let lately = FRONTS.with_borrow_mut(|fronts| fronts.lately(self.at, rules.after));
        let front = in_front();
        // For a moment in between two windows there's nobody.
        let gone = unsafe { GetTickCount64() }.saturating_sub(self.at);
        if front == Who::Nobody && gone < 750 {
            return Some(25);
        }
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
                *self.missed.lock().unwrap() = None;
            }
            Err(why) if why.news().is_some() => *self.missed.lock().unwrap() = Some((why, crate::engine::now())),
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
    fn known_letters_are_what_windows_makes_of_them() {
        // Every one of them, between others that it could change along with it.
        for letter in '\u{80}'..'\u{260}' {
            let text = format!("A{letter}\u{301}b {letter}{letter} \u{301}Z{letter}");
            for text in [&text, text.trim_start_matches('A'), &text.replace('\u{301}', "")] {
                assert_eq!(*plain(text), *bare(&text.to_lowercase()), "{letter:?}");
            }
        }
        assert!(known().iter().all(Option::is_some));
        assert_eq!(*plain("Ünïted ŻÓŁĆ, Straße"), "united zołc, straße");
        assert_eq!(*plain("Ελλάδα ガ 한"), *bare("ελλάδα ガ 한"));
    }

    #[test]
    fn the_clock_on_the_wall_is_asked_of_windows() {
        let there = local(1_800_000_000);
        // It was the 15th of January 2027 at eight in the morning in London, and within a day of that everywhere.
        assert!((there.year, there.month) == (2027, 1) && (14..=16).contains(&there.day) && there.time.contains(':'), "{there:?}");
        assert_eq!(local(u64::MAX), Local::default());
    }

    #[test]
    fn words_are_found_where_they_would_be_in_plain_text() {
        let texts = ["", "a", "The Old LIGHTHOUSE opens @ ten [now] {Later}", "Crème Brûlée, KREM", "ll lla llama", "\u{212A}elvin"];
        for text in texts {
            for word in ["", "a", "light", "house", "[now]", "{now}", "{later}", "[later]", "@", "`", "creme", "krem", "llama", "llamas", "é", "kelvin", "ten"] {
                assert_eq!(Searched::new(text).has(word), plain(text).contains(word), "{word:?} in {text:?}");
            }
        }
    }
}
