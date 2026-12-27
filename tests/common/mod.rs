#![allow(dead_code)]
use clips::{clip::Source, vault::Guard};
use std::{path::PathBuf, sync::atomic::{AtomicUsize, Ordering::Relaxed}};
use zeroize::Zeroizing;

/// A folder of its own, gone when the test is done.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let folder = std::env::temp_dir().join(format!("clips-test-{}-{}", std::process::id(), COUNT.fetch_add(1, Relaxed)));
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    /// Every file, also those further in.
    pub fn files(&self) -> Vec<PathBuf> {
        fn look(at: &std::path::Path, all: &mut Vec<PathBuf>) {
            for path in std::fs::read_dir(at).unwrap().map(|e| e.unwrap().path()) {
                if path.is_dir() { look(&path, all) } else { all.push(path) }
            }
        }
        let mut all = Vec::new();
        look(&self.0, &mut all);
        all
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Stands in for Windows: another number is another user.
pub struct Pretend(pub u8);

impl Guard for Pretend {
    fn lock(&self, key: &[u8]) -> Result<Vec<u8>, String> {
        Ok([self.0].into_iter().chain(key.iter().map(|b| b ^ 0x5A)).collect())
    }

    fn unlock(&self, locked: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
        match locked.split_first() {
            Some((user, key)) if *user == self.0 => Ok(Zeroizing::new(key.iter().map(|b| b ^ 0x5A).collect())),
            _ => Err("someone else's".into()),
        }
    }
}

pub fn app(name: &str) -> Source {
    Source { name: name.into(), path: format!("C:\\Made up\\{}.exe", name.to_lowercase()) }
}
