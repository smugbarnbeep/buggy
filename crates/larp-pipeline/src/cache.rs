use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};

use crate::Converter;

/// Identifies one conversion result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CacheKey(blake3::Hash);

impl CacheKey {
    pub fn new(converter: &dyn Converter, input: &[u8]) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(converter.id().as_bytes());
        h.update(&[0]);
        h.update(&converter.version().to_le_bytes());
        h.update(input);
        CacheKey(h.finalize())
    }

    pub fn to_hex(&self) -> String {
        self.0.to_hex().to_string()
    }
}

/// Content-addressed store under the user's cache directory.
#[derive(Debug, Clone)]
pub struct Cache {
    root: PathBuf,
}

/// Whether a conversion could not be stored since the start: the first
/// failure is a warning, the later ones are debug lines.
static STORE_FAILED: AtomicBool = AtomicBool::new(false);

impl Cache {
    /// Opens (creating) a cache at `root`. Refuses locations inside the repo.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        larp_core::ensure_outside_repo(&root)?;
        std::fs::create_dir_all(&root).with_context(|| format!("creating {}", root.display()))?;
        Ok(Cache { root })
    }

    pub fn path_for(&self, key: &CacheKey) -> PathBuf {
        let hex = key.to_hex();
        self.root.join(&hex[..2]).join(&hex[2..])
    }

    /// Returns the cached output for `input`, converting it first if needed.
    ///
    /// Only a failed conversion is an error. A conversion that cannot be
    /// stored (a full or read-only disk, a folder or file an antivirus
    /// scanner holds) is logged and its path returned all the same, with no
    /// entry behind it: the caller finds none there and keeps a conversion
    /// of its own in memory, as the shader cache does after a look-up that
    /// does not read back. Adapted from VODKA (skuza-oss/vodka), from
    /// Whiskey v0.1.1 by @frizzynero (nerofrizzy), GPL-3.0-or-later.
    pub fn get_or_convert(&self, converter: &dyn Converter, input: &[u8]) -> Result<PathBuf> {
        let looking = larp_tracy::zone!("cache: look up");
        let key = CacheKey::new(converter, input);
        let path = self.path_for(&key);
        let found = path.is_file();
        drop(looking);
        if found {
            tracing::trace!(converter = converter.id(), key = %key.to_hex(), "cache: hit");
            return Ok(path);
        }
        let output = converter
            .convert(input)
            .with_context(|| format!("converter {} v{}", converter.id(), converter.version()))?;
        if let Err(error) = self.store(&key, &output) {
            if STORE_FAILED.swap(true, Ordering::Relaxed) {
                tracing::debug!(
                    converter = converter.id(),
                    path = %path.display(),
                    error = %format!("{error:#}"),
                    "cache: a conversion could not be stored, kept in memory only"
                );
            } else {
                tracing::warn!(
                    converter = converter.id(),
                    path = %path.display(),
                    error = %format!("{error:#}"),
                    "cache: a conversion could not be stored, kept in memory only (later ones at debug)"
                );
            }
        }
        Ok(path)
    }

    /// Writes `output` as the entry of `key`: to a file of its own, then
    /// renamed, so readers never see partial output. A rename Windows
    /// refuses because the entry is there already and open (another thread
    /// or process converted the same input and reads it) counts as stored
    /// when that entry holds these very bytes.
    fn store(&self, key: &CacheKey, output: &[u8]) -> Result<()> {
        let _zone = larp_tracy::zone!("cache: write");
        let path = self.path_for(key);
        let dir = path.parent().expect("hashed path has a parent");
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        let tmp = tempfile_in(dir);
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .with_context(|| format!("creating {}", tmp.display()))?;
        let written = file.write_all(output);
        drop(file);
        if let Err(error) = written.and_then(|()| std::fs::rename(&tmp, &path)) {
            let _ = std::fs::remove_file(&tmp);
            if !std::fs::read(&path).is_ok_and(|bytes| bytes == output) {
                return Err(error).with_context(|| format!("writing {}", path.display()));
            }
        }
        Ok(())
    }
}

fn tempfile_in(dir: &Path) -> PathBuf {
    use std::sync::atomic::AtomicU64;
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".tmp-{}-{n}", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::{Cache, CacheKey};
    use crate::Converter;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Reverses its input, counting its runs; fails on an empty input.
    struct Reverse(AtomicUsize);

    impl Reverse {
        fn new() -> Self {
            Reverse(AtomicUsize::new(0))
        }

        fn runs(&self) -> usize {
            self.0.load(Ordering::Relaxed)
        }
    }

    impl Converter for Reverse {
        fn id(&self) -> &'static str {
            "reverse"
        }

        fn version(&self) -> u32 {
            1
        }

        fn convert(&self, input: &[u8]) -> anyhow::Result<Vec<u8>> {
            self.0.fetch_add(1, Ordering::Relaxed);
            anyhow::ensure!(!input.is_empty(), "nothing to reverse");
            Ok(input.iter().rev().copied().collect())
        }
    }

    /// A fresh cache root outside the source tree, removed when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("larp-cache-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir(&dir).unwrap();
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Every file below `dir`, relative to it.
    fn files(dir: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut pending = vec![dir.to_path_buf()];
        while let Some(next) = pending.pop() {
            for entry in std::fs::read_dir(&next).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    found.push(path.strip_prefix(dir).unwrap().to_path_buf());
                }
            }
        }
        found
    }

    #[test]
    fn an_output_is_stored_under_its_key_and_converted_once() {
        let scratch = Scratch::new("once");
        let cache = Cache::open(&scratch.0).unwrap();
        let reverse = Reverse::new();
        let path = cache.get_or_convert(&reverse, b"abc").unwrap();
        assert_eq!(path, cache.path_for(&CacheKey::new(&reverse, b"abc")));
        assert_eq!(std::fs::read(&path).unwrap(), b"cba");
        assert_eq!(cache.get_or_convert(&reverse, b"abc").unwrap(), path);
        assert_eq!(reverse.runs(), 1, "the second call is a hit");
        assert_eq!(
            files(&scratch.0).len(),
            1,
            "the entry only, no temporary file"
        );
    }

    #[test]
    fn a_conversion_that_cannot_be_stored_is_still_given_out() {
        let scratch = Scratch::new("unstored");
        let cache = Cache::open(&scratch.0).unwrap();
        let reverse = Reverse::new();
        let path = cache.path_for(&CacheKey::new(&reverse, b"abc"));
        // A file where the entry's folder goes: nothing can be written there.
        std::fs::write(path.parent().unwrap(), b"in the way").unwrap();
        assert_eq!(cache.get_or_convert(&reverse, b"abc").unwrap(), path);
        assert_eq!(reverse.runs(), 1);
        assert!(
            !path.exists(),
            "no entry: the caller keeps its own conversion"
        );
        // Nothing stored, so the next look-up converts again.
        assert_eq!(cache.get_or_convert(&reverse, b"abc").unwrap(), path);
        assert_eq!(reverse.runs(), 2);
        assert_eq!(
            files(&scratch.0).len(),
            1,
            "the file in the way only, no temporary file"
        );
    }

    #[test]
    fn a_failed_conversion_is_still_an_error_and_stores_nothing() {
        let scratch = Scratch::new("failed");
        let cache = Cache::open(&scratch.0).unwrap();
        let reverse = Reverse::new();
        let error = cache.get_or_convert(&reverse, b"").unwrap_err();
        assert_eq!(
            format!("{error:#}"),
            "converter reverse v1: nothing to reverse"
        );
        assert!(files(&scratch.0).is_empty());
    }

    /// Windows refuses to replace a file that is open without delete
    /// sharing, as when another thread or process reads the entry it has
    /// just stored.
    #[cfg(windows)]
    #[test]
    fn a_refused_rename_counts_as_stored_only_onto_the_same_bytes() {
        use std::os::windows::fs::OpenOptionsExt;

        let scratch = Scratch::new("locked");
        let cache = Cache::open(&scratch.0).unwrap();
        let key = CacheKey::new(&Reverse::new(), b"input");
        cache.store(&key, b"tupni").unwrap();
        let path = cache.path_for(&key);
        let _reader = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1) // FILE_SHARE_READ, without FILE_SHARE_DELETE
            .open(&path)
            .unwrap();
        cache.store(&key, b"tupni").unwrap();
        assert!(cache.store(&key, b"other").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"tupni");
        assert_eq!(
            files(&scratch.0).len(),
            1,
            "the entry only, no temporary file"
        );
    }

    #[test]
    fn threads_converting_the_same_input_all_get_the_whole_output() {
        let scratch = Scratch::new("threads");
        let cache = Cache::open(&scratch.0).unwrap();
        let reverse = Reverse::new();
        let input: Vec<u8> = (0..=255u8).cycle().take(1 << 16).collect();
        let expected: Vec<u8> = input.iter().rev().copied().collect();
        let start = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    start.wait();
                    let path = cache.get_or_convert(&reverse, &input).unwrap();
                    assert_eq!(std::fs::read(path).unwrap(), expected);
                });
            }
        });
        assert_eq!(files(&scratch.0).len(), 1);
    }
}
