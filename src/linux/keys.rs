//! The keys that open Clips, which can be chosen here. How they're taken is in `popup/src/linux/combo.rs`.

use popup::combo;
pub use popup::combo::{Combo, allowed, next, only_by_hand, says, stop_asking};

/// Only Windows forgets who asked.
pub fn again() {}

/// What was chosen. Otherwise Super + V, or Super + Shift + V where the desktop itself has something on that.
pub fn wanted(chosen: Option<Combo>) -> Combo {
    chosen.filter(|keys| allowed(*keys)).unwrap_or_else(|| (if combo::super_v_is_taken() { combo::SUPER | combo::SHIFT } else { combo::SUPER }, 0x56))
}

/// Takes the keys or gives them back. False if another program has them.
pub fn set(on: bool, keys: Combo) -> bool {
    combo::take(on.then_some(keys))
}
