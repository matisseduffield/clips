# Notes on Clips

A searchable history of what's been copied, in a popup above the taskbar. Works offline. Nothing is written in plain text.

## Parts

- `src/win.rs`: the real clipboard, Windows' own lock (DPAPI), being told when something's copied, and letters without their accents for searching. Tests touch only the lock and the letters.
- `src/board.rs`: what may be taken. It's decided before any content is read, and whatever can't be checked is skipped.
- `src/clip.rs`, `src/shapes.rs`: text, links, colours, images and files, and turning clipboard formats into them and back.
- `src/vault.rs`: the locked files. `src/keeper.rs`: the history and its limits. `src/engine.rs`: the thread that ties them together.
- `src/keys.rs`: Windows + V, and nothing else. `src/caret.rs`: where someone is typing. `src/prefs.rs`: what's chosen in the settings.
- `src/app.rs`, `src/app/`: the popup, and the settings' window in `settings.rs`. `history.rs` is the list with its search bar at the bottom: the bar is glass, a blurred copy of the rows behind it (`Blur` and `glass` in `parts.rs`, the same as in Stash). `opened.rs` is one copy on its own page, with a right-click or the right arrow key: Paste if Clips was opened with Windows + V, Copy, pin, bin, and Open for a link, which goes to the browser. Enter, Delete, the left arrow and Escape work there. Pictures are read whole on another thread, and of a text at most 20,000 letters are shown. `demo.rs` has the made-up copies.
- `src/app/copies.rs`: the page Copies in the settings' window, which the gear opens: everything as a table, for what was copied days ago. It has its own search, tabs and order, and nothing of it is kept once the page or the window goes (`Table::put_away`). Only the lines in view are drawn, and a line's small picture is made the first time it's seen. A line opens to all of that copy, two can be on the move at once (one opening, one closing), and Copy there leaves the window open. The menu of the icon still opens General. The day and the time are Windows' own (`local` in `src/win.rs`), with a fixed clock in the tests.
- `popup/`: the shared parts, copied from Swap. Only the colours and corners in `look.rs` are different.

## What's never kept

Anything marked as private by the program it came from, anything from Stash or Swap (or copied while one of them is in front, or was within the last two seconds, or up to 30 if that's chosen), and anything from an app on the ignore list. If another program is using the clipboard, a copy is waited for, up to half a minute (`wait` in `src/board.rs`), and everyone who was in front until then counts.

Windows says that a window comes to the front as soon as it asks to, even if it's then refused, and never takes that back. Up to 0.3.2 a Stash that opened without getting the front could therefore count as in front long after it had closed, and every copy was left alone until someone changed windows. Windows also says nothing when the same window is shown a second time. So the window it named last is followed until it can't be seen any more, and again when it's shown (`follow` and `settle` in `src/win.rs`).

A copy that someone may be waiting for, but that was left alone, is mentioned once under the list the next time the popup opens within ten minutes (`news` in `src/board.rs`): that Stash or Swap was open, that it was too big, or that it couldn't be read. Nothing about the copy itself is kept, and nothing's said about copies marked as private or from an ignored app.

## Holding the clipboard

The clipboard is opened with a window of Clips named as the one that has it, so that nothing else opens it at the same moment. Up to 0.3.2 a copy was lost now and then when something else read the clipboard just then. Inside Clips it's one at a time (`Hold` in `src/win.rs`).

A copy is looked at a moment after Windows tells of it, and again a few times if someone else has the clipboard. If a pick is pasted before that, the copy would be written over unread. So whatever is new on the clipboard is read first, for up to 0.6 seconds, by the same rules as always (`read_first` in `src/board.rs` and `src/win.rs`).

## Limits

500 copies and 30 days unless something else is chosen, 8 MB of text, 1 GB of images. Pinned copies stay. The room for images is chosen under History (`ROOMS` in `src/prefs.rs`, up to 20 GB): up to 0.6.0 it was 256 MB, also with "Always", and nothing said so. Under Images in the popup a meter shows how full it is (`draw_meter` in `src/app/history.rs`), by the same count that decides what has to go (`room_used` in `src/keeper.rs`). From seven eighths on it's amber and "More" gives the next size at once. It takes its place from the list, so the popup is as high as under any other kind. If the settings can't be read, or say something senseless there, it's the most there is, so that nothing goes. Nothing goes because of its age until the clock has been steady for ten minutes, as a PC may start with a wrong one (`src/clock.rs`). A damaged history is put aside, never written over. Nor are the settings: if something holds on to their file at the start, nothing is kept and nothing goes until they've been read, which is tried every five seconds (`read_again` in `src/app.rs`). A history that something holds on to, or whose key Windows won't open yet, is tried again as well: after five seconds, then less and less often, and whenever something is copied or the popup opens (`open_late` in `src/engine.rs`).

At the end, also when the PC is shut down, whatever was copied just now is still kept, for which it takes up to three seconds, and "Clear by itself: When I quit" is done (`finish` in `src/engine.rs`). "After a restart" is done at the first start since someone signed in. Windows forgets the mark for that by itself (`Session` in `src/win.rs`); the time the PC has been on says nothing, as an ordinary shutdown doesn't start it over.

If a copy can't be kept, or a pick doesn't reach the clipboard, one message from Windows says so at once (`aloud` in `src/engine.rs`).

Text keeps its bold, colours and links: what programs put on the clipboard as "HTML Format" is kept beside the words, up to 4 MB each and 64 MB in all, and goes back with them, so a program that only wants plain words gets those. It's only read once a copy may be kept, never sooner than the words. It's a file in `pictures`, locked the same way, and goes with its copy. A file there never changes, which Kit's backup counts on: the same words with another look get a new one. If it's damaged, or over the 64 MB, the words are pasted plain. It isn't shown in Clips itself. Shift + Enter leaves it out for one paste (`As::Plain` in `src/engine.rs`), in the list and on a copy's own page: only the words go to the clipboard, so whatever is pasted after that is plain too. What's kept doesn't change, and images and files are pasted as always. "Keep bold, colours and links" under History switches it off, also for what was kept before.

Files are in `%APPDATA%\Clips`: `clips.dat`, `clips latest.dat` (the save before), `pictures`, `set aside`, and `settings.json`.

## Windows + V

Clips first asks for the keys the ordinary way. Windows has them already, so it then sees keys before others do, for as long as the switch is on. Only V is looked at, and whether the Windows key is held. No Windows setting is changed. It can't work while a program that runs as administrator is in front: Windows' own list opens then. Windows + V with Ctrl, Alt or Shift is passed on. Windows stops asking a listener that was ever too slow, without a word, so it's put in afresh when the PC is unlocked or wakes up. And again 5, 15, 45 and 120 seconds after the start and when a bar comes, as whoever asked last gets the keys first, and Smooth has a list of its own on the same ones.

Once V has been kept, Clips presses 0xE8 itself, a key that nobody has: then the Start menu stays shut, and Windows says that Clips' keys were pressed, which lets it come to the front. Others press that same key for the first reason, Smooth each time it opens its Start and AutoHotkey too. Up to 0.4.0 Clips always listened for it along with the Windows key, so it opened on the Windows key alone. Now it only listens while it's about to press it itself, and counts (`Expected` in `src/keys.rs`).

A pick is pasted by pressing Ctrl + V in the window that was in front, if it's in front again. Otherwise it's only copied. With Ctrl, Alt, Shift or the Windows key held that would be another shortcut, so it waits until they're let go, up to 3 seconds.

`cargo test --offline --test keys -- --ignored --test-threads=1` takes the keys and really presses them, beside another listener that does as Smooth does. For Wine or a spare PC. With `windows_lets` at the end it only takes them for a moment and gives them back, without pressing anything.

## The icon

A taskbar that replaces Windows' own, such as Smooth, may start after Clips. Then the icon went to the other bar, and nobody sees it. So it's put there again 5, 15, 45 and 120 seconds after the start and after a bar says it's new, and when something is copied, at most once a minute. There's never a second one, and nothing wakes up otherwise. The same as in Charge.

`cargo test --offline --workspace` also runs the tests in `popup/`.

## Where it opens, and when it goes

It stands on the bar, over where its icon was clicked. The screen says where its bar is, not the click: a taskbar such as Smooth can show icons in a window of its own, anywhere on the screen, and up to 0.2.3 the popup then opened there, and again every time after that. With no icon known it opens above the end of the bar.

Windows + V opens it where someone is typing: 8 px over the line, its words starting right at the text cursor, or under the line if there's too little room over it and more below (`at_line` in `popup/src/platform.rs`). If nobody is typing, or the program won't say where, it's over the icon as with a click. "Open at" in the settings can also say Taskbar or Mouse. The newest copy is chosen already, so Enter pastes it, as in Windows' own list. One that was copied the moment before, and only gets there in the first second, takes its place. Once the arrows were used the light stays on the same copy, whatever comes. The mouse puts it out after 6 px, not sooner, as a table shakes while someone types. Page Up, Page Down, Home and End go through the list too, the last two while nothing is typed. Delete held down only takes one copy, and with letters marked in the search box it's for those.

`src/caret.rs` asks for the place, never for what's written there, and only when the keys are pressed. First the question that magnifiers ask, which Windows answers for ordinary programs and browsers for themselves, then Windows' own knowledge of the cursor it draws, then the question that screen readers ask, for Windows' newer apps and the terminal. Browsers and apps made of one never get that last one: it makes them keep a second copy of every page from then on. Nobody is waited for longer than 0.2 s. `cargo run --example caret -- 30` says for 30 seconds what the program in front answers.

With the focus it goes when that's lost. Windows doesn't always give it the focus, and until it does, it's looked at 33 times a second whether someone clicks beside it or another program comes to the front (`Watch` in `popup/src/platform.rs`). That stops as soon as it has the focus or is closed, so nothing runs while it's closed.

To replace the program without the popup opening, start it with `--minimized`.

## Quick and light

What a screen is copied as, four bytes a dot, is read by Clips itself (`usual` in `src/shapes.rs`); every other kind goes to the decoder, and so does anything that doesn't look right. Making pictures small is `smaller` there. Both give the same dots as the library to the last bit, which their tests check on thousands of made-up ones, so a picture kept by an older version is still known when it's copied again.

Searching looks through text without accents as it is, and only writes the rest out in plain letters first (`Searched` in `src/win.rs`). What Windows makes of the letters of European languages is asked for once.

Fonts that Windows lends for emoji and other scripts are used where they are, not read into memory (`Mapped` in `popup/src/look.rs`).

The window is drawn with Direct3D 11 (`popup/src/run.rs` and `d3d.rs`), and the graphics card is let go of 20 seconds after it closed. OpenGL's driver would keep some 50 MB for as long as the program runs. Everything that comes from other people is built for size, except what draws, locks and reads pictures (`Cargo.toml`).

Until the popup is opened, nothing is read or drawn for it, whatever gets copied (`stay_away` in `src/app.rs`). Up to 0.5.1 every screenshot copied before the first opening stayed in memory as a small picture.

Where the icon was pressed is saved once the popup has closed (`elsewhere` in `src/app.rs`), as a checked save takes 10 to 15 ms.

## Movement and sounds

`popup/src/motion.rs` has all the curves: 0.14 s for small things, 0.22 s for pages and rows, 0.11 s to close. Everything carries on from where it is when interrupted, and is there at once when Windows' "Animation effects" is off. Picking, pasting and typing never wait for it.

`src/sounds.rs` works the sounds out; there are no files. They're off at first, and so is the one for new copies. To listen to them as files:

    CLIPS_SOUNDS=<folder> cargo test --offline --test keeping sounds_as_files -- --ignored

## Who gets the keyboard back

Closed with Windows + V, Escape or a pick, the popup hands the keyboard back at once, before it fades: to the window that was in front when Windows + V was pressed. If that one is gone, or the popup was opened over the settings or by its icon, it goes to the window used last. After a click elsewhere it stays where the click was. Only the window from which Windows + V was pressed ever gets a paste. The rule is `heir` in `popup/src/platform.rs`.

## "Close window"

The bar and Alt + F4 can ask the settings and the popup to close. The window library then ends the program unless it's told not to, so `asked_to_close` in `src/app.rs` only puts the window away. Quit is in the menu of the icon, and only there.

## What's typed while it opens

After a rest the graphics card takes a moment to get ready. The popup is brought to the front before the app even hears that it's open, and until then the app waits (`first_in_front` in `popup/src/platform.rs`, `hold` in `popup/src/run.rs`): with the app busy, Windows would leave the keyboard with the program before it. The search box asks for it before it's drawn, so that it also gets the letters that arrive with the very first picture (`search_field` in `src/app/history.rs`).

Text from other programs can be pasted into the search box, and what's cut there goes to the clipboard like anywhere else (`share_clipboard` in `popup/src/run.rs`). The demo doesn't have that.

## Windows + V over Clips itself

The window library asks for keys straight from the keyboard as well. Windows then skips Clips' own listener while a window of Clips is in front, so Windows + V went to Windows, and the release of V got lost. Clips doesn't need those, so `keys_only_once` in `popup/src/platform.rs` gives them back at the start. Over the popup Windows + V closes it, over the settings it opens the history. Pressed again before the popup can be seen, which takes longer on a busy PC, it changes nothing (`on_its_way`): up to 0.5.0 that closed it, and neither press seemed to do anything.

## Windows' own taskbar, and others

`popup/src/taskbar.rs` finds out whose bar is in use. With Windows' own the popup stays 8 px from it, also on a small screen, from under the ^ arrow, and with a bar that hides by itself or sits on another edge. White parts of the icon turn dark on a light bar. If the icon is under the ^ arrow, one message says so, once ever (`tip-shown` beside the settings). With another bar, such as Smooth, none of that counts: the popup stands on the bar and the icon stays as it was.

## Building

Rust 1.95 or newer.

    cargo test --offline
    cargo build --offline --release

A test build does nothing when it's started, so it can't listen to the real clipboard by mistake.

The copy for filming has made-up copies, its own name and files (in "Made-up copies" beside it, or where `CLIPSDEMO_DIR` says), and no way to the real clipboard, the keyboard hook, pasting or the start list. It's decided when it's built, so no argument turns it into the real one, and it doesn't build with both:

    cargo build --offline --release --no-default-features --features demo

`--minimized` starts it hidden, a plain start opens the popup, `--settings` opens the settings, `--new` adds the next made-up copy, `--quit` ends it.

Pictures of every state, without a window:

    CLIPS_PICTURES=<folder> cargo test --offline pictures -- --ignored

In the moving picture on the page, the app's own code drew its windows, with made-up content. The desktop, pointer and captions were drawn around them, and some waits are shorter than in real life. It isn't a recording of a screen.

## Random use

`src/app/monkey.rs` presses anything in any order while things are copied and time goes by, and starts with settings files full of nonsense. `MONKEYS=500 cargo test monkey -- --nocapture` for a long run, `MONKEY=<start> MONKEYS=1` for one of them again.

## What's new

`CHANGELOG.md` has every version, newest first. It's written once and used three times: About shows the line below the newest heading,
GitHub's release has the whole entry, and `update.txt` gets its short lines from it.

- The heading is `## 0.0.0 · 1 January 2027`, and the line below it says the main thing in at most 60 characters, without markdown.
- Then what someone notices, a line each, about five at most. New things first.
- Small faults aren't listed one by one: "Bug fixes and improvements" covers them. One gets its own line only if people ran into it, or have to do something.

## New versions

A card above the popup asks once how someone wants them: automatically, only to be told, or not at all. Until there's an answer, and after a
no, GitHub is never asked for anything. The About page has a switch for each, and resetting the settings brings the card back. Someone who
answered in Kit isn't asked again here, and a copy from the Microsoft Store has neither card nor switches. With either switch on it asks
GitHub right away and then once a day, for one small text beside the newest release, `update.txt`. GitHub sees the name Clips and an
address, as with any download, and nothing else.

- `renew/` does the work and has no window code: looking, getting, checking, putting in place. `popup/src/notice.rs` is what's seen: a
  dot on the icon, a badge on the popup's corner, the page it opens, a line in the menu, and the card and switch on the About page.
  Both are the same in every app.
- With "Update automatically" on, a new version is got and put in place by itself, but only while nothing of it can be seen, and not over a
  game or a film. Without internet it tries again later without a word. A version that didn't start isn't tried a second time by itself.
  Kit leaves an app that's running and does this alone, so the two never do it at once.
- Leaving the badge alone changes nothing. **Later** hides it for that version; the menu and the About page still have the update. The
  badge comes back with the next version.
- `update.txt` says the version, the size and the SHA-256 of the program, and is signed (ECDSA, P-256, by Windows' own code). The public
  half of the key is `KEYS` in `renew/src/lib.rs`. The other half is only on the PC that makes the releases, where Windows doesn't give
  it out. Another app's text, an older version, or a text or program with one bit changed is refused before anything is run. Windows'
  virus scanner sees it too.
- The new program is put beside the old one, the settings and the list are copied to `previous`, and the two change names. The list
  goes from there as soon as anything is deleted from the real one. If the new one doesn't say
  within a minute that it has started, the old one and its files come back. Otherwise the old one stays as `Clips (previous).exe`.

A release, on the PC with the key:

1. The tag `v0.3.0` makes GitHub test, build and put up a draft, which nobody else sees. The build's log has the SHA-256 of `Clips.exe`.
2. Download `Clips.exe` from the draft and compare: `Get-FileHash Clips.exe` has to say the same as the log.
3. Sign it with the tool there, which writes `update.txt`, and upload that to the draft.
4. Only then publish the draft as the latest release. Apps look at the latest one only, and one without `update.txt` tells nobody anything.

`cargo test -p renew --features renew/trial` runs the whole of it with programs that take each other's place. With that feature
`RENEW_FROM` and `RENEW_KEY` say whom to ask and which key counts; the real program doesn't have it.

## The links in About

Below the version are the app's page on taskbar.cc, its source code and an address to write to (`popup/src/links.rs`, the same file in every app).
The app itself doesn't go online for them: a press hands the address to the browser, or to whatever someone writes mail with. As not every
PC has that, the button then shows the address for a few seconds.

The row below them says what the newest version brought: the first line of `CHANGELOG.md`, which is built into the program. A press
opens the whole list on GitHub. A test holds that the list starts with the version in `Cargo.toml`. While a new version waits, its card
has that place.

## Linux

- `popup/src/linux` is the part all the apps share (the icon, the window, keys, the clipboard, the keyring), and `src/linux.rs` is this app's own. Windows' code is as it was: everything else sits behind `cfg`. Words that differ go through `here(windows, linux)`, and the tests see those of Windows.
- The window goes through X11, also on Wayland: only there may a program put its popup beside the bar. Started once more, the app opens its popup, so any desktop can put it on a key.
- The keys that open the popup are chosen in the settings (`popup/src/linux/combo.rs`). On X11 the app asks for them itself. Gnome with Wayland
  gives a program no keys outside its own windows, so there they go into Gnome's own list of custom shortcuts through `gsettings`, under a
  place of Clips' own; the other entries stay as they are, and keys that something else has are refused. Pressed, Gnome starts Clips once
  more, which opens the popup. The entry stays after Clips is removed unless the switch was turned off first. Other desktops with Wayland
  leave it to the person.
- Nothing in `popup/src/linux` may ask egui anything: it's often called from inside `ctx.input(...)`, and asking there waits forever. What it
  needs to know, such as how big things are drawn, `run.rs` tells it in each frame.
- Keys are locked with the desktop's keyring (Secret Service). Without one nothing secret is written.
- `linux/pack.py` makes the `.deb` and the `.tar.gz`, `linux/try.sh` installs one and starts it, and `linux/THIRD-PARTY.txt` lists what's built into the program there.
- A release has a tag of its own, `linux-v` and the version, and is never marked as the latest: that's where the apps on Windows look for theirs. GitHub makes a draft with the text in `linux/news.md`. The link in the README goes to that release, so it changes along.

### New versions on Linux

The card, the switches and the code are the same as on Windows, and so is the key. What's different is in `renew/src/linux`:

- The signed text is in this repository: `linux/new/deb.txt` for the package and `linux/new/tar.txt` for the archive. It's only put there
  once the release is public. Without it nobody is told anything.
- Each text names what it's for, "Clips for Linux" or "Clips for Linux, deb", so none of them goes for the other, for another app or for Windows.
- Unpacked somewhere you may write, Clips swaps its own program, as on Windows. The old one stays beside it as `clips (previous)`.
- The `.deb` is the system's. It brings a small program, `renew-clips`, which the system runs as its administrator through `pkexec`. That
  one trusts nothing it's handed: it checks the signature and the sum once more, takes only this app's package and nothing older than
  what's there, and lets `apt-get` install it. As it can do nothing else, whoever sits at the computer isn't asked for a password
  (`allow_active` in the rule that `linux/pack.py` writes). Anyone else is.
- A copy that came some other way, such as a package somebody else made, has neither card nor switches.
- By itself it only happens while nothing of Clips can be seen, nothing fills the screen, and what was copied here last isn't needed anymore.

A release for Linux: the draft's two files are compared with the build's log and signed, each for its own name:
`sign "Clips for Linux" 0.10.2 Clips-0.10.2-linux.tar.gz` and `sign "Clips for Linux, deb" 0.10.2 Clips-0.10.2.deb`. Publish the release, never as the
latest, and only then commit the two texts to `linux/new`.
