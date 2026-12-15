//! XGameSave: the user's game saves, kept on the host under the title's
//! data directory, next to persistent local storage (`runtime::Title::
//! saves`), never in the cache. A provider is a folder per user and
//! service configuration, a container a folder in it.
//!
//! An update is all or nothing, as documented: each one writes a complete
//! new version of the container (`v<N>.new/`, unchanged blobs hard-linked
//! from the previous version), flushed to disk, and one directory rename
//! commits it (`v<N>`); the highest committed version is the container.
//! A crash leaves the old version or the new one, never a mix; leftovers
//! are removed on sight. Deleting a container renames it away first.
//!
//! Names are exact: a version's `manifest` holds the container's name, its
//! display name and the blob names (blob `i` is the file `i`), so case,
//! characters the host forbids, reserved device names and length never
//! reach a file name. A container's folder is its name made safe (and
//! shortened) plus a hash of the exact name, so names differing only in
//! case get different folders. Offline there is no cloud copy, so nothing
//! ever needs a sync.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::{CString, c_char, c_void};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::xasync::{self, AsyncBlock, E_INVALIDARG};
use super::xgameruntime::{
    Guid, HRESULT, Interface, Methods, Object, S_OK, add_ref, missing, put, text,
};
use super::{storage, xuser};
use crate::runtime;

pub const PROVIDER: Guid = Guid::new(
    0x704c_3f58,
    0xe629,
    0x4cc2,
    [0xb1, 0x97, 0x30, 0x51, 0x1b, 0x99, 0x6f, 0xe2],
);
/// As the title (2026) asks for it; every slot it calls takes
/// the public API's arguments in the same order as under the provider's
/// own id (older titles).
pub const IID_2026: Guid = Guid::new(
    0x1bff_f3af,
    0xf14a,
    0x40a3,
    [0x8e, 0x35, 0x9a, 0xda, 0x90, 0x65, 0x93, 0xf9],
);

pub static OBJECT: Object = Object::new("game save", &VTABLE);
pub const INTERFACES: &[Interface] =
    &[(PROVIDER, PROVIDER, &OBJECT), (PROVIDER, IID_2026, &OBJECT)];

// The public API's error codes.
pub const INVALID_CONTAINER_NAME: HRESULT = 0x8083_0001_u32 as i32;
pub const NO_ACCESS: HRESULT = 0x8083_0002_u32 as i32;
pub const OUT_OF_LOCAL_STORAGE: HRESULT = 0x8083_0003_u32 as i32;
pub const UPDATE_TOO_BIG: HRESULT = 0x8083_0005_u32 as i32;
pub const QUOTA_EXCEEDED: HRESULT = 0x8083_0006_u32 as i32;
pub const BUFFER_TOO_SMALL: HRESULT = 0x8083_0007_u32 as i32;
pub const BLOB_NOT_FOUND: HRESULT = 0x8083_0008_u32 as i32;

/// Per user and title, as documented.
const QUOTA: u64 = 256 << 20;
/// What one update may write in all, as documented.
const MAX_UPDATE: usize = 16 << 20;
const MANIFEST: &str = "manifest";
/// Readable part of a container's folder name, at most.
const READABLE: usize = 100;

/// Every save operation, so none sees another's half-made version.
static SAVES: Mutex<()> = Mutex::new(());

fn saves_lock() -> std::sync::MutexGuard<'static, ()> {
    SAVES.lock().unwrap_or_else(|e| e.into_inner())
}

/// Updates handed in and not yet written, by number, oldest first; and the
/// number of the next.
struct Turns {
    next: u64,
    waiting: std::collections::BTreeSet<u64>,
}

static TURNS: Mutex<Turns> = Mutex::new(Turns { next: 0, waiting: std::collections::BTreeSet::new() });
static TURN_ENDED: std::sync::Condvar = std::sync::Condvar::new();

fn turns() -> std::sync::MutexGuard<'static, Turns> {
    TURNS.lock().unwrap_or_else(|e| e.into_inner())
}

/// An update's place in the order the title handed them in. It is given up
/// when dropped: written, failed, or never begun.
struct Turn(u64);

impl Turn {
    fn take() -> Turn {
        let mut t = turns();
        let n = t.next;
        t.next += 1;
        t.waiting.insert(n);
        Turn(n)
    }

    /// Waits until every update handed in before this one is done.
    fn wait(&self) {
        wait_before(self.0);
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        turns().waiting.remove(&self.0);
        TURN_ENDED.notify_all();
    }
}

fn wait_before(n: u64) {
    let mut t = turns();
    while t.waiting.first().is_some_and(|&first| first < n) {
        t = TURN_ENDED.wait(t).unwrap_or_else(|e| e.into_inner());
    }
}

/// Waits until every update handed in so far is written. The process must
/// not end before that.
pub fn written() {
    let next = turns().next;
    wait_before(next);
}

/// [`saves_lock`], once the updates handed in so far are written: what reads
/// the saves after an update sees it, as when updates were written at the
/// call.
fn settled() -> std::sync::MutexGuard<'static, ()> {
    written();
    saves_lock()
}

/// `name` as a file name: letters, digits, `-` and `_` stay, every other
/// byte becomes `%XX`. The result never contains a dot.
fn file_name(name: &str) -> String {
    name.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The name behind a file name from [`file_name`]; `None` for other files.
fn decode(file: &str) -> Option<String> {
    if file.contains('.') {
        return None;
    }
    let mut out = Vec::new();
    let mut bytes = file.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let hex = [bytes.next()?, bytes.next()?];
            out.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).ok()
}

/// The name behind a folder or blob of the old layout: only a name that
/// [`file_name`] gives back as it is, so a folder such as `My Backups`
/// (`decode` takes it as is) is no container.
fn legacy_name(file: &str) -> Option<String> {
    let name = decode(file)?;
    file_name(&name).eq_ignore_ascii_case(file).then_some(name)
}

/// A symbolic link or junction (a reparse point on Windows).
fn linked(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.is_symlink()
}

/// The container's folder: its name made safe, cut short, then `~` and a
/// hash of the exact name (64-bit FNV-1a, stable across builds).
fn container_dir(root: &Path, name: &str) -> PathBuf {
    let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    let mut readable = file_name(name);
    readable.truncate(READABLE); // ASCII only
    root.join(format!("{readable}~{hash:016x}"))
}

/// Documented: the path part (up to the last `/`) letters, digits, `_` and
/// `/`; the file part letters, digits, `_`, `.` and `-`, not empty, not
/// ending in `.`, no `..`; 256 characters at most.
fn valid_container(name: &str) -> bool {
    let (path, file) = name.rsplit_once('/').unwrap_or(("", name));
    name.len() <= 256
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'/')
        && !file.is_empty()
        && !file.ends_with('.')
        && !file.contains("..")
        && file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// A committed version of a container.
struct Version {
    dir: PathBuf,
    /// Includes occupied newer numbers whose version could not be read.
    highest: u64,
    name: String,
    display: String,
    /// Blob names; blob `i` is the file `i`.
    blobs: Vec<String>,
}

impl Version {
    fn blob(&self, i: usize) -> PathBuf {
        self.dir.join(i.to_string())
    }

    fn sizes(&self) -> Vec<(String, u64)> {
        let size = |i| std::fs::metadata(self.blob(i)).map_or(0, |m| m.len());
        let blobs = self.blobs.iter().enumerate();
        blobs.map(|(i, n)| (n.clone(), size(i))).collect()
    }
}

/// The manifest: length-prefixed strings (u32 LE): container name, display
/// name, then each blob name.
fn manifest(name: &str, display: &str, blobs: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    for s in [name, display].into_iter().chain(blobs.iter().copied()) {
        out.extend_from_slice(&(s.len() as u32).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
    }
    out
}

fn parse_manifest(bytes: &[u8]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let (len, tail) = rest.split_first_chunk::<4>()?;
        let len = u32::from_le_bytes(*len) as usize;
        out.push(String::from_utf8(tail.get(..len)?.to_vec()).ok()?);
        rest = &tail[len..];
    }
    (out.len() >= 2).then_some(out)
}

fn version_number(name: &str) -> Option<u64> {
    let digits = name.strip_prefix('v')?;
    if digits.is_empty() || digits.starts_with('0') || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// VIctory's recovery rule: establish a readable version before pruning
/// any older one. A broken newer directory keeps its number, not its priority.
fn current(dir: &Path) -> std::io::Result<Option<Version>> {
    let mut committed = Vec::new();
    let mut highest = 0;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let file = entry.file_name();
        let file = file.to_string_lossy();
        if let Some(n) = version_number(&file) {
            highest = highest.max(n);
            if entry.file_type()?.is_dir() { committed.push(n); }
        } else if file.strip_suffix(".new").and_then(version_number).is_some() {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    committed.sort_unstable_by(|a, b| b.cmp(a));
    for (i, number) in committed.iter().enumerate() {
        let path = dir.join(format!("v{number}"));
        let manifest = match std::fs::read(path.join(MANIFEST)) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        let Some(mut names) = parse_manifest(&manifest) else { continue };
        let blobs = names.split_off(2);
        let Ok([name, display]) = <[String; 2]>::try_from(names) else { continue };
        let expected = container_dir(Path::new(""), &name);
        if !dir.file_name().zip(expected.file_name()).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b)) {
            continue;
        }
        let complete = (0..blobs.len()).try_fold(true, |ok, b| -> std::io::Result<bool> {
            match std::fs::metadata(path.join(b.to_string())) {
                Ok(m) => Ok(ok && m.is_file()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
                Err(e) => Err(e),
            }
        })?;
        if !complete { continue; }
        for old in &committed[i + 1..] {
            let _ = std::fs::remove_dir_all(dir.join(format!("v{old}")));
        }
        return Ok(Some(Version { dir: path, highest, name, display, blobs }));
    }
    if highest == 0 { Ok(None) } else {
        Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "no complete committed save version"))
    }
}

/// The version of container `name` in `dir`; none for a missing container
/// or another name that hashes alike.
fn current_named(dir: &Path, name: &str) -> std::io::Result<Option<Version>> {
    match current(dir) {
        Ok(v) => Ok(v.filter(|v| v.name == name)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// A blob of a new version: new data, or the previous version's file.
enum Source<'a> {
    Data(&'a [u8]),
    Kept(PathBuf),
}

/// Writes version `number` of the container in `dir` and commits it.
fn commit(
    dir: &Path,
    number: u64,
    name: &str,
    display: &str,
    blobs: &[(&str, Source<'_>)],
) -> std::io::Result<()> {
    let staged = dir.join(format!("v{number}.new"));
    if staged.exists() {
        std::fs::remove_dir_all(&staged)?;
    }
    std::fs::create_dir_all(&staged)?;
    let write = |path: PathBuf, data: &[u8]| -> std::io::Result<()> {
        let mut file = std::fs::File::create(path)?;
        file.write_all(data)?;
        file.sync_all()
    };
    for (i, (_, source)) in blobs.iter().enumerate() {
        let path = staged.join(i.to_string());
        match source {
            Source::Data(data) => write(path, data)?,
            // Files are never changed in place, so sharing one is safe.
            Source::Kept(from) => std::fs::hard_link(from, &path)
                .or_else(|_| std::fs::copy(from, &path).map(drop))?,
        }
    }
    let names: Vec<&str> = blobs.iter().map(|(n, _)| *n).collect();
    write(staged.join(MANIFEST), &manifest(name, display, &names))?;
    std::fs::rename(&staged, dir.join(format!("v{number}")))?;
    Ok(())
}

/// The containers under a provider's root, by exact name; containers in
/// the old one-file-per-blob layout are converted first.
fn containers(root: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let path = entry.path();
        let file = entry.file_name().to_string_lossy().into_owned();
        if !path.is_dir() {
            continue;
        }
        if file.ends_with(".gone") {
            let _ = std::fs::remove_dir_all(&path);
        } else if file.contains('~') {
            if let Ok(Some(v)) = current(&path) {
                out.push((v.name, path));
            }
        } else if let Some(name) = legacy_name(&file)
            && !std::fs::symlink_metadata(&path).is_ok_and(|m| linked(&m))
            && let Some(dir) = migrate(root, &name, &path)
        {
            out.push((name, dir));
        }
    }
    // An old folder that keeps other files is there at the next call too,
    // as is the new folder; a folder made by `migrate` may also be listed.
    out.sort();
    out.dedup();
    out
}

/// The blobs and the display name of a container of the old layout, read.
struct Legacy {
    display: Option<String>,
    blobs: Vec<(String, PathBuf, Vec<u8>)>,
}

/// Reads a folder of the old layout: every file named as a blob, and the
/// `.display` file. Any other entry (a file with a dot, a folder, a link)
/// is no part of it. A file that cannot be read stops it, named.
fn legacy_contents(old: &Path) -> Result<Legacy, (PathBuf, std::io::Error)> {
    use std::io::{Error, ErrorKind};
    let mut blobs = Vec::new();
    for entry in std::fs::read_dir(old).map_err(|e| (old.to_owned(), e))? {
        let entry = entry.map_err(|e| (old.to_owned(), e))?;
        let Some(blob) = entry.file_name().to_str().and_then(legacy_name) else { continue };
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path).map_err(|e| (path.clone(), e))?;
        if !meta.is_file() || linked(&meta) {
            continue;
        }
        let data = std::fs::read(&path).map_err(|e| (path.clone(), e))?;
        blobs.push((blob, path, data));
    }
    blobs.sort_by(|a, b| a.0.cmp(&b.0));
    if let Some(pair) = blobs.windows(2).find(|pair| pair[0].0 == pair[1].0) {
        let e = Error::new(ErrorKind::InvalidData, "two files name the same blob");
        return Err((pair[1].1.clone(), e));
    }
    let display = match std::fs::read_to_string(old.join(".display")) {
        Ok(display) => Some(display),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err((old.join(".display"), e)),
    };
    Ok(Legacy { display, blobs })
}

/// Moves a container of the old layout (blob files named by encoded name,
/// a `.display` file) into a committed version, then removes the files it
/// moved, and the old folder if nothing else is in it. A file or folder
/// that is no blob (a backup a player put there) stays where it is; before,
/// the whole folder was removed with it.
fn migrate(root: &Path, name: &str, old: &Path) -> Option<PathBuf> {
    let dir = container_dir(root, name);
    // Every blob is read or nothing is moved: a blob left out here would
    // stay behind in the old folder. What cannot be read now (another
    // program holds it) stays where it is, and the move is made at a later
    // open.
    let legacy = match legacy_contents(old) {
        Ok(legacy) => legacy,
        Err((what, e)) => {
            tracing::warn!(
                container = name,
                file = %what.display(),
                %e,
                "game save: not moved to the versioned layout yet"
            );
            return None;
        }
    };
    type Moved<'a> = Vec<&'a (String, PathBuf, Vec<u8>)>;
    let (moved, saved_display): (Moved<'_>, String) = match current_named(&dir, name).ok()? {
        None => {
            if legacy.blobs.is_empty() {
                return None; // no blob: other files, no container
            }
            let sources: Vec<_> = legacy
                .blobs
                .iter()
                .map(|(n, _, d)| (n.as_str(), Source::Data(d)))
                .collect();
            let display = legacy.display.as_deref().unwrap_or("");
            commit(&dir, 1, name, display, &sources).ok()?;
            tracing::debug!(container = name, "game save: moved to the versioned layout");
            (legacy.blobs.iter().collect(), display.to_owned())
        }
        // A crash after the commit: the blobs moved are those the save
        // has as they are. One that differs (a copy put back later) stays.
        Some(v) => {
            let saved = |n: &str| {
                let i = v.blobs.iter().position(|b| b == n)?;
                std::fs::read(v.blob(i)).ok()
            };
            let same = legacy.blobs.iter().filter(|(n, _, d)| saved(n).as_ref() == Some(d));
            (same.collect(), v.display)
        }
    };
    // Only what is as it was read: a file written since stays.
    for (_, path, data) in moved {
        if std::fs::read(path).is_ok_and(|now| now == *data) {
            let _ = std::fs::remove_file(path);
        }
    }
    let display = old.join(".display");
    if legacy.display.as_ref() == Some(&saved_display)
        && std::fs::read_to_string(&display).is_ok_and(|now| now == saved_display)
    {
        let _ = std::fs::remove_file(&display);
    }
    if std::fs::remove_dir(old).is_err() {
        left_behind(old);
    }
    Some(dir)
}

/// Says once per folder and run what stays in an old folder after the move.
fn left_behind(old: &Path) {
    use std::collections::BTreeSet;
    static TOLD: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
    if !TOLD.lock().unwrap_or_else(|e| e.into_inner()).insert(old.to_owned()) {
        return;
    }
    let mut left: Vec<String> = std::fs::read_dir(old)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    tracing::warn!(
        folder = %old.display(),
        ?left,
        "game save: moved to the versioned layout; what is no part of the save stays in the old folder"
    );
}

fn used_bytes(root: &Path) -> u64 {
    containers(root)
        .iter()
        .filter_map(|(name, dir)| current_named(dir, name).ok().flatten())
        .map(|v| v.sizes().iter().map(|(_, size)| size).sum::<u64>())
        .sum()
}

struct Provider {
    root: PathBuf,
}
struct Container {
    name: String,
    dir: PathBuf,
}
#[derive(Clone)]
struct Update {
    name: String,
    dir: PathBuf,
    display: Option<String>,
    /// Blob writes (`Some`) and deletions (`None`), in order.
    changes: Vec<(String, Option<Vec<u8>>)>,
}

/// A handle we gave out.
fn get<'a, T>(handle: *const T) -> Option<&'a T> {
    // SAFETY: handles are boxes we created and the title has not closed.
    unsafe { handle.as_ref() }
}
fn give<T>(value: T) -> *mut T {
    Box::into_raw(Box::new(value))
}
fn take<T>(handle: *mut T) {
    if !handle.is_null() {
        // SAFETY: as in `get`; closing ends the handle.
        drop(unsafe { Box::from_raw(handle) });
    }
}

impl Provider {
    /// The provider for the only user and `config` (the service
    /// configuration id), under `saves`. An empty id names no
    /// configuration, like none: as a folder name it would be the user's
    /// folder itself, where the other configurations' folders are.
    fn open(saves: &Path, config: Option<&str>) -> Result<Provider, HRESULT> {
        let config = config.filter(|c| !c.is_empty()).unwrap_or("default");
        let root = saves
            .join(format!("{:016X}", xuser::XUID))
            .join(file_name(config));
        std::fs::create_dir_all(&root).map_err(|_| NO_ACCESS)?;
        let _saves = settled();
        containers(&root); // converts old containers now
        Ok(Provider { root })
    }

    fn remaining(&self) -> u64 {
        let _saves = settled();
        remaining(&self.root)
    }

    fn container(&self, name: &str) -> Container {
        Container {
            name: name.to_owned(),
            dir: container_dir(&self.root, name),
        }
    }
}

/// Quota left under a provider's root, or less if the host disk is fuller.
fn remaining(root: &Path) -> u64 {
    QUOTA
        .saturating_sub(used_bytes(root))
        .min(storage::disk_free(root))
}

/// Why an update writing `written` bytes, `replaced` of them over blobs it
/// replaces, does not fit: past the per-user quota (`used` bytes kept), or
/// past the host disk's `free` bytes, which is not the user's quota (the
/// new version is written before the old one goes, so nothing it replaces
/// counts there).
fn no_room(written: u64, replaced: u64, used: u64, free: u64) -> Option<HRESULT> {
    if written > QUOTA.saturating_sub(used) + replaced {
        Some(QUOTA_EXCEEDED)
    } else if written > free {
        Some(OUT_OF_LOCAL_STORAGE)
    } else {
        None
    }
}

fn io_error(dir: &Path, e: &std::io::Error) -> HRESULT {
    tracing::warn!(dir = %dir.display(), %e, "game save: failed");
    if e.kind() == std::io::ErrorKind::StorageFull {
        OUT_OF_LOCAL_STORAGE
    } else {
        NO_ACCESS
    }
}

impl Update {
    /// Applies the update as one new version of the container.
    fn submit(&self) -> HRESULT {
        let _saves = saves_lock();
        let current = match current(&self.dir) {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return io_error(&self.dir, &e),
        };
        if current.as_ref().is_some_and(|v| v.name != self.name) {
            // Another container's name hashes alike: never mix the two.
            return NO_ACCESS;
        }
        // The blobs after the update: name → new data or the kept file.
        let mut blobs: Vec<(&str, Source<'_>)> = current
            .iter()
            .flat_map(|v| {
                let kept = v.blobs.iter().enumerate();
                kept.map(|(i, n)| (n.as_str(), Source::Kept(v.blob(i))))
            })
            .collect();
        for (name, data) in &self.changes {
            blobs.retain(|(n, _)| n != name);
            if let Some(data) = data {
                blobs.push((name, Source::Data(data)));
            }
        }
        blobs.sort_by(|a, b| a.0.cmp(b.0));
        let written: usize = blobs
            .iter()
            .map(|(_, s)| match s {
                Source::Data(d) => d.len(),
                Source::Kept(_) => 0,
            })
            .sum();
        if written > MAX_UPDATE {
            return UPDATE_TOO_BIG;
        }
        let replaced: u64 = current.as_ref().map_or(0, |v| {
            let sizes = v.sizes();
            let changed = sizes.iter().filter(|(n, _)| self.changes.iter().any(|(c, _)| c == n));
            changed.map(|(_, size)| size).sum()
        });
        let root = self.dir.parent().unwrap_or(&self.dir);
        let free = storage::disk_free(root);
        if let Some(hr) = no_room(written as u64, replaced, used_bytes(root), free) {
            return hr;
        }
        let display = self.display.as_deref();
        let display = display.or(current.as_ref().map(|v| v.display.as_str()));
        let Some(number) = current.as_ref().map_or(Some(1), |v| v.highest.checked_add(1)) else { return NO_ACCESS };
        if let Err(e) = commit(&self.dir, number, &self.name, display.unwrap_or(""), &blobs) {
            return io_error(&self.dir, &e);
        }
        // The old version is garbage now; a crash here leaves it for later.
        if let Some(old) = &current {
            let _ = std::fs::remove_dir_all(&old.dir);
        }
        S_OK
    }
}

/// A blob of the old layout that cannot be read now (another program
/// holds it open) stops the move: the old folder stays as it is, and the
/// move is made whole at a later open. Before, the blob was left out of the
/// new version, and the next open deleted the old folder with it.
#[cfg(all(test, windows))]
#[test]
fn a_blob_that_cannot_be_read_is_not_lost_when_the_old_layout_is_moved() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("larp-migrate-{}-{unique}", std::process::id()));
    let old = root.join(file_name("slot"));
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join(file_name("a")), b"first").unwrap();
    std::fs::write(old.join(file_name("b")), b"second").unwrap();
    std::fs::write(old.join(".display"), b"Slot").unwrap();
    {
        // Open with no sharing, as a scanner or a backup tool may hold it.
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(old.join(file_name("b")));
        let _held = held.unwrap();
        let _ = migrate(&root, "slot", &old);
    }
    let found = containers(&root);
    let c = Container { dir: container_dir(&root, "slot"), name: "slot".into() };
    let blobs = read(&c, None);
    let _ = std::fs::remove_dir_all(&root);
    let blobs = blobs.expect("the container is there");
    let names: Vec<&str> = blobs.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["a", "b"]);
    assert_eq!(blobs[1].1, b"second");
    assert_eq!(found.len(), 1, "{found:?}");
}

#[cfg(test)]
fn scratch_root(what: &str) -> PathBuf {
    let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    std::env::temp_dir().join(format!("larp-{what}-{}-{unique}", std::process::id()))
}

/// Moving the old layout takes the blobs and the display name and nothing
/// else: a file whose name is no blob's, a folder and what is in it stay,
/// and so does the old folder with them. Before, it was removed whole.
#[cfg(test)]
#[test]
fn moving_the_old_layout_keeps_what_is_no_part_of_the_save() {
    let root = scratch_root("migrate-keeps");
    let old = root.join(file_name("slot"));
    std::fs::create_dir_all(old.join("backup")).unwrap();
    std::fs::write(old.join(file_name("a")), b"first").unwrap();
    std::fs::write(old.join(file_name("b")), b"second").unwrap();
    std::fs::write(old.join(".display"), b"Slot").unwrap();
    std::fs::write(old.join("notes.txt"), b"mine").unwrap();
    std::fs::write(old.join("my notes"), b"mine too").unwrap();
    std::fs::write(old.join("backup").join("slot1.bak"), b"old save").unwrap();
    let found = containers(&root);
    let again = containers(&root);
    let used = used_bytes(&root);
    let c = Container { dir: container_dir(&root, "slot"), name: "slot".into() };
    let blobs = read(&c, None);
    let display = current_named(&c.dir, "slot").unwrap().map(|v| v.display);
    let gone = [file_name("a"), file_name("b"), ".display".into()].map(|f| !old.join(f).exists());
    let kept = (
        std::fs::read(old.join("notes.txt")).ok(),
        std::fs::read(old.join("my notes")).ok(),
        std::fs::read(old.join("backup").join("slot1.bak")).ok(),
    );
    let _ = std::fs::remove_dir_all(&root);
    let blobs = blobs.expect("the container is there");
    assert_eq!(blobs, [("a".to_owned(), b"first".to_vec()), ("b".to_owned(), b"second".to_vec())]);
    assert_eq!(display.as_deref(), Some("Slot"));
    assert_eq!(gone, [true; 3]);
    assert_eq!(kept.0.as_deref(), Some(&b"mine"[..]));
    assert_eq!(kept.1.as_deref(), Some(&b"mine too"[..]));
    assert_eq!(kept.2.as_deref(), Some(&b"old save"[..]));
    assert_eq!(found, [("slot".to_owned(), c.dir.clone())]);
    assert_eq!(again, found, "the old folder left is not a second container");
    assert_eq!(used, 11);
}

/// A folder in the saves that holds no blob is no container: nothing in it
/// is moved or removed, and no empty save is made of it.
#[cfg(test)]
#[test]
fn a_folder_of_other_files_is_left_alone() {
    let root = scratch_root("migrate-foreign");
    std::fs::create_dir_all(root.join("backup")).unwrap();
    std::fs::write(root.join("backup").join("slot1.bak"), b"old save").unwrap();
    std::fs::create_dir_all(root.join("My Backups")).unwrap();
    std::fs::write(root.join("My Backups").join("slot1"), b"older save").unwrap();
    let found = containers(&root);
    let mut names: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let kept = (
        std::fs::read(root.join("backup").join("slot1.bak")).ok(),
        std::fs::read(root.join("My Backups").join("slot1")).ok(),
    );
    let _ = std::fs::remove_dir_all(&root);
    assert!(found.is_empty(), "{found:?}");
    assert_eq!(names, ["My Backups", "backup"]);
    assert_eq!(kept.0.as_deref(), Some(&b"old save"[..]));
    assert_eq!(kept.1.as_deref(), Some(&b"older save"[..]));
}

/// After a crash between the commit and the clean-up, an old blob is
/// removed only if the save holds it as it is; one that differs stays.
#[cfg(test)]
#[test]
fn after_a_crash_only_blobs_the_save_holds_are_removed() {
    let root = scratch_root("migrate-crash");
    let old = root.join(file_name("slot"));
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join(file_name("a")), b"first").unwrap();
    std::fs::write(old.join(file_name("b")), b"put back").unwrap();
    std::fs::write(old.join(".display"), b"Slot").unwrap();
    let dir = container_dir(&root, "slot");
    let blobs = [("a", Source::Data(b"first")), ("b", Source::Data(b"second"))];
    commit(&dir, 1, "slot", "Slot", &blobs).unwrap();
    let found = containers(&root);
    let c = Container { dir: dir.clone(), name: "slot".into() };
    let read_back = read(&c, None);
    let a_gone = !old.join(file_name("a")).exists();
    let b_kept = std::fs::read(old.join(file_name("b"))).ok();
    let display_gone = !old.join(".display").exists();
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(found, [("slot".to_owned(), dir)]);
    assert_eq!(read_back.unwrap()[1].1, b"second");
    assert!(a_gone);
    assert_eq!(b_kept.as_deref(), Some(&b"put back"[..]));
    assert!(display_gone);
}

#[cfg(test)]
#[test]
fn a_bad_newer_version_does_not_displace_the_last_complete_save() {
    let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("larp-recover-{}-{unique}", std::process::id()));
    let dir = container_dir(&root, "test");
    commit(&dir, 1, "test", "", &[("checkpoint", Source::Data(b"last good"))]).unwrap();
    std::fs::create_dir(dir.join("v2")).unwrap();
    std::fs::write(dir.join("v2/manifest"), b"torn").unwrap();
    std::fs::create_dir(dir.join("v3")).unwrap();
    std::fs::write(dir.join("v3/manifest"), manifest("test", "", &["missing"])).unwrap();
    commit(&dir, 4, "another slot", "", &[("checkpoint", Source::Data(b"wrong slot"))]).unwrap();
    std::fs::create_dir(dir.join("v09")).unwrap();
    let c = Container { dir: dir.clone(), name: "test".into() };
    assert_eq!(read(&c, None).unwrap()[0].1, b"last good");
    let update = Update { dir: dir.clone(), name: "test".into(), display: None,
        changes: vec![("checkpoint".into(), Some(b"next".to_vec()))] };
    assert_eq!(update.submit(), S_OK);
    assert!(dir.join("v5/manifest").is_file());
    assert_eq!(read(&c, None).unwrap()[0].1, b"next");
    assert!(dir.join("v09").is_dir());
    std::fs::remove_dir_all(root).unwrap();
}

/// Deletes a container: renamed away (one step), then removed.
fn delete(root: &Path, name: &str) -> HRESULT {
    let _saves = settled();
    let dir = container_dir(root, name);
    match current_named(&dir, name) {
        Ok(Some(_)) => {}
        Ok(None) => return S_OK,
        Err(e) => return io_error(&dir, &e),
    }
    let gone = dir.with_extension("gone");
    let _ = std::fs::remove_dir_all(&gone);
    if let Err(e) = std::fs::rename(&dir, &gone) {
        return io_error(&dir, &e);
    }
    let _ = std::fs::remove_dir_all(&gone);
    S_OK
}

/// Reads the named blobs (all of them for `None`) of a container.
fn read(c: &Container, names: Option<Vec<String>>) -> Result<Vec<(String, Vec<u8>)>, HRESULT> {
    let _saves = settled();
    let version = current_named(&c.dir, &c.name)
        .map_err(|e| io_error(&c.dir, &e))?
        .ok_or(BLOB_NOT_FOUND)?;
    let names = names.unwrap_or_else(|| version.blobs.clone());
    names
        .into_iter()
        .map(|name| {
            let i = version.blobs.iter().position(|b| *b == name).ok_or(BLOB_NOT_FOUND)?;
            let data = std::fs::read(version.blob(i)).map_err(|e| io_error(&c.dir, &e))?;
            Ok((name, data))
        })
        .collect()
}

/// One blob as the public API lays it out: name, size, data.
const BLOB: usize = 24;

/// Blobs laid out as the title reads them: the blob array, then each name
/// (NUL-terminated) and its data, with pointers `base` plus offset.
fn layout(blobs: &[(String, Vec<u8>)], base: usize) -> Vec<u8> {
    let mut out = vec![0u8; blobs.len() * BLOB];
    for (i, (name, data)) in blobs.iter().enumerate() {
        let name_at = base + out.len();
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        let data_at = base + out.len();
        out.extend_from_slice(data);
        let entry = &mut out[i * BLOB..(i + 1) * BLOB];
        entry[..8].copy_from_slice(&name_at.to_le_bytes());
        entry[8..12].copy_from_slice(&(data.len() as u32).to_le_bytes());
        entry[16..].copy_from_slice(&data_at.to_le_bytes());
    }
    out
}

/// The names a title passes (`count` strings, or all blobs if null).
fn names(names: *const *const c_char, count: u32) -> Option<Vec<String>> {
    if names.is_null() {
        return None;
    }
    // SAFETY: the title passes `count` strings.
    let names = unsafe { std::slice::from_raw_parts(names, count as usize) };
    Some(names.iter().map(|&n| text(n).unwrap_or_default()).collect())
}

type This = *const Object;
type ContainerCallback = extern "system" fn(*const ContainerInfo, *mut c_void) -> bool;
type BlobCallback = extern "system" fn(*const BlobInfo, *mut c_void) -> bool;

#[repr(C)]
pub struct ContainerInfo {
    pub name: *const c_char,
    pub display_name: *const c_char,
    pub blob_count: u32,
    pub total_size: u64,
    pub last_modified: i64,
    pub needs_sync: bool,
}

#[repr(C)]
pub struct BlobInfo {
    pub name: *const c_char,
    pub size: u32,
}

/// Calls `callback` with the information of each container that passes
/// `keep` until it returns false; never under our lock (it may call us).
fn report(root: &Path, keep: impl Fn(&str) -> bool, context: *mut c_void, callback: ContainerCallback) {
    let infos: Vec<(CString, CString, u32, u64, i64)> = {
        let _saves = settled();
        containers(root)
            .into_iter()
            .filter(|(name, _)| keep(name))
            .filter_map(|(name, dir)| current_named(&dir, &name).ok().flatten())
            .map(|v| {
                let modified = std::fs::metadata(v.dir.join(MANIFEST))
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs() as i64);
                let size = v.sizes().iter().map(|(_, s)| s).sum();
                let count = v.blobs.len() as u32;
                (cstring(&v.name), cstring(&v.display), count, size, modified)
            })
            .collect()
    };
    for (name, display, blob_count, total_size, last_modified) in &infos {
        let info = ContainerInfo {
            name: name.as_ptr(),
            display_name: display.as_ptr(),
            blob_count: *blob_count,
            total_size: *total_size,
            last_modified: *last_modified,
            needs_sync: false,
        };
        if !callback(&info, context) {
            break;
        }
    }
}

fn cstring(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

static INIT: u8 = 0;
static QUOTA_CALL: u8 = 0;
static DELETE: u8 = 0;
static READ: u8 = 0;
static SUBMIT: u8 = 0;

extern "system" fn initialize_async(
    _: This,
    _user: *const c_void,
    config: *const c_char,
    _sync_on_demand: bool,
    block: *mut AsyncBlock,
) -> HRESULT {
    let saves = runtime::title().saves();
    let result = if saves.parent().is_none_or(|p| p.as_os_str().is_empty()) {
        Err(NO_ACCESS)
    } else {
        Provider::open(&saves, text(config).as_deref()).map(|p| xasync::bytes(give(p)))
    };
    xasync::finished_with(block, (&raw const INIT).cast(), result)
}
extern "system" fn initialize_result(
    _: This,
    block: *mut AsyncBlock,
    out: *mut *mut Provider,
) -> HRESULT {
    xasync::result(block, (&raw const INIT).cast(), out)
}
extern "system" fn close_provider(_: This, provider: *mut Provider) {
    take(provider);
}

extern "system" fn quota_async(
    _: This,
    provider: *const Provider,
    block: *mut AsyncBlock,
) -> HRESULT {
    let result = get(provider)
        .ok_or(E_INVALIDARG)
        .map(|p| xasync::bytes(p.remaining() as i64));
    xasync::finished_with(block, (&raw const QUOTA_CALL).cast(), result)
}
extern "system" fn quota_result(_: This, block: *mut AsyncBlock, out: *mut i64) -> HRESULT {
    xasync::result(block, (&raw const QUOTA_CALL).cast(), out)
}

extern "system" fn delete_async(
    _: This,
    provider: *const Provider,
    name: *const c_char,
    block: *mut AsyncBlock,
) -> HRESULT {
    let hr = match (get(provider), text(name)) {
        (Some(p), Some(name)) if valid_container(&name) => delete(&p.root, &name),
        (Some(_), Some(_)) => INVALID_CONTAINER_NAME,
        _ => E_INVALIDARG,
    };
    xasync::finished(block, (&raw const DELETE).cast(), hr)
}
extern "system" fn delete_result(_: This, block: *mut AsyncBlock) -> HRESULT {
    let none = std::ptr::null_mut();
    xasync::XAsyncGetResult(block, (&raw const DELETE).cast(), 0, none, none.cast())
}

/// Reports the container if it exists; a missing one is no error, the
/// callback just does not run.
extern "system" fn container_info(
    _: This,
    provider: *const Provider,
    name: *const c_char,
    context: *mut c_void,
    callback: Option<ContainerCallback>,
) -> HRESULT {
    let (Some(p), Some(name), Some(callback)) = (get(provider), text(name), callback) else {
        return E_INVALIDARG;
    };
    if !valid_container(&name) {
        return INVALID_CONTAINER_NAME;
    }
    report(&p.root, |n| n == name, context, callback);
    S_OK
}

extern "system" fn enumerate_containers(
    _: This,
    provider: *const Provider,
    context: *mut c_void,
    callback: Option<ContainerCallback>,
) -> HRESULT {
    let (Some(p), Some(callback)) = (get(provider), callback) else {
        return E_INVALIDARG;
    };
    report(&p.root, |_| true, context, callback);
    S_OK
}

/// The container exists once an update to it is submitted.
extern "system" fn create_container(
    _: This,
    provider: *const Provider,
    name: *const c_char,
    out: *mut *mut Container,
) -> HRESULT {
    let (Some(p), Some(name)) = (get(provider), text(name)) else {
        return E_INVALIDARG;
    };
    if !valid_container(&name) {
        return INVALID_CONTAINER_NAME;
    }
    put(out, give(p.container(&name)))
}
extern "system" fn close_container(_: This, container: *mut Container) {
    take(container);
}

extern "system" fn enumerate_blobs(
    _: This,
    container: *const Container,
    prefix: *const c_char,
    context: *mut c_void,
    callback: Option<BlobCallback>,
) -> HRESULT {
    let (Some(c), Some(callback)) = (get(container), callback) else {
        return E_INVALIDARG;
    };
    let prefix = text(prefix).unwrap_or_default();
    let blobs = {
        let _saves = settled();
        let version = current_named(&c.dir, &c.name).ok().flatten();
        version.map(|v| v.sizes()).unwrap_or_default()
    };
    for (name, size) in blobs.into_iter().filter(|(n, _)| n.starts_with(&prefix)) {
        let name = cstring(&name);
        let info = BlobInfo {
            name: name.as_ptr(),
            size: size as u32,
        };
        if !callback(&info, context) {
            break;
        }
    }
    S_OK
}

extern "system" fn read_blobs(
    _: This,
    container: *const Container,
    blob_names: *const *const c_char,
    count: *mut u32,
    size: usize,
    out: *mut u8,
) -> HRESULT {
    let Some(c) = get(container) else {
        return E_INVALIDARG;
    };
    // SAFETY: the title passes its count.
    let wanted = unsafe { count.as_ref() }.copied().unwrap_or(0);
    let blobs = match read(c, names(blob_names, wanted)) {
        Ok(blobs) => blobs,
        Err(hr) => return hr,
    };
    let bytes = layout(&blobs, out as usize);
    if out.is_null() || size < bytes.len() {
        return BUFFER_TOO_SMALL;
    }
    // SAFETY: the buffer holds `size` bytes, checked above.
    unsafe { out.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
    put(count, blobs.len() as u32)
}

/// Read at once; the result holds the layout with pointers relative to the
/// title's buffer, fixed up when the title takes it.
extern "system" fn read_async(
    _: This,
    container: *const Container,
    blob_names: *const *const c_char,
    count: u32,
    block: *mut AsyncBlock,
) -> HRESULT {
    let result = match get(container) {
        Some(c) => read(c, names(blob_names, count)).map(|blobs| layout(&blobs, 0)),
        None => Err(E_INVALIDARG),
    };
    xasync::finished_with(block, (&raw const READ).cast(), result)
}
extern "system" fn read_result(
    _: This,
    block: *mut AsyncBlock,
    size: usize,
    out: *mut u8,
    count: *mut u32,
) -> HRESULT {
    let mut used = 0;
    let hr = xasync::XAsyncGetResult(block, (&raw const READ).cast(), size, out.cast(), &mut used);
    // The documented error for a small buffer; the result stays for a
    // retry with a larger one.
    if hr == xasync::E_NOT_SUFFICIENT_BUFFER {
        return BUFFER_TOO_SMALL;
    }
    if hr < 0 {
        return hr;
    }
    // The first name follows the blob array, so its offset gives the count.
    let blobs = if used == 0 {
        0
    } else {
        // SAFETY: the result holds at least one blob entry.
        unsafe { out.cast::<usize>().read_unaligned() / BLOB }
    };
    for i in 0..blobs {
        for field in [0, 16] {
            // SAFETY: within the blob array just written.
            unsafe {
                let p = out.add(i * BLOB + field).cast::<usize>();
                p.write_unaligned(p.read_unaligned() + out as usize);
            }
        }
    }
    put(count, blobs as u32)
}

extern "system" fn create_update(
    _: This,
    container: *const Container,
    display: *const c_char,
    out: *mut *mut Update,
) -> HRESULT {
    let Some(c) = get(container) else {
        return E_INVALIDARG;
    };
    put(
        out,
        give(Update {
            name: c.name.clone(),
            dir: c.dir.clone(),
            display: text(display),
            changes: Vec::new(),
        }),
    )
}
extern "system" fn close_update(_: This, update: *mut Update) {
    take(update);
}

extern "system" fn write_blob(
    _: This,
    update: *mut Update,
    name: *const c_char,
    data: *const u8,
    size: usize,
) -> HRESULT {
    // SAFETY: a handle we gave out; the title does not use it concurrently.
    let (Some(update), Some(name)) = (unsafe { update.as_mut() }, text(name)) else {
        return E_INVALIDARG;
    };
    if name.is_empty() || (data.is_null() && size > 0) {
        return E_INVALIDARG;
    }
    if size > MAX_UPDATE {
        return UPDATE_TOO_BIG;
    }
    let data = if size == 0 {
        Vec::new()
    } else {
        // SAFETY: the title passes `size` bytes.
        unsafe { std::slice::from_raw_parts(data, size) }.to_vec()
    };
    update.changes.push((name, Some(data)));
    S_OK
}

extern "system" fn delete_blob(_: This, update: *mut Update, name: *const c_char) -> HRESULT {
    // SAFETY: as in `write_blob`.
    match (unsafe { update.as_mut() }, text(name)) {
        (Some(update), Some(name)) if !name.is_empty() => {
            update.changes.push((name, None));
            S_OK
        }
        _ => E_INVALIDARG,
    }
}

extern "system" fn submit_async(_: This, update: *const Update, block: *mut AsyncBlock) -> HRESULT {
    let identity = (&raw const SUBMIT).cast();
    // A copy: the title may close the handle once the call is made.
    let Some(update) = get(update).cloned() else {
        return xasync::finished(block, identity, E_INVALIDARG);
    };
    if !async_saves() {
        return xasync::finished(block, identity, write(&update));
    }
    let turn = Turn::take();
    xasync::pending_with(block, identity, move || {
        turn.wait();
        let hr = write(&update);
        drop(turn);
        if hr < 0 { Err(hr) } else { Ok(Vec::new()) }
    })
}

/// Writes `update` and says how long it took.
fn write(update: &Update) -> HRESULT {
    let started = std::time::Instant::now();
    let hr = update.submit();
    tracing::info!(
        ms = started.elapsed().as_millis() as u64,
        result = format_args!("{hr:#x}"),
        in_background = async_saves(),
        "game save: update written"
    );
    hr
}

/// `LARP_ASYNC_SAVES` (on unless `0`): an update is written on a thread of
/// ours and the call stays pending until it is on the disk, as on the
/// console. Written at the call, each blob flushed to the disk, it held the
/// title's thread as long as the disk took (thanos-larp measured 0.7 and
/// 2.1 s at two autosaves; the idea is theirs, GPL-3.0).
fn async_saves() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_ASYNC_SAVES").map_or(true, |v| v.trim() != "0"))
}
extern "system" fn submit_result(_: This, block: *mut AsyncBlock) -> HRESULT {
    let none = std::ptr::null_mut();
    xasync::XAsyncGetResult(block, (&raw const SUBMIT).cast(), 0, none, none.cast())
}

static VTABLE: Methods<30> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    missing::<3> as *const (),         // 0x18 initialize (blocking)
    initialize_async as *const (),     // 0x20
    initialize_result as *const (),    // 0x28
    close_provider as *const (),       // 0x30
    missing::<7> as *const (),         // 0x38 remaining quota (blocking)
    quota_async as *const (),          // 0x40
    quota_result as *const (),         // 0x48
    missing::<10> as *const (),        // 0x50 delete (blocking)
    delete_async as *const (),         // 0x58
    delete_result as *const (),        // 0x60
    container_info as *const (),       // 0x68
    enumerate_containers as *const (), // 0x70
    missing::<15> as *const (),        // 0x78 by name prefix
    create_container as *const (),     // 0x80
    close_container as *const (),      // 0x88
    missing::<18> as *const (),        // 0x90 all blob info
    enumerate_blobs as *const (),      // 0x98 by name prefix
    read_blobs as *const (),           // 0xa0
    read_async as *const (),           // 0xa8
    read_result as *const (),          // 0xb0
    create_update as *const (),        // 0xb8
    close_update as *const (),         // 0xc0
    write_blob as *const (),           // 0xc8
    delete_blob as *const (),          // 0xd0
    missing::<27> as *const (),        // 0xd8 submit (blocking)
    submit_async as *const (),         // 0xe0
    submit_result as *const (),        // 0xe8
]);

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    /// One test: the turns are the process's.
    #[test]
    fn updates_are_written_in_order_and_seen_by_what_follows() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let mut held: Vec<Turn> = (0..5).map(|_| Turn::take()).collect();
        // One whose call never began gives its place up.
        drop(held.remove(2));
        let threads: Vec<_> = held
            .into_iter()
            .rev()
            .map(|turn| {
                let order = order.clone();
                std::thread::spawn(move || {
                    turn.wait();
                    std::thread::sleep(Duration::from_millis(5));
                    order.lock().unwrap().push(turn.0);
                })
            })
            .collect();
        written();
        let seen = order.lock().unwrap().clone();
        assert_eq!(seen.len(), 4, "written() came back before every update was done");
        assert!(seen.is_sorted());
        for t in threads {
            t.join().unwrap();
        }

        // Two updates of one container through the title's calls, the
        // handles closed at once: the second is what is read after them.
        let root = std::env::temp_dir().join(format!("larp-save-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut queue = std::ptr::null();
        assert_eq!(xasync::XTaskQueueCreate(0, 0, &mut queue), S_OK);
        let mut blocks: Vec<Box<AsyncBlock>> = Vec::new();
        for value in [b"first".as_slice(), b"second"] {
            let update = give(Update {
                name: "slot".into(),
                dir: container_dir(&root, "slot"),
                display: None,
                changes: vec![("blob".into(), Some(value.to_vec()))],
            });
            // SAFETY: plain data; all zero is an idle block.
            let mut block: Box<AsyncBlock> = Box::new(unsafe { std::mem::zeroed() });
            block.queue = queue;
            assert_eq!(submit_async(std::ptr::null_mut(), update, &mut *block), S_OK);
            close_update(std::ptr::null_mut(), update);
            blocks.push(block);
        }
        let container = Container { name: "slot".into(), dir: container_dir(&root, "slot") };
        let blobs = read(&container, None).unwrap();
        assert_eq!(blobs, [("blob".to_string(), b"second".to_vec())]);
        for block in &mut blocks {
            assert_eq!(xasync::XAsyncGetStatus(&mut **block, true), S_OK);
            assert_eq!(submit_result(std::ptr::null_mut(), &mut **block), S_OK);
        }
        xasync::XTaskQueueCloseHandle(queue);
        let _ = std::fs::remove_dir_all(&root);
    }
}
