//! Super + V. X11 hands a key to whoever asks for it first, so there's nothing to listen to.

/// Only Windows forgets who asked.
pub fn again() {}

/// Takes the keys or gives them back. False if another program has them.
pub fn set(on: bool, _: fn()) -> bool {
    popup::platform::take_keys(8, 0x56, on)
}
