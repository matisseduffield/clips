//! What only Windows can do: the icon on the bar, placing the popup over it, starting along with Windows, a quiet message.

use crate::shade;
use crate::{
    look::ROOM,
    store,
    taskbar::{self, Aim, Screen},
};
use std::{
    path::{Path, PathBuf},
    ptr,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{Dwm::*, Gdi::*},
    System::{LibraryLoader::*, Registry::*, RemoteDesktop::*, SystemInformation::GetTickCount64, Threading::*},
    UI::{Input::{KeyboardAndMouse::*, *}, Shell::*, WindowsAndMessaging::*},
};

static NAME: OnceLock<&'static str> = OnceLock::new();

/// Before anything else.
pub fn call_it(name: &'static str) {
    let _ = NAME.set(name);
}

pub(crate) fn name() -> &'static str {
    NAME.get().copied().unwrap_or("Popup")
}

/// `<APP>_DIR` puts the files somewhere else, for testing.
pub fn data_folder() -> PathBuf {
    if let Some(folder) = std::env::var_os(format!("{}_DIR", name().to_uppercase())) {
        return folder.into();
    }
    std::env::var_os("APPDATA").map_or_else(|| ".".into(), PathBuf::from).join(name())
}

pub(crate) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Copies what fits, and always leaves the nought at the end.
fn fill(to: &mut [u16], text: &str) {
    let room = to.len() - 1;
    for (to, from) in to[..room].iter_mut().zip(text.encode_utf16()) {
        *to = from;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// The popup is about to open, or its menu, after a click with the other button.
    /// `again` if it was only just closing: then it's still in view, and `Shown` doesn't come.
    Opened { menu: bool, again: bool },
    /// The same, but by keys, and nothing has been clicked.
    Keyed { again: bool },
    /// From here on it can be seen.
    Shown,
    /// It's to go, as its icon was clicked or its keys were pressed.
    Closed,
    /// The icon was clicked with the wheel: the settings are wanted, and aren't open yet.
    Middle,
    /// Windows was locked, went to sleep, or was handed to someone else.
    Locked,
    /// It's back from that, or another bar may have come: whoever listens to keys should ask for them again.
    Back,
    /// What `wake_in` asked for.
    Due,
    /// Another start of the same program asked for this with `tell_other`.
    Asked(usize),
}

// Messages to the icon's window.
const TRAY: u32 = WM_APP + 1;
const OPEN: u32 = WM_APP + 2;
const LATER: u32 = WM_APP + 3;
const LEAVE: u32 = WM_APP + 4;
const ICON: u32 = WM_APP + 5;
const HAND_OVER: u32 = WM_APP + 9;
const KEYED: u32 = WM_APP + 6;
const CHECK: u32 = WM_APP + 7;
const ASKED: u32 = WM_APP + 8;
// Its timers.
const RETRY: usize = 1;
const UNCLOAK: usize = 2;
pub(crate) const WIPE: usize = 3;
const DUE: usize = 4;
const GONE: usize = 5;
const WATCH: usize = 6;
/// The first of a few, one for each of `CHECKS`.
const EARLY: usize = 10;
/// How long after the start, and after a bar says it's new, the icon is put there again, in milliseconds.
const CHECKS: [u32; 4] = [5_000, 15_000, 45_000, 120_000];
/// How often it's looked at whether the popup should go, in milliseconds, while it's open and doesn't have the focus.
const LOOK: isize = 30;
/// For this long after opening, another program may still be on its way to the front.
const SETTLING: u64 = 500;
/// Closing never takes longer than this, whatever the drawing does.
const LONGEST: isize = 400;

/// Where the popup belongs: the middle of its icon, and the y its nearest edge keeps.
static ANCHOR: Mutex<Option<(i32, i32)>> = Mutex::new(None);
/// Where it opens this time, if that isn't over the icon.
static SPOT: Mutex<Option<Spot>> = Mutex::new(None);
/// Where keys open it.
static PLACE: Mutex<Place> = Mutex::new(Place::Icon);
/// How high the popup would like to be, without its shadow and before scaling.
static WISH: AtomicU32 = AtomicU32::new(400);
/// What was in front when keys opened it.
static BEFORE: Mutex<Option<Front>> = Mutex::new(None);
static HIDDEN_AT: AtomicU64 = AtomicU64::new(0);
/// It's fading away, and counts as closed.
static LEAVING: AtomicBool = AtomicBool::new(false);
/// Where it was opened last, which is where it's fading.
static WAS: Mutex<Option<(i32, i32)>> = Mutex::new(None);
/// The settings are open: an ordinary window rather than the popup.
static SPREAD: AtomicBool = AtomicBool::new(false);
/// The settings have been put in the middle, and may be dragged from there.
static CENTRED: AtomicBool = AtomicBool::new(false);
/// Open, and not known to have had the focus yet.
static WATCHED: Mutex<Option<Watch>> = Mutex::new(None);
/// Whether the menu was what opened last.
static MENU: AtomicBool = AtomicBool::new(false);
/// Started along with Windows.
static QUIET: AtomicBool = AtomicBool::new(false);
static TRAY_WINDOW: AtomicIsize = AtomicIsize::new(0);
static HAS_ICON: AtomicBool = AtomicBool::new(false);
static HEARS: AtomicBool = AtomicBool::new(false);
/// There's a new version, so the icon has a dot.
static DOT: AtomicBool = AtomicBool::new(false);
/// What says that this is the only copy, for as long as it's open.
static ONLY: AtomicIsize = AtomicIsize::new(0);
/// A new version is taking over.
static ASIDE: AtomicBool = AtomicBool::new(false);
/// What the icon should be, and the words when pointing at it.
static WANTED: Mutex<Option<(Picture, String)>> = Mutex::new(None);
/// Messages that are waiting to be shown, the oldest first.
static MESSAGES: Mutex<Vec<(Picture, String, String)>> = Mutex::new(Vec::new());

/// A square of red, green, blue and how solid, four bytes a dot, from the top.
#[derive(Clone)]
pub struct Picture {
    pub size: usize,
    pub dots: Vec<u8>,
}

struct Shell {
    window: Window,
    tell: Box<dyn Fn(Event) + Send + Sync>,
    taskbar_created: u32,
}
static SHELL: OnceLock<Shell> = OnceLock::new();

fn tray_window() -> HWND {
    TRAY_WINDOW.load(Relaxed) as HWND
}

fn tray_class() -> Vec<u16> {
    wide(&format!("{}Tray", name()))
}

/// Starts one of the timers, or starts it over. Only the thread that owns the icon's window may, so it's asked to.
pub(crate) fn later(timer: usize, milliseconds: isize) -> bool {
    !tray_window().is_null() && unsafe { PostMessageW(tray_window(), LATER, timer, milliseconds) } != 0
}

/// Asks for `Event::Due` once, this many milliseconds from now. Asking again puts it off.
pub fn wake_in(milliseconds: u32) {
    later(DUE, milliseconds.min(i32::MAX as u32) as isize);
}

/// For when there's no window to say it in.
pub fn alert(text: &str) {
    unsafe { MessageBoxW(ptr::null_mut(), wide(text).as_ptr(), wide(name()).as_ptr(), MB_ICONERROR | MB_SETFOREGROUND) };
}

/// Opens one of Windows' own pages, such as `ms-settings:sound`.
pub fn open_page(address: &str) {
    unsafe { ShellExecuteW(ptr::null_mut(), wide("open").as_ptr(), wide(address).as_ptr(), ptr::null(), ptr::null(), SW_SHOWNORMAL) };
}

// ------------------------------------------------------------ the window

/// Where the popup opens when it's opened by keys.
#[derive(Clone, Copy)]
pub enum Place {
    /// Over its icon, as with a click.
    Icon,
    Mouse,
    /// At the line that's being typed on in the window in front, which this finds. Over the icon if nobody is typing.
    Text(fn(isize) -> Option<Line>),
}

/// A line of text on the screen: where its cursor is, and what mustn't be covered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub x: i32,
    pub top: i32,
    pub bottom: i32,
}

/// Away from the icon: at the mouse, or at a line of text. There it's known whether it hangs down from that or stands on it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    x: i32,
    y: i32,
    hangs: Option<bool>,
}

/// From the popup's side to its words, which go right over what's being typed.
const WORDS: f32 = 18.0;

/// Over the line, as what's typed next goes under it, or under it if there's too little room for the popup there and more below.
fn at_line(line: Line, screen: &Screen, wish: f32) -> Spot {
    let Screen { work, gap, .. } = *screen;
    let (over, under) = (line.top - gap, line.bottom + gap);
    let room = |hangs, edge| screen.free(&Aim { x: line.x, middle: false, edge, hangs });
    let hangs = room(false, over) < (wish * gap as f32 / taskbar::GAP) as i32 && room(true, under) > room(false, over);
    Spot { x: line.x.clamp(work.left, work.right - 1), y: if hangs { under } else { over }, hangs: Some(hangs) }
}

/// The monitor the popup is on, or goes to. If nothing is known, the main one: that's where the bar is.
fn here() -> Screen {
    let (x, y) = spot().unwrap_or((0, 0));
    Screen::at(x, y, ROOM)
}

/// Where the popup goes just now: the screen, and how it's aimed there. `None` without a window, as in tests.
pub(crate) fn stand() -> Option<(Screen, taskbar::Aim)> {
    if crate::run::window() == 0 {
        return None;
    }
    let screen = here();
    let aim = aim(&screen);
    Some((screen, aim))
}

/// Where the mouse is on the screen, whatever the window does meanwhile.
pub(crate) fn pointer_at() -> Option<(i32, i32)> {
    let mut at = POINT { x: 0, y: 0 };
    (unsafe { GetCursorPos(&mut at) } != 0).then_some((at.x, at.y))
}

/// Puts the popup's window there, between two of the screen's own pictures: what's drawn for that place has to follow at once.
pub(crate) fn put_at([x, y, w, h]: [i32; 4]) {
    unsafe {
        DwmFlush();
        SetWindowPos(crate::run::window() as HWND, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
    }
}

/// On this screen, this time.
fn aim(screen: &Screen) -> Aim {
    aimed(screen, *SPOT.lock().unwrap(), anchor())
}

fn aimed(screen: &Screen, spot: Option<Spot>, icon: Option<(i32, i32)>) -> Aim {
    match spot {
        Some(Spot { x, y, hangs: Some(hangs) }) => Aim { x: x - (WORDS * screen.gap as f32 / taskbar::GAP).round() as i32, middle: false, edge: y, hangs },
        other => screen.aim(other.map(|spot| (spot.x, spot.y)), icon),
    }
}

/// The window library leaves the top row of dots to Windows, which draws a white line there. This way all of it is ours. Nor may
/// Windows draw a title bar over it, as it does for a moment when the popup gets the focus before `stay_out` has had its say.
unsafe extern "system" fn all_of_it(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    /// Two that Windows sends itself to draw the title bar and the frame. They have no names.
    const DRAW_CAPTION: u32 = 0xAE;
    const DRAW_FRAME: u32 = 0xAF;
    match message {
        WM_NCCALCSIZE if w != 0 => 0,
        WM_NCPAINT | DRAW_CAPTION | DRAW_FRAME => 0,
        // A bar can close the settings while they're minimised. The app isn't drawn then, so it couldn't say that only its window goes,
        // and all of it would stop.
        WM_CLOSE => unsafe {
            Window(hwnd as isize).unminimise();
            DefSubclassProc(hwnd, message, w, l)
        },
        WM_WINDOWPOSCHANGED => unsafe {
            let answer = DefSubclassProc(hwnd, message, w, l);
            shade::follow(hwnd);
            answer
        },
        // Minus one: take note, but draw nothing.
        WM_NCACTIVATE => unsafe { DefSubclassProc(hwnd, message, w, -1) },
        _ => unsafe { DefSubclassProc(hwnd, message, w, l) },
    }
}

/// What the popup comes out of: the bar under it, one over it, or this dot of its own window, where the mouse or the text cursor is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Origin {
    Below,
    Above,
    At(i32, i32),
}

/// Winit also asks for every key and every move of the mouse straight from the devices. Nothing here uses those, and a program that has
/// them isn't asked by Windows about keys before anyone else gets them while its own window is in front. Whoever listens for Windows + V
/// would miss it then, and the release of V after the popup opened. What's typed arrives another way and stays.
fn keys_only_once() {
    let none = [2, 6].map(|usage| RAWINPUTDEVICE { usUsagePage: 1, usUsage: usage, dwFlags: RIDEV_REMOVE, hwndTarget: ptr::null_mut() });
    unsafe { RegisterRawInputDevices(none.as_ptr(), 2, size_of::<RAWINPUTDEVICE>() as u32) };
}

/// Whether the keys that open the popup close it this time. From the menu and the settings they lead to what they always open.
fn keys_close(spread: bool, open: bool, menu: bool) -> bool {
    open && !spread && !menu
}

/// The popup is on its way: since when, and since when it has the size of what's on it now. The app gives it that as soon as it draws,
/// which can take longer than usual on a busy PC. Seen before that, its lower end would be cut off.
#[derive(Clone, Copy)]
struct Coming { asked: u64, sized: Option<(u64, (i32, i32))> }

static COMING: Mutex<Option<Coming>> = Mutex::new(None);

impl Coming {
    /// Not yet to be seen. The picture comes a moment after the size, and an app that never says a size isn't waited for any longer.
    fn waits(self, now: u64) -> bool {
        match self.sized {
            Some((at, _)) => now.saturating_sub(at) < 20,
            None => now.saturating_sub(self.asked) < 1500,
        }
    }
}

/// Whether the history is open but can't be seen yet, however long that takes. The settings never are: `spread` sees to that.
fn on_its_way(coming: bool, open: bool, menu: bool) -> bool {
    open && !menu && coming
}

/// The popup. The handle may cross threads.
#[derive(Clone, Copy)]
pub struct Window(isize);

impl raw_window_handle::HasWindowHandle for Window {
    fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        use raw_window_handle::*;
        let handle = Win32WindowHandle::new(std::num::NonZeroIsize::new(self.0).ok_or(HandleError::Unavailable)?);
        // It lives as long as the program.
        Ok(unsafe { WindowHandle::borrow_raw(handle.into()) })
    }
}

impl raw_window_handle::HasDisplayHandle for Window {
    fn display_handle(&self) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        Ok(raw_window_handle::DisplayHandle::windows())
    }
}

impl Window {
    pub fn of(cc: &eframe::CreationContext<'_>) -> Self {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let window = match cc.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => Self(h.hwnd.get()),
            _ => Self(crate::run::window()),
        };
        // It draws its own corners, edge and shadow.
        let (square, none) = (DWMWCP_DONOTROUND, DWMWA_COLOR_NONE);
        unsafe {
            DwmSetWindowAttribute(window.hwnd(), DWMWA_WINDOW_CORNER_PREFERENCE as u32, (&raw const square).cast(), 4);
            DwmSetWindowAttribute(window.hwnd(), DWMWA_BORDER_COLOR as u32, (&raw const none).cast(), 4);
            SetWindowSubclass(window.hwnd(), Some(all_of_it), 1, 0);
        }
        keys_only_once();
        window
    }

    fn hwnd(self) -> HWND {
        self.0 as HWND
    }

    /// Open and on a screen. Before it's first used it is "visible" as well, but far off to the side.
    pub fn visible(self) -> bool {
        unsafe { IsWindowVisible(self.hwnd()) != 0 && !MonitorFromWindow(self.hwnd(), MONITOR_DEFAULTTONULL).is_null() }
    }

    /// It's about to fade away. From now on it counts as closed.
    pub fn leave(self) {
        if self.visible() && !LEAVING.swap(true, Relaxed) {
            HIDDEN_AT.store(unsafe { GetTickCount64() }, Relaxed);
            later(GONE, LONGEST);
        }
    }

    /// It has faded away. Not if it was opened again meanwhile.
    pub fn gone(self) {
        if LEAVING.swap(false, Relaxed) {
            unsafe { ShowWindow(self.hwnd(), SW_HIDE) };
        }
    }

    /// Where it comes from.
    pub fn origin(self) -> Origin {
        let mut now: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetWindowRect(self.hwnd(), &mut now) };
        if let Some(Spot { x, y, .. }) = *SPOT.lock().unwrap() {
            return Origin::At(x - now.left, y - now.top);
        }
        if aim(&here()).hangs { Origin::Above } else { Origin::Below }
    }

    /// At once.
    pub fn hide(self) {
        *COMING.lock().unwrap() = None;
        if self.visible() && !LEAVING.swap(false, Relaxed) {
            HIDDEN_AT.store(unsafe { GetTickCount64() }, Relaxed);
        }
        unsafe { ShowWindow(self.hwnd(), SW_HIDE) };
    }

    /// Hidden by its own thread. Windows only gives the focus back to the program before it when that thread does it,
    /// and what's done with the icon comes in on another.
    fn hide_itself(self) {
        if self.visible() {
            HIDDEN_AT.store(unsafe { GetTickCount64() }, Relaxed);
        }
        unsafe { ShowWindowAsync(self.hwnd(), SW_HIDE) };
    }

    /// Started with Windows: it has to draw once, off to the side, before it can be put away.
    pub fn hide_once_drawn(self) {
        std::thread::spawn(move || {
            // A PC that's still starting up can take its time over the first picture.
            for _ in 0..600 {
                std::thread::sleep(Duration::from_millis(100));
                if unsafe { IsWindowVisible(self.hwnd()) } != 0 {
                    break;
                }
            }
            // Someone may be opening it just now: it's shown a moment before it's put against the bar.
            if !self.visible() && WATCHED.lock().unwrap().is_none() {
                self.hide();
            }
        });
    }

    /// While cloaked the window draws but isn't seen, so an old picture never flashes up.
    fn cloak(self, on: bool) {
        let on = i32::from(on);
        unsafe { DwmSetWindowAttribute(self.hwnd(), DWMWA_CLOAK as u32, (&raw const on).cast(), 4) };
    }

    /// Without the frame and close button that Windows would draw behind it, which
    /// show through where the popup is clear.
    fn stay_out(self) {
        unsafe {
            let now = GetWindowLongPtrW(self.hwnd(), GWL_STYLE);
            let wanted = (now | WS_POPUP as isize) & !((WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX) as isize);
            if wanted != now {
                SetWindowLongPtrW(self.hwnd(), GWL_STYLE, wanted);
                SetWindowPos(self.hwnd(), ptr::null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
            }
            let now = GetWindowLongPtrW(self.hwnd(), GWL_EXSTYLE);
            // Ordinary windows are in the taskbar and Alt+Tab. Tool windows, like the popup, stay out of both.
            let (add, drop) = if SPREAD.load(Relaxed) { (WS_EX_APPWINDOW, WS_EX_TOOLWINDOW) } else { (WS_EX_TOOLWINDOW, WS_EX_APPWINDOW) };
            let wanted = (now | add as isize) & !(drop as isize);
            if wanted != now {
                SetWindowLongPtrW(self.hwnd(), GWL_EXSTYLE, wanted);
            }
        }
    }

    /// To the front, with the focus. Windows may refuse that to a program that wasn't itself clicked just now;
    /// an empty mouse event counts as being used, and moves nothing.
    fn front(self) {
        unsafe {
            if SetForegroundWindow(self.hwnd()) == 0 {
                let nothing: INPUT = std::mem::zeroed();
                SendInput(1, &nothing, size_of::<INPUT>() as i32);
                SetForegroundWindow(self.hwnd());
            }
        }
    }

    /// Asked for the way the taskbar does it, so that winit hears of it too.
    fn unminimise(self) {
        unsafe {
            if IsIconic(self.hwnd()) != 0 {
                SendMessageW(self.hwnd(), WM_SYSCOMMAND, SC_RESTORE as usize, 0);
            }
        }
    }

    /// Keeps it out of screenshots, recordings and screen sharing. False if Windows wouldn't.
    pub fn hide_from_capture(self, on: bool) -> bool {
        unsafe { SetWindowDisplayAffinity(self.hwnd(), if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }) != 0 }
    }

    /// Whether the settings are open.
    pub fn is_spread(self) -> bool {
        SPREAD.load(Relaxed)
    }

    /// Turns the popup into an ordinary window in the middle of the screen, for the settings. Windows rounds it off and gives it a
    /// shadow.
    pub fn spread(self) {
        unsafe {
            SPREAD.store(true, Relaxed);
            *COMING.lock().unwrap() = None;
            CENTRED.store(false, Relaxed);
            self.cloak(true);
            // The taskbar only looks at what kind of window it is when it appears.
            ShowWindow(self.hwnd(), SW_HIDE);
            self.round(true);
            self.stay_out();
            SetWindowPos(self.hwnd(), HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED);
            ShowWindow(self.hwnd(), SW_SHOW);
            self.front();
            if !later(UNCLOAK, 120) {
                self.cloak(false);
            }
        }
    }

    /// Puts the settings away. What opens next is the popup.
    pub fn gather(self) {
        unsafe { ShowWindow(self.hwnd(), SW_HIDE) };
        SPREAD.store(false, Relaxed);
        self.round(false);
    }

    fn round(self, on: bool) {
        shade::round(self.hwnd(), on);
    }

    /// Gives the settings their size, at first in the middle of the screen the popup is on. After that they stay where they were
    /// dragged, also when that is a screen with another scale.
    pub fn centre(self, size: (i32, i32)) {
        unsafe {
            self.stay_out();
            let mut now: RECT = std::mem::zeroed();
            GetWindowRect(self.hwnd(), &mut now);
            let moved = CENTRED.swap(true, Relaxed);
            if moved && (now.right - now.left, now.bottom - now.top) == size {
                return;
            }
            let (x, y) = spot().unwrap_or((0, 0));
            let work = if moved { Screen::at(now.left, now.top, ROOM) } else { Screen::at(x, y, ROOM) }.work;
            let (w, h) = (size.0.min(work.right - work.left), size.1.min(work.bottom - work.top));
            // As big as there's room for, so there's nothing to do with every frame.
            if moved && (now.right - now.left, now.bottom - now.top) == (w, h) {
                return;
            }
            let (x, y) = ((work.left + work.right - w) / 2, (work.top + work.bottom - h) / 2);
            SetWindowPos(self.hwnd(), ptr::null_mut(), x, y, w, h, SWP_NOACTIVATE | SWP_NOZORDER | if moved { SWP_NOMOVE } else { 0 });
        }
    }

    /// `again` if it's in view already.
    fn show(self, again: bool) {
        if SPREAD.load(Relaxed) {
            self.unminimise();
            unsafe { ShowWindow(self.hwnd(), SW_SHOW) };
            self.front();
            return;
        }
        if again {
            self.front();
            return;
        }
        self.cloak(true);
        // The settings may have been put away like that, and it's the same window.
        self.unminimise();
        self.stay_out();
        // Before it's shown: the app's thread may draw right away, and if that was all there was to draw, it says the size only once.
        *COMING.lock().unwrap() = Some(Coming { asked: unsafe { GetTickCount64() }, sized: None });
        unsafe { ShowWindow(self.hwnd(), SW_SHOW) };
        // First of all, or the first letters typed go to the program that was in front: the next line waits until the app's thread is
        // done with whatever it's doing, and after a rest that's getting the graphics card ready.
        self.front();
        self.place(None);
        if !later(UNCLOAK, 90) {
            *COMING.lock().unwrap() = None;
            self.cloak(false);
        }
    }

    /// Sizes the popup, shadow included, and keeps it against its icon. `None` keeps the current size.
    pub fn place(self, size: Option<(i32, i32)>) {
        unsafe {
            // Winit has its own idea of what kind of window this is, and gets its way when it first shows it.
            self.stay_out();
            let mut now: RECT = std::mem::zeroed();
            GetWindowRect(self.hwnd(), &mut now);
            let (w, h) = size.unwrap_or((now.right - now.left, now.bottom - now.top));
            let screen = here();
            let (x, y) = screen.put(&aim(&screen), (w, h));
            if size.is_none() || (now.left, now.top, now.right - now.left, now.bottom - now.top) != (x, y, w, h) {
                SetWindowPos(self.hwnd(), HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
            }
            if size.is_some()
                && let Some(coming) = COMING.lock().unwrap().as_mut()
            {
                let since = coming.sized.map_or_else(|| GetTickCount64(), |(since, _)| since);
                coming.sized = Some((since, (w, h)));
            }
        }
    }

    /// Whether the popup can be seen from now on. If its old size came back in between, as both threads place it, it gets its own again.
    fn is_sized(self) -> bool {
        let Some(coming) = *COMING.lock().unwrap() else { return true };
        if coming.waits(unsafe { GetTickCount64() }) {
            return false;
        }
        *COMING.lock().unwrap() = None;
        if let Some((_, size)) = coming.sized
            && !SPREAD.load(Relaxed)
        {
            self.place(Some(size));
        }
        true
    }
}

/// Whether the popup or the settings can be seen.
pub fn is_open() -> bool {
    SHELL.get().is_some_and(|shell| shell.window.visible())
}

pub fn anchor() -> Option<(i32, i32)> {
    *ANCHOR.lock().unwrap()
}

pub fn set_anchor(at: Option<(i32, i32)>) {
    *ANCHOR.lock().unwrap() = at;
}

/// Where it is or was open.
fn spot() -> Option<(i32, i32)> {
    SPOT.lock().unwrap().map(|spot| (spot.x, spot.y)).or_else(anchor)
}

/// Where keys open it from now on.
pub fn open_by_keys_at(place: Place) {
    *PLACE.lock().unwrap() = place;
}

/// How high the popup would like to be the next time, so that it opens where there's room for it.
pub fn wish(high: f32) {
    WISH.store(high as u32, Relaxed);
}

/// Opens the popup, or closes it if it's open. For whoever hears the keys: it only leaves a message, and never waits.
pub fn open_by_keys() {
    if !tray_window().is_null() {
        unsafe { PostMessageW(tray_window(), KEYED, 0, 0) };
    }
}

/// On keys that the program presses itself, so that whoever listens to keys can let them through.
pub const OWN_KEY: usize = 0x436C_6970;

/// Another program's window that was in front.
#[derive(Clone, Copy)]
pub struct Front {
    window: isize,
    process: u32,
}

impl Front {
    fn now() -> Option<Self> {
        unsafe {
            let window = GetForegroundWindow();
            let mut process = 0;
            GetWindowThreadProcessId(window, &mut process);
            (process != 0 && process != GetCurrentProcessId()).then_some(Self { window: window as isize, process })
        }
    }

    /// For tests: nobody's.
    pub fn nobody() -> Self {
        Self { window: 0, process: 0 }
    }

    /// Whether it's still the same one, and in front.
    fn is_in_front(self) -> bool {
        Self::now().is_some_and(|now| (now.window, now.process) == (self.window, self.process))
    }

    /// Presses Ctrl and V in it. Not if anything else is in front by then, or a key is held that would make it another shortcut. Shift
    /// may well be, after Shift + Enter, so that's waited for: up to 3 seconds, but only one for the window.
    pub fn paste(self) -> bool {
        const BUSY: [u16; 5] = [VK_LWIN, VK_RWIN, VK_CONTROL, VK_SHIFT, VK_MENU];
        let ready = || self.is_in_front() && unsafe { BUSY.iter().all(|key| GetAsyncKeyState(i32::from(*key)) >= 0) };
        let began = unsafe { GetTickCount64() };
        loop {
            let gone = unsafe { GetTickCount64() }.saturating_sub(began);
            if gone > 3000 || gone > 1000 && !self.is_in_front() {
                return false;
            }
            if ready() {
                // It has to find out itself which of its boxes has the keyboard.
                std::thread::sleep(Duration::from_millis(40));
                if ready() {
                    let of = |key, flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: OWN_KEY } } };
                    let all = [of(VK_CONTROL, 0), of(VK_V, 0), of(VK_V, KEYEVENTF_KEYUP), of(VK_CONTROL, KEYEVENTF_KEYUP)];
                    return unsafe { SendInput(4, all.as_ptr(), size_of::<INPUT>() as i32) } == 4;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// A window on the desktop, as far as it matters for who gets the keyboard.
#[derive(Clone, Copy, Debug)]
struct Other {
    window: isize,
    process: u32,
    /// In view, and not minimised.
    there: bool,
    /// Someone could type in it: it isn't switched off, on another desktop, without a size, a bar, or the desktop itself.
    takes: bool,
    /// It stays over the others, so its place among them says nothing about when it was used.
    over: bool,
}

impl Other {
    fn of(window: HWND) -> Self {
        unsafe {
            let mut process = 0;
            GetWindowThreadProcessId(window, &mut process);
            let there = IsWindowVisible(window) != 0 && IsIconic(window) == 0;
            let kind = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
            let mut cloaked = 0u32;
            DwmGetWindowAttribute(window, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast(), 4);
            let mut rect: RECT = std::mem::zeroed();
            GetWindowRect(window, &mut rect);
            let mut class = [0u16; 32];
            let long = GetClassNameW(window, class.as_mut_ptr(), class.len() as i32).max(0) as usize;
            let desktop = ["Progman", "WorkerW"].contains(&String::from_utf16_lossy(&class[..long]).as_str());
            let takes = there && IsWindowEnabled(window) != 0 && cloaked == 0 && rect.right > rect.left && rect.bottom > rect.top && kind & (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT) == 0 && !desktop;
            Self { window: window as isize, process, there, takes, over: kind & WS_EX_TOPMOST != 0 }
        }
    }

    /// All of them, from the front to the back.
    fn all() -> Vec<Self> {
        unsafe extern "system" fn one(window: HWND, all: LPARAM) -> i32 {
            unsafe { (*(all as *mut Vec<Other>)).push(Other::of(window)) };
            1
        }
        let mut all = Vec::new();
        unsafe { EnumWindows(Some(one), (&raw mut all) as LPARAM) };
        all
    }
}

/// Who gets the keyboard when the popup goes: whoever was in front when keys opened it. `was` is what has become of that window. If it's
/// gone, or the popup was opened over the settings or by its icon, it's the window that was used last, which is the one furthest to the
/// front. Nobody if another program is in front already: someone clicked there.
fn heir(ours: u32, in_front: u32, before: Option<Front>, was: Option<Other>, all: impl FnOnce() -> Vec<Other>) -> Option<isize> {
    if in_front != ours {
        return None;
    }
    // Its window may be gone by now, and another program's have its number.
    if let Some(before) = before.filter(|before| was.is_some_and(|was| was.there && was.process == before.process)) {
        return Some(before.window);
    }
    let all = all();
    let mut others = all.iter().filter(|other| other.takes && other.process != ours);
    others.clone().find(|other| !other.over).or_else(|| others.next()).map(|other| other.window)
}

/// Gives the keyboard back. Only works while this program has it, so before the popup goes.
pub fn hand_back(before: Option<Front>) {
    unsafe {
        let mut in_front = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), &mut in_front);
        let was = before.map(|before| Other::of(before.window as HWND));
        if let Some(window) = heir(GetCurrentProcessId(), in_front, before, was, Other::all) {
            SetForegroundWindow(window as HWND);
        }
    }
}

/// Whatever was in front when keys opened the popup. None if it was opened another way.
pub fn before() -> Option<Front> {
    *BEFORE.lock().unwrap()
}

/// The same as `free_height`, and whether the popup hangs down from a bar along the top.
pub fn room() -> (i32, bool) {
    let screen = here();
    let aim = aim(&screen);
    (screen.free(&aim), aim.hangs)
}

/// How high the popup can be without covering the bar or leaving the screen, in the screen's own dots and without its shadow.
pub fn free_height() -> i32 {
    let screen = here();
    screen.free(&aim(&screen))
}

// ------------------------------------------------------------ closing without the focus

/// What there is to see from outside the popup.
#[derive(Clone, Copy, Debug)]
struct Sight {
    now: u64,
    /// It's in view, and not on its way out.
    open: bool,
    /// The window in front, and whether that's the popup.
    front: isize,
    ours: bool,
    /// A button of the mouse is down, or was since the last look, and the mouse isn't on the popup.
    down: bool,
    tapped: bool,
    beside: bool,
}

#[cfg(not(test))]
fn sight(window: Window) -> Sight {
    unsafe {
        let keys = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2].map(|key| GetAsyncKeyState(i32::from(key)));
        let (mut at, mut rect) = (POINT { x: 0, y: 0 }, std::mem::zeroed::<RECT>());
        let known = GetCursorPos(&mut at) != 0 && GetWindowRect(window.hwnd(), &mut rect) != 0;
        let front = GetForegroundWindow();
        Sight {
            now: GetTickCount64(),
            open: window.visible() && !LEAVING.load(Relaxed) && !SPREAD.load(Relaxed),
            front: front as isize,
            ours: front == window.hwnd(),
            down: keys.iter().any(|key| *key < 0),
            tapped: keys.iter().any(|key| key & 1 != 0),
            beside: known && PtInRect(&rect, at) == 0,
        }
    }
}
#[cfg(test)]
use tests::sight;

#[derive(Debug, PartialEq)]
enum Verdict {
    Go,
    Stay,
    /// There's nothing to watch any more.
    Over,
}

/// Windows doesn't always give the focus to a popup, and one that never had it never loses it either: it would stay until it's pressed.
/// So until it has it, it's looked at whether someone clicks beside it or another program comes to the front. Only then: nothing of
/// this runs while the popup is closed, or once it has the focus.
struct Watch {
    began: u64,
    /// When it was first in view.
    since: Option<u64>,
    front: isize,
    down: bool,
}

impl Watch {
    fn look(&mut self, sight: Sight) -> Verdict {
        let Sight { now, open, front, ours, .. } = sight;
        let was_down = std::mem::replace(&mut self.down, sight.down);
        if !open {
            // After a start it takes a moment to come into view.
            return if self.since.is_none() && now.saturating_sub(self.began) < 10_000 { Verdict::Stay } else { Verdict::Over };
        }
        let Some(since) = self.since else {
            // What was pressed before is what opened it.
            (self.since, self.front) = (Some(now), front);
            return Verdict::Stay;
        };
        if sight.beside && (sight.tapped || sight.down && !was_down) {
            return Verdict::Go;
        }
        // Nobody is in front for a moment whenever that changes.
        if front != 0 && front != self.front {
            self.front = front;
            if !ours && now.saturating_sub(since) > SETTLING {
                return Verdict::Go;
            }
        }
        Verdict::Stay
    }
}

/// The popup is about to open.
pub fn watch() {
    *WATCHED.lock().unwrap() = Some(Watch { began: unsafe { GetTickCount64() }, since: None, front: 0, down: true });
    later(WATCH, LOOK);
}

/// The popup has the focus, so from now on it knows by itself when to go.
pub fn has_focus() {
    *WATCHED.lock().unwrap() = None;
}

fn look(hwnd: HWND, shell: &Shell) {
    let sight = sight(shell.window);
    let verdict = WATCHED.lock().unwrap().as_mut().map_or(Verdict::Over, |watch| watch.look(sight));
    if verdict == Verdict::Stay {
        return;
    }
    unsafe { KillTimer(hwnd, WATCH) };
    *WATCHED.lock().unwrap() = None;
    if verdict == Verdict::Go {
        shell.window.leave();
        (shell.tell)(Event::Closed);
    }
}

// ------------------------------------------------------------ the icon

/// The popup was opened as its menu, and shows its main page now: the next click on the icon puts it away, as with any other.
pub fn left_menu() {
    MENU.store(false, Relaxed);
}

/// The icon was clicked: open above it (or below, for a bar along the top).
fn clicked(shell: &Shell, menu: bool) {
    let window = shell.window;
    if SPREAD.load(Relaxed) {
        if !menu {
            window.show(false);
            return;
        }
        // The menu comes from the same window, so the settings make way for it. Minimised, they'd take it along.
        window.cloak(true);
        window.unminimise();
        window.gather();
    }
    unsafe {
        // The click already took the focus, which closed the popup: that was the whole point of it.
        let just_closed = GetTickCount64().saturating_sub(HIDDEN_AT.load(Relaxed)) < 300;
        if (window.visible() || just_closed) && MENU.load(Relaxed) == menu {
            // A bar that takes no focus leaves it with the popup, and it mustn't go down with that.
            hand_back(before());
            window.leave();
            // It may never have had the focus, and then nothing else would say so.
            (shell.tell)(Event::Closed);
            return;
        }
        let mut at = POINT { x: 0, y: 0 };
        if GetCursorPos(&mut at) != 0 {
            let (x, y) = taskbar::middle(tray_window(), 1, (at.x, at.y));
            set_anchor(Some(Screen::at(x, y, ROOM).icon_at(x, y)));
        }
    }
    open(shell, menu);
}

/// The icon was clicked with the wheel: straight to the settings, or to the front with them if they're open.
fn wheeled(shell: &Shell) {
    if SPREAD.load(Relaxed) {
        shell.window.show(false);
        return;
    }
    // It may still be fading, and would be put away at the end of that.
    LEAVING.store(false, Relaxed);
    MENU.store(false, Relaxed);
    (shell.tell)(Event::Middle);
}

fn open(shell: &Shell, menu: bool) {
    if SPREAD.load(Relaxed) {
        shell.window.show(false);
        return;
    }
    MENU.store(menu, Relaxed);
    *SPOT.lock().unwrap() = None;
    *BEFORE.lock().unwrap() = None;
    let again = still_there();
    watch();
    first_in_front(shell, again, Event::Opened { menu, again });
}

/// First of all it has to be in front: what's typed until then goes to the program before it. So the app waits meanwhile, and hears that
/// it's open before anything that was typed.
fn first_in_front(shell: &Shell, again: bool, opened: Event) {
    crate::run::soon();
    crate::run::hold(true);
    shell.window.show(again);
    (shell.tell)(opened);
    crate::run::hold(false);
}

/// Whether it's still fading away in the place where it's to open. From here on it doesn't go any more.
fn still_there() -> bool {
    let leaving = LEAVING.swap(false, Relaxed);
    let spot = spot();
    std::mem::replace(&mut *WAS.lock().unwrap(), spot) == spot && leaving
}

fn keyed(shell: &Shell) {
    let window = shell.window;
    // Pressed again because nothing was to be seen yet, as on a busy PC. Closed now, it would look as if neither press did anything.
    if on_its_way(COMING.lock().unwrap().is_some(), window.visible() && !LEAVING.load(Relaxed), MENU.load(Relaxed)) {
        return;
    }
    if keys_close(SPREAD.load(Relaxed), window.visible() && !LEAVING.load(Relaxed), MENU.load(Relaxed)) {
        // Whatever's typed next is for whoever had the keyboard before.
        hand_back(before());
        window.leave();
        (shell.tell)(Event::Closed);
        return;
    }
    *BEFORE.lock().unwrap() = Front::now();
    // It's one window for both, and the history is what was asked for.
    if SPREAD.load(Relaxed) {
        window.gather();
    }
    MENU.store(false, Relaxed);
    let place = *PLACE.lock().unwrap();
    let there = match place {
        Place::Icon => None,
        Place::Mouse => {
            let mut at = POINT { x: 0, y: 0 };
            (unsafe { GetCursorPos(&mut at) } != 0).then_some(Spot { x: at.x, y: at.y, hangs: None })
        }
        // Before the popup has the keyboard: then nobody else is typing any more.
        Place::Text(find) => before().and_then(|front| find(front.window)).map(|line| at_line(line, &Screen::at(line.x, (line.top + line.bottom) / 2, ROOM), WISH.load(Relaxed) as f32)),
    };
    *SPOT.lock().unwrap() = there;
    let again = still_there();
    watch();
    first_in_front(shell, again, Event::Keyed { again });
}

/// Finds the copy that's running already.
fn other() -> Option<HWND> {
    let other = unsafe { FindWindowW(tray_class().as_ptr(), ptr::null()) };
    (!other.is_null()).then_some(other)
}

/// False if the app is already running, in which case its popup has been opened, unless this was a quiet start.
pub fn first_instance(quietly: bool) -> bool {
    QUIET.store(quietly, Relaxed);
    unsafe {
        // The other copy may only just have been started and have no window yet, or be stopping and have none any more.
        for _ in 0..50 {
            // Held for the life of the process, if it's ours, or until a new version takes over.
            let ours = CreateMutexW(ptr::null(), 0, wide(&format!("Local\\{}.single-instance", name())).as_ptr());
            let why = GetLastError();
            // Refused: it exists, and belongs to a copy that was started as administrator.
            if why != ERROR_ALREADY_EXISTS && !(ours.is_null() && why == ERROR_ACCESS_DENIED) {
                ONLY.store(ours as isize, Relaxed);
                return true;
            }
            // Otherwise it would go on existing after the other copy is gone.
            if !ours.is_null() {
                CloseHandle(ours);
            }
            if quietly {
                break;
            }
            if let Some(other) = other() {
                let mut process = 0;
                GetWindowThreadProcessId(other, &mut process);
                AllowSetForegroundWindow(process);
                PostMessageW(other, OPEN, 0, 0);
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }
}

/// Hands `Event::Asked` to the copy that's running. False if there's none.
pub fn tell_other(what: usize) -> bool {
    other().is_some_and(|other| unsafe { PostMessageW(other, ASKED, what, 0) } != 0)
}

/// Asks the copy that's running to stop, as its own menu does, and waits until it has: only then can its file be replaced.
pub fn quit_other() {
    let Some(other) = other() else { return };
    unsafe {
        let mut id = 0;
        GetWindowThreadProcessId(other, &mut id);
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, id);
        PostMessageW(other, LEAVE, 0, 0);
        if !process.is_null() {
            // Most stop at once. One that's finishing something takes as long as that does.
            WaitForSingleObject(process, 90_000);
            CloseHandle(process);
        }
    }
}

/// Windows' own kind of icon. Whoever asks for it has to give it back.
fn handle(picture: &Picture) -> HICON {
    unsafe {
        let size = picture.size as i32;
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: size, biHeight: -size, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..std::mem::zeroed() };
        let mut bits = ptr::null_mut();
        let colour = CreateDIBSection(ptr::null_mut(), &info, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
        if colour.is_null() {
            return ptr::null_mut();
        }
        let to = std::slice::from_raw_parts_mut(bits.cast::<u8>(), picture.size * picture.size * 4);
        for (to, from) in to.chunks_exact_mut(4).zip(picture.dots.chunks_exact(4)) {
            to.copy_from_slice(&[from[2], from[1], from[0], from[3]]);
        }
        let mask = CreateBitmap(size, size, 1, 1, ptr::null());
        let icon = CreateIconIndirect(&ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: colour });
        DeleteObject(mask);
        DeleteObject(colour);
        icon
    }
}

/// How big the icon should be drawn: twice what's asked for, as bars like to scale it.
pub fn icon_size() -> usize {
    (unsafe { GetSystemMetrics(SM_CXSMICON) } * 2).max(16) as usize
}

pub fn set_icon(picture: Picture, words: String) {
    *WANTED.lock().unwrap() = Some((picture, words));
    if !tray_window().is_null() {
        unsafe { PostMessageW(tray_window(), ICON, 0, 0) };
    }
}

/// One quiet message from Windows, without a sound, which waits while it's asked not to disturb.
pub fn notify(picture: Picture, title: String, text: String) {
    MESSAGES.lock().unwrap().push((picture, title, text));
    if !tray_window().is_null() {
        unsafe { PostMessageW(tray_window(), ICON, 0, 0) };
    }
}

fn entry(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut entry: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    entry.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    entry.hWnd = hwnd;
    entry.uID = 1;
    entry
}

#[cfg(not(test))]
fn ask_bar(message: NOTIFY_ICON_MESSAGE, entry: &NOTIFYICONDATAW) -> bool {
    unsafe { Shell_NotifyIconW(message, entry) != 0 }
}
#[cfg(test)]
use tests::ask_bar;

fn tray_icon(hwnd: HWND, message: NOTIFY_ICON_MESSAGE) -> bool {
    let Some((mut picture, words)) = WANTED.lock().unwrap().clone() else { return false };
    if taskbar::draw_light() {
        taskbar::ink(&mut picture.dots);
    }
    if DOT.load(Relaxed) {
        crate::notice::dot(&mut picture);
    }
    let mut entry = entry(hwnd);
    entry.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    entry.uCallbackMessage = TRAY;
    entry.hIcon = handle(&picture);
    fill(&mut entry.szTip, &words);
    unsafe {
        let done = ask_bar(message, &entry);
        // The bar keeps a copy.
        DestroyIcon(entry.hIcon);
        done
    }
}

/// Shows all that waited: two can come in a row, before there was time for the first.
fn messages(hwnd: HWND) {
    if !HAS_ICON.load(Relaxed) {
        return;
    }
    let waiting = std::mem::take(&mut *MESSAGES.lock().unwrap());
    for (picture, title, text) in waiting {
        let mut entry = entry(hwnd);
        entry.uFlags = NIF_INFO;
        entry.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON | NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME;
        entry.hBalloonIcon = handle(&picture);
        fill(&mut entry.szInfoTitle, &title);
        fill(&mut entry.szInfo, &text);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &entry);
            DestroyIcon(entry.hBalloonIcon);
        }
    }
}

/// Puts the icon there, or brings it up to date. Windows may refuse while it's still starting, so then it's asked again in a
/// while, and only then: nothing has to wake up once it's there.
fn settle(hwnd: HWND) {
    if ASIDE.load(Relaxed) {
        return;
    }
    // A busy bar can say no and still add it. Then changing it works.
    let there = if HAS_ICON.load(Relaxed) { tray_icon(hwnd, NIM_MODIFY) || tray_icon(hwnd, NIM_ADD) } else { tray_icon(hwnd, NIM_ADD) || tray_icon(hwnd, NIM_MODIFY) };
    HAS_ICON.store(there, Relaxed);
    unsafe {
        if there && HEARS.load(Relaxed) {
            KillTimer(hwnd, RETRY);
        } else {
            SetTimer(hwnd, RETRY, 5000, None);
        }
    }
    messages(hwnd);
}

/// On the thread that owns the icon's window.
fn hand_over(hwnd: HWND, away: bool) {
    if away {
        HAS_ICON.store(false, Relaxed);
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &entry(hwnd));
            KillTimer(hwnd, RETRY);
        }
    } else {
        check(hwnd);
    }
}

/// Puts the icon there again, even if it was there already. A bar that replaces Windows' own may start later than this does,
/// or say it's new before it listens. The icon then went to the other bar, which said yes, and nobody sees it.
pub fn check_icon() {
    if !tray_window().is_null() {
        unsafe { PostMessageW(tray_window(), CHECK, 0, 0) };
    }
}

fn check(hwnd: HWND) {
    HAS_ICON.store(false, Relaxed);
    settle(hwnd);
}

/// A few checks while everything is still starting, then none.
fn check_early(hwnd: HWND) {
    for (at, after) in CHECKS.into_iter().enumerate() {
        unsafe { SetTimer(hwnd, EARLY + at, after, None) };
    }
}

/// Says once where Windows has put the icon, and how to get it out from there. After a quiet start only at the last check: a bar
/// that replaces Windows' own may take that long to come.
fn tip(hwnd: HWND, check: usize) {
    if !HAS_ICON.load(Relaxed) || QUIET.load(Relaxed) && check + 1 < CHECKS.len() {
        return;
    }
    let Some((title, text)) = taskbar::tip(name(), &data_folder(), hwnd) else { return };
    let mut entry = entry(hwnd);
    entry.uFlags = NIF_INFO;
    entry.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON | NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME;
    unsafe {
        // The app's own icon, which can be seen on any colour.
        let size = GetSystemMetrics(SM_CXICON);
        entry.hBalloonIcon = LoadImageW(GetModuleHandleW(ptr::null()), 1 as *const u16, IMAGE_ICON, size, size, LR_SHARED);
        fill(&mut entry.szInfoTitle, &title);
        fill(&mut entry.szInfo, &text);
        Shell_NotifyIconW(NIM_MODIFY, &entry);
    }
}

/// The bar has gone from dark to light or back, so the icon is drawn again.
fn turn(hwnd: HWND) {
    if HAS_ICON.load(Relaxed) && taskbar::has_turned() {
        settle(hwnd);
    }
}

/// Windows has a switch for animations, under Accessibility.
pub fn wants_calm() -> bool {
    let mut on = 1i32;
    let asked = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    asked != 0 && on == 0
}

unsafe extern "system" fn tray_proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(shell) = SHELL.get() else { return unsafe { DefWindowProcW(hwnd, message, w, l) } };
    match message {
        TRAY => match l as u32 {
            // Whoever points at the icon is about to press it.
            WM_MOUSEMOVE => crate::run::soon(),
            WM_LBUTTONUP => clicked(shell, false),
            WM_RBUTTONUP => clicked(shell, true),
            WM_MBUTTONUP => wheeled(shell),
            _ => {}
        },
        OPEN => open(shell, w == 1),
        HAND_OVER => hand_over(hwnd, w == 1),
        KEYED => keyed(shell),
        ASKED => (shell.tell)(Event::Asked(w)),
        LATER => unsafe {
            SetTimer(hwnd, w, l as u32, None);
        },
        WM_TIMER if w == UNCLOAK && !shell.window.is_sized() => unsafe {
            SetTimer(hwnd, UNCLOAK, 15, None);
        },
        WM_TIMER if w == UNCLOAK => {
            unsafe { KillTimer(hwnd, UNCLOAK) };
            shell.window.cloak(false);
            // Becoming an ordinary window means going away for a moment, and the focus may have gone elsewhere.
            if SPREAD.load(Relaxed) && shell.window.visible() && unsafe { GetForegroundWindow() } != shell.window.hwnd() {
                shell.window.front();
            }
            (shell.tell)(Event::Shown);
        }
        WM_TIMER if (EARLY..EARLY + CHECKS.len()).contains(&w) => {
            unsafe { KillTimer(hwnd, w) };
            check(hwnd);
            tip(hwnd, w - EARLY);
        }
        CHECK => check(hwnd),
        WM_TIMER if w == GONE => {
            unsafe { KillTimer(hwnd, GONE) };
            if LEAVING.load(Relaxed) {
                shell.window.gone();
                (shell.tell)(Event::Closed);
            }
        }
        WM_TIMER if w == WIPE => {
            // Otherwise the timer comes round again.
            if crate::careful::wiped() {
                unsafe { KillTimer(hwnd, WIPE) };
            }
        }
        WM_TIMER if w == WATCH => look(hwnd, shell),
        WM_TIMER if w == DUE => {
            unsafe { KillTimer(hwnd, DUE) };
            (shell.tell)(Event::Due);
        }
        WM_WTSSESSION_CHANGE if matches!(w as u32, WTS_SESSION_LOCK | WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT) => (shell.tell)(Event::Locked),
        WM_WTSSESSION_CHANGE if matches!(w as u32, WTS_SESSION_UNLOCK | WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT) => (shell.tell)(Event::Back),
        WM_POWERBROADCAST => {
            match w as u32 {
                PBT_APMSUSPEND => (shell.tell)(Event::Locked),
                PBT_APMRESUMEAUTOMATIC => (shell.tell)(Event::Back),
                _ => {}
            }
            return 1;
        }
        WM_TIMER | ICON => {
            if message == WM_TIMER {
                // Another bar that has come by now listens to keys as well, and whoever asked last gets them first.
                (shell.tell)(Event::Back);
            }
            hear_locking(hwnd);
            settle(hwnd);
        }
        LEAVE => crate::ending::asked(false),
        // The PC is being shut down or someone signs out, and it wasn't called off. Once this is answered it can be over at any time.
        WM_ENDSESSION if w != 0 => crate::ending::asked(true),
        // Colours may have changed, and those of the bar with them.
        WM_SETTINGCHANGE => turn(hwnd),
        // Only the app itself decides when the icon goes.
        WM_CLOSE => {}
        // The bar was restarted or replaced, and has forgotten every icon.
        _ if message == shell.taskbar_created => {
            check(hwnd);
            check_early(hwnd);
        }
        _ => return unsafe { DefWindowProcW(hwnd, message, w, l) },
    }
    0
}

/// Windows only says that it's being locked to whoever asked, and may not be ready for that yet while it starts.
fn hear_locking(hwnd: HWND) {
    if !HEARS.load(Relaxed) {
        HEARS.store(unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) } != 0, Relaxed);
    }
}

/// Puts the icon on the bar, as soon as `set_icon` has said what it is, and listens for it.
pub fn start_shell(window: Window, tell: impl Fn(Event) + Send + Sync + 'static) {
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let class = tray_class();
        let module = GetModuleHandleW(ptr::null());
        let taskbar_created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        let _ = SHELL.set(Shell { window, tell: Box::new(tell), taskbar_created });
        let mut kind: WNDCLASSW = std::mem::zeroed();
        kind.lpfnWndProc = Some(tray_proc);
        kind.hInstance = module;
        kind.lpszClassName = class.as_ptr();
        RegisterClassW(&kind);
        // Never shown, but a real top-level window: only those hear that the bar was restarted.
        let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), ptr::null(), WS_POPUP, 0, 0, 0, 0, ptr::null_mut(), ptr::null_mut(), module, ptr::null());
        // When run as administrator, these would otherwise not get through from ordinary programs.
        for message in [taskbar_created, TRAY, OPEN, LEAVE] {
            ChangeWindowMessageFilterEx(hwnd, message, MSGFLT_ALLOW, ptr::null_mut());
        }
        TRAY_WINDOW.store(hwnd as isize, Relaxed);
        hear_locking(hwnd);
        settle(hwnd);
        check_early(hwnd);
        let _ = send.send(());
        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    });
    let _ = receive.recv();
}

/// Whether the icon has a dot, for a new version.
pub fn set_dot(on: bool) {
    if DOT.swap(on, Relaxed) != on && !tray_window().is_null() {
        unsafe { PostMessageW(tray_window(), ICON, 0, 0) };
    }
}

/// Lets go of all that only one copy can have, for a new version that's about to start: being the only one, the icon, and the keys.
/// Nothing should be written to the app's files from here on, see `is_aside`.
pub fn step_aside() {
    ASIDE.store(true, Relaxed);
    if let Some(shell) = SHELL.get() {
        shell.window.hide_itself();
    }
    unsafe {
        if !tray_window().is_null() {
            SendMessageW(tray_window(), HAND_OVER, 1, 0);
        }
        let only = ONLY.swap(0, Relaxed);
        if only != 0 {
            CloseHandle(only as _);
        }
    }
}

/// The new version didn't start, so this one goes on. `open` brings the popup back for whoever had it open.
pub fn come_back(open: bool) {
    unsafe {
        ONLY.store(CreateMutexW(ptr::null(), 0, wide(&format!("Local\\{}.single-instance", name())).as_ptr()) as isize, Relaxed);
        ASIDE.store(false, Relaxed);
        if !tray_window().is_null() {
            SendMessageW(tray_window(), HAND_OVER, 0, 0);
            if open {
                PostMessageW(tray_window(), OPEN, 0, 0);
            }
        }
    }
}

/// Whether a new version is taking over just now. The files are its own then.
pub fn is_aside() -> bool {
    ASIDE.load(Relaxed)
}

/// Plays a whole WAV file while everything else goes on. Another one cuts it short. It's asked for on a thread of its own, as Windows
/// can take its time with the first one. Windows lets go of the speakers when it's over, and without any nothing happens.
pub fn play(file: Vec<u8>) {
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
    static PLAYER: OnceLock<std::sync::mpsc::Sender<Vec<u8>>> = OnceLock::new();
    let player = PLAYER.get_or_init(|| {
        let (send, receive) = std::sync::mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            // Windows reads it while it plays, so it stays until the next one has taken its place.
            let mut _playing = Vec::new();
            while let Ok(file) = receive.recv() {
                unsafe {
                    PlaySoundW(ptr::null(), ptr::null_mut(), 0);
                    PlaySoundW(file.as_ptr().cast(), ptr::null_mut(), SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
                }
                _playing = file;
            }
        });
        send
    });
    let _ = player.send(file);
}

/// Plays it to its end. Whether Windows did.
pub fn play_through(file: &[u8]) -> bool {
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_MEMORY, SND_NODEFAULT, SND_SYNC};
    unsafe { PlaySoundW(file.as_ptr().cast(), ptr::null_mut(), SND_MEMORY | SND_SYNC | SND_NODEFAULT) != 0 }
}

/// Waits, and still answers what's sent to this thread's windows meanwhile, as others may be waiting for that. Nothing new is begun.
pub(crate) fn answer_until(done: impl Fn() -> bool) {
    while !done() {
        let mut message: MSG = unsafe { std::mem::zeroed() };
        unsafe { PeekMessageW(&mut message, ptr::null_mut(), 0, 0, PM_NOREMOVE | QS_SENDMESSAGE << 16) };
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Takes the icon off the bar and stops. Everything worth keeping has been saved by then.
pub fn leave() -> ! {
    crate::ending::last_words();
    crate::careful::forget_at_last();
    if !tray_window().is_null() {
        unsafe { Shell_NotifyIconW(NIM_DELETE, &entry(tray_window())) };
    }
    std::process::exit(0)
}

// ------------------------------------------------------------ starting with Windows

const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
/// Where Task Manager keeps what was switched off there. An odd first byte means off.
const APPROVED: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";
const QUIETLY: &str = " --minimized";

/// What Windows starts under this app's name.
fn run_entry() -> Option<String> {
    let (mut text, mut size) = ([0u16; 2048], 4096);
    let (key, name) = (wide(RUN), wide(name()));
    let result = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, ptr::null_mut(), text.as_mut_ptr().cast(), &mut size) };
    (result == 0).then(|| String::from_utf16_lossy(&text[..(size as usize / 2).saturating_sub(1)]))
}

fn switched_off() -> bool {
    let (mut state, mut size) = ([0u8; 64], 64);
    let (key, name) = (wide(APPROVED), wide(name()));
    let result = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_BINARY, ptr::null_mut(), state.as_mut_ptr().cast(), &mut size) };
    result == 0 && state[0] & 1 == 1
}

fn run_command() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(format!("\"{}\"{QUIETLY}", exe.display()))
}

fn write_run_entry() -> Result<(), String> {
    let command = wide(&run_command()?);
    let (key, name, size) = (wide(RUN), wide(name()), (command.len() * 2) as u32);
    let result = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, command.as_ptr().cast(), size) };
    if result == 0 { Ok(()) } else { Err(format!("Windows refused the change (error {result}).")) }
}

fn remove_value(key: &str) -> u32 {
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(name()).as_ptr()) }
}

/// Whether this entry starts that program. The same file can be written in several ways: with a short name, or through a link or
/// another drive, and Windows tells a program the one it was started by.
fn starts(entry: &str, exe: &Path) -> bool {
    let Some((there, then)) = entry.strip_prefix('"').and_then(|rest| rest.split_once('"')) else { return false };
    let same = || Some(std::fs::canonicalize(there).ok()? == std::fs::canonicalize(exe).ok()?);
    then.eq_ignore_ascii_case(QUIETLY) && (there.eq_ignore_ascii_case(&exe.to_string_lossy()) || same().unwrap_or(false))
}

/// True only if Windows really will start this copy of the program.
pub fn starts_with_windows() -> bool {
    if store::from_store() {
        return store::starts_with_windows();
    }
    run_entry().zip(std::env::current_exe().ok()).is_some_and(|(entry, exe)| starts(&entry, &exe)) && !switched_off()
}

pub fn set_starts_with_windows(on: bool) -> Result<(), String> {
    if store::from_store() {
        return store::set_starts_with_windows(on);
    }
    if on {
        write_run_entry()?;
        remove_value(APPROVED);
        return Ok(());
    }
    match remove_value(RUN) {
        0 | 2 => Ok(()), // gone, or never there
        result => Err(format!("Windows refused the change (error {result}).")),
    }
}

/// The program was moved: Windows is told where it is now, unless the entry is for another copy that's still there.
pub fn follow_move() {
    // One from the Store never moves, and what it reads there may be about the other copy.
    if store::from_store() {
        return;
    }
    let moved = run_entry().is_some_and(|entry| entry.trim_start_matches('"').split('"').next().is_some_and(|exe| !Path::new(exe).exists()));
    if moved {
        let _ = write_run_entry();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up bar: whether it listens, which icons it has, and how often one was added. The real one is never asked.
    static BAR: Mutex<(bool, Vec<(isize, u32)>, usize)> = Mutex::new((false, Vec::new(), 0));

    pub fn ask_bar(message: NOTIFY_ICON_MESSAGE, entry: &NOTIFYICONDATAW) -> bool {
        let (listens, icons, added) = &mut *BAR.lock().unwrap();
        let icon = (entry.hWnd as isize, entry.uID);
        let has = icons.contains(&icon);
        match message {
            _ if !*listens => false,
            NIM_ADD if !has => {
                icons.push(icon);
                *added += 1;
                true
            }
            NIM_MODIFY => has,
            _ => false,
        }
    }

    /// One window for the icon at a time, as there is only one in a program.
    static ONE: Mutex<()> = Mutex::new(());
    static TOLD: Mutex<Vec<Event>> = Mutex::new(Vec::new());
    const NEW_BAR: u32 = WM_APP + 100;

    fn icon_window() -> HWND {
        let _ = SHELL.set(Shell { window: Window(0), tell: Box::new(|event| TOLD.lock().unwrap().push(event)), taskbar_created: NEW_BAR });
        // Not a window that can be seen: it only gets messages.
        let hwnd = unsafe { CreateWindowExW(0, wide("STATIC").as_ptr(), ptr::null(), 0, 0, 0, 0, 0, HWND_MESSAGE, ptr::null_mut(), ptr::null_mut(), ptr::null()) };
        assert!(!hwnd.is_null());
        hwnd
    }

    /// What there would be to see: the popup is open, a window called 1 is in front, and the mouse is somewhere else.
    const CALM: Sight = Sight { now: 0, open: true, front: 1, ours: false, down: false, tapped: false, beside: true };
    static SIGHT: Mutex<Sight> = Mutex::new(CALM);

    pub fn sight(_: Window) -> Sight {
        *SIGHT.lock().unwrap()
    }

    /// Looks at one thing after another, 30 ms apart, and says after how many it goes or is over. The first is the moment it opens.
    fn watched(all: impl IntoIterator<Item = Sight>) -> Option<(usize, Verdict)> {
        let mut watch = Watch { began: 0, since: None, front: 0, down: true };
        all.into_iter().enumerate().map(|(at, sight)| (at, watch.look(Sight { now: at as u64 * 30, ..sight }))).find(|(_, verdict)| *verdict != Verdict::Stay)
    }

    /// This test is also the programs in it, when it's started with a word for what they do.
    #[test]
    fn whoever_is_asked_to_stop_finishes_first() {
        const WHAT: &str = "POPUP_TEST_OF_LEAVING";
        let this = "platform::tests::whoever_is_asked_to_stop_finishes_first";
        if let Ok(what) = std::env::var(WHAT) {
            let (does, file) = what.split_once(' ').unwrap();
            call_it("PopupTestOfLeaving");
            if does == "asks" {
                return quit_other();
            }
            let file = PathBuf::from(file);
            let then = move |more: &str| std::fs::write(&file, std::fs::read_to_string(&file).unwrap_or_default() + more).unwrap();
            let (first, last, halfway) = (then.clone(), then.clone(), then);
            crate::ending::before_leaving(move || {
                std::thread::sleep(Duration::from_millis(700));
                first("first ");
            });
            crate::ending::at_last(move || last("last"));
            let under_way = crate::ending::under_way().unwrap();
            start_shell(Window(0), |_| {});
            while crate::ending::under_way().is_some() {
                std::thread::sleep(Duration::from_millis(20));
            }
            // It's to stop, but this isn't over yet.
            std::thread::sleep(Duration::from_millis(300));
            halfway("whole ");
            drop(under_way);
            panic!("it went on");
        }
        let file = std::env::temp_dir().join(format!("popup-leaving-{}", std::process::id()));
        let run = |does: &str| {
            let mut command = std::process::Command::new(std::env::current_exe().unwrap());
            command.args(["--exact", this]).env(WHAT, format!("{does} {}", file.display())).stdout(std::process::Stdio::null()).spawn().unwrap()
        };
        for by_windows in [false, true] {
            let mut app = run("works");
            let class = wide("PopupTestOfLeavingTray");
            let window = (0..500).find_map(|_| {
                std::thread::sleep(Duration::from_millis(20));
                Some(unsafe { FindWindowW(class.as_ptr(), ptr::null()) }).filter(|window| !window.is_null())
            });
            if by_windows {
                // Only asked whether it may, and then it doesn't happen after all.
                unsafe { SendMessageW(window.unwrap(), WM_ENDSESSION, 0, 0) };
                assert!(app.try_wait().unwrap().is_none());
                unsafe { SendMessageW(window.unwrap(), WM_ENDSESSION, 1, 0) };
            } else {
                window.unwrap();
                assert!(run("asks").wait().unwrap().success());
            }
            // Whoever asked has waited for it.
            assert_eq!(std::fs::read_to_string(&file).unwrap_or_default(), "first whole last", "{by_windows}");
            assert!(app.wait().unwrap().success());
            std::fs::remove_file(&file).unwrap();
        }
    }

    #[test]
    fn without_the_focus_a_click_beside_it_closes_it() {
        // Nothing happens for ten minutes.
        assert_eq!(watched(vec![CALM; 20_000]), None);
        let still = || std::iter::repeat_n(CALM, 5);
        // Held for a while, or so short that it's up again by the next look.
        for click in [Sight { down: true, ..CALM }, Sight { tapped: true, ..CALM }] {
            assert_eq!(watched(still().chain([click])), Some((5, Verdict::Go)), "{click:?}");
            // On the popup itself it's for the popup, and then gives it the focus.
            assert_eq!(watched(still().chain([Sight { beside: false, ..click }, CALM])), None);
        }
        // The press that opened it doesn't count, however long it's held.
        let held = Sight { down: true, tapped: true, ..CALM };
        assert_eq!(watched([held].into_iter().chain(vec![Sight { tapped: false, ..held }; 50]).chain([CALM])), None);
        // Nor does anything while it hasn't been drawn yet.
        let coming = Sight { open: false, tapped: true, ..CALM };
        assert_eq!(watched(vec![coming; 40].into_iter().chain([held, CALM])), None);
    }

    #[test]
    fn without_the_focus_another_program_in_front_closes_it() {
        let front = |window| Sight { front: window, ..CALM };
        let since = |many| std::iter::repeat_n(CALM, many);
        assert_eq!(watched(since(40).chain([front(2)])), Some((40, Verdict::Go)));
        // Whoever comes to the front right after it opened was on the way there already.
        assert_eq!(watched(since(3).chain([front(2)]).chain(vec![front(2); 100])), None);
        assert_eq!(watched(since(3).chain([front(2)]).chain(vec![front(2); 100]).chain([front(1)])), Some((104, Verdict::Go)));
        // Nobody for a moment is nobody else, and the popup itself is no other program.
        assert_eq!(watched(since(40).chain([front(0), front(1)])), None);
        let own = Sight { front: 9, ours: true, ..CALM };
        assert_eq!(watched(since(40).chain([own, own])), None);
        assert_eq!(watched(since(40).chain([own, own, front(1)])), Some((42, Verdict::Go)));
    }

    #[test]
    fn nothing_is_watched_while_it_is_closed_or_has_the_focus() {
        let _one = ONE.lock().unwrap();
        let hwnd = icon_window();
        let was_set = || unsafe { KillTimer(hwnd, WATCH) != 0 };
        // As `later` asks for it, which goes to the real icon's window.
        let start = || {
            watch();
            unsafe { tray_proc(hwnd, LATER, WATCH, LOOK) };
        };
        let tick = |sight: Sight| {
            *SIGHT.lock().unwrap() = Sight { now: unsafe { GetTickCount64() }, ..sight };
            unsafe { tray_proc(hwnd, WM_TIMER, WATCH, 0) };
        };
        TOLD.lock().unwrap().clear();
        // A click beside it: it's told to go, once, and it's quiet from then on.
        start();
        tick(CALM);
        assert!(TOLD.lock().unwrap().is_empty());
        tick(Sight { tapped: true, ..CALM });
        assert_eq!(*TOLD.lock().unwrap(), [Event::Closed]);
        assert!(!was_set() && WATCHED.lock().unwrap().is_none());
        // It has the focus, or was closed another way.
        for focus in [true, false] {
            TOLD.lock().unwrap().clear();
            start();
            tick(CALM);
            if focus {
                has_focus();
            }
            tick(Sight { open: focus, ..CALM });
            assert!(!was_set() && WATCHED.lock().unwrap().is_none(), "focus: {focus}");
            assert!(TOLD.lock().unwrap().is_empty());
        }
        // A start that never comes into view isn't watched for ever.
        assert_eq!(watched(vec![Sight { open: false, ..CALM }; 400]), Some((334, Verdict::Over)));
        unsafe { DestroyWindow(hwnd) };
    }

    /// Which of the mouse (2) and the keyboard (6) this program has asked for straight from the devices.
    fn devices() -> Vec<u16> {
        let one = size_of::<RAWINPUTDEVICE>() as u32;
        let mut all: [RAWINPUTDEVICE; 8] = unsafe { std::mem::zeroed() };
        let mut many = all.len() as u32;
        let many = unsafe { GetRegisteredRawInputDevices(all.as_mut_ptr(), &mut many, one) };
        assert!(many <= 8, "Windows wouldn't say");
        all[..many as usize].iter().map(|device| device.usUsage).collect()
    }

    /// With the window library's own loop, which has no window that can be seen. It's never run, and nothing is pressed.
    /// A program can only make one of those, and `run`'s own test needs one too, so this goes on in a program of its own.
    #[test]
    fn the_keys_come_once_so_that_windows_and_v_is_heard_over_its_own_window() {
        use winit::platform::windows::EventLoopBuilderExtWindows;
        const ALONE: &str = "POPUP_TEST_ALONE";
        if std::env::var_os(ALONE).is_none() {
            let name = std::thread::current().name().unwrap().to_owned();
            let it = std::process::Command::new(std::env::current_exe().unwrap()).args([&name, "--exact"]).env(ALONE, "1").output().unwrap();
            let said = String::from_utf8_lossy(&it.stdout);
            assert!(it.status.success() && said.contains("1 passed"), "{said}");
            return;
        }
        let _loop = winit::event_loop::EventLoop::builder().with_any_thread(true).with_dpi_aware(false).build().unwrap();
        assert_eq!(devices(), [2, 6], "winit doesn't ask for them any more, so this can go");
        keys_only_once();
        assert_eq!(devices(), [0_u16; 0]);
        // Nothing to take back is fine too.
        keys_only_once();
        assert_eq!(devices(), [0_u16; 0]);
    }

    #[test]
    fn the_keys_close_the_history_and_open_it_from_anywhere_else() {
        assert!(keys_close(false, true, false));
        // Closed or on its way out, the menu, and the settings, in front or not.
        for (spread, open, menu) in [(false, false, false), (false, false, true), (false, true, true), (true, true, false), (true, true, true), (true, false, false)] {
            assert!(!keys_close(spread, open, menu), "{spread} {open} {menu}");
        }
    }

    #[test]
    fn the_keys_leave_a_popup_alone_that_nobody_has_seen_yet() {
        assert!(on_its_way(true, true, false));
        // Once it's there they close it. Closed, on its way out or as the menu, they open it.
        for (coming, open, menu) in [(false, true, false), (true, false, false), (true, true, true), (false, false, false)] {
            assert!(!on_its_way(coming, open, menu), "{coming} {open} {menu}");
        }
    }

    /// The popup is this program's, 7, and is in front unless something else is said.
    const OURS: u32 = 7;

    fn plain(window: isize, process: u32) -> Other {
        Other { window, process, there: true, takes: true, over: false }
    }

    /// The popup lies over everything, then a bar, then something that's always on top, then ordinary windows, last used first.
    fn desktop() -> Vec<Other> {
        vec![
            Other { over: true, ..plain(1, OURS) },
            Other { over: true, takes: false, ..plain(2, 20) },
            Other { over: true, ..plain(3, 30) },
            Other { takes: false, ..plain(4, 40) },
            Other { there: false, takes: false, ..plain(5, 50) },
            plain(6, 60),
            plain(8, 80),
        ]
    }

    /// Opened by keys while this window was in front, and closed with those windows there.
    fn after(before: Option<(isize, u32)>, all: Vec<Other>) -> Option<isize> {
        let before = before.map(|(window, process)| Front { window, process });
        let was = before.and_then(|before| all.iter().copied().find(|other| other.window == before.window));
        heir(OURS, OURS, before, was, || all)
    }

    #[test]
    fn the_keyboard_goes_back_to_whoever_had_it() {
        // Also if others have come over it, and if it's one that's always on top.
        for (window, process) in [(6, 60), (8, 80), (3, 30)] {
            assert_eq!(after(Some((window, process)), desktop()), Some(window));
        }
    }

    #[test]
    fn opened_from_the_settings_or_the_icon_it_goes_to_the_last_one_used() {
        assert_eq!(after(None, desktop()), Some(6));
        // The settings themselves are this program's too, whether they're still there or not.
        let mut all = desktop();
        all.insert(5, plain(9, OURS));
        assert_eq!(after(None, all), Some(6));
        // One that's always on top only if there's nothing else, and if there's nobody at all it's up to Windows.
        assert_eq!(after(None, desktop()[..5].to_vec()), Some(3));
        assert_eq!(after(None, desktop()[..2].to_vec()), None);
    }

    #[test]
    fn if_that_one_has_closed_since_the_next_one_gets_it() {
        // Gone, its number taken by another program, or minimised.
        assert_eq!(after(Some((99, 90)), desktop()), Some(6));
        assert_eq!(after(Some((8, 90)), desktop()), Some(6));
        assert_eq!(after(Some((5, 50)), desktop()), Some(6));
    }

    #[test]
    fn whoever_was_clicked_or_came_to_the_front_keeps_it() {
        for in_front in [80, 60, 0] {
            for before in [None, Some(Front { window: 6, process: 60 })] {
                assert_eq!(heir(OURS, in_front, before, Some(plain(6, 60)), desktop), None, "{in_front} is in front");
            }
        }
    }

    #[test]
    fn the_same_program_is_known_however_its_path_is_written() {
        let folder = std::env::temp_dir().join(format!("popup-starts-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("inside")).unwrap();
        let (exe, other) = (folder.join("Made up.exe"), folder.join("inside").join("Made up.exe"));
        for file in [&exe, &other] {
            std::fs::write(file, b"").unwrap();
        }
        let entry = |path: &Path| format!("\"{}\"{QUIETLY}", path.display());
        let around = folder.join("inside").join("..").join("Made up.exe");
        let answers = [
            starts(&entry(&exe), &exe),
            starts(&entry(&exe).to_uppercase(), &exe),
            starts(&entry(&around), &exe),
            starts(&entry(&exe), &around),
            // Another copy, one that's gone, and one that would open its window.
            starts(&entry(&other), &exe),
            starts(&entry(&folder.join("gone.exe")), &exe),
            starts(&format!("\"{}\"", exe.display()), &exe),
            starts("", &exe),
        ];
        // Also when it can't be found out.
        let gone = Path::new("Z:\\nowhere\\Made up.exe");
        let by_words = starts(&entry(gone), gone);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(answers, [true, true, true, true, false, false, false, false]);
        assert!(by_words);
    }

    #[test]
    fn windows_starts_it_quietly() {
        assert!(run_command().unwrap().ends_with("\" --minimized"));
    }

    #[test]
    fn a_bar_that_starts_later_gets_the_icon_once_and_then_it_is_quiet() {
        let _one = ONE.lock().unwrap();
        *WANTED.lock().unwrap() = Some((Picture { size: 16, dots: vec![255; 16 * 16 * 4] }, "Made up".into()));
        let hwnd = icon_window();
        let icons = || BAR.lock().unwrap().1.len();
        let tell = |message, w| unsafe { tray_proc(hwnd, message, w, 0) };
        // Stopping a timer says whether there was one.
        let was_set = |timer| unsafe { KillTimer(hwnd, timer) != 0 };
        HEARS.store(true, Relaxed);
        // No bar yet: it's asked again in a while.
        settle(hwnd);
        assert!(icons() == 0 && was_set(RETRY));
        BAR.lock().unwrap().0 = true;
        check_early(hwnd);
        tell(WM_TIMER, RETRY);
        assert!(icons() == 1 && !was_set(RETRY));
        for at in 0..CHECKS.len() {
            // Another bar has come instead, without a word.
            BAR.lock().unwrap().1.clear();
            tell(WM_TIMER, EARLY + at);
            assert_eq!(icons(), 1, "lost for good after check {at}");
            assert!(!was_set(EARLY + at), "check {at} comes round again");
        }
        // While it's still there, checking adds no second one.
        let added = BAR.lock().unwrap().2;
        for _ in 0..3 {
            tell(CHECK, 0);
        }
        assert_eq!((icons(), BAR.lock().unwrap().2), (1, added));
        assert!(HAS_ICON.load(Relaxed) && !was_set(RETRY));
        // A bar that says it's new gets it at once, and a few checks after that.
        BAR.lock().unwrap().1.clear();
        tell(NEW_BAR, 0);
        assert_eq!(icons(), 1);
        assert!((0..CHECKS.len()).all(|at| was_set(EARLY + at)));
        // Nothing's left that would wake it.
        assert!((0..100).all(|timer| !was_set(timer)));
        unsafe { DestroyWindow(hwnd) };
    }

    /// A screen of 2560 x 1440 with a bar as high as the one in use, at the bottom unless something else is said.
    fn screen(top: i32, bottom: i32) -> Screen {
        let whole = RECT { left: 0, top: 0, right: 2560, bottom: 1440 };
        Screen { work: RECT { top, bottom: 1440 - bottom, ..whole }, whole, gap: 8, room: 28, own: false }
    }

    const SIZE: (i32, i32) = (360, 310);

    /// The popup itself, without its shadow: left, top, right, bottom.
    fn seen(screen: &Screen, mouse: Option<(i32, i32)>, icon: Option<(i32, i32)>) -> (i32, i32, i32, i32) {
        let (x, y) = screen.put(&screen.aim(mouse, icon), SIZE);
        (x + 28, y + 28, x + SIZE.0 - 28, y + SIZE.1 - 28)
    }

    #[test]
    fn it_stands_on_the_bar_wherever_the_icon_was_clicked() {
        let screen = screen(0, 58);
        // On the bar, in a tray that unfolds over it, and in a window in the middle of the screen, which is what happened.
        for click in [(1682, 1411), (1682, 1437), (1682, 1384), (1700, 1290), (1682, 300), (1682, 5)] {
            let kept = screen.icon_at(click.0, click.1);
            let (left, _, _, bottom) = seen(&screen, None, Some(kept));
            assert_eq!((left, bottom), (click.0 - 152, 1382), "clicked at {click:?}");
        }
        // And what an earlier version has written down is put right.
        assert_eq!(seen(&screen, None, Some((1658, 324))), (1506, 1128, 1810, 1382));
        assert_eq!(screen.free(&screen.aim(None, Some((1658, 324)))), 1382 - 2 * 8, "all of the screen but a gap at both ends");
    }

    #[test]
    fn without_an_icon_it_stands_on_the_bar_beside_the_clock() {
        let screen = screen(0, 58);
        assert_eq!(seen(&screen, None, None), (2560 - 8 - 304, 1382 - 254, 2560 - 8, 1382));
    }

    #[test]
    fn other_bars_and_screens_work_too() {
        // Along the top it hangs down from it.
        let top = screen(48, 0);
        for y in [24, 700, 48] {
            assert_eq!(seen(&top, None, Some(top.icon_at(1500, y))).1, 48, "clicked at {y}");
        }
        assert!(top.aim(None, None).hangs);
        // One that hides itself leaves no room, so only the click says where it is.
        let hidden = screen(0, 0);
        assert_eq!(seen(&hidden, None, Some(hidden.icon_at(1500, 1416))).3, 1392);
        assert_eq!(seen(&hidden, None, Some(hidden.icon_at(1500, 24))).1, 48);
        assert_eq!(seen(&hidden, None, Some(hidden.icon_at(1500, 600))).3, 1432);
        assert_eq!(seen(&hidden, None, None).3, 1432);
        // What was kept stays what it is when it's looked at again.
        for screen in [&top, &hidden, &screen(0, 58)] {
            for y in (0..1440).step_by(7) {
                let kept = screen.icon_at(1500, y);
                assert_eq!(screen.bar(kept.1).0, kept.1, "clicked at {y}");
            }
        }
        // A second screen to the left, half as fine and with a bar of its own.
        let whole = RECT { left: -1920, top: 200, right: 0, bottom: 1280 };
        let left = Screen { work: RECT { bottom: 1232, ..whole }, whole, gap: 8, room: 28, own: false };
        assert_eq!(seen(&left, None, Some(left.icon_at(-1915, 600))), (-1912, 1232 - 254, -1912 + 304, 1232));
    }

    #[test]
    fn at_the_mouse_it_stays_at_the_mouse_and_in_view() {
        let screen = screen(0, 58);
        let icon = Some((1658, 1382));
        assert_eq!(seen(&screen, Some((600, 300)), icon), (600, 300, 904, 554));
        assert_eq!(seen(&screen, Some((600, 1000)), icon), (600, 746, 904, 1000));
        for mouse in [(0, 0), (2559, 0), (0, 1439), (2559, 1439), (1280, 719)] {
            let (left, top, right, bottom) = seen(&screen, Some(mouse), None);
            assert!(left >= 8 && top >= 0 && right <= 2552 && bottom <= 1382, "{mouse:?}");
        }
    }

    /// The settings have no button for it, but a taskbar can still minimise them, and Windows + V then opens the history.
    #[test]
    fn the_popup_comes_back_after_the_settings_were_closed_while_minimised() {
        // It comes to the front, which other tests look at.
        let _one = ONE.lock().unwrap();
        // So small that `taskbar::is_open` takes no notice of it.
        let hwnd = unsafe { CreateWindowExW(0, wide("STATIC").as_ptr(), ptr::null(), WS_POPUP, 40, 40, 90, 60, ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null()) };
        if hwnd.is_null() {
            // No screen here.
            return;
        }
        let window = Window(hwnd as isize);
        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            ShowWindow(hwnd, SW_MINIMIZE);
            assert!(IsIconic(hwnd) != 0);
        }
        window.gather();
        window.show(false);
        assert!(window.visible() && unsafe { IsIconic(hwnd) } == 0);
        unsafe { DestroyWindow(hwnd) };
    }

    /// Windows that belong to another thread, as the popup does. They wait off to the side, and aren't shown yet.
    fn made_elsewhere(name: &str) -> Window {
        let class = wide(&format!("Popup test of {name} {}", std::process::id()));
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || unsafe {
            let mut kind: WNDCLASSW = std::mem::zeroed();
            kind.lpfnWndProc = Some(DefWindowProcW);
            kind.lpszClassName = class.as_ptr();
            RegisterClassW(&kind);
            let hwnd = CreateWindowExW(0, class.as_ptr(), ptr::null(), WS_POPUP, -10_000, -10_000, 50, 50, ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null());
            send.send(Window(hwnd as isize)).unwrap();
            let mut message: MSG = std::mem::zeroed();
            while GetMessageW(&mut message, ptr::null_mut(), 0, 0) > 0 {
                DispatchMessageW(&message);
            }
        });
        receive.recv().unwrap()
    }

    fn soon(what: impl Fn() -> bool) -> bool {
        (0..200).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            what()
        })
    }

    #[test]
    fn two_messages_in_a_row_both_wait_their_turn() {
        for title in ["one", "two"] {
            notify(Picture { size: 1, dots: vec![0; 4] }, title.into(), String::new());
        }
        // Without a bar, as here, none of them is shown.
        assert_eq!(MESSAGES.lock().unwrap().iter().map(|(_, title, _)| title.as_str()).collect::<Vec<_>>(), ["one", "two"]);
    }

    #[test]
    fn a_quiet_start_puts_the_popup_away_but_not_from_under_a_click() {
        let _one = ONE.lock().unwrap();
        let popup = made_elsewhere("starting");
        if popup.0 == 0 {
            // No screen here.
            return;
        }
        let shown = || unsafe { IsWindowVisible(popup.hwnd()) != 0 };
        unsafe { ShowWindow(popup.hwnd(), SW_SHOWNOACTIVATE) };
        popup.hide_once_drawn();
        assert!(soon(|| !shown()), "it has been drawn");
        // The icon was clicked, and the popup is on its way to the bar.
        watch();
        unsafe { ShowWindow(popup.hwnd(), SW_SHOWNOACTIVATE) };
        assert!(shown() && !popup.visible());
        popup.hide_once_drawn();
        std::thread::sleep(Duration::from_millis(400));
        assert!(shown(), "whoever clicked wants to see it");
        has_focus();
        popup.hide();
    }

    #[test]
    fn a_minimised_window_is_there_again_when_the_app_hears_it_should_close() {
        let _alone = crate::taskbar::SHOWING.lock();
        static MINIMISED: AtomicIsize = AtomicIsize::new(-1);
        unsafe extern "system" fn app(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            if message == WM_CLOSE {
                MINIMISED.store(unsafe { IsIconic(hwnd) } as isize, Relaxed);
                return 0;
            }
            unsafe { DefWindowProcW(hwnd, message, w, l) }
        }
        let _one = ONE.lock().unwrap();
        unsafe {
            let class = wide(&format!("Popup test of closing {}", std::process::id()));
            let mut kind: WNDCLASSW = std::mem::zeroed();
            kind.lpfnWndProc = Some(app);
            kind.lpszClassName = class.as_ptr();
            RegisterClassW(&kind);
            let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), ptr::null(), WS_POPUP, 10, 10, 50, 50, ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null());
            if hwnd.is_null() {
                // No screen here.
                return;
            }
            SetWindowSubclass(hwnd, Some(all_of_it), 1, 0);
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            ShowWindow(hwnd, SW_MINIMIZE);
            assert_ne!(IsIconic(hwnd), 0);
            SendMessageW(hwnd, WM_CLOSE, 0, 0);
            DestroyWindow(hwnd);
        }
        assert_eq!(MINIMISED.load(Relaxed), 0);
    }

    #[test]
    fn settings_that_are_bigger_than_the_screen_are_only_placed_once() {
        static PLACED: AtomicIsize = AtomicIsize::new(0);
        unsafe extern "system" fn count(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
            if message == WM_WINDOWPOSCHANGING {
                PLACED.fetch_add(1, Relaxed);
            }
            unsafe { DefSubclassProc(hwnd, message, w, l) }
        }
        let _one = ONE.lock().unwrap();
        // It's never shown.
        let hwnd = unsafe { CreateWindowExW(0, wide("STATIC").as_ptr(), ptr::null(), WS_POPUP, 40, 40, 90, 60, ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null()) };
        if hwnd.is_null() {
            // No screen here.
            return;
        }
        let window = Window(hwnd as isize);
        window.centre((20_000, 20_000));
        unsafe { SetWindowSubclass(hwnd, Some(count), 2, 0) };
        for _ in 0..5 {
            window.centre((20_000, 20_000));
        }
        assert_eq!(PLACED.load(Relaxed), 0);
        // Another size still counts.
        window.centre((300, 200));
        let mut now: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetWindowRect(hwnd, &mut now) };
        assert_eq!((now.right - now.left, now.bottom - now.top), (300, 200));
        unsafe { DestroyWindow(hwnd) };
        CENTRED.store(false, Relaxed);
    }

    /// Ends itself, as if the PC was shut down. What it's told last is written to a file.
    #[test]
    #[ignore = "only for the next one"]
    fn a_program_at_the_end() {
        let file = std::env::var_os("POPUP_TEST_LAST").unwrap();
        crate::ending::at_last(move || {
            let before = std::fs::read_to_string(&file).unwrap_or_default();
            std::fs::write(&file, before + "done").unwrap();
        });
        let hwnd = icon_window();
        // Called off, so it goes on.
        unsafe { tray_proc(hwnd, WM_QUERYENDSESSION, 0, 0) };
        unsafe { tray_proc(hwnd, WM_ENDSESSION, 0, 0) };
        std::fs::write(std::env::var_os("POPUP_TEST_LAST").unwrap(), "still there, ").unwrap();
        unsafe { tray_proc(hwnd, WM_ENDSESSION, 1, 0) };
        panic!("it went on");
    }

    #[test]
    fn shutting_down_the_pc_is_an_end_too() {
        let file = std::env::temp_dir().join(format!("popup-last-{}", std::process::id()));
        let ended = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "platform::tests::a_program_at_the_end"])
            .env("POPUP_TEST_LAST", &file)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        let said = std::fs::read_to_string(&file).unwrap();
        let _ = std::fs::remove_file(&file);
        assert_eq!((said.as_str(), ended.code()), ("still there, done", Some(0)));
    }

    /// The other program in the next test. It ends when that one says so, or is gone.
    #[test]
    #[ignore = "only for the next one"]
    fn another_program() {
        let window = made_elsewhere("another program");
        // To the front once and not twice: the next test goes on as soon as it's there.
        unsafe { SetWindowPos(window.hwnd(), ptr::null_mut(), 10, 10, 50, 50, SWP_SHOWWINDOW | SWP_NOACTIVATE) };
        window.front();
        let _ = std::io::stdin().read_line(&mut String::new());
    }

    /// The popup goes while it still has the keyboard, and the program before it should get what's typed next.
    #[test]
    fn putting_it_away_by_its_icon_gives_the_keyboard_back() {
        let _one = ONE.lock().unwrap();
        let popup = made_elsewhere("focus");
        if popup.0 == 0 {
            // No screen here.
            return;
        }
        let mut other = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "platform::tests::another_program"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let in_front = || {
            let mut process = 0;
            unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut process) };
            process
        };
        assert!(soon(|| in_front() == other.id()));
        unsafe { SetWindowPos(popup.hwnd(), ptr::null_mut(), 10, 10, 50, 50, SWP_SHOWWINDOW) };
        popup.front();
        // The popup itself, not just any window of this program.
        assert!(soon(|| unsafe { GetForegroundWindow() } == popup.hwnd()));
        clicked(&Shell { window: popup, tell: Box::new(|_| {}), taskbar_created: 0 }, false);
        let back = soon(|| in_front() == other.id());
        popup.gone();
        drop(other.stdin.take());
        other.wait().unwrap();
        assert!(back, "nobody else got it");
    }

    #[test]
    fn a_new_version_can_start_while_this_one_steps_aside() {
        call_it("PopupTestOfStarting");
        // While it's aside no icon is put on the bar, which other tests wait for.
        let _turns = (ONE.lock(), STARTING.lock());
        assert!(first_instance(true));
        assert!(!first_instance(true), "there's one");
        step_aside();
        assert!(is_aside());
        let new = unsafe { CreateMutexW(ptr::null(), 0, wide("Local\\PopupTestOfStarting.single-instance").as_ptr()) };
        assert_ne!(unsafe { GetLastError() }, ERROR_ALREADY_EXISTS, "it could still be told that there's another");
        // It didn't get far.
        unsafe { CloseHandle(new) };
        come_back(false);
        assert!(!is_aside() && !first_instance(true));
        unsafe { CloseHandle(ONLY.swap(0, Relaxed) as _) };
    }

    /// Both tests that are about being the only copy use the same name.
    static STARTING: Mutex<()> = Mutex::new(());

    #[test]
    fn a_start_while_the_last_copy_is_still_stopping_waits_for_it() {
        // A name of its own, or it would meet a real one.
        call_it("PopupTestOfStarting");
        let _turn = STARTING.lock();
        let old = unsafe { CreateMutexW(ptr::null(), 0, wide("Local\\PopupTestOfStarting.single-instance").as_ptr()) } as isize;
        assert!(!first_instance(true), "there is one, and a quiet start leaves it at that");
        let stopping = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            unsafe { CloseHandle(old as _) };
        });
        assert!(first_instance(false));
        stopping.join().unwrap();
        unsafe { CloseHandle(ONLY.swap(0, Relaxed) as _) };
    }

    #[test]
    fn a_popup_that_is_slow_to_draw_is_only_seen_once_it_has_its_size() {
        let start = Coming { asked: 1000, sized: None };
        assert!(start.waits(1090) && start.waits(2400) && !start.waits(2500), "for a while, but not for ever");
        let sized = Coming { sized: Some((1500, (360, 386))), ..start };
        assert!(sized.waits(1510) && !sized.waits(1520));

        const WHAT: &str = "POPUP_TEST_OF_COMING";
        if std::env::var_os(WHAT).is_none() {
            // It has an icon and timers of its own, so it's a program of its own.
            let _one = ONE.lock().unwrap();
            let this = "platform::tests::a_popup_that_is_slow_to_draw_is_only_seen_once_it_has_its_size";
            let done = std::process::Command::new(std::env::current_exe().unwrap()).args([this, "--exact"]).env(WHAT, "1").output().unwrap();
            assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stdout));
            return;
        }
        /// Draws only once, the moment it's shown, and then has nothing more to draw.
        static ONCE: AtomicBool = AtomicBool::new(false);
        unsafe extern "system" fn app(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            if message == WM_SHOWWINDOW && w != 0 && ONCE.swap(false, Relaxed) {
                Window(hwnd as isize).place(Some((360, 386)));
            }
            unsafe { DefWindowProcW(hwnd, message, w, l) }
        }
        /// Lets the window's thread answer for so long, or until this has been said.
        fn go_on(heard: &std::sync::mpsc::Receiver<Event>, until: Event, most: u64) -> bool {
            let since = std::time::Instant::now();
            while since.elapsed() < Duration::from_millis(most) {
                let mut message: MSG = unsafe { std::mem::zeroed() };
                while unsafe { PeekMessageW(&mut message, ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
                    unsafe { DispatchMessageW(&message) };
                }
                if heard.try_iter().any(|event| event == until) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            false
        }
        call_it("PopupTestOfComing");
        unsafe {
            let class = wide("Popup test of coming");
            let mut kind: WNDCLASSW = std::mem::zeroed();
            kind.lpfnWndProc = Some(app);
            kind.lpszClassName = class.as_ptr();
            RegisterClassW(&kind);
            let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), ptr::null(), WS_POPUP, -10_000, -10_000, 360, 292, ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null());
            let popup = Window(hwnd as isize);
            let high = || {
                let mut rect: RECT = std::mem::zeroed();
                GetWindowRect(hwnd, &mut rect);
                rect.bottom - rect.top
            };
            let (tell, heard) = std::sync::mpsc::channel();
            let tell = Mutex::new(tell);
            start_shell(popup, move |event| {
                let _ = tell.lock().unwrap().send(event);
            });
            PostMessageW(tray_window(), OPEN, 0, 0);
            assert!(!go_on(&heard, Event::Shown, 500), "the app hasn't drawn it yet");
            assert_eq!(high(), 292);
            popup.place(Some((360, 386)));
            // The other thread was still busy with the old size.
            SetWindowPos(hwnd, ptr::null_mut(), 0, 0, 360, 292, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            assert!(go_on(&heard, Event::Shown, 1000), "now it can be seen");
            assert_eq!(high(), 386, "all of it");

            // An app that never gives it a size isn't left out of sight.
            popup.hide();
            HIDDEN_AT.store(0, Relaxed);
            PostMessageW(tray_window(), OPEN, 0, 0);
            assert!(go_on(&heard, Event::Shown, 4000));

            // One that said it right away, before Windows was done showing it, was heard.
            popup.hide();
            HIDDEN_AT.store(0, Relaxed);
            ONCE.store(true, Relaxed);
            PostMessageW(tray_window(), OPEN, 0, 0);
            assert!(go_on(&heard, Event::Shown, 700), "it only says so once");

            // The menu can be had while the settings are open, also minimised.
            for how in [SW_SHOW, SW_MINIMIZE] {
                popup.spread();
                ShowWindow(hwnd, how);
                go_on(&heard, Event::Shown, 300);
                PostMessageW(tray_window(), TRAY, 0, WM_RBUTTONUP as LPARAM);
                assert!(go_on(&heard, Event::Shown, 4000));
                assert!(popup.visible() && IsIconic(hwnd) == 0 && MENU.load(Relaxed) && !SPREAD.load(Relaxed));
                popup.hide();
                HIDDEN_AT.store(0, Relaxed);
            }

            // The wheel brings open settings to the front, also minimised, and otherwise asks for them.
            for how in [SW_SHOW, SW_MINIMIZE] {
                popup.spread();
                ShowWindow(hwnd, how);
                go_on(&heard, Event::Shown, 300);
                PostMessageW(tray_window(), TRAY, 0, WM_MBUTTONUP as LPARAM);
                assert!(!go_on(&heard, Event::Middle, 300), "they're open");
                assert!(popup.visible() && IsIconic(hwnd) == 0 && SPREAD.load(Relaxed));
                popup.gather();
                PostMessageW(tray_window(), TRAY, 0, WM_MBUTTONUP as LPARAM);
                assert!(go_on(&heard, Event::Middle, 1000));
                assert!(!popup.visible(), "that's for the app to do");
            }
        }
    }

    /// The popup, without its shadow, of a line on this screen: left, top, right, bottom.
    fn at(screen: &Screen, line: Line, (wide, high): (i32, i32)) -> [i32; 4] {
        let aim = aimed(screen, Some(at_line(line, screen, high as f32 * taskbar::GAP / screen.gap as f32)), Some((1700, 1400)));
        let high = high.min(screen.free(&aim));
        let (x, y) = screen.put(&aim, (wide + 2 * screen.room, high + 2 * screen.room));
        let (left, top) = (x + screen.room, y + screen.room);
        [left, top, left + wide, top + high]
    }

    #[test]
    fn at_a_line_it_covers_neither_that_nor_the_bar() {
        // 100% and 150%, with a bar below, and a screen to the left of the main one.
        for (scale, start, wide, high) in [(2, 0, 2560, 1440), (3, 0, 2560, 1440), (2, -1920, 1920, 1080)] {
            let whole = RECT { left: start, top: 0, right: start + wide, bottom: high };
            let screen = Screen { work: RECT { bottom: high - 48, ..whole }, whole, gap: 4 * scale, room: 14 * scale, own: true };
            let size = (152 * scale, 200 * scale);
            for x in (start..start + wide).step_by(37) {
                for top in (0..high - 70).step_by(13) {
                    let line = Line { x, top, bottom: top + 20 };
                    let [left, up, right, down] = at(&screen, line, size);
                    assert!(left >= start && right <= start + wide && up >= 0 && down <= high - 48, "{line:?}: {:?}", [left, up, right, down]);
                    assert!(down == top - screen.gap || up == line.bottom + screen.gap, "{line:?}: {:?}", [left, up, right, down]);
                    // Over it whenever it fits there, and there it's never cut down.
                    let fits = top - 2 * screen.gap >= size.1;
                    assert_eq!(down < top, fits || top - screen.gap > high - 48 - line.bottom - screen.gap, "{line:?}");
                    assert!(!fits || down - up == size.1);
                }
            }
        }
        // Its words begin right over the cursor.
        let screen = Screen { work: RECT { left: 0, top: 0, right: 2560, bottom: 1392 }, whole: RECT { left: 0, top: 0, right: 2560, bottom: 1440 }, gap: 8, room: 28, own: true };
        assert_eq!(at(&screen, Line { x: 900, top: 1000, bottom: 1030 }, (304, 400)), [882, 592, 1186, 992]);
        // Without a line it's over its icon, as before.
        assert_eq!(aimed(&screen, None, Some((1700, 1384))), screen.aim(None, Some((1700, 1384))));
    }
}
