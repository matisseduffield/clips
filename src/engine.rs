//! Puts it all together: one thread hears of copies, another keeps them, and the popup looks at what's there.

use crate::{
    board::{Board, Format, Raw, Rules, Taken},
    clip::Body,
    keeper::{Keeper, New},
    prefs::Prefs,
    shapes,
    vault::{self, Broken, Guard},
};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::{AtomicU64, Ordering::Relaxed}, mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel}},
    time::Duration,
};
use zeroize::Zeroizing;

pub type Then = Box<dyn FnOnce() + Send>;

pub enum Job {
    New(Taken),
    /// Puts this one back on the clipboard, and then does something, if that worked.
    Copy(String, Option<Then>),
    /// The limits may have changed.
    Tidy,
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
    /// Something that went wrong while nobody was asking.
    pub trouble: Arc<Mutex<Option<String>>>,
    /// How many copies were kept since the start.
    pub heard: Arc<AtomicU64>,
    pub jobs: SyncSender<Job>,
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn opened(folder: &Path, guard: Box<dyn Guard>, prefs: &Prefs) -> State {
    match Keeper::open(folder, guard) {
        Ok(mut keeper) => {
            (keeper.limits, keeper.to_top) = (prefs.limits(), prefs.to_top);
            State::Open(Box::new(keeper))
        }
        Err((why, guard)) => State::Broken(why, guard),
    }
}

impl Engine {
    /// `wake` is called when there's something new to show. It hears of no copies yet: whoever listens sends them to `jobs`.
    pub fn start(folder: PathBuf, prefs: &Prefs, guard: Box<dyn Guard>, board: Box<dyn Board>, wake: impl Fn() + Send + 'static) -> Self {
        let state = Arc::new(Mutex::new(opened(&folder, guard, prefs)));
        // Whatever ended the program last time, such as a power cut, it may not have been able to do this.
        let left = if let State::Open(keeper) = &mut *state.lock().unwrap() && prefs.clear_after { keeper.clear(false, now()).err() } else { None };
        let trouble = Arc::new(Mutex::new(left));
        // More than this at once means that something copies faster than anyone could read. What doesn't fit is left out.
        let (jobs, todo) = sync_channel(8);
        let rules = Arc::new(Mutex::new(prefs.rules()));
        let heard = Arc::new(AtomicU64::new(0));
        let worker = Worker { state: state.clone(), trouble: trouble.clone(), rules: rules.clone(), heard: heard.clone(), board };
        std::thread::spawn(move || worker.run(&todo, wake));
        Self { folder, state, rules, trouble, heard, jobs }
    }

    /// Goes by these settings from now on. What's too old by them goes with the next `Job::Tidy` or copy.
    pub fn follow(&self, prefs: &Prefs) {
        *self.rules.lock().unwrap() = prefs.rules();
        if let State::Open(keeper) = &mut *self.state.lock().unwrap() {
            (keeper.limits, keeper.to_top) = (prefs.limits(), prefs.to_top);
        }
    }

    /// The last thing before the program ends, if that's what was chosen: all but what's pinned goes. Nothing can be added after it.
    pub fn last_clear(state: &Mutex<State>) {
        let Ok(mut state) = state.lock() else { return };
        if let State::Open(keeper) = &mut *state {
            let _ = keeper.clear(false, now());
            *state = State::Broken(Broken::InUse, Box::new(NoGuard));
        }
    }

    /// Another copy of the program needs the files. Nothing's kept or shown until `take_back`.
    pub fn let_go(&self) {
        let mut state = self.state.lock().unwrap();
        if let State::Open(_) = &*state
            && let State::Open(keeper) = std::mem::replace(&mut *state, State::Broken(Broken::InUse, Box::new(NoGuard)))
        {
            *state = State::Broken(Broken::InUse, keeper.let_go());
        }
    }

    /// It didn't need them after all.
    pub fn take_back(&self, prefs: &Prefs) {
        let mut state = self.state.lock().unwrap();
        if let State::Broken(Broken::InUse, _) = &*state
            && let State::Broken(_, guard) = std::mem::replace(&mut *state, State::Broken(Broken::InUse, Box::new(NoGuard)))
        {
            *state = opened(&self.folder, guard, prefs);
        }
    }

    /// After damage: goes on with the last save, or with nothing. What was there is put aside, not deleted.
    pub fn repair(&self, back: bool, prefs: &Prefs) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        let State::Broken(why, guard) = &*state else { return Ok(()) };
        if matches!(why, Broken::InUse | Broken::Newer) {
            return Err(why.to_string());
        }
        if back { vault::go_back(&self.folder, &**guard, now())? } else { vault::start_again(&self.folder, now())? }
        let State::Broken(_, guard) = std::mem::replace(&mut *state, State::Broken(Broken::InUse, Box::new(NoGuard))) else { unreachable!() };
        *state = opened(&self.folder, guard, prefs);
        match &*state {
            State::Open(_) => Ok(()),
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
    state: Arc<Mutex<State>>,
    trouble: Arc<Mutex<Option<String>>>,
    rules: Arc<Mutex<Rules>>,
    heard: Arc<AtomicU64>,
    board: Box<dyn Board>,
}

impl Worker {
    fn run(mut self, todo: &Receiver<Job>, wake: impl Fn()) {
        // With a full disk, say, what's too old can't go yet. Then it's tried again after a while, not all the time.
        const LATER: u64 = 600;
        let mut soonest = 1;
        loop {
            // Sleeps until there's something to do, or until something is too old. At most a day, as the clock may be changed.
            let next = match &*self.state.lock().unwrap() {
                State::Open(keeper) => keeper.next_end().map(|end| end.saturating_sub(now()).clamp(soonest, 86_400)),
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
            soonest = 1;
            // If something in it panics, that's one copy less. Without this it would be every copy from then on, and nobody would know.
            let done = catch_unwind(AssertUnwindSafe(|| self.act(job))).unwrap_or_else(|_| Err("Something went wrong".into()));
            if let Err(why) = done {
                soonest = LATER;
                *self.trouble.lock().unwrap() = Some(why);
            }
            wake();
        }
    }

    fn act(&mut self, job: Job) -> Result<(), String> {
        match job {
            Job::New(taken) => {
                let new = match taken.raw {
                    Raw::Text(text) => New::Text(text),
                    Raw::Files(paths) => New::Files(paths),
                    picture => match shapes::shot(&picture) {
                        Some(shot) if shot.png.len() > self.rules.lock().unwrap().most_picture => return Ok(()),
                        Some(shot) => New::Picture(shot),
                        // Not a picture anyone could show, so nothing's lost.
                        None => return Ok(()),
                    },
                };
                match &mut *self.state.lock().unwrap() {
                    State::Open(keeper) => keeper.add(new, taken.source, now()).map(|_| {
                        self.heard.fetch_add(1, Relaxed);
                    }),
                    State::Broken(..) => Ok(()),
                }
            }
            Job::Copy(id, then) => {
                self.put_back(&id)?;
                if let Some(then) = then {
                    then();
                }
                Ok(())
            }
            Job::Tidy => match &mut *self.state.lock().unwrap() {
                State::Open(keeper) => keeper.tidy(now()).map(drop),
                State::Broken(..) => Ok(()),
            },
        }
    }

    fn put_back(&mut self, id: &str) -> Result<(), String> {
        let mut all: Vec<(Format, Zeroizing<Vec<u8>>)> = vec![(Format::Ours, Zeroizing::new(vec![1]))];
        let png = {
            let state = self.state.lock().unwrap();
            let State::Open(keeper) = &*state else { return Ok(()) };
            let clip = keeper.get(id).ok_or("That copy is gone")?;
            match &clip.body {
                Body::Files(paths) => {
                    all.push((Format::Files, Zeroizing::new(shapes::files_bytes(paths))));
                    None
                }
                Body::Picture { .. } => Some(keeper.picture(id, false).ok_or("That image can’t be read any more")?),
                other => {
                    all.push((Format::Text, shapes::text_bytes(other.text().unwrap_or_default())));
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
        let mut held = self.board.hold().ok_or("Another app is using the clipboard")?;
        if held.put(&all) { Ok(()) } else { Err("Windows wouldn’t take that copy".into()) }
    }
}
