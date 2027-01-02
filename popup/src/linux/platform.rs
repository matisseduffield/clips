//! What this app hears and asks for on Linux. Nearly all of the work is in `desk`.

pub use crate::desk::*;
use std::{
    sync::atomic::Ordering::Relaxed,
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection,
    protocol::{
        xproto::{ClientMessageEvent, ConnectionExt as _, EventMask, KEY_PRESS_EVENT, KEY_RELEASE_EVENT, KeyButMask},
        xtest::ConnectionExt as _,
    },
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event { Opened { menu: bool, again: bool }, Keyed { again: bool }, Shown, Closed, Middle, Locked, Back, Due, Asked(usize) }

/// What the popup comes out of: the bar under it, one over it, or this dot of its own window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Origin { Below, Above, At(i32, i32) }

/// A line of text on the screen: where its cursor is, and what mustn't be covered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line { pub x: i32, pub top: i32, pub bottom: i32 }

/// Where the popup opens when it's opened by keys. No two programs here say in the same way where someone's typing, so that one is the
/// mouse's too, or with Wayland the icon's.
#[derive(Clone, Copy)]
pub enum Place { Icon, Mouse, Text(fn(isize) -> Option<Line>) }

pub fn open_by_keys_at(place: Place) {
    // With Wayland the mouse is only heard of while it's over an old kind of program: it may have been somewhere else for hours.
    let lost = std::env::var_os("WAYLAND_DISPLAY").is_some();
    AT_MOUSE.store(match place { Place::Icon => false, Place::Mouse => true, Place::Text(_) => !lost }, Relaxed);
}

/// On Linux the keys open it by themselves.
pub fn open_by_keys() {}

pub fn wish(high: f32) {
    WISH.store(high as u32, Relaxed);
}

/// Takes the keys that open it, or gives them back. False if another program has them.
pub fn take_keys(held: u32, key: u32, on: bool) -> bool {
    keys_open(true);
    set_all_keys(&[on.then_some((held, key))]).is_empty()
}

impl Window {
    pub fn origin(self) -> Origin {
        let spot = *SPOT.lock().unwrap();
        match (spot, self.corner()) {
            (Some(spot), Some(at)) => Origin::At(spot.0 - at.0, spot.1 - at.1),
            _ if hangs() => Origin::Above,
            _ => Origin::Below,
        }
    }
}

/// Another program's window that was in front.
#[derive(Clone, Copy)]
pub struct Front { window: u32 }

/// Whatever was in front when keys opened the popup. None if it was opened another way.
pub fn before() -> Option<Front> {
    Some(Front { window: WAS.load(Relaxed) }).filter(|front| front.window != 0)
}

pub fn hand_back(before: Option<Front>) {
    let Some((x, before)) = x().zip(before) else { return };
    if let Some(kind) = x.atom("_NET_ACTIVE_WINDOW") {
        let _ = x.line.send_event(false, x.root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, ClientMessageEvent::new(32, before.window, kind, [2, x11rb::CURRENT_TIME, 0, 0, 0]));
        let _ = x.line.flush();
    }
}

impl Front {
    /// For tests: nobody's.
    pub fn nobody() -> Self {
        Self { window: 0 }
    }

    /// In a terminal Ctrl and V alone mean something else.
    fn is_terminal(self, x: &X) -> bool {
        let class = x.line.get_property(false, self.window, x11rb::protocol::xproto::AtomEnum::WM_CLASS, x11rb::protocol::xproto::AtomEnum::ANY, 0, 64).ok().and_then(|asked| asked.reply().ok()).map(|found| String::from_utf8_lossy(&found.value).to_lowercase()).unwrap_or_default();
        ["term", "konsole", "kitty", "alacritty", "tilix", "ptyxis", "guake", "yakuake", "kgx", "ghostty", "gnome.console"].iter().any(|name| class.contains(name))
    }

    /// Presses Ctrl and V in it. Not if anything else is in front by then, or a key is held that would make it another shortcut. Shift
    /// may well be, after Shift + Enter, so that's waited for: up to 3 seconds, but only one for the window.
    pub fn paste(self) -> bool {
        let Some(x) = x().filter(|_| self.window != 0) else { return false };
        let in_front = || x.in_front() == Some(self.window);
        let held = || {
            let busy = [KeyButMask::CONTROL, KeyButMask::SHIFT, KeyButMask::MOD1, KeyButMask::MOD4].map(u16::from).iter().sum::<u16>();
            x.line.query_pointer(x.root).ok().and_then(|asked| asked.reply().ok()).is_none_or(|now| u16::from(now.mask) & busy != 0)
        };
        let began = Instant::now();
        loop {
            let gone = began.elapsed();
            if gone > Duration::from_secs(3) || gone > Duration::from_secs(1) && !in_front() {
                return false;
            }
            if in_front() && !held() {
                // It has to find out itself which of its boxes has the keyboard.
                std::thread::sleep(Duration::from_millis(60));
                if in_front() && !held() {
                    let mut keys = vec![0xFFE3];
                    if self.is_terminal(x) {
                        keys.push(0xFFE1);
                    }
                    keys.push(0x76);
                    let Some(codes) = keys.into_iter().map(|sign| x.key_for(sign)).collect::<Option<Vec<u8>>>() else { return false };
                    let press = |what: u8, code: u8| _ = x.line.xtest_fake_input(what, code, x11rb::CURRENT_TIME, x.root, 0, 0, 0);
                    codes.iter().for_each(|code| press(KEY_PRESS_EVENT, *code));
                    codes.iter().rev().for_each(|code| press(KEY_RELEASE_EVENT, *code));
                    return x.line.flush().is_ok();
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }
}

fn heard(what: Heard) -> Option<Event> {
    Some(match what {
        Heard::Opened { menu } => Event::Opened { menu, again: LEAVING.swap(false, Relaxed) },
        // Started once more: most likely by a key that the desktop has for it.
        Heard::Again | Heard::Keys(_) => Event::Keyed { again: LEAVING.swap(false, Relaxed) },
        Heard::Shown => Event::Shown,
        Heard::Closed | Heard::Beside => Event::Closed,
        Heard::Middle => Event::Middle,
        Heard::Locked => Event::Locked,
        Heard::Back => Event::Back,
        Heard::Due => Event::Due,
        Heard::Refused(_) | Heard::Quit | Heard::Twice | Heard::Big => return None,
    })
}

pub fn start_shell(window: Window, tell: impl Fn(Event) + Send + Sync + 'static) {
    FADES.store(true, Relaxed);
    when_told({
        let tell = std::sync::Arc::new(tell);
        let other = tell.clone();
        start(window, move |what| _ = heard(what).map(&*other));
        move |word| _ = word.parse().ok().map(|what| tell(Event::Asked(what)))
    });
}

/// Hands `Event::Asked` to the copy that's running. False if there's none.
pub fn tell_other(what: usize) -> bool {
    tell_word(&what.to_string())
}
