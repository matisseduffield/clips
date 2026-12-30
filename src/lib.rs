//! Everything about copies that can be tested without a window.

/// The clipboard, a made-up one, and which copies are left alone.
pub mod board;
/// Where someone is typing.
pub mod caret;
pub mod clip;
/// Whether what it says can be believed.
pub mod clock;
pub mod disk;
pub mod drawing;
pub mod engine;
pub mod keeper;
/// The settings window's small drawings.
pub mod icons;
/// Windows + V, and nothing else.
pub mod keys;
pub mod prefs;
/// How pictures and files lie on the clipboard.
pub mod shapes;
pub mod sounds;
pub mod vault;
/// The only part that touches the real clipboard and Windows' own key.
pub mod win;

pub const NAME: &str = "Clips";
