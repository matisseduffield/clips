//! What happens to V. No key is really pressed and none is listened to, but for the one that's only for when it's asked for.
#![cfg(windows)]
use clips::keys::{Answer::{self, *}, Expected, Keys};

/// Each press or release, the milliseconds since the last, and whether the Windows key was held.
fn run(all: &[(bool, u32, bool)]) -> Vec<Answer> {
    let (mut keys, mut now) = (Keys::default(), u32::MAX - 500);
    let mut answers = Vec::new();
    for (down, later, windows) in all {
        now = now.wrapping_add(*later);
        answers.push(keys.v(*down, now, false, || *windows));
    }
    answers
}

const DOWN: bool = true;
const UP: bool = false;

#[test]
fn an_ordinary_v_is_left_alone() {
    assert_eq!(run(&[(DOWN, 0, false), (UP, 80, false), (DOWN, 200, false), (UP, 80, false)]), [Pass; 4]);
}

#[test]
fn with_the_windows_key_it_opens_once() {
    // Held for a while, so it repeats, and let go after the Windows key.
    assert_eq!(run(&[(DOWN, 0, true), (DOWN, 500, true), (DOWN, 30, true), (DOWN, 30, false), (UP, 30, false)]), [Open, Keep, Keep, Keep, Keep]);
    // Again and again while the Windows key stays down.
    assert_eq!(run(&[(DOWN, 0, true), (UP, 60, true), (DOWN, 90, true), (UP, 60, true)]), [Open, Keep, Open, Keep]);
}

#[test]
fn a_v_that_was_held_before_the_windows_key_stays_with_its_app() {
    assert_eq!(run(&[(DOWN, 0, false), (DOWN, 500, true), (DOWN, 30, true), (UP, 30, true)]), [Pass; 4]);
}

#[test]
fn nothing_gets_stuck_if_the_release_was_missed() {
    // The PC was locked with both held, and unlocked a while later.
    assert_eq!(run(&[(DOWN, 0, true), (DOWN, 5000, false), (UP, 60, false)]), [Open, Pass, Pass]);
    assert_eq!(run(&[(DOWN, 0, false), (DOWN, 5000, true), (UP, 60, true)]), [Pass, Open, Keep]);
    // A release that nobody saw begin.
    assert_eq!(run(&[(UP, 0, true)]), [Pass]);
}

#[test]
fn whether_the_windows_key_is_held_is_only_asked_for_a_new_press() {
    let mut keys = Keys::default();
    keys.v(DOWN, 0, false, || true);
    keys.v(DOWN, 500, false, || panic!("asked for a repeat"));
    keys.v(UP, 530, false, || panic!("asked for a release"));
}

/// As happened for real: the release after Windows + V never came, and the V that Clips pressed to paste was taken for a repeat.
#[test]
fn a_paste_right_after_gets_through_even_if_the_release_was_missed() {
    for later in [60, 300, 900] {
        let mut keys = Keys::new(600);
        assert_eq!(keys.v(DOWN, 0, false, || true), Open);
        assert_eq!(keys.v(DOWN, later, true, || false), Pass, "{later} ms later");
        assert_eq!(keys.v(UP, later + 5, true, || false), Pass);
        // And the next Windows + V is one again.
        assert_eq!(keys.v(DOWN, later + 90, false, || true), Open);
    }
    // A keyboard that's changed by another program holds the Windows key and V like any other.
    let mut keys = Keys::new(600);
    assert_eq!([0, 500, 530, 560].map(|at| keys.v(DOWN, at, true, || true)), [Open, Keep, Keep, Keep]);
}

#[test]
fn typing_a_v_soon_after_works_even_if_the_release_was_missed() {
    // No longer than a held key takes to repeat.
    let mut keys = Keys::new(600);
    assert_eq!(keys.v(DOWN, 0, false, || true), Open);
    assert_eq!(keys.v(DOWN, 601, false, || false), Pass);
    // Once it has repeated, a pause ends it sooner.
    let mut keys = Keys::new(600);
    assert_eq!([0, 500, 530].map(|at| keys.v(DOWN, at, false, || true)), [Open, Keep, Keep]);
    assert_eq!(keys.v(DOWN, 530 + 451, false, || false), Pass);
}

/// Takes the keys for a moment and gives them back, with the same protection as the program has. Nothing is pressed.
#[test]
#[ignore = "takes Windows + V for a moment"]
fn windows_lets_them_be_taken_and_given_back() {
    popup::careful::harden();
    for _ in 0..3 {
        assert!(clips::keys::set(true, || {}), "Windows wouldn't have it");
        assert!(clips::keys::set(true, || {}), "asking again changes nothing");
        clips::keys::again();
        assert!(clips::keys::set(false, || {}));
    }
}

#[test]
fn the_key_that_nobody_has_only_counts_if_clips_pressed_it() {
    let mut expected = Expected::default();
    // As Smooth presses it, each time the Windows key is let go.
    assert!(!expected.came() && !expected.came() && !expected.over());
    expected.pressed();
    assert!(expected.came() && expected.none() && !expected.came());
    // Pressed twice before the first was heard of, and one that never came.
    expected.pressed();
    expected.pressed();
    assert!(expected.came() && !expected.none() && expected.over() && expected.none());
    assert!(!expected.over() && !expected.came());
}

mod real {
    //! With Windows itself, so keys are really pressed. Beside Clips there's another listener that does as Smooth does.
    use std::{ptr, sync::atomic::{AtomicBool, AtomicU32, Ordering::*}, thread, time::Duration};
    use windows_sys::Win32::{System::Threading::GetCurrentThreadId, UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*}};

    const THEIRS: usize = 77;
    const V: u16 = 0x56;
    static OPENED: AtomicU32 = AtomicU32::new(0);
    /// What the other listener saw of V, of the Windows key and of a letter.
    static SEEN: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
    static USED: AtomicBool = AtomicBool::new(false);
    /// How often their own menu opened, and their own list of copies.
    static MENU: AtomicU32 = AtomicU32::new(0);
    static LIST: AtomicU32 = AtomicU32::new(0);

    fn send(key: u16, down: bool, from: usize) {
        let flags = if down { 0 } else { KEYEVENTF_KEYUP };
        let one = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: from } } };
        assert_eq!(unsafe { SendInput(1, &one, size_of::<INPUT>() as i32) }, 1);
    }

    unsafe extern "system" fn theirs(code: i32, message: usize, event: isize) -> isize {
        let key = unsafe { &*(event as *const KBDLLHOOKSTRUCT) };
        let down = matches!(message as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if code == 0 && key.dwExtraInfo != THEIRS {
            let windows = unsafe { GetAsyncKeyState(i32::from(VK_LWIN)) } < 0;
            match key.vkCode as u16 {
                VK_LWIN => {
                    SEEN[1].fetch_add(1, SeqCst);
                    if down {
                        USED.store(false, SeqCst);
                    } else if !USED.load(SeqCst) {
                        MENU.fetch_add(1, SeqCst);
                        send(0xE8, true, THEIRS);
                        send(0xE8, false, THEIRS);
                    }
                }
                V => {
                    SEEN[0].fetch_add(1, SeqCst);
                    if windows && down {
                        LIST.fetch_add(1, SeqCst);
                        return 1;
                    }
                }
                0x41 => _ = SEEN[2].fetch_add(1, SeqCst),
                _ if down => USED.store(true, SeqCst),
                _ => {}
            }
        }
        unsafe { CallNextHookEx(ptr::null_mut(), code, message, event) }
    }

    /// Runs the other listener until what comes back is called.
    fn listen() -> impl FnOnce() {
        let (send, receive) = std::sync::mpsc::channel();
        let thread = thread::spawn(move || unsafe {
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(theirs), ptr::null_mut(), 0);
            assert!(!hook.is_null());
            send.send(GetCurrentThreadId()).unwrap();
            let mut message = std::mem::zeroed();
            while GetMessageW(&mut message, ptr::null_mut(), 0, 0) > 0 {}
            UnhookWindowsHookEx(hook);
        });
        let id = receive.recv().unwrap();
        move || {
            unsafe { PostThreadMessageW(id, WM_QUIT, 0, 0) };
            thread.join().unwrap();
        }
    }

    /// Presses these, `+` for down and `-` for up, and says how often Clips opened.
    fn keys(all: &str) -> u32 {
        OPENED.store(0, SeqCst);
        for one in all.split(' ') {
            let key = match &one[1..] { "win" => VK_LWIN, "v" => V, "a" => 0x41, "ctrl" => VK_LCONTROL, "shift" => VK_LSHIFT, "alt" => VK_LMENU, "nobody" => 0xE8, _ => panic!("{one}") };
            send(key, one.starts_with('+'), 1);
            thread::sleep(Duration::from_millis(15));
        }
        thread::sleep(Duration::from_millis(400));
        for key in [VK_LWIN, V, VK_LCONTROL, VK_LSHIFT, VK_LMENU] {
            assert!(unsafe { GetAsyncKeyState(i32::from(key)) } >= 0, "{key:#x} is stuck after {all}");
        }
        OPENED.load(SeqCst)
    }

    #[test]
    #[ignore = "really presses keys"]
    fn only_the_windows_key_with_v_opens_it() {
        popup::careful::harden();
        // Windows' own list has these keys, so Clips has to listen.
        let mine = unsafe { RegisterHotKey(ptr::null_mut(), 9, MOD_WIN, V.into()) };
        for first in [true, false] {
            // With the other listener there before Clips, and after it, as after a restart.
            let before = first.then(listen);
            assert!(clips::keys::set(true, || _ = OPENED.fetch_add(1, SeqCst)));
            let after = (!first).then(listen);
            thread::sleep(Duration::from_millis(100));
            let count = |all: &[AtomicU32]| all.iter().map(|one| one.swap(0, SeqCst)).collect::<Vec<_>>();
            count(&SEEN);
            MENU.store(0, SeqCst);
            // The Windows key alone, and then typing to search. It and the letters get to everyone.
            assert_eq!(keys("+win -win"), 0, "the Windows key alone, theirs first: {first}");
            assert_eq!(keys("+win -win +a -a +v -v"), 0);
            assert_eq!((count(&SEEN), MENU.swap(0, SeqCst)), (vec![2, 4, 2], 2));
            for other in ["+win +a -a -win", "+win +nobody -nobody -win", "+shift +win +nobody -nobody -win -shift", "+ctrl +v -v -ctrl", "+v +win -win -v", "+v +win -v -win"] {
                assert_eq!(keys(other), 0, "{other}");
            }
            // From here on Clips is asked first again, whoever came last, as it has heard the other one.
            MENU.store(0, SeqCst);
            LIST.store(0, SeqCst);
            count(&SEEN);
            for right in ["+win +v -v -win", "+win +v -win -v", "+win +v +v +v -win -v"] {
                assert_eq!(keys(right), 1, "{right}, theirs first: {first}");
                // The other one saw the Windows key both times and never the V, and that it wasn't pressed alone.
                assert_eq!((count(&SEEN), MENU.swap(0, SeqCst), LIST.load(SeqCst)), (vec![0, 2, 0], 0, 0), "{right}");
            }
            assert_eq!(keys("+win +v -v +v -v -win"), 2);
            // Straight after it the Windows key is itself again.
            assert_eq!(keys("+win -win"), 0);
            // With another key held it's another shortcut, which the others get.
            for other in ["+ctrl +win +v -v -win -ctrl", "+win +shift +v -v -shift -win"] {
                assert_eq!(keys(other), 0, "{other}");
            }
            assert!(clips::keys::set(false, || {}));
            assert_eq!(keys("+win +v -v -win"), 0, "switched off");
            before.into_iter().for_each(|end| end());
            after.into_iter().for_each(|end| end());
        }
        if mine != 0 {
            unsafe { UnregisterHotKey(ptr::null_mut(), 9) };
        }
    }
}
