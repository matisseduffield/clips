//! Pieces of what was copied that are left lying in memory that's given back. On its own, as it watches every piece that is.
mod common;

use clips::{
    board::{Format, Memory, Raw, Rules, Who, take},
    keeper::{Keeper, New},
    shapes,
};
use common::{Folder, Pretend, app};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};

/// Long enough that growing towards it takes a few steps.
const MARK: &str = "xylophone-marmalade";
static LEFT: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static WATCHED: Cell<bool> = const { Cell::new(false) };
}

struct Watch;

unsafe impl GlobalAlloc for Watch {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe { System.alloc_zeroed(layout) }
    }

    // Growing goes through this one as well.
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        if WATCHED.try_with(Cell::get).unwrap_or(false) {
            let bytes = unsafe { std::slice::from_raw_parts(at, layout.size()) };
            let (plain, wide) = (&MARK.as_bytes()[..8], MARK.as_bytes()[..8].iter().flat_map(|b| [*b, 0]));
            let mut both = [0; 16];
            both.iter_mut().zip(wide).for_each(|(to, from)| *to = from);
            if bytes.windows(8).any(|part| part == plain) || bytes.windows(16).any(|part| part == both) {
                LEFT.fetch_add(1, Relaxed);
            }
        }
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static MEMORY: Watch = Watch;

fn left<T>(act: impl FnOnce() -> T) -> (usize, T) {
    let before = LEFT.load(Relaxed);
    WATCHED.set(true);
    let made = act();
    WATCHED.set(false);
    (LEFT.load(Relaxed) - before, made)
}

// One test, as they'd count each other's.
#[test]
fn text_that_is_deleted_is_not_left_behind() {
    assert_eq!(left(|| drop(MARK.to_owned())).0, 1, "it does see it");
    let words = format!("  {} ", MARK.repeat(40));
    let board = Memory::default();
    board.0.lock().unwrap().all = vec![(Format::Text, shapes::text_bytes(&words).to_vec())];
    let read = |trim| {
        let (mut board, rules) = (board.clone(), Rules { trim, ..Default::default() });
        let (pieces, taken) = left(|| take(&mut board, &rules, &[Who::App(app("Notes"))], "clips.exe").unwrap());
        assert_eq!(pieces, 0, "reading it, trimmed: {trim}");
        let Raw::Text(text) = taken.raw else { panic!() };
        text
    };
    read(false);
    let folder = Folder::new();
    let mut keeper = Keeper::open(&folder.0, Box::new(Pretend(1))).map_err(|(why, _)| why).unwrap();
    let (first, again) = (read(true), read(true));
    let (pieces, id) = left(|| keeper.add(New::Text(first), app("Notes"), 5).unwrap());
    assert_eq!(pieces, 0, "keeping it");
    assert_eq!(left(|| keeper.add(New::Text(again), app("Notes"), 6).unwrap()), (0, id.clone()), "a repeat");
    assert_eq!(left(|| keeper.delete(&id, 7).unwrap()).0, 0, "deleting it");
}
