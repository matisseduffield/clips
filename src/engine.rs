//! Puts it all together: one thread hears of copies, another keeps them, and the popup looks at what's there.

use crate::{
    board::{Board, Format, Raw, Rules, Skip, Taken},
    clip::Body,
    clock::{Clock, Look},
    keeper::{Keeper, New},
    prefs::Prefs,
    shapes,
    vault::{self, Broken, Guard},
    win,
};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::{AtomicU64, Ordering::Relaxed}, mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel}},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

pub type Then = Box<dyn FnOnce() + Send>;

/// How text goes back to the clipboard. Everything else is always as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum As {
    /// With its bold, colours and links, if those were kept.
    Copied,
    /// Only the words.
    Plain,
}

pub enum Job {
    New(Taken),
    /// Puts this one back on the clipboard, and then does something, if that worked.
    Copy(String, As, Option<Then>),
    /// The limits may have changed.
    Tidy,
    /// The program is about to end. Whatever came before this is done first, and then it's answered.
    Last(SyncSender<()>),
}

/// The history, or why there's none.
pub enum State {
    Open(Box<Keeper>),
    Broken(Broken, Box<dyn Guard>),
}

pub struct Engine {
    pub folder: PathBuf,
    pub state: Arc<Mutex<State>>,
    pub rules: Arc<Mutex<Rules>>,
    wanted: Arc<Mutex<Wanted>>,
    /// Something that went wrong while nobody was asking.
    pub trouble: Arc<Mutex<Option<String>>>,
    /// What can't wait until someone looks: what it is, and why.
    pub aloud: Arc<Mutex<Option<(&'static str, String)>>>,
    /// Why the last copy was left alone, and when, if it was. Never what it was.
    pub missed: Arc<Mutex<Option<(Skip, u64)>>>,
    /// How many copies were kept since the start.
    pub heard: Arc<AtomicU64>,
    pub jobs: SyncSender<Job>,
}

/// The time since someone signed in to Windows.
pub trait Session: Send {
    /// Nobody has said `seen` in it yet.
    fn is_new(&self) -> bool;
    fn seen(&self);
}

/// Where nobody signs in.
struct Always;

impl Session for Always {
    fn is_new(&self) -> bool {
        false
    }
    fn seen(&self) {}
}

/// What a history that opens late has to go by.
struct Wanted {
    session: Box<dyn Session>,
    prefs: Prefs,
    /// It hasn't been open yet, so what the start does with it is still to be done.
    first: bool,
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Wanted {
    /// What the start does with a history, once it's open and it's known what was chosen.
    fn begin(&mut self, keeper: &mut Keeper) -> Result<(), String> {
        self.first = false;
        if self.prefs.unread {
            return Ok(());
        }
        if self.prefs.clear_after || self.prefs.clear_restart && self.session.is_new() {
            // Whatever ended the program last time, such as a power cut, it may not have been able to do this.
            keeper.clear(false, now())?;
        }
        self.session.seen();
        Ok(())
    }
}

fn opened(folder: &Path, guard: Box<dyn Guard>, prefs: &Prefs) -> State {
    match Keeper::open(folder, guard) {
        Ok(mut keeper) => {
            // Whether the clock is right isn't known yet.
            (keeper.limits, keeper.to_top, keeper.ages) = (prefs.limits(), prefs.to_top, false);
            State::Open(Box::new(keeper))
        }
        Err((why, guard)) => State::Broken(why, guard),
    }
}

/// Tries again with one that may have been held up. Then it's as if it had been open from the start.
fn open_late(folder: &Path, state: &mut State, wanted: &Mutex<Wanted>) -> Result<(), String> {
    if !matches!(state, State::Broken(why, _) if why.may_pass()) || vault::is_held(folder) {
        return Ok(());
    }
    let State::Broken(_, guard) = std::mem::replace(state, State::Broken(Broken::LetGo, Box::new(NoGuard))) else { unreachable!() };
    let mut wanted = wanted.lock().unwrap();
    *state = opened(folder, guard, &wanted.prefs);
    let State::Open(keeper) = state else { return Ok(()) };
    if wanted.first { wanted.begin(keeper) } else { Ok(()) }
}

impl Engine {
    /// `wake` is called when there's something new to show. It hears of no copies yet: whoever listens sends them to `jobs`.
    pub fn start(folder: PathBuf, prefs: &Prefs, guard: Box<dyn Guard>, board: Box<dyn Board>, wake: impl Fn() + Send + 'static) -> Self {
        Self::start_by(Box::new(|| (now(), win::been_on())), folder, prefs, guard, board, wake)
    }

    /// The same, knowing whether Windows was restarted since the last time.
    pub fn start_in(session: Box<dyn Session>, folder: PathBuf, prefs: &Prefs, guard: Box<dyn Guard>, board: Box<dyn Board>, wake: impl Fn() + Send + 'static) -> Self {
        Self::start_with(session, Box::new(|| (now(), win::been_on())), folder, prefs, guard, board, wake)
    }

    /// The same by another clock, for tests.
    pub fn start_by(clock: Look, folder: PathBuf, prefs: &Prefs, guard: Box<dyn Guard>, board: Box<dyn Board>, wake: impl Fn() + Send + 'static) -> Self {
        Self::start_with(Box::new(Always), clock, folder, prefs, guard, board, wake)
    }

    fn start_with(session: Box<dyn Session>, clock: Look, folder: PathBuf, prefs: &Prefs, guard: Box<dyn Guard>, board: Box<dyn Board>, wake: impl Fn() + Send + 'static) -> Self {
        let mut state = opened(&folder, guard, prefs);
        let mut wanted = Wanted { session, prefs: prefs.clone(), first: true };
        let left = if let State::Open(keeper) = &mut state { wanted.begin(keeper).err() } else { None };
        let (state, wanted) = (Arc::new(Mutex::new(state)), Arc::new(Mutex::new(wanted)));
        let trouble = Arc::new(Mutex::new(left));
        let aloud = Arc::new(Mutex::new(None));
        // More than this at once means that something copies faster than anyone could read. What doesn't fit is left out.
        let (jobs, todo) = sync_channel(8);
        let rules = Arc::new(Mutex::new(prefs.rules()));
        let heard = Arc::new(AtomicU64::new(0));
        let worker = Worker { folder: folder.clone(), wanted: wanted.clone(), state: state.clone(), trouble: trouble.clone(), aloud: aloud.clone(), rules: rules.clone(), heard: heard.clone(), board, clock: Clock::new(clock), early: Vec::new(), tries: 0, told: false };
        std::thread::spawn(move || worker.run(&todo, wake));
        Self { folder, state, rules, wanted, trouble, aloud, missed: Arc::default(), heard, jobs }
    }

    /// Goes by these settings from now on. What's too old by them goes with the next `Job::Tidy` or copy.
    pub fn follow(&self, prefs: &Prefs) {
        *self.rules.lock().unwrap() = prefs.rules();
        self.wanted.lock().unwrap().prefs = prefs.clone();
        if let State::Open(keeper) = &mut *self.state.lock().unwrap() {
            (keeper.limits, keeper.to_top) = (prefs.limits(), prefs.to_top);
        }
    }

    /// The settings couldn't be read when it started, and now they have been: what the start would have done with them.
    pub fn begin(&self) -> Result<(), String> {
        match &mut *self.state.lock().unwrap() {
            State::Open(keeper) => self.wanted.lock().unwrap().begin(keeper),
            State::Broken(..) => {
                self.wanted.lock().unwrap().first = true;
                Ok(())
            }
        }
    }

    /// The last thing before the program ends. What was copied just now is still kept, unless that takes too long, and with `clear`
    /// everything goes that isn't pinned.
    pub fn finish(jobs: &SyncSender<Job>, state: &Mutex<State>, clear: bool) {
        // Windows gives up on a program after five seconds when the PC is shut down.
        let until = Instant::now() + Duration::from_secs(3);
        let (done, answer) = sync_channel(1);
        let mut last = Job::Last(done);
        while let Err(TrySendError::Full(job)) = jobs.try_send(last) {
            if Instant::now() > until {
                break;
            }
            last = job;
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = answer.recv_timeout(until.saturating_duration_since(Instant::now()));
        if clear {
            Self::last_clear(state);
        }
    }

    /// If that's what was chosen: all but what's pinned goes. Nothing can be added after it.
    pub fn last_clear(state: &Mutex<State>) {
        let Ok(mut state) = state.lock() else { return };
        if let State::Open(keeper) = &mut *state {
            let _ = keeper.clear(false, now());
        }
        *state = State::Broken(Broken::LetGo, Box::new(NoGuard));
    }

    /// Another copy of the program needs the files. Nothing's kept or shown until `take_back`.
    pub fn let_go(&self) {
        let mut state = self.state.lock().unwrap();
        *state = match std::mem::replace(&mut *state, State::Broken(Broken::LetGo, Box::new(NoGuard))) {
            State::Open(keeper) => State::Broken(Broken::LetGo, keeper.let_go()),
            // Or it would be tried again meanwhile.
            State::Broken(why, guard) if why.may_pass() => State::Broken(Broken::LetGo, guard),
            broken => broken,
        };
    }

    /// It didn't need them after all.
    pub fn take_back(&self, prefs: &Prefs) {
        let mut state = self.state.lock().unwrap();
        if let State::Broken(Broken::LetGo, _) = &*state
            && let State::Broken(_, guard) = std::mem::replace(&mut *state, State::Broken(Broken::LetGo, Box::new(NoGuard)))
        {
            *state = opened(&self.folder, guard, prefs);
        }
        drop(state);
        // The next one to go is worked out again, or the next try.
        self.ask(Job::Tidy);
    }

    /// After damage: goes on with the last save, or with nothing. What was there is put aside, not deleted.
    pub fn repair(&self, back: bool, prefs: &Prefs) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        if matches!(*state, State::Broken(Broken::Key, _)) {
            // Windows may be ready by now, and then nothing's wrong with it.
            open_late(&self.folder, &mut state, &self.wanted)?;
        }
        let State::Broken(why, guard) = &*state else { return Ok(()) };
        if matches!(why, Broken::InUse | Broken::LetGo | Broken::Newer) {
            return Err(why.to_string());
        }
        if back { vault::go_back(&self.folder, &**guard, now())? } else { vault::start_again(&self.folder, now())? }
        let State::Broken(_, guard) = std::mem::replace(&mut *state, State::Broken(Broken::InUse, Box::new(NoGuard))) else { unreachable!() };
        *state = opened(&self.folder, guard, prefs);
        self.wanted.lock().unwrap().first = false;
        match &*state {
            State::Open(_) => {
                self.wanted.lock().unwrap().session.seen();
                Ok(())
            }
            State::Broken(why, _) => Err(why.to_string()),
        }
    }

    pub fn ask(&self, job: Job) {
        // It only waits if there's a lot to do, and what was pressed mustn't get lost.
        let _ = self.jobs.send(job);
    }
}

/// Holds the place for a moment.
struct NoGuard;

impl Guard for NoGuard {
    fn lock(&self, _: &[u8]) -> Result<Vec<u8>, String> {
        Err(String::new())
    }
    fn unlock(&self, _: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
        Err(String::new())
    }
}

struct Worker {
    folder: PathBuf,
    wanted: Arc<Mutex<Wanted>>,
    state: Arc<Mutex<State>>,
    trouble: Arc<Mutex<Option<String>>>,
    aloud: Arc<Mutex<Option<(&'static str, String)>>>,
    rules: Arc<Mutex<Rules>>,
    heard: Arc<AtomicU64>,
    board: Box<dyn Board>,
    clock: Clock,
    /// Copied since the clock was last changed, and before it could be believed.
    early: Vec<String>,
    /// How often a history that's held up has been tried in a row.
    tries: u32,
    /// It has been said that nothing's kept.
    told: bool,
}

impl Worker {
    fn run(mut self, todo: &Receiver<Job>, wake: impl Fn()) {
        // With a full disk, say, what's too old can't go yet. Then it's tried again after a while, not all the time.
        const LATER: u64 = 600;
        // A history that couldn't be opened is tried again after this, and then less and less often.
        const AGAIN: u64 = 5;
        let (mut soonest, mut again) = (1, AGAIN);
        loop {
            // Sleeps until there's something to do, or until something is too old. At most a day, as the clock may be changed.
            let next = match &*self.state.lock().unwrap() {
                State::Open(keeper) => {
                    (again, self.tries, self.told) = (AGAIN, 0, false);
                    keeper.next_end().map(|end| end.saturating_sub(self.clock.now()).max(self.clock.left()).clamp(soonest, 86_400))
                }
                State::Broken(why, _) if why.may_pass() => {
                    self.tries += 1;
                    let next = again;
                    again = (2 * next).min(LATER);
                    Some(next)
                }
                State::Broken(..) => None,
            };
            let job = match next {
                Some(seconds) => match todo.recv_timeout(Duration::from_secs(seconds)) {
                    Err(RecvTimeoutError::Timeout) => Job::Tidy,
                    Ok(job) => job,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match todo.recv() {
                    Ok(job) => job,
                    Err(_) => return,
                },
            };
            if let Job::Last(done) = job {
                let _ = done.send(());
                return;
            }
            soonest = 1;
            // If something in it panics, that's one copy less. Without this it would be every copy from then on, and nobody would know.
            let done = catch_unwind(AssertUnwindSafe(|| {
                // Also before a new copy, or it would be lost.
                let late = open_late(&self.folder, &mut self.state.lock().unwrap(), &self.wanted);
                let time = self.tell_time();
                self.act(job).and(late).and(time)
            }))
            .unwrap_or_else(|_| Err("Something went wrong".into()));
            if let Err(why) = done {
                soonest = LATER;
                *self.trouble.lock().unwrap() = Some(why);
            }
            wake();
        }
    }

    /// What's too old only goes by a clock that has been steady for a while. If it's put right before that, so is the age of what was
    /// copied meanwhile.
    fn tell_time(&mut self) -> Result<(), String> {
        let changed = self.clock.look();
        let steady = self.clock.left() == 0;
        if steady {
            self.early.clear();
        }
        let State::Open(keeper) = &mut *self.state.lock().unwrap() else { return Ok(()) };
        keeper.ages = steady;
        match changed {
            Some(by) if !self.early.is_empty() => keeper.shift(&self.early, by, self.clock.now()),
            _ => Ok(()),
        }
    }

    fn act(&mut self, job: Job) -> Result<(), String> {
        match job {
            Job::New(taken) => {
                let new = match taken.raw {
                    Raw::Text(text) => New::Text(text),
                    Raw::Styled(text, style) => New::Styled(text, style),
                    Raw::Files(paths) => New::Files(paths),
                    picture => match shapes::shot(picture) {
                        Some(shot) if shot.png.len() > self.rules.lock().unwrap().most_picture => return Ok(()),
                        Some(shot) => New::Picture(shot),
                        // Not a picture anyone could show, so nothing's lost.
                        None => return Ok(()),
                    },
                };
                match &mut *self.state.lock().unwrap() {
                    State::Open(keeper) => keeper.add(new, taken.source, self.clock.now()).map(|id| {
                        self.heard.fetch_add(1, Relaxed);
                        if self.clock.left() > 0 && !self.early.contains(&id) {
                            self.early.push(id);
                        }
                    }),
                    State::Broken(why, _) => {
                        // Held up for a moment is no news, and once is enough.
                        let news = *why != Broken::LetGo && (!why.may_pass() || self.tries > 4);
                        if news && !std::mem::replace(&mut self.told, true) {
                            *self.aloud.lock().unwrap() = Some(("New copies aren’t kept", why.to_string()));
                        }
                        Ok(())
                    }
                }
            }
            Job::Copy(id, how, then) => {
                if let Err(why) = self.put_back(&id, how) {
                    // The popup has gone by now, and whoever picked it would only find something else pasted.
                    *self.aloud.lock().unwrap() = Some(("Nothing was copied", why));
                    return Ok(());
                }
                if let Some(then) = then {
                    then();
                }
                Ok(())
            }
            Job::Tidy => match &mut *self.state.lock().unwrap() {
                State::Open(keeper) if keeper.ages => keeper.tidy(self.clock.now()).map(drop),
                _ => Ok(()),
            },
            Job::Last(_) => Ok(()),
        }
    }

    fn put_back(&mut self, id: &str, how: As) -> Result<(), String> {
        let mut all: Vec<(Format, Zeroizing<Vec<u8>>)> = vec![(Format::Ours, Zeroizing::new(vec![1]))];
        let png = {
            let state = self.state.lock().unwrap();
            let keeper = match &*state {
                State::Open(keeper) => keeper,
                // Or whatever is on the clipboard already would be pasted instead.
                State::Broken(why, _) => return Err(why.to_string()),
            };
            let clip = keeper.get(id).ok_or("That copy is gone")?;
            match &clip.body {
                Body::Files(paths) => {
                    all.push((Format::Files, Zeroizing::new(shapes::files_bytes(paths))));
                    None
                }
                Body::Picture { .. } => Some(keeper.picture(id, false).ok_or("That image can’t be read any more")?),
                other => {
                    all.push((Format::Text, shapes::text_bytes(other.text().unwrap_or_default())));
                    // Whoever pastes takes the best they understand.
                    if how == As::Copied
                        && self.rules.lock().unwrap().style
                        && let Some(style) = keeper.style(id)
                    {
                        all.push((Format::Html, style));
                    }
                    None
                }
            }
        };
        if let Some(png) = png {
            let picture = shapes::picture(&png).ok_or("That image can’t be read any more")?;
            all.push((Format::DibV5, Zeroizing::new(shapes::dib_v5(&picture))));
            all.push((Format::Png, png));
        }
        let all: Vec<(Format, &[u8])> = all.iter().map(|(format, bytes)| (*format, bytes.as_slice())).collect();
        self.board.read_first();
        let mut held = self.board.hold().ok_or("Another app is using the clipboard")?;
        if held.put(&all) { Ok(()) } else { Err(popup::here("Windows wouldn’t take that copy", "That couldn’t be copied").into()) }
    }
}
