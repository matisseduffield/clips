#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;

#[cfg(all(feature = "demo", feature = "real"))]
compile_error!("the demo is built with --no-default-features, so that nothing in it can reach the real clipboard");

use clips::NAME;
use eframe::egui;
use popup::{careful, platform};

/// Shows made-up copies, and neither looks at the clipboard nor changes it. It has another name, so it's never in the way of the real one.
/// A program built with this can't be anything else, however it's started.
fn demo() -> bool {
    cfg!(feature = "demo")
}

#[global_allocator]
static MEMORY: careful::Wiping = careful::Wiping(std::alloc::System);

fn main() {
    let demo = demo();
    // Only the finished program listens to the real clipboard. One made for tests does nothing if it's started by mistake.
    if cfg!(debug_assertions) && cfg!(windows) && !demo {
        return;
    }
    platform::call_it(if demo { "ClipsDemo" } else { NAME });
    careful::harden();
    if std::env::args().any(|arg| arg == "--quit") {
        platform::quit_other();
        return;
    }
    #[cfg(feature = "demo")]
    if let Some(what) = app::demo::asked(std::env::args()) {
        platform::tell_other(what);
        return;
    }
    let title = if demo { "Clips Demo" } else { NAME };
    let quietly = std::env::args().any(|arg| arg == "--minimized") || popup::store::came_along();
    if !platform::first_instance(quietly) {
        return;
    }
    if !demo {
        platform::follow_move();
        // What another program copied can be pasted into the search box.
        popup::run::share_clipboard();
    }
    let look = egui::ViewportBuilder::default()
        .with_title(title)
        .with_app_id(title.to_lowercase().replace(' ', "-"))
        .with_decorations(false)
        .with_has_shadow(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_taskbar(false)
        .with_always_on_top()
        // Starting with Windows shouldn't take the focus from anything.
        .with_active(!quietly)
        // Off to the side until it knows where it belongs.
        .with_position([-10_000.0, -10_000.0])
        .with_inner_size(app::FIRST);
    if let Err(why) = popup::run::window_of(look, move |cc| Box::new(app::App::new(cc, quietly, demo))) {
        platform::alert(&format!("{NAME} couldn't open its window. Updating or reinstalling the graphics driver usually fixes this.\n\n{why}"));
    }
    platform::leave()
}
