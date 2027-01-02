//! The clipboard of X11. Nothing lies there by itself: whoever copied something hands it out when it's asked for, and so does this.
//! One thread hears who's in front, that something was copied, and hands out what's from here. Reading has a line of its own.

use super::*;
use std::{
    collections::HashMap,
    os::fd::AsRawFd,
    sync::atomic::{AtomicBool, AtomicU64},
};
use x11rb::{
    COPY_DEPTH_FROM_PARENT,
    connection::{Connection, RequestConnection},
    protocol::{
        Event,
        res::{self, ConnectionExt as _},
        xfixes::{ConnectionExt as _, SelectionEventMask},
        xproto::{AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux, EventMask, PropMode, Property, SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent, WindowClass},
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

pub(super) struct Line { line: RustConnection, root: u32, window: u32, names: Mutex<HashMap<String, u32>> }

/// As much as goes in one piece.
const PIECE: usize = 256 << 10;

impl Line {
    pub fn new() -> Option<Self> {
        let (line, screen) = x11rb::connect(None).ok()?;
        let root = line.setup().roots[screen].root;
        let window = line.generate_id().ok()?;
        let how = CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        line.create_window(COPY_DEPTH_FROM_PARENT, window, root, -10, -10, 1, 1, 0, WindowClass::INPUT_OUTPUT, 0, &how).ok()?.check().ok()?;
        Some(Self { line, root, window, names: Mutex::default() })
    }

    fn atom(&self, name: &str) -> u32 {
        let mut names = lock(&self.names);
        if let Some(had) = names.get(name) {
            return *had;
        }
        let new = self.line.intern_atom(false, name.as_bytes()).ok().and_then(|asked| asked.reply().ok()).map_or(0, |it| it.atom);
        names.insert(name.to_owned(), new);
        new
    }

    fn numbers(&self, window: u32, name: &str) -> Vec<u32> {
        let asked = self.line.get_property(false, window, self.atom(name), AtomEnum::ANY, 0, 1024).ok().and_then(|asked| asked.reply().ok());
        asked.and_then(|found| found.value32().map(Iterator::collect)).unwrap_or_default()
    }

    /// The program a window belongs to. The screen knows that by itself, and some programs say so.
    fn process(&self, window: u32) -> Option<u32> {
        let spec = res::ClientIdSpec { client: window, mask: res::ClientIdMask::LOCAL_CLIENT_PID };
        let known = self.line.extension_information(res::X11_EXTENSION_NAME).ok().flatten().is_some();
        let asked = known.then(|| self.line.res_query_client_ids(&[spec]).ok()?.reply().ok()).flatten();
        asked.and_then(|all| all.ids.iter().find_map(|one| one.value.first().copied())).filter(|id| *id != 0).or_else(|| self.numbers(window, "_NET_WM_PID").first().copied())
    }

    fn who(&self, window: u32) -> Who {
        self.process(window).and_then(program).map_or(Who::Unknown, Who::App)
    }

    pub fn in_front(&self) -> Who {
        match self.numbers(self.root, "_NET_ACTIVE_WINDOW").first() {
            Some(window) if *window != 0 => self.who(*window),
            // Nothing from X11 is in front. On Wayland that's what most programs look like, and nobody tells who they are.
            _ if is_wayland() => Who::App(Source { name: "Another app".into(), path: "another app".into() }),
            _ => Who::Nobody,
        }
    }

    /// The windows that are open, each with its program.
    pub fn open(&self) -> Vec<Source> {
        self.numbers(self.root, "_NET_CLIENT_LIST").into_iter().filter(|window| {
            let kinds = self.numbers(*window, "_NET_WM_WINDOW_TYPE");
            !["_NET_WM_WINDOW_TYPE_DESKTOP", "_NET_WM_WINDOW_TYPE_DOCK"].iter().any(|kind| kinds.contains(&self.atom(kind))) && !self.numbers(*window, "_NET_WM_STATE").contains(&self.atom("_NET_WM_STATE_SKIP_TASKBAR"))
        }).filter_map(|window| program(self.process(window)?)).collect()
    }

    fn owner_window(&self) -> Option<u32> {
        Some(self.line.get_selection_owner(self.atom("CLIPBOARD")).ok()?.reply().ok()?.owner)
    }

    /// On Wayland the desktop passes on what others copied.
    fn is_passed_on(&self, owner: u32) -> bool {
        is_wayland() && matches!(self.who(owner), Who::App(source) if ["gnome-shell", "mutter", "kwin_wayland", "xwayland", "sway", "hyprland"].iter().any(|name| source.exe().to_lowercase().starts_with(name)))
    }

    pub fn owner(&self) -> Who {
        match self.owner_window() {
            None => Who::Unknown,
            Some(0) => Who::Nobody,
            Some(window) if self.is_passed_on(window) => Who::Nobody,
            Some(window) => match self.who(window) {
                Who::Unknown if self.has_left() => Who::Nobody,
                who => who,
            },
        }
    }

    /// Whoever copied has left, and a part of it stays behind to hand the copy out. Small programs for the terminal do that. Nobody knows who
    /// that part is, so whoever was in front counts, as it does for a program that doesn't say who it is.
    pub fn has_left(&self) -> bool {
        self.owner_window().filter(|window| *window != 0).and_then(|window| self.process(window)).is_some_and(|id| !Path::new(&format!("/proc/{id}")).exists())
    }

    /// Waits for something, for so long at most.
    fn wait<T>(&self, until: Instant, mut found: impl FnMut(Event) -> Option<T>) -> Option<T> {
        loop {
            match self.line.poll_for_event().ok()? {
                Some(event) => if let Some(found) = found(event) {
                    return Some(found);
                },
                None => {
                    let left = until.checked_duration_since(Instant::now())?;
                    let mut on = libc::pollfd { fd: self.line.stream().as_raw_fd(), events: libc::POLLIN, revents: 0 };
                    unsafe { libc::poll(&mut on, 1, left.as_millis().clamp(1, 1000) as i32) };
                }
            }
        }
    }

    /// Asks whoever copied for it in this way. `Err` if it's more than `most`.
    pub fn ask(&self, target: &str, most: usize) -> Result<Option<Zeroizing<Vec<u8>>>, ()> {
        let (own, target) = (self.atom("CLIPS"), self.atom(target));
        let patient = |long: u64| Instant::now() + Duration::from_millis(long);
        while let Ok(Some(_)) = self.line.poll_for_event() {}
        let _ = self.line.delete_property(self.window, own);
        let asked = self.line.convert_selection(self.window, self.atom("CLIPBOARD"), target, own, x11rb::CURRENT_TIME);
        if asked.is_err() || self.line.flush().is_err() {
            return Ok(None);
        }
        let given = self.wait(patient(1500), |event| match event {
            Event::SelectionNotify(it) if it.target == target => Some(it.property != x11rb::NONE),
            _ => None,
        });
        if given != Some(true) {
            return Ok(None);
        }
        let size = |property: u32| self.line.get_property(false, self.window, property, AtomEnum::ANY, 0, 0).ok()?.reply().ok();
        let take = |into: &mut Zeroizing<Vec<u8>>| -> Option<usize> {
            let mut many = 0;
            loop {
                let mut part = self.line.get_property(false, self.window, own, AtomEnum::ANY, (many / 4) as u32, (PIECE / 4) as u32).ok()?.reply().ok()?;
                many += part.value.len();
                into.extend_from_slice(&part.value);
                part.value.zeroize();
                if part.bytes_after == 0 || part.value_len == 0 {
                    return Some(many);
                }
            }
        };
        let Some(about) = size(own) else { return Ok(None) };
        let mut all = Zeroizing::new(Vec::new());
        if about.type_ != self.atom("INCR") {
            if about.bytes_after as usize > most {
                let _ = self.line.delete_property(self.window, own);
                return Err(());
            }
            all.reserve_exact(about.bytes_after as usize);
            let got = take(&mut all);
            let _ = self.line.delete_property(self.window, own);
            let _ = self.line.flush();
            return Ok(got.map(|_| all));
        }
        // In pieces: each comes once the one before it was taken away. Nothing in one of them is the end.
        loop {
            let _ = self.line.delete_property(self.window, own);
            let _ = self.line.flush();
            let came = self.wait(patient(3000), |event| matches!(event, Event::PropertyNotify(it) if it.atom == own && it.state == Property::NEW_VALUE).then_some(()));
            if came.is_none() {
                return Ok(None);
            }
            match take(&mut all) {
                Some(0) => break,
                Some(_) if all.len() <= most => {}
                Some(_) => return Err(()),
                None => return Ok(None),
            }
        }
        let _ = self.line.delete_property(self.window, own);
        let _ = self.line.flush();
        Ok(Some(all))
    }

    /// What it can be asked for as.
    pub fn targets(&self) -> Option<Vec<String>> {
        if self.owner_window()? == 0 {
            return Some(Vec::new());
        }
        let all = self.ask("TARGETS", 64 << 10).ok()??;
        let name = |four: &[u8]| {
            let number = u32::from_ne_bytes(four.try_into().ok()?);
            Some(String::from_utf8_lossy(&self.line.get_atom_name(number).ok()?.reply().ok()?.name).into_owned())
        };
        Some(all.chunks_exact(4).filter_map(name).collect())
    }
}

// ------------------------------------------------------------ handing out, and hearing of copies

/// What's from here, by what it can be asked for as.
pub(super) type Given = Vec<(&'static str, Zeroizing<Vec<u8>>)>;
static GIVEN: Mutex<Option<Arc<Given>>> = Mutex::new(None);
/// The line that hands it out.
static OUT: OnceLock<Arc<Line>> = OnceLock::new();
/// Goes up with every copy. And when the last one was, in milliseconds since this began.
pub(super) static COPIES: AtomicU32 = AtomicU32::new(0);
pub(super) static COPIED: AtomicU64 = AtomicU64::new(0);

/// Whether the last copy was heard of the Wayland way, and is asked for that way too.
pub(super) static BY_WAY: AtomicBool = AtomicBool::new(false);

fn heard(by_way: bool) {
    BY_WAY.store(by_way, Relaxed);
    COPIED.store(clock(), Relaxed);
    COPIES.fetch_add(1, Relaxed);
}

pub(super) fn clock() -> u64 {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    BEGAN.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Puts it there instead of whatever there was.
pub(super) fn give(all: Given) -> bool {
    let Some(out) = OUT.get() else { return false };
    let all = Arc::new(all);
    let before = COPIES.load(Relaxed);
    let went = if way::is_on() { way::give(all) } else {
        *lock(&GIVEN) = Some(all);
        popup::platform::board_is_from(out.window);
        out.line.set_selection_owner(out.window, out.atom("CLIPBOARD"), x11rb::CURRENT_TIME).is_ok() && out.line.flush().is_ok()
    };
    // Heard of like any other copy, and by then it's there.
    let until = Instant::now() + Duration::from_millis(500);
    while went && COPIES.load(Relaxed) == before && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(2));
    }
    went
}

/// A piece that someone takes bit by bit.
struct Slow { to: u32, property: u32, kind: u32, all: Arc<Given>, which: usize, at: usize, last: Instant }

fn answer(out: &Line, asks: &SelectionRequestEvent, slow: &mut Vec<Slow>) {
    let property = if asks.property == x11rb::NONE { asks.target } else { asks.property };
    let given = lock(&GIVEN).clone();
    let went = given.and_then(|all| {
        if asks.target == out.atom("TARGETS") {
            let kinds: Vec<u32> = all.iter().map(|(name, _)| out.atom(name)).chain([out.atom("TARGETS")]).collect();
            return out.line.change_property32(PropMode::REPLACE, asks.requestor, property, AtomEnum::ATOM, &kinds).ok().map(|_| ());
        }
        let which = all.iter().position(|(name, _)| out.atom(name) == asks.target)?;
        let bytes = &all[which].1;
        if bytes.len() <= PIECE {
            return out.line.change_property8(PropMode::REPLACE, asks.requestor, property, asks.target, bytes).ok().map(|_| ());
        }
        out.line.change_window_attributes(asks.requestor, &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE)).ok()?;
        out.line.change_property32(PropMode::REPLACE, asks.requestor, property, out.atom("INCR"), &[bytes.len() as u32]).ok()?;
        slow.push(Slow { to: asks.requestor, property, kind: asks.target, all: all.clone(), which, at: 0, last: Instant::now() });
        Some(())
    });
    let said = SelectionNotifyEvent { response_type: SELECTION_NOTIFY_EVENT, sequence: 0, time: asks.time, requestor: asks.requestor, selection: asks.selection, target: asks.target, property: if went.is_some() { property } else { x11rb::NONE } };
    let _ = out.line.send_event(false, asks.requestor, EventMask::NO_EVENT, said);
    let _ = out.line.flush();
}

/// Hears everything until the screen is gone. `came` for whoever is in front now, `copied` for every copy.
pub(super) fn live(ready: &SyncSender<bool>, came: impl Fn(Who), copied: Arc<dyn Fn() + Send + Sync>) {
    let begin = || {
        let out = Arc::new(Line::new()?);
        out.line.xfixes_query_version(5, 0).ok()?.reply().ok()?;
        out.line.xfixes_select_selection_input(out.window, out.atom("CLIPBOARD"), SelectionEventMask::SET_SELECTION_OWNER | SelectionEventMask::SELECTION_WINDOW_DESTROY | SelectionEventMask::SELECTION_CLIENT_CLOSE).ok()?.check().ok()?;
        out.line.change_window_attributes(out.root, &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE)).ok()?.check().ok()?;
        Some(out)
    };
    let Some(out) = begin() else {
        let _ = ready.send(false);
        return;
    };
    // Who's in front is asked over another line: an answer that's waited for on this one could come after a copy.
    let Some(look) = Line::new() else {
        let _ = ready.send(false);
        return;
    };
    let front = out.atom("_NET_ACTIVE_WINDOW");
    came(look.in_front());
    let _ = OUT.set(out.clone());
    let _ = ready.send(true);
    if is_wayland() {
        let copied = copied.clone();
        way::listen(move |_| {
            heard(true);
            copied();
        });
    }
    let mut slow: Vec<Slow> = Vec::new();
    while let Ok(event) = out.line.wait_for_event() {
        match event {
            Event::XfixesSelectionNotify(it) => {
                if it.owner != out.window {
                    *lock(&GIVEN) = None;
                }
                // What the desktop only passes on was heard of already.
                if it.owner != out.window && way::is_on() && look.is_passed_on(it.owner) {
                    continue;
                }
                heard(false);
                copied();
            }
            Event::PropertyNotify(it) if it.window == out.root && it.atom == front => came(look.in_front()),
            Event::PropertyNotify(it) if it.state == Property::DELETE => {
                slow.retain_mut(|one| {
                    if (one.to, one.property) != (it.window, it.atom) {
                        return one.last.elapsed() < Duration::from_secs(20);
                    }
                    let bytes = &one.all[one.which].1;
                    let part = &bytes[one.at..bytes.len().min(one.at + PIECE)];
                    let _ = out.line.change_property8(PropMode::REPLACE, one.to, one.property, one.kind, part);
                    one.at += part.len();
                    one.last = Instant::now();
                    !part.is_empty()
                });
                let _ = out.line.flush();
            }
            Event::SelectionRequest(asks) => answer(&out, &asks, &mut slow),
            _ => {}
        }
    }
}
