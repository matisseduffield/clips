//! The clipboard on Wayland, where the desktop lets a clipboard program have it: KDE, Sway, Hyprland and others, not Gnome. Gnome passes
//! every copy on to X11 and needs none of this. KDE does that only while a window of X11 is in front, which would miss most of them.

use super::{OURS, line::Given, lock};
use std::{
    fs::File,
    io::{ErrorKind, Read, Write},
    os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd},
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering::Relaxed}},
    time::{Duration, Instant},
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, event_created_child, globals::{GlobalListContents, registry_queue_init}, protocol::{wl_registry::WlRegistry, wl_seat::WlSeat}};
use wayland_protocols::ext::data_control::v1::client as ext;
use wayland_protocols_wlr::data_control::v1::client as wlr;
use zeroize::Zeroizing;

use ext::{ext_data_control_device_v1::{self as ext_device, ExtDataControlDeviceV1}, ext_data_control_manager_v1::ExtDataControlManagerV1, ext_data_control_offer_v1::{self as ext_offer, ExtDataControlOfferV1}, ext_data_control_source_v1::{self as ext_source, ExtDataControlSourceV1}};
use wlr::{zwlr_data_control_device_v1::{self as wlr_device, ZwlrDataControlDeviceV1}, zwlr_data_control_manager_v1::ZwlrDataControlManagerV1, zwlr_data_control_offer_v1::{self as wlr_offer, ZwlrDataControlOfferV1}, zwlr_data_control_source_v1::{self as wlr_source, ZwlrDataControlSourceV1}};

/// What someone copied, and what it can be had as.
enum Offer { Wlr(ZwlrDataControlOfferV1), Ext(ExtDataControlOfferV1) }

impl Offer {
    fn receive(&self, name: String, into: BorrowedFd<'_>) {
        match self { Self::Wlr(it) => it.receive(name, into), Self::Ext(it) => it.receive(name, into) }
    }
}

impl Drop for Offer {
    fn drop(&mut self) {
        match self { Self::Wlr(it) => it.destroy(), Self::Ext(it) => it.destroy() }
    }
}

enum Desk { Wlr(ZwlrDataControlManagerV1, ZwlrDataControlDeviceV1), Ext(ExtDataControlManagerV1, ExtDataControlDeviceV1) }

struct Out { line: Connection, queue: QueueHandle<State>, desk: Desk }

/// What's there now. One that was taken away is nothing.
static NOW: Mutex<Option<(Offer, Vec<String>)>> = Mutex::new(None);
static OUT: Mutex<Option<Out>> = Mutex::new(None);
static ON: AtomicBool = AtomicBool::new(false);

struct State {
    /// Offers come before anyone says which of them it is.
    fresh: Vec<(Offer, Vec<String>)>,
    ready: bool,
    copied: Box<dyn Fn() + Send>,
}

impl State {
    fn names(&mut self, is: impl Fn(&Offer) -> bool, name: String) {
        if let Some((_, names)) = self.fresh.iter_mut().find(|(offer, _)| is(offer)) {
            names.push(name);
        }
    }

    /// The clipboard is this now. Whatever else was offered is the other one, which only marking things fills.
    fn chosen(&mut self, is: impl Fn(&Offer) -> bool) {
        let now = self.fresh.iter().position(|(offer, _)| is(offer)).map(|at| self.fresh.swap_remove(at));
        *lock(&NOW) = now;
        if self.ready {
            (self.copied)();
        }
    }

    fn other(&mut self, is: impl Fn(&Offer) -> bool) {
        self.fresh.retain(|(offer, _)| !is(offer));
    }
}

/// Whether the clipboard is had this way.
pub fn is_on() -> bool {
    ON.load(Relaxed)
}

/// What the last copy can be asked for as.
pub fn names() -> Vec<String> {
    lock(&NOW).as_ref().map(|(_, names)| names.clone()).unwrap_or_default()
}

fn wait(file: &impl AsRawFd, what: i16, until: Instant) -> bool {
    let left = until.saturating_duration_since(Instant::now()).as_millis().min(60_000) as i32;
    let mut on = libc::pollfd { fd: file.as_raw_fd(), events: what, revents: 0 };
    left > 0 && unsafe { libc::poll(&mut on, 1, left) } > 0
}

/// Asks whoever copied for it in this way. `Err` if it's more than `most`.
pub fn ask(name: &str, most: usize) -> Result<Option<Zeroizing<Vec<u8>>>, ()> {
    let mut ends = [0; 2];
    if unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Ok(None);
    }
    let (mut from, into) = unsafe { (File::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1])) };
    {
        let now = lock(&NOW);
        let Some((offer, _)) = &*now else { return Ok(None) };
        offer.receive(name.to_owned(), into.as_fd());
        if lock(&OUT).as_ref().is_none_or(|out| out.line.flush().is_err()) {
            return Ok(None);
        }
    }
    drop(into);
    let mut all = Zeroizing::new(Vec::new());
    let mut part = Zeroizing::new(vec![0; 64 << 10]);
    loop {
        // Nobody has to hurry, but one that says nothing at all isn't waited for.
        if !wait(&from, libc::POLLIN, Instant::now() + Duration::from_millis(if all.is_empty() { 1500 } else { 3000 })) {
            return Ok(None);
        }
        match from.read(&mut part) {
            Ok(0) => return Ok(Some(all)),
            Ok(many) if all.len() + many > most => return Err(()),
            Ok(many) => {
                // Growing leaves the old room behind as it was, so it's wiped.
                if all.capacity() < all.len() + many {
                    let mut more = Zeroizing::new(Vec::with_capacity((2 * all.capacity()).max(all.len() + many)));
                    more.extend_from_slice(&all);
                    all = more;
                }
                all.extend_from_slice(&part[..many]);
            }
            Err(why) if why.kind() == ErrorKind::Interrupted => {}
            Err(_) => return Ok(None),
        }
    }
}

/// Puts it there instead of whatever there was.
pub fn give(all: Arc<Given>) -> bool {
    let out = lock(&OUT);
    let Some(Out { line, queue, desk }) = &*out else { return false };
    let names: Vec<String> = all.iter().map(|(name, _)| (*name).to_owned()).collect();
    match desk {
        Desk::Wlr(manager, device) => {
            let source = manager.create_data_source(queue, all);
            names.into_iter().for_each(|name| source.offer(name));
            device.set_selection(Some(&source));
        }
        Desk::Ext(manager, device) => {
            let source = manager.create_data_source(queue, all);
            names.into_iter().for_each(|name| source.offer(name));
            device.set_selection(Some(&source));
        }
    }
    line.flush().is_ok()
}

/// Hands it to whoever asked, who may be slow.
fn hand(all: &Arc<Given>, name: String, into: OwnedFd) {
    let all = all.clone();
    std::thread::spawn(move || {
        let Some((_, bytes)) = all.iter().find(|(had, _)| *had == name) else { return };
        let (mut into, mut left) = (File::from(into), &bytes[..]);
        while !left.is_empty() && wait(&into, libc::POLLOUT, Instant::now() + Duration::from_secs(20)) {
            match into.write(&left[..left.len().min(4096)]) {
                Ok(0) => return,
                Ok(many) => left = &left[many..],
                Err(why) if matches!(why.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock) => {}
                Err(_) => return,
            }
        }
    });
}

/// Hears of every copy from now on, if the desktop lets it. `copied` is told whether it's from here.
pub fn listen(copied: impl Fn(bool) + Send + 'static) -> bool {
    let begin = || {
        let line = Connection::connect_to_env().ok()?;
        let (globals, queue) = registry_queue_init::<State>(&line).ok()?;
        let handle = queue.handle();
        let seat: WlSeat = globals.bind(&handle, 1..=1, ()).ok()?;
        let desk = match globals.bind::<ExtDataControlManagerV1, _, _>(&handle, 1..=1, ()) {
            Ok(manager) => { let device = manager.get_data_device(&seat, &handle, ()); Desk::Ext(manager, device) }
            Err(_) => { let manager = globals.bind::<ZwlrDataControlManagerV1, _, _>(&handle, 1..=2, ()).ok()?; let device = manager.get_data_device(&seat, &handle, ()); Desk::Wlr(manager, device) }
        };
        Some((Out { line, queue: handle, desk }, queue))
    };
    let Some((out, mut queue)) = begin() else { return false };
    *lock(&OUT) = Some(out);
    let ours = || names().iter().any(|name| name == OURS);
    let mut state = State { fresh: Vec::new(), ready: false, copied: Box::new(move || copied(ours())) };
    // What was copied before this began comes first, and is nothing new.
    if queue.roundtrip(&mut state).is_err() || queue.roundtrip(&mut state).is_err() {
        forget();
        return false;
    }
    state.ready = true;
    ON.store(true, Relaxed);
    std::thread::spawn(move || {
        live(&mut queue, &mut state);
        forget();
    });
    true
}

fn live(queue: &mut EventQueue<State>, state: &mut State) {
    while queue.blocking_dispatch(state).is_ok() {
        // The device is gone: another program isn't let any more, or the seat went.
        if !ON.load(Relaxed) {
            return;
        }
    }
}

fn forget() {
    ON.store(false, Relaxed);
    *lock(&NOW) = None;
    *lock(&OUT) = None;
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

macro_rules! silent { ($($what:ty),*) => { $(impl Dispatch<$what, ()> for State {
    fn event(_: &mut Self, _: &$what, _: <$what as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
})* } }
silent!(WlSeat, ZwlrDataControlManagerV1, ExtDataControlManagerV1);

/// Both ways are the same but for their names.
macro_rules! heard { ($kind:ident, $device:ty, $devices:ident, $offer:ty, $offers:ident, $source:ty, $sources:ident) => {
    impl Dispatch<$device, ()> for State {
        fn event(state: &mut Self, _: &$device, event: $devices::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
            let same = |id: Option<$offer>| move |offer: &Offer| matches!((offer, &id), (Offer::$kind(it), Some(id)) if it == id);
            match event {
                $devices::Event::DataOffer { id } => state.fresh.push((Offer::$kind(id), Vec::new())),
                $devices::Event::Selection { id } => state.chosen(same(id)),
                $devices::Event::PrimarySelection { id } => state.other(same(id)),
                $devices::Event::Finished => ON.store(false, Relaxed),
                _ => {}
            }
        }
        event_created_child!(State, $device, [$devices::EVT_DATA_OFFER_OPCODE => ($offer, ())]);
    }
    impl Dispatch<$offer, ()> for State {
        fn event(state: &mut Self, offer: &$offer, event: $offers::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
            if let $offers::Event::Offer { mime_type } = event {
                state.names(|one| matches!(one, Offer::$kind(it) if it == offer), mime_type);
            }
        }
    }
    impl Dispatch<$source, Arc<Given>> for State {
        fn event(_: &mut Self, source: &$source, event: $sources::Event, all: &Arc<Given>, _: &Connection, _: &QueueHandle<Self>) {
            match event {
                $sources::Event::Send { mime_type, fd } => hand(all, mime_type, fd),
                $sources::Event::Cancelled => source.destroy(),
                _ => {}
            }
        }
    }
} }
heard!(Wlr, ZwlrDataControlDeviceV1, wlr_device, ZwlrDataControlOfferV1, wlr_offer, ZwlrDataControlSourceV1, wlr_source);
heard!(Ext, ExtDataControlDeviceV1, ext_device, ExtDataControlOfferV1, ext_offer, ExtDataControlSourceV1, ext_source);
