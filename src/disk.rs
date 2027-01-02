//! Writing files so that there's always a whole one, the way Stash does it.

use std::{fs, io, io::Write, path::Path, time::Duration};

const CHANGED: &str = "Couldn’t save: the disk didn’t keep what was written.";

/// Virus scanners hold on to a file for a moment, and Windows then refuses to touch it.
pub fn patiently<T>(mut action: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for wait in [10, 30, 60, 120, 250, 500] {
        match action() {
            // 5 is access denied, 32 and 33 mean another program has it open.
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33)) => std::thread::sleep(Duration::from_millis(wait)),
            done => return done,
        }
    }
    action()
}

/// Whether another program has it open just now. Looks once and doesn't wait.
pub fn is_held(path: &Path) -> bool {
    #[cfg(windows)]
    use std::os::windows::fs::OpenOptionsExt;
    #[cfg(windows)]
    return matches!(fs::OpenOptions::new().read(true).share_mode(0).open(path), Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33)));
    #[cfg(not(windows))]
    fs::File::open(path).is_ok_and(|file| matches!(file.try_lock_shared(), Err(fs::TryLockError::WouldBlock)))
}

/// Opens it so that nobody else can have it meanwhile. None if someone has.
pub fn only(path: &Path) -> io::Result<Option<fs::File>> {
    let mut how = fs::OpenOptions::new();
    how.write(true).create(true).truncate(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        match patiently(|| how.share_mode(0).open(path)) {
            Err(e) if e.raw_os_error() == Some(32) => Ok(None),
            done => done.map(Some),
        }
    }
    #[cfg(not(windows))]
    {
        let file = how.open(path)?;
        // One that's just ending takes a moment.
        for wait in [10, 30, 60, 120, 250, 500, 0] {
            match file.try_lock() {
                Ok(()) => return Ok(Some(file)),
                Err(fs::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(wait)),
                Err(fs::TryLockError::Error(e)) => return Err(e),
            }
        }
        Ok(None)
    }
}

/// Writes beside the target, flushes, checks, then swaps it in: a crash leaves the old file or the new one, never half of one.
pub fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let failed = |e: io::Error| format!("Couldn’t save: {e}");
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(failed)?;
    }
    let mut name = path.file_name().ok_or("Couldn’t save: that isn’t a file name.")?.to_owned();
    name.push(".tmp");
    let fresh = path.with_file_name(name);
    let written = patiently(|| fs::File::create(&fresh))
        .and_then(|mut file| file.write_all(bytes).and_then(|()| file.sync_all()))
        .map_err(failed)
        .and_then(|()| match patiently(|| fs::read(&fresh)) {
            Ok(back) if back == bytes => Ok(()),
            Ok(_) => Err(CHANGED.to_owned()),
            Err(e) => Err(failed(e)),
        })
        .and_then(|()| patiently(|| fs::rename(&fresh, path)).map_err(failed));
    if written.is_err() {
        let _ = fs::remove_file(&fresh);
    }
    written?;
    match patiently(|| fs::read(path)) {
        Ok(back) if back != bytes => Err(CHANGED.to_owned()),
        _ => Ok(()),
    }
}
