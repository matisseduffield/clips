//! Windows + V.
//!
//! Windows keeps these keys for its own list of copies, and only gives them away to programs that see them first. So while the switch
//! in the settings is on, and only then, Clips asks Windows to be shown every key before anyone else gets it. What it does with that
//! is all in this file: if the key isn't V, it's passed on without another look. If it is, the only question is whether the Windows key
//! is held. Nothing is written down, counted, stored or sent anywhere, and no Windows setting is changed: when Clips ends or the
//! switch goes off, the keys are Windows' own again.
//!
//! It can't work while a program that runs as administrator is in front, as Windows shows its keys to nobody. Then Windows' own list opens.

use std::{
    cell::RefCell,
    ptr,
    sync::{Mutex, mpsc},
    thread::JoinHandle,
};
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, WPARAM},
    System::{LibraryLoader::GetModuleHandleW, Threading::*},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

/// What happens to a key.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    /// It goes on to whoever it's for.
    Pass,
    /// Nobody else gets it.
    Keep,
    /// The same, and Clips opens.
    Open,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Held {
    #[default]
    No,
    /// It was pressed along with the Windows key, so nobody else knows that it's down. With the time it was last heard of.
    Ours(u32),
    Theirs(u32),
}

/// What's known about V, and nothing else.
#[derive(Debug)]
pub struct Keys {
    held: Held,
    /// How long after a press it may be pressed again by itself for the first time, in milliseconds.
    first: u32,
    /// The same from then on, and whether that has begun.
    repeating: bool,
}

/// The longest that Windows can be set to wait before a held key repeats, and between two repeats after that, with something to
/// spare. After more than that its release was missed, and this is another press. That happens: other programs that look at keys can
/// keep the release of V to themselves.
const LONGEST: u32 = 1100;
const BETWEEN: u32 = 450;

impl Default for Keys {
    fn default() -> Self {
        Self::new(LONGEST)
    }
}

impl Keys {
    pub fn new(first: u32) -> Self {
        Self { held: Held::No, first: first.min(LONGEST), repeating: false }
    }

    /// V went down or up at this time in milliseconds. `made` says that a program pressed it. `windows` tells whether the Windows
    /// key is held, and is only asked if it matters.
    pub fn v(&mut self, down: bool, time: u32, made: bool, windows: impl Fn() -> bool) -> Answer {
        if !down {
            self.repeating = false;
            return if matches!(std::mem::take(&mut self.held), Held::Ours(_)) { Answer::Keep } else { Answer::Pass };
        }
        let most = if self.repeating { BETWEEN } else { self.first };
        let again = |last: u32| time.wrapping_sub(last) <= most;
        match self.held {
            // A program doesn't hold a key, so without the Windows key that's a new one, such as a paste.
            Held::Ours(last) if again(last) && !(made && !windows()) => {
                (self.held, self.repeating) = (Held::Ours(time), true);
                Answer::Keep
            }
            Held::Theirs(last) if again(last) => {
                (self.held, self.repeating) = (Held::Theirs(time), true);
                Answer::Pass
            }
            _ if windows() => {
                (self.held, self.repeating) = (Held::Ours(time), false);
                Answer::Open
            }
            _ => {
                (self.held, self.repeating) = (Held::Theirs(time), false);
                Answer::Pass
            }
        }
    }
}

/// How often Clips has pressed the key that nobody has and hasn't heard of it yet. Others press that key too: Smooth, and most programs
/// that change what keys do, each time the Windows key is let go, so that the Start menu stays shut. It only means Windows + V if Clips
/// has just seen a V.
#[derive(Debug, Default, PartialEq)]
pub struct Expected(u32);

impl Expected {
    pub fn pressed(&mut self) {
        self.0 += 1;
    }

    /// Windows says that it was pressed. Whether that was on Clips' account.
    pub fn came(&mut self) -> bool {
        let ours = self.0 > 0;
        self.0 = self.0.saturating_sub(1);
        ours
    }

    /// It has been too long. Whether there was still one to come.
    pub fn over(&mut self) -> bool {
        std::mem::take(&mut self.0) > 0
    }

    pub fn none(&self) -> bool {
        self.0 == 0
    }
}

/// How long Windows waits before a held key repeats: a quarter of a second up to a whole one, and a little to spare.
fn first_repeat() -> u32 {
    let mut step = 3u32;
    unsafe { SystemParametersInfoW(SPI_GETKEYBOARDDELAY, 0, (&raw mut step).cast(), 0) };
    250 * (step.min(3) + 1) + 100
}

/// On keys that come from here, so that they're let through.
const OWN: usize = popup::platform::OWN_KEY;
/// A key that no keyboard has and that does nothing.
const NOBODY: u16 = 0xE8;
/// The names of what's been asked for: Windows and V, then Windows and that key, with any of Alt, Ctrl and Shift.
const PLAIN: i32 = 1;
const ASIDE: i32 = 2;
/// How long to wait for Windows to say so, in milliseconds. It doesn't if the Windows key was let go just before.
const PATIENCE: u32 = 250;
const GO: u32 = WM_APP;
const AGAIN: u32 = WM_APP + 1;

thread_local! {
    static KEYS: RefCell<Keys> = RefCell::default();
}

/// Sees every key before anyone else, and gives an answer at once.
unsafe extern "system" fn seen(code: i32, message: WPARAM, event: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            let key = &*(event as *const KBDLLHOOKSTRUCT);
            if key.vkCode == u32::from(VK_V) && key.dwExtraInfo != OWN {
                let held = || [VK_LWIN, VK_RWIN].iter().any(|key| GetAsyncKeyState(i32::from(*key)) < 0);
                let answer = KEYS.with_borrow_mut(|keys| keys.v(matches!(message as u32, WM_KEYDOWN | WM_SYSKEYDOWN), key.time, key.flags & LLKHF_INJECTED != 0, held));
                if answer == Answer::Open {
                    // The rest happens once the key has been answered for.
                    PostThreadMessageW(GetCurrentThreadId(), GO, 0, 0);
                }
                if answer != Answer::Pass {
                    return 1;
                }
            } else if key.vkCode == u32::from(NOBODY) && key.dwExtraInfo != OWN && message as u32 == WM_KEYDOWN {
                // Another program listens to the Windows key, and may have been asked before Clips. Not the next time.
                PostThreadMessageW(GetCurrentThreadId(), AGAIN, 0, 0);
            }
        }
        CallNextHookEx(ptr::null_mut(), code, message, event)
    }
}

fn press(key: u16) {
    let of = |flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: OWN } } };
    let both = [of(0), of(KEYEVENTF_KEYUP)];
    unsafe { SendInput(2, both.as_ptr(), size_of::<INPUT>() as i32) };
}

/// Asks to be told when the key that nobody has is pressed along with the Windows key. Only while Clips is about to press it: at any
/// other time it's someone else's. All or none.
fn expect(on: bool) -> bool {
    let all = |id: u32| ASIDE + id as i32;
    let took = !on || (0..8u32).all(|held| unsafe { RegisterHotKey(ptr::null_mut(), all(held), MOD_WIN | MOD_NOREPEAT | held, u32::from(NOBODY)) } != 0);
    if !on || !took {
        (0..8).for_each(|held| _ = unsafe { UnregisterHotKey(ptr::null_mut(), all(held)) });
    }
    on && took
}

/// The thread that has the keys, and what ends it.
static RUNNING: Mutex<Option<(u32, JoinHandle<()>)>> = Mutex::new(None);

/// What's held and the key, as Windows numbers them. Which ones can only be chosen on Linux: here they're always Windows + V.
pub type Combo = (u32, u32);

pub fn wanted(_: Option<Combo>) -> Combo {
    (8, u32::from(VK_V))
}

/// If an answer ever took too long, as it may while the PC wakes up, Windows has stopped asking without a word. This makes it ask again.
pub fn again() {
    if let Some((id, _)) = &*RUNNING.lock().unwrap() {
        unsafe { PostThreadMessageW(*id, AGAIN, 0, 0) };
    }
}

/// Takes the keys or gives them back. False if Windows won't let Clips have them. `open` is called for every press.
pub fn set(on: bool, open: fn()) -> bool {
    let mut running = RUNNING.lock().unwrap();
    if on == running.is_some() {
        return true;
    }
    if let Some((id, thread)) = running.take() {
        unsafe { PostThreadMessageW(id, WM_QUIT, 0, 0) };
        let _ = thread.join();
        return true;
    }
    let (send, receive) = mpsc::channel();
    let thread = std::thread::spawn(move || unsafe {
        let mut message: MSG = std::mem::zeroed();
        // Gives the thread its queue, without which nothing can be posted to it.
        PeekMessageW(&mut message, ptr::null_mut(), 0, 0, PM_NOREMOVE);
        KEYS.set(Keys::new(first_repeat()));
        let listen = || {
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(seen), GetModuleHandleW(ptr::null()), 0)
        };
        let mut hook = if RegisterHotKey(ptr::null_mut(), PLAIN, MOD_WIN | MOD_NOREPEAT, u32::from(VK_V)) != 0 {
            None
        } else {
            // Windows waits for the answer before anything else gets the key, so this goes before other work.
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            Some(listen())
        };
        if hook.is_some_and(|hook| hook.is_null()) {
            let _ = send.send(None);
            return;
        }
        // Pressing the key that nobody has does three things. The Windows key wasn't pressed alone, so the Start menu stays shut when
        // it's let go. Windows tells Clips that its keys were pressed, and only then lets it come to the front. And it says whether
        // Ctrl, Alt or Shift is held too: those are other shortcuts, and they get their V back.
        let (mut expected, mut alone, mut timer) = (Expected::default(), true, 0);
        let _ = send.send(Some(GetCurrentThreadId()));
        while GetMessageW(&mut message, ptr::null_mut(), 0, 0) > 0 {
            match message.message {
                GO => {
                    alone = [VK_CONTROL, VK_SHIFT, VK_MENU].iter().all(|key| GetAsyncKeyState(i32::from(*key)) >= 0);
                    if !expected.none() || expect(true) {
                        expected.pressed();
                        timer = SetTimer(ptr::null_mut(), timer, PATIENCE, None);
                        press(NOBODY);
                    } else {
                        press(NOBODY);
                        open();
                    }
                }
                AGAIN if let Some(old) = hook => {
                    let new = listen();
                    if !new.is_null() {
                        UnhookWindowsHookEx(old);
                        hook = Some(new);
                    }
                }
                WM_HOTKEY if message.wParam as i32 == PLAIN => open(),
                WM_HOTKEY if expected.came() => {
                    if message.wParam as i32 == ASIDE {
                        open();
                    } else {
                        press(VK_V);
                    }
                    if expected.none() {
                        expect(false);
                        KillTimer(ptr::null_mut(), timer);
                    }
                }
                WM_TIMER => {
                    KillTimer(ptr::null_mut(), timer);
                    if expected.over() {
                        expect(false);
                        // The Windows key was let go before Windows could say so. With another key held it may have been another shortcut.
                        if alone {
                            open();
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(hook) = hook {
            UnhookWindowsHookEx(hook);
        }
        UnregisterHotKey(ptr::null_mut(), PLAIN);
        expect(false);
    });
    match receive.recv() {
        Ok(Some(id)) => {
            *running = Some((id, thread));
            true
        }
        _ => {
            let _ = thread.join();
            false
        }
    }
}
