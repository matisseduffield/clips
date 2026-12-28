//! Whether the clock can be believed. A PC may start or wake up with one that's months ahead or behind, until Windows puts it right a
//! moment later. Until it's been steady for a while, nothing goes because of its age.

use std::time::Duration;

/// For this many seconds.
const STEADY: u64 = 600;
/// More than this, in seconds, and it was changed rather than a little off.
const JUMP: u64 = 3600;

/// The clock on the wall, in seconds, and how long the PC has been on, asleep or not. Nothing changes that one.
pub type Look = Box<dyn Fn() -> (u64, Duration) + Send>;

pub struct Clock {
    look: Look,
    last: (u64, u64),
    /// What the PC had been on for when it was last changed, or when this began.
    since: u64,
}

impl Clock {
    pub fn new(look: Look) -> Self {
        let (now, on) = look();
        Self { look, last: (now, on.as_secs()), since: on.as_secs() }
    }

    /// Looks again. If it was changed since the last time, gives back by how many seconds.
    pub fn look(&mut self) -> Option<i64> {
        let (now, on) = (self.look)();
        let on = on.as_secs();
        let by = now as i64 - (self.last.0 + on.saturating_sub(self.last.1)) as i64;
        self.last = (now, on);
        if by.unsigned_abs() < JUMP {
            return None;
        }
        self.since = on;
        Some(by)
    }

    /// What it said at the last look.
    pub fn now(&self) -> u64 {
        self.last.0
    }

    /// How many seconds it still has to be steady for.
    pub fn left(&self) -> u64 {
        (self.since + STEADY).saturating_sub(self.last.1)
    }
}
