//! The files on disk, all of them sealed. There's one for the list, `clips.dat`, a copy of its last save, `clips latest.dat`, and in
//! `pictures` two for each picture: the whole one and a small one.
//!
//! The list: magic (8), how long the locked key is (4), the locked key, nonce (24), XChaCha20-Poly1305 ciphertext. Everything before
//! the ciphertext is authenticated along with it. The key is random, and locked by Windows so that only this user on this PC can open
//! it. Inside is JSON. Pictures: magic (8), nonce (24), ciphertext, authenticated along with which picture it is, so that one can't
//! be put in another's place. What's sealed ends in noughts up to a round size, so a file's size says little about what's in it.

use crate::{clip::Clip, disk};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce, aead::AeadInOut};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fmt, fs, io, io::Write, path::{Path, PathBuf}};
use zeroize::Zeroizing;

const MAGIC: &[u8; 7] = b"CLIPS\0\0";
const VERSION: u8 = 1;
const PICTURE: &[u8; 8] = b"CLIPPIC\x01";
const NONCE: usize = 24;
const TAG: usize = 16;
const ROUND: usize = 4096;
const LONGEST_KEY: usize = 8192;

/// Locks a key so that only this Windows user can open it again.
pub trait Guard: Send {
    fn lock(&self, key: &[u8]) -> Result<Vec<u8>, String>;
    fn unlock(&self, locked: &[u8]) -> Result<Zeroizing<Vec<u8>>, String>;
}

/// The newest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Contents {
    pub clips: Vec<Clip>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Broken {
    /// The list can't be read, or it's gone while other files of it are there. `spare` says whether its last save can be opened.
    Damaged { spare: bool },
    /// Windows wouldn't open the key: another user's, or another PC's.
    Key,
    /// From a later version of this program.
    Newer,
    /// Another copy of the program has it open.
    InUse,
    /// Let go of on purpose, for a new version or the end of the program.
    LetGo,
    Io(String),
}

impl Broken {
    /// Whether it may be over in a while: something held on to the files, or Windows wasn't ready to open the key yet.
    pub fn may_pass(&self) -> bool {
        matches!(self, Self::Key | Self::InUse | Self::Io(_))
    }
}

impl fmt::Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Damaged { .. } => f.write_str("The history is damaged"),
            Self::Key => f.write_str(popup::here("Windows can’t unlock the history", "The history can’t be unlocked")),
            Self::Newer => f.write_str("The history is from a newer version"),
            Self::InUse | Self::LetGo => f.write_str("The history is already open"),
            Self::Io(why) => write!(f, "The history couldn’t be read: {why}"),
        }
    }
}

type Key = Zeroizing<[u8; 32]>;

pub struct Vault {
    key: Key,
    /// What the list's file starts with, the locked key in it.
    head: Vec<u8>,
    /// The list's file as it was last read or written, to notice when something else has changed it.
    seen: Option<[u8; 32]>,
}

pub fn file(folder: &Path) -> PathBuf {
    folder.join("clips.dat")
}

pub fn latest(folder: &Path) -> PathBuf {
    folder.join("clips latest.dat")
}

pub fn pictures(folder: &Path) -> PathBuf {
    folder.join("pictures")
}

/// What couldn't be read, kept as it was found.
pub fn aside(folder: &Path) -> PathBuf {
    folder.join("set aside")
}

fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

pub fn new_id() -> Result<String, String> {
    Ok(random::<16>()?.iter().map(|b| format!("{b:02x}")).collect())
}

/// Seals `plain`, which has room for the tag, and puts `about` and the nonce in front. Opened again before anyone relies on it.
fn seal(key: &Key, about: &[u8], bound: &[u8], mut plain: Zeroizing<Vec<u8>>) -> Result<Vec<u8>, String> {
    let nonce = random::<NONCE>()?;
    let before = digest(&plain);
    let known = [about, &nonce, bound].concat();
    XChaCha20Poly1305::new((&**key).into()).encrypt_in_place(&XNonce::from(nonce), &known, &mut *plain).map_err(|_| "Encryption failed.")?;
    let bytes = [about, &nonce, &plain].concat();
    match unseal(key, about.len(), bound, &bytes) {
        Some(again) if digest(&again) == before => Ok(bytes),
        _ => Err("Something went wrong while encrypting, so nothing was saved.".into()),
    }
}

fn unseal(key: &Key, about: usize, bound: &[u8], bytes: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let (known, sealed) = bytes.split_at_checked(about + NONCE)?;
    let nonce: [u8; NONCE] = known[about..].try_into().ok()?;
    let mut plain = Zeroizing::new(sealed.to_vec());
    XChaCha20Poly1305::new((&**key).into()).decrypt_in_place(&XNonce::from(nonce), &[known, bound].concat(), &mut *plain).ok()?;
    Some(plain)
}

/// In a buffer that never has to grow and so leaves no copies behind.
fn pack(contents: &Contents) -> Result<Zeroizing<Vec<u8>>, String> {
    struct Count(usize);
    impl Write for Count {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut size = Count(0);
    serde_json::to_writer(&mut size, contents).map_err(|e| e.to_string())?;
    let full = size.0.next_multiple_of(ROUND);
    let mut out = Zeroizing::new(Vec::with_capacity(full + TAG));
    serde_json::to_writer(&mut *out, contents).map_err(|e| e.to_string())?;
    out.resize(full, b' ');
    Ok(out)
}

/// What the file starts with, and the locked key in it.
fn head(bytes: &[u8]) -> Result<(&[u8], &[u8]), Broken> {
    let damaged = Broken::Damaged { spare: false };
    if bytes.get(..7) != Some(MAGIC) {
        return Err(damaged);
    }
    match bytes.get(7) {
        Some(&VERSION) => {}
        // A nought there is damage, not a version.
        Some(1..) => return Err(Broken::Newer),
        _ => return Err(damaged),
    }
    let long = bytes.get(8..12).map(|four| u32::from_le_bytes(four.try_into().unwrap()) as usize).filter(|long| *long <= LONGEST_KEY).ok_or(damaged.clone())?;
    Ok((bytes.get(..12 + long).ok_or(damaged.clone())?, bytes.get(12..12 + long).ok_or(damaged)?))
}

fn open_bytes(bytes: &[u8], guard: &dyn Guard) -> Result<(Contents, Vault), Broken> {
    let (head, locked) = head(bytes)?;
    let key = guard.unlock(locked).map_err(|_| Broken::Key)?;
    let key: Key = Zeroizing::new(key.as_slice().try_into().map_err(|_| Broken::Key)?);
    let plain = unseal(&key, head.len(), b"", bytes).ok_or(Broken::Damaged { spare: false })?;
    let contents = serde_json::from_slice(&plain).map_err(|_| Broken::Damaged { spare: false })?;
    Ok((contents, Vault { key, head: head.to_vec(), seen: Some(digest(bytes)) }))
}

fn there(path: &Path) -> bool {
    path.try_exists().unwrap_or(true)
}

/// Opens what's there, or starts a new one if nothing at all is. Changes nothing on disk.
pub fn open(folder: &Path, guard: &dyn Guard) -> Result<(Contents, Vault), Broken> {
    let has_spare = || disk::patiently(|| fs::read(latest(folder))).is_ok_and(|bytes| open_bytes(&bytes, guard).is_ok());
    match disk::patiently(|| fs::read(file(folder))) {
        Ok(bytes) => open_bytes(&bytes, guard).map_err(|why| match why {
            Broken::Damaged { .. } => Broken::Damaged { spare: has_spare() },
            Broken::Key if has_spare() => Broken::Damaged { spare: true },
            other => other,
        }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let has_pictures = fs::read_dir(pictures(folder)).is_ok_and(|mut all| all.next().is_some());
            if there(&latest(folder)) || has_pictures {
                return Err(Broken::Damaged { spare: has_spare() });
            }
            Ok((Contents::default(), Vault::new(guard).map_err(Broken::Io)?))
        }
        Err(e) => Err(Broken::Io(e.to_string())),
    }
}

/// Whether another program has one of the files open that `open` needs. Looks once and doesn't wait.
pub fn is_held(folder: &Path) -> bool {
    [folder.join("in use"), file(folder)].iter().any(|path| disk::is_held(path))
}

/// A folder of its own in `set aside`, named after now.
fn new_aside(folder: &Path, now: u64) -> Result<PathBuf, String> {
    let to = (now..).map(|at| aside(folder).join(at.to_string())).find(|to| !there(to)).expect("there's always a later second");
    fs::create_dir_all(&to).map_err(|e| e.to_string())?;
    Ok(to)
}

fn move_to(to: &Path, from: &Path) -> Result<(), String> {
    if !there(from) {
        return Ok(());
    }
    let name = from.file_name().ok_or("That isn’t a file name.")?;
    disk::patiently(|| fs::rename(from, to.join(name))).map_err(|e| format!("Couldn’t put the old history aside: {e}"))
}

/// Puts all of it aside, so that opening starts a new one.
pub fn start_again(folder: &Path, now: u64) -> Result<(), String> {
    let to = new_aside(folder, now)?;
    // The list goes last: until it's gone, nothing takes the rest for something new.
    for path in [pictures(folder), latest(folder), file(folder)] {
        move_to(&to, &path)?;
    }
    Ok(())
}

/// Puts the list aside and the copy of its last save in its place.
pub fn go_back(folder: &Path, guard: &dyn Guard, now: u64) -> Result<(), String> {
    let bytes = disk::patiently(|| fs::read(latest(folder))).map_err(|e| e.to_string())?;
    open_bytes(&bytes, guard).map_err(|why| why.to_string())?;
    move_to(&new_aside(folder, now)?, &file(folder))?;
    disk::write(&file(folder), &bytes)
}

impl Vault {
    pub fn new(guard: &dyn Guard) -> Result<Self, String> {
        let key = Zeroizing::new(random::<32>()?);
        let locked = guard.lock(&*key)?;
        if locked.len() > LONGEST_KEY || guard.unlock(&locked)?.as_slice() != key.as_slice() {
            return Err(popup::here("Windows couldn’t lock the key.", "The keyring couldn’t lock the key.").into());
        }
        let head = [&MAGIC[..], &[VERSION], &(locked.len() as u32).to_le_bytes(), &locked].concat();
        Ok(Self { key, head, seen: None })
    }

    /// Saves the list, and once more as the copy. If something else has changed the file, that's put aside first.
    pub fn save(&mut self, folder: &Path, contents: &Contents, now: u64) -> Result<(), String> {
        let sealed = seal(&self.key, &self.head, b"", pack(contents)?)?;
        match disk::patiently(|| fs::read(file(folder))) {
            Ok(there) if self.seen != Some(digest(&there)) => move_to(&new_aside(folder, now)?, &file(folder))?,
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Couldn’t save: {e}")),
        }
        disk::write(&file(folder), &sealed)?;
        self.seen = Some(digest(&sealed));
        Ok(())
    }

    /// The copy has to follow, or it would still have what was deleted.
    pub fn save_copy(&self, folder: &Path) -> Result<(), String> {
        let copy = latest(folder);
        disk::patiently(|| fs::read(file(folder))).map_err(|e| e.to_string()).and_then(|bytes| disk::write(&copy, &bytes)).or_else(|why| {
            let gone = disk::patiently(|| fs::remove_file(&copy));
            if gone.is_ok() || !there(&copy) { Ok(()) } else { Err(why) }
        })
    }

    pub fn save_picture(&self, folder: &Path, id: &str, small: bool, png: &[u8]) -> Result<(), String> {
        let full = (4 + png.len()).next_multiple_of(ROUND);
        let mut plain = Zeroizing::new(Vec::with_capacity(full + TAG));
        plain.extend_from_slice(&(png.len() as u32).to_le_bytes());
        plain.extend_from_slice(png);
        plain.resize(full, 0);
        let sealed = seal(&self.key, PICTURE, bound(id, small).as_bytes(), plain)?;
        disk::write(&picture_file(folder, id, small), &sealed)
    }

    pub fn picture(&self, folder: &Path, id: &str, small: bool) -> Option<Zeroizing<Vec<u8>>> {
        let bytes = disk::patiently(|| fs::read(picture_file(folder, id, small))).ok()?;
        if !bytes.starts_with(PICTURE) {
            return None;
        }
        let mut plain = unseal(&self.key, PICTURE.len(), bound(id, small).as_bytes(), &bytes)?;
        let long = u32::from_le_bytes(*plain.first_chunk()?) as usize;
        if long > plain.len() - 4 {
            return None;
        }
        plain.copy_within(4..4 + long, 0);
        plain.truncate(long);
        Some(plain)
    }
}

fn bound(id: &str, small: bool) -> String {
    format!("{id}{}", if small { " small" } else { "" })
}

fn picture_file(folder: &Path, id: &str, small: bool) -> PathBuf {
    pictures(folder).join(format!("{}.dat", bound(id, small)))
}

pub fn drop_picture(folder: &Path, id: &str) {
    for small in [true, false] {
        let _ = disk::patiently(|| match fs::remove_file(picture_file(folder, id, small)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            done => done,
        });
    }
}

/// The list as it was before the last new version, which `renew` keeps in `previous`, and pieces of that from when the PC stopped at the
/// wrong moment. They're only good until the new one has started, and still have what was deleted since.
pub fn drop_previous(folder: &Path) -> io::Result<()> {
    let before = folder.join("previous");
    let mut done = Ok(());
    for path in ["clips.dat", "clips latest.dat", "clips.dat.tmp", "clips latest.dat.tmp"].map(|name| before.join(name)).into_iter().chain(["clips.back", "clips latest.back"].map(|name| folder.join(name))) {
        match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => done = Err(e),
            _ => {}
        }
    }
    done
}

/// Pictures that aren't on the list: one was deleted while something held on to its file, or the PC stopped at the wrong moment.
pub fn drop_strays(folder: &Path, contents: &Contents) {
    for path in fs::read_dir(pictures(folder)).into_iter().flatten().flatten().map(|e| e.path()) {
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        // Only what this program itself could have put there.
        let ours = name.len() > 32 && name.as_bytes()[..32].iter().all(u8::is_ascii_hexdigit) && matches!(&name[32..], ".dat" | " small.dat" | ".dat.tmp" | " small.dat.tmp");
        if ours && (name.ends_with(".tmp") || !contents.clips.iter().any(|clip| clip.id == name[..32])) {
            let _ = fs::remove_file(path);
        }
    }
}

impl Vault {
    pub fn seen(&self) -> Option<[u8; 32]> {
        self.seen
    }

    /// The same key, in place of one that last saw the file like this.
    pub fn after(mut self, seen: Option<[u8; 32]>) -> Self {
        self.seen = seen;
        self
    }
}
