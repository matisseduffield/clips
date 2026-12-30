//! Where someone is typing, so that Windows + V can open right there.
//!
//! Only the place is asked for, never what's written there, and only at the moment the keys are pressed. Every program has its own way of
//! saying where its text cursor is, so there are three questions, the cheapest first. Some programs take their time or never answer, so it's
//! all asked on a thread of its own, and after a moment the popup opens without knowing.

use popup::platform::Line;
use std::{
    ptr,
    sync::{atomic::{AtomicBool, Ordering::Relaxed}, mpsc},
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::Gdi::ClientToScreen,
        System::{Com::*, Variant::VARIANT},
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
    core::Interface,
};

/// Longer than nearly every program needs, and too short to be felt.
const PATIENCE: Duration = Duration::from_millis(200);

/// Someone who never answered is still being waited for. Until that's over nobody else is asked, so there's never more than one thread.
static ASKING: AtomicBool = AtomicBool::new(false);

struct Asking;

impl Drop for Asking {
    fn drop(&mut self) {
        ASKING.store(false, Relaxed);
    }
}

/// The line that's being typed on in this window, which is in front. None if nobody's typing there, or it won't say.
pub fn find(window: isize) -> Option<Line> {
    within(PATIENCE, move || look(HWND(window as _)))
}

fn within(patience: Duration, ask: impl FnOnce() -> Option<Line> + Send + 'static) -> Option<Line> {
    if ASKING.swap(true, Relaxed) {
        return None;
    }
    let asking = Asking;
    let (send, receive) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .spawn(move || {
            let found = ask();
            drop(asking);
            let _ = send.send(found);
        })
        .ok()?;
    receive.recv_timeout(patience).ok().flatten()
}

/// What a program said about its text cursor.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Said {
    At(RECT),
    /// Something else in it has the keyboard, such as a button.
    Nowhere,
    Nothing,
}

fn look(window: HWND) -> Option<Line> {
    let ours = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let found = ask(window);
    if ours {
        unsafe { CoUninitialize() };
    }
    found
}

fn ask(window: HWND) -> Option<Line> {
    let (mut whole, mut about) = (RECT::default(), GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() });
    unsafe {
        GetWindowRect(window, &mut whole).ok()?;
        let _ = GetGUIThreadInfo(GetWindowThreadProcessId(window, None), &mut about);
    }
    let focus = if about.hwndFocus.is_invalid() { window } else { about.hwndFocus };
    let kind = class(focus);
    // Firefox only begins to say it once it has been asked.
    let tries = if kind.starts_with("Mozilla") { 3 } else { 1 };
    for again in 0..tries {
        if again > 0 {
            std::thread::sleep(Duration::from_millis(25));
        }
        match said(focus) {
            Said::At(caret) if inside(&caret, &whole) => return Some(line(caret, own_box(focus, window), &whole)),
            Said::At(_) | Said::Nowhere => return None,
            Said::Nothing => {}
        }
    }
    if let Some(caret) = drawn_by_windows(&about).filter(|caret| inside(caret, &whole)) {
        return Some(line(caret, own_box(focus, window), &whole));
    }
    // Asking a browser, or an app made like one, the last question makes it keep a second copy of every page for screen readers from then
    // on, which slows it down. They have answered already anyway.
    if kind.starts_with("Chrome_") || kind.starts_with("Mozilla") {
        return None;
    }
    let (caret, field) = by_automation().unwrap_or_default();
    match (caret, field) {
        (Some(caret), field) if inside(&caret, &whole) => Some(line(caret, field, &whole)),
        // An empty box may have no text to say anything about. It's written at its start.
        (None, Some(field)) if inside(&field, &whole) => {
            let high = (field.bottom - field.top).min(EMPTY);
            Some(Line { x: field.left + high / 4, top: field.top, bottom: field.top + high })
        }
        _ => None,
    }
}

/// The most of an empty box that counts as its first line.
const EMPTY: i32 = 60;

fn class(window: HWND) -> String {
    let mut name = [0u16; 64];
    let long = unsafe { GetClassNameW(window, &mut name) }.max(0) as usize;
    String::from_utf16_lossy(&name[..long])
}

/// The question that screen magnifiers ask. Windows answers it for programs that let it draw their cursor. Browsers answer it themselves,
/// and so do the many apps made of one.
fn said(window: HWND) -> Said {
    unsafe {
        let mut caret = ptr::null_mut();
        if AccessibleObjectFromWindow(window, OBJID_CARET.0 as u32, &IAccessible::IID, &mut caret).is_err() || caret.is_null() {
            return Said::Nothing;
        }
        let caret = IAccessible::from_raw(caret);
        let (mut x, mut y, mut w, mut h) = (0, 0, 0, 0);
        if caret.accLocation(&mut x, &mut y, &mut w, &mut h, &VARIANT::from(CHILDID_SELF as i32)).is_err() {
            return Said::Nothing;
        }
        judge([x, y, w, h])
    }
}

/// With a height but no width it's a cursor that's put away.
fn judge([x, y, w, h]: [i32; 4]) -> Said {
    let caret = RECT { left: x, top: y, right: x + w, bottom: y + h };
    match (w, h) {
        (0, 1..) => Said::Nowhere,
        _ if thin(&caret) => Said::At(caret),
        _ => Said::Nothing,
    }
}

/// A cursor or a letter, rather than a whole line or a whole box, which some give instead.
fn thin(caret: &RECT) -> bool {
    let (w, h) = (caret.right - caret.left, caret.bottom - caret.top);
    w > 0 && (4..400).contains(&h) && w <= 4 * h
}

/// Its middle is in that window. A cursor that's scrolled out of view may be anywhere.
fn inside(caret: &RECT, whole: &RECT) -> bool {
    let (x, y) = ((caret.left + caret.right.min(caret.left + 40)) / 2, (caret.top + caret.bottom.min(caret.top + 40)) / 2);
    (whole.left..=whole.right).contains(&x) && (whole.top..=whole.bottom).contains(&y)
}

/// What Windows itself knows of the cursor it draws.
fn drawn_by_windows(about: &GUITHREADINFO) -> Option<RECT> {
    if about.hwndCaret.is_invalid() {
        return None;
    }
    let (mut from, mut to) = (POINT { x: about.rcCaret.left, y: about.rcCaret.top }, POINT { x: about.rcCaret.right, y: about.rcCaret.bottom });
    let known = unsafe { ClientToScreen(about.hwndCaret, &mut from).as_bool() && ClientToScreen(about.hwndCaret, &mut to).as_bool() };
    let caret = RECT { left: from.x, top: from.y, right: to.x.max(from.x + 1), bottom: to.y };
    (known && thin(&caret)).then_some(caret)
}

/// The box around the cursor, if it's a window of its own.
fn own_box(focus: HWND, window: HWND) -> Option<RECT> {
    let mut field = RECT::default();
    (focus != window && unsafe { GetWindowRect(focus, &mut field) }.is_ok()).then_some(field)
}

/// The popup has to keep off the whole box if that's about as high as the line in it. In a larger one, such as a page, it keeps off the
/// line. Many boxes can't be seen from outside, so there's some room around the line, about as much as a box usually has.
fn line(caret: RECT, field: Option<RECT>, whole: &RECT) -> Line {
    let high = caret.bottom - caret.top;
    let room = high * 2 / 5;
    let field = field.filter(|field| field.bottom - field.top <= 3 * high && field.top <= caret.top + 2 && field.bottom >= caret.bottom - 2);
    let (top, bottom) = field.map_or((caret.top - room, caret.bottom + room), |field| (field.top.min(caret.top), field.bottom.max(caret.bottom)));
    Line { x: caret.left, top: top.max(whole.top.min(caret.top)), bottom: bottom.min(whole.bottom.max(caret.bottom)) }
}

/// The question that screen readers ask: the cursor and the box it's in. For Windows' newer apps and the terminal.
fn by_automation() -> windows::core::Result<(Option<RECT>, Option<RECT>)> {
    unsafe {
        let all: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let on = all.GetFocusedElement()?;
        let field = on.CurrentBoundingRectangle().ok();
        let written = on.CurrentControlType()? == UIA_EditControlTypeId;
        let first = |range: &IUIAutomationTextRange| -> Option<RECT> {
            let (mut rects, many) = (ptr::null_mut(), range.GetBoundingRectangles().ok()?);
            let count = all.SafeArrayToRectNativeArray(many, &mut rects).unwrap_or(0);
            let first = (count > 0 && !rects.is_null()).then(|| *rects);
            CoTaskMemFree(Some(rects.cast()));
            let _ = windows::Win32::System::Ole::SafeArrayDestroy(many);
            first.filter(thin)
        };
        let place = |range: IUIAutomationTextRange| {
            first(&range).or_else(|| {
                // Between two letters there's nothing to see, so it's the letter after it.
                let letter = range.Clone().ok()?;
                letter.ExpandToEnclosingUnit(TextUnit_Character).ok()?;
                first(&letter)
            })
        };
        let exact = || {
            let text: IUIAutomationTextPattern2 = on.GetCurrentPatternAs(UIA_TextPattern2Id).ok()?;
            let mut active = Default::default();
            let range = text.GetCaretRange(&mut active).ok()?;
            active.as_bool().then_some(range)
        };
        // What's chosen begins or ends at the cursor, and is empty if nothing is.
        let chosen = || {
            let text: IUIAutomationTextPattern = on.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
            let all = text.GetSelection().ok()?;
            all.GetElement(0).ok()
        };
        let caret = exact().and_then(place).or_else(|| chosen().and_then(place));
        Ok((caret, field.filter(|_| written || caret.is_some())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn rect(left: i32, top: i32, wide: i32, high: i32) -> RECT {
        RECT { left, top, right: left + wide, bottom: top + high }
    }

    #[test]
    fn a_cursor_is_told_from_other_answers() {
        // Notepad, a browser, the terminal.
        for [w, h] in [[1, 15], [1, 21], [9, 19]] {
            assert_eq!(judge([100, 200, w, h]), Said::At(rect(100, 200, w, h)));
        }
        // A browser with a button in use keeps the height.
        assert_eq!(judge([100, 200, 0, 21]), Said::Nowhere);
        assert_eq!(judge([0; 4]), Said::Nothing);
        // A whole box, and a whole line.
        assert_eq!(judge([100, 200, 548, 40]), Said::Nothing);
        assert_eq!(judge([100, 200, 1663, 19]), Said::Nothing);
    }

    #[test]
    fn a_cursor_out_of_view_does_not_count() {
        let whole = rect(-1000, 100, 800, 600);
        assert!(inside(&rect(-900, 300, 1, 20), &whole));
        assert!(!inside(&rect(-900, 40, 1, 20), &whole) && !inside(&rect(-100, 300, 1, 20), &whole) && !inside(&rect(-900, 2000, 1, 20), &whole));
    }

    #[test]
    fn it_keeps_off_the_box_but_not_off_a_whole_page() {
        let whole = rect(0, 0, 1000, 800);
        let caret = rect(300, 400, 1, 20);
        assert_eq!(line(caret, Some(rect(290, 390, 400, 40)), &whole), Line { x: 300, top: 390, bottom: 430 });
        for field in [None, Some(rect(10, 50, 900, 700)), Some(rect(290, 600, 400, 40))] {
            assert_eq!(line(caret, field, &whole), Line { x: 300, top: 392, bottom: 428 });
        }
    }

    /// In a program of its own, as only one at a time is asked.
    #[test]
    fn whoever_never_answers_is_not_waited_for() {
        let there = Line { x: 1, top: 2, bottom: 3 };
        assert_eq!(within(Duration::from_secs(20), move || Some(there)), Some(there));
        let (go, wait) = mpsc::channel::<()>();
        let start = Instant::now();
        let asked = within(Duration::from_millis(50), move || {
            let _ = wait.recv();
            Some(there)
        });
        assert!(asked.is_none() && start.elapsed() < Duration::from_secs(5));
        // Meanwhile nobody is asked, and nobody waits.
        assert_eq!(within(Duration::from_secs(20), || unreachable!()), None);
        drop(go);
        assert!((0..500).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            within(Duration::from_secs(20), move || Some(there)) == Some(there)
        }));
    }
}
