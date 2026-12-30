//! Says every second where the text cursor of the window in front is, as Windows + V would ask for it, and how long that took. For trying
//! programs one by one. Nothing that's typed is read, and nothing is written down. `cargo run --example caret -- 30` for 30 seconds.

use std::time::{Duration, Instant};
use windows_sys::Win32::UI::{HiDpi::*, WindowsAndMessaging::GetForegroundWindow};

fn main() {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let seconds = std::env::args().nth(1).and_then(|word| word.parse().ok()).unwrap_or(30);
    for _ in 0..seconds {
        let window = unsafe { GetForegroundWindow() };
        let mut id = 0;
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(window, &mut id) };
        let start = Instant::now();
        let line = clips::caret::find(window as isize);
        println!("{}: {line:?} in {:?}", clips::win::program(id).map_or_else(|| "?".into(), |app| app.exe()), start.elapsed());
        std::thread::sleep(Duration::from_secs(1));
    }
}
