//! What happens to V. No key is really pressed and none is listened to, but for the one that's only for when it's asked for.
use clips::keys::{Answer::{self, *}, Keys};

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
