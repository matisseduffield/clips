//! Keys that someone chooses to open an app with: what they're called, which ones may be taken, listening for the next ones, and taking
//! them. Most desktops hand a key to whoever asks the screen for it first. Gnome doesn't on Wayland, which is all it has since version
//! 50: there only its own settings decide. So on Gnome the app puts itself in those, under Keyboard, Custom Shortcuts, where anyone can
//! see and change it. Gnome then starts the app once more, and that opens the popup of the one that's running.

use crate::desk::{X, is_real, name, own_program, plain};
use std::{
    process::{Command, Stdio},
    sync::atomic::{AtomicU32, Ordering::SeqCst},
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xproto::{ConnectionExt as _, GrabMode, GrabStatus, KeyButMask},
    },
};

pub const ALT: u32 = 1;
pub const CTRL: u32 = 2;
pub const SHIFT: u32 = 4;
pub const SUPER: u32 = 8;
/// What's held, and the key, as Windows numbers them.
pub type Combo = (u32, u32);

const fn is_f(key: u32) -> bool {
    matches!(key, 0x70..=0x7B)
}

/// Every other program loses these keys, so they mustn't be ones that something else is likely to want, such as Ctrl and C.
pub fn allowed((held, key): Combo) -> bool {
    held <= ALT | CTRL | SHIFT | SUPER && (matches!(key, 0x30..=0x39 | 0x41..=0x5A) || is_f(key)) && (held & SUPER != 0 || held & (ALT | CTRL) != 0 && held.count_ones() >= 2)
}

pub fn says((held, key): Combo) -> String {
    let key = if is_f(key) { format!("F{}", key - 0x6F) } else { char::from_u32(key).unwrap_or('?').to_string() };
    let held = [(SUPER, "Super"), (CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift")].into_iter().filter(|(one, _)| held & one != 0).map(|(_, name)| name);
    held.chain([key.as_str()]).collect::<Vec<_>>().join(" + ")
}

fn desktop_is(name: &str) -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|all| all.split(':').any(|one| one.eq_ignore_ascii_case(name)))
}

/// The desktop itself has something on Super + V: Gnome its notifications, and KDE its own list of copies.
pub fn super_v_is_taken() -> bool {
    desktop_is("GNOME") || desktop_is("KDE")
}

/// Neither asking the screen nor Gnome's settings will do, or only while an old program is in front.
pub fn only_by_hand() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some() && !desktop_is("GNOME")
}

/// Takes these, or gives back what was taken. False if the desktop or another program has them.
pub fn take(combo: Option<Combo>) -> bool {
    if is_real() && desktop_is("GNOME") && let Some(done) = gnome::take(combo) {
        return done;
    }
    crate::desk::keys_open(true);
    crate::desk::set_all_keys(&[combo]).is_empty()
}

// ------------------------------------------------------------ listening

/// Goes up each time, so that only the newest one waits.
static ASKING: AtomicU32 = AtomicU32::new(0);

pub fn stop_asking() {
    ASKING.fetch_add(1, SeqCst);
}

/// The next keys that are pressed together, which nobody else gets. None for Escape, or after a while.
pub fn next() -> Option<Combo> {
    const LONG: Duration = Duration::from_secs(10);
    let own = ASKING.fetch_add(1, SeqCst) + 1;
    if !is_real() {
        return None;
    }
    // A line of its own, as what it takes ends with it.
    let (line, screen) = x11rb::connect(None).ok()?;
    let x = X { root: line.setup().roots[screen].root, line };
    let (first, last) = (x.line.setup().min_keycode, x.line.setup().max_keycode);
    let map = x.line.get_keyboard_mapping(first, last - first + 1).ok()?.reply().ok()?;
    let many = usize::from(map.keysyms_per_keycode.max(1));
    let began = Instant::now();
    // The click that asked for it may hold the keyboard for a moment.
    while x.line.grab_keyboard(true, x.root, x11rb::CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC).ok()?.reply().ok()?.status != GrabStatus::SUCCESS {
        if began.elapsed() > Duration::from_secs(1) {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    while began.elapsed() < LONG && ASKING.load(SeqCst) == own {
        let Some(event) = x.line.poll_for_event().ok()? else {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        };
        let Event::KeyPress(key) = event else { continue };
        let signs = map.keysyms.chunks(many).nth(usize::from(key.detail.saturating_sub(first))).unwrap_or_default();
        let Some(found) = signs.iter().take(2).find_map(|sign| numbered(*sign)) else { continue };
        if found == 0x1B {
            return None;
        }
        let held = [(KeyButMask::MOD1, ALT), (KeyButMask::CONTROL, CTRL), (KeyButMask::SHIFT, SHIFT), (KeyButMask::MOD4, SUPER)];
        return Some((held.into_iter().filter(|(mask, _)| u16::from(key.state) & u16::from(*mask) != 0).map(|(_, one)| one).sum(), found));
    }
    None
}

/// The number Windows has for a key, by what X11 calls it. None for those that are held with another.
fn numbered(sign: u32) -> Option<u32> {
    let sign = if (0x41..=0x5A).contains(&sign) { sign + 0x20 } else { sign };
    (1..=0xFE).find(|key| plain(*key) == Some(sign))
}

// ------------------------------------------------------------ Gnome

mod gnome {
    use super::*;

    const MEDIA: &str = "org.gnome.settings-daemon.plugins.media-keys";
    const LIST: &str = "custom-keybindings";

    fn place(app: &str) -> String {
        format!("/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/{}/", app.to_lowercase())
    }

    fn settings(words: &[&str]) -> Option<String> {
        let said = Command::new("gsettings").args(words).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
        said.status.success().then(|| String::from_utf8_lossy(&said.stdout).trim().to_owned())
    }

    /// None if Gnome's settings can't be reached, and nothing has been changed then.
    pub fn take(combo: Option<Combo>) -> Option<bool> {
        let (place, own) = (place(name()), own_program()?);
        let all = list(&settings(&["get", MEDIA, LIST])?)?;
        let there = all.contains(&place);
        let Some(combo) = combo else {
            if there {
                let rest: Vec<String> = all.into_iter().filter(|one| *one != place).collect();
                settings(&["set", MEDIA, LIST, &written(&rest)])?;
                settings(&["reset-recursively", &format!("{MEDIA}.custom-keybinding:{place}")]);
            }
            return Some(true);
        };
        let keys = accelerator(combo)?;
        if taken(&keys, &all, &place)? {
            // What was there before isn't what's wanted any more.
            take(None);
            return Some(false);
        }
        // Gnome takes the command apart as a shell would.
        let command = format!("'{}'", own.to_str()?.replace('\'', "'\\''"));
        for (key, value) in [("name", name()), ("command", command.as_str()), ("binding", keys.as_str())] {
            let (at, value) = (format!("{MEDIA}.custom-keybinding:{place}"), text(value));
            // Written again it would be taken again, which is a moment without it.
            if settings(&["get", &at, key]).as_deref() != Some(value.as_str()) {
                settings(&["set", &at, key, &value])?;
            }
        }
        if !there {
            settings(&["set", MEDIA, LIST, &written(&[all, vec![place]].concat())])?;
        }
        Some(true)
    }

    /// Whether Gnome itself, or someone's own shortcut for something else, has these.
    fn taken(keys: &str, all: &[String], own: &str) -> Option<bool> {
        let wanted = apart(keys)?;
        let is = |one: &String| apart(one).as_ref() == Some(&wanted);
        let gnome = settings(&["list-recursively"])?;
        let its = |line: &&str| ["org.gnome.shell", "org.gnome.mutter", "org.gnome.desktop.wm.keybindings", MEDIA].iter().any(|one| line.starts_with(one));
        Some(gnome.lines().filter(its).flat_map(strings).any(|one| is(&one)) || all.iter().filter(|one| *one != own).any(|one| {
            settings(&["get", &format!("{MEDIA}.custom-keybinding:{one}"), "binding"]).is_some_and(|said| strings(&said).iter().any(&is))
        }))
    }

    /// How Gnome writes them.
    pub fn accelerator((held, key): Combo) -> Option<String> {
        let held: String = [(SUPER, "<Super>"), (CTRL, "<Control>"), (ALT, "<Alt>"), (SHIFT, "<Shift>")].into_iter().filter(|(one, _)| held & one != 0).map(|(_, name)| name).collect();
        let key = if is_f(key) { format!("F{}", key - 0x6F) } else { char::from_u32(key)?.to_ascii_lowercase().to_string() };
        Some(held + &key)
    }

    /// The same keys can be written in several ways, in any order. None if there's no key in it.
    pub fn apart(written: &str) -> Option<(u32, String)> {
        let (mut held, mut rest) = (0, written);
        while let Some((one, after)) = rest.strip_prefix('<').and_then(|rest| rest.split_once('>')) {
            held |= match one.to_ascii_lowercase().as_str() {
                "super" | "mod4" => SUPER,
                "control" | "ctrl" | "ctl" | "primary" => CTRL,
                "alt" | "mod1" => ALT,
                "shift" | "shft" => SHIFT,
                _ => return None,
            };
            rest = after;
        }
        (!rest.is_empty()).then(|| (held, rest.to_ascii_lowercase()))
    }

    /// All the texts in what `gsettings` says.
    pub fn strings(said: &str) -> Vec<String> {
        let (mut all, mut now, mut letters) = (Vec::new(), None::<(char, String)>, said.chars());
        while let Some(letter) = letters.next() {
            match &mut now {
                None if matches!(letter, '\'' | '"') => now = Some((letter, String::new())),
                None => {}
                Some((end, text)) if *end == letter => {
                    all.push(std::mem::take(text));
                    now = None;
                }
                Some((_, text)) => text.extend(if letter == '\\' { letters.next() } else { Some(letter) }),
            }
        }
        all
    }

    /// Someone's other shortcuts are in there too. What isn't clearly a list is left alone.
    pub fn list(said: &str) -> Option<Vec<String>> {
        let inside = said.strip_prefix("@as ").unwrap_or(said).strip_prefix('[')?.strip_suffix(']')?;
        let all = strings(inside);
        (written(&all) == format!("[{inside}]") || inside.is_empty()).then_some(all)
    }

    pub fn text(words: &str) -> String {
        // Gnome writes those with an apostrophe in them like this, and reads them back the same.
        if words.contains('\'') && !words.contains('"') { format!("\"{}\"", words.replace('\\', "\\\\")) } else { format!("'{}'", words.replace('\\', "\\\\").replace('\'', "\\'")) }
    }

    pub fn written(all: &[String]) -> String {
        if all.is_empty() { "@as []".into() } else { format!("[{}]", all.iter().map(|one| text(one)).collect::<Vec<_>>().join(", ")) }
    }
}

#[cfg(test)]
mod tests {
    use super::{gnome::*, *};

    #[test]
    fn keys_have_the_same_numbers_as_on_windows() {
        assert_eq!([0x61, 0x41, 0x31, 0xFFBE, 0xFF1B].map(numbered), [Some(0x41), Some(0x41), Some(0x31), Some(0x70), Some(0x1B)]);
        // Shift or Super alone is no key yet.
        assert_eq!([0xFFE1, 0xFFEB].map(numbered), [None; 2]);
    }

    #[test]
    fn only_keys_that_nothing_else_needs_can_be_chosen() {
        for combo in [(SUPER, 0x56), (SUPER | SHIFT, 0x56), (CTRL | ALT, 0x43), (CTRL | SHIFT, 0x70), (SUPER, 0x31)] {
            assert!(allowed(combo), "{}", says(combo));
        }
        for combo in [(CTRL, 0x43), (ALT, 0x73), (SHIFT, 0x41), (0, 0x70), (SUPER, 0x20), (16, 0x41)] {
            assert!(!allowed(combo), "{combo:?}");
        }
        assert_eq!((says((SUPER | SHIFT, 0x56)), says((CTRL | ALT, 0x74))), ("Super + Shift + V".into(), "Ctrl + Alt + F5".into()));
    }

    #[test]
    fn the_same_keys_are_known_however_gnome_writes_them() {
        let own = apart(&accelerator((SUPER | SHIFT, 0x56)).unwrap());
        assert_eq!(accelerator((SUPER | SHIFT, 0x56)).unwrap(), "<Super><Shift>v");
        for same in ["<Shift><Super>V", "<Mod4><Shift>v", "<super><SHIFT>v"] {
            assert_eq!(apart(same), own, "{same}");
        }
        for other in ["<Super>v", "<Super><Shift><Alt>v", "<Super><Shift>F5", "", "<Super>", "<Hyper><Super><Shift>v"] {
            assert_ne!(apart(other), own, "{other}");
        }
        assert!(strings("org.gnome.shell.keybindings toggle-message-tray ['<Super>v', '<Super>m']").iter().any(|one| apart(one) == apart("<Super>V")));
    }

    #[test]
    fn someones_other_shortcuts_stay_as_they_are() {
        for said in ["['/a/custom0/']", "['/a/custom0/', '/a/b c/']", "['/a/custom0/', \"/a/it's/\"]"] {
            assert_eq!(written(&list(said).unwrap()), said);
        }
        assert_eq!((list("@as []"), list("[]")), (Some(vec![]), Some(vec![])));
        // Anything that would come out differently isn't touched.
        for odd in ["", "nothing", "['/a/'", "['/a/','/b/']", "[1, 2]"] {
            assert_eq!(list(odd), None, "{odd}");
        }
        assert_eq!((text("'/home/sam/it's/clips'"), text("plain")), ("\"'/home/sam/it's/clips'\"".into(), "'plain'".into()));
    }
}
