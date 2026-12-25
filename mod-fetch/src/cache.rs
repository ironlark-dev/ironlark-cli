use std::fs::{self, File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

use ironlark_mod_files::ContentHash;

use crate::{Calls, FetchError, FetchEvent, FetchEvents, FetchOptions, Fetcher};

pub const BLOBS: &str = "blobs";
pub const CACHE_LOCK: &str = "cache.lock";
const RECORDS_LOCK: &str = "records.lock";
pub const PROVEN: &str = "proven.toml";
pub const USED: &str = "used.toml";
pub const USED_UNREADABLE: &str = "used.toml.unreadable";

/// The cache of mod files and file lists by their hash, one for every content folder; held shared while open, and
/// always locked before any content folder.
#[derive(Debug)]
pub struct Cache {
    root: PathBuf,
    lock: File,
}

/// How much the cache holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheSummary {
    /// Files under `blobs/`, partial ones included.
    pub files: u64,
    /// Their bytes.
    pub bytes: u64,
}

impl Cache {
    /// Opens the cache at `root`, creating it when absent, and holds it shared until dropped.
    ///
    /// # Errors
    /// `Io` when the folder or its lock cannot be made or taken.
    pub fn open(root: &Path) -> Result<Self, FetchError> {
        let blobs = root.join(BLOBS);
        fs::create_dir_all(&blobs).map_err(FetchError::io(&blobs))?;
        let lock = Self::lock_file(root)?;
        lock.lock_shared()
            .map_err(FetchError::io(root.join(CACHE_LOCK)))?;
        Ok(Self {
            root: root.to_path_buf(),
            lock,
        })
    }

    /// Counts the files and bytes under `blobs/`.
    ///
    /// # Errors
    /// `Io` when a folder of the cache cannot be read.
    pub fn summary(&self) -> Result<CacheSummary, FetchError> {
        let mut summary = CacheSummary { files: 0, bytes: 0 };
        let blobs = self.root.join(BLOBS);
        for shard in fs::read_dir(&blobs).map_err(FetchError::io(&blobs))? {
            let shard = shard.map_err(FetchError::io(&blobs))?.path();
            if !shard.is_dir() {
                continue;
            }
            for file in fs::read_dir(&shard).map_err(FetchError::io(&shard))? {
                let metadata = file
                    .and_then(|file| file.metadata())
                    .map_err(FetchError::io(&shard))?;
                if metadata.is_file() {
                    summary.files += 1;
                    summary.bytes += metadata.len();
                }
            }
        }
        Ok(summary)
    }

    /// Lets go of this handle's shared hold, waits for the cache alone, and removes every cached file and every record.
    ///
    /// # Errors
    /// `Io` when the lock cannot be taken or a file cannot be removed.
    pub fn clear(self, events: &dyn FetchEvents) -> Result<(), FetchError> {
        let Self { root, lock } = self;
        drop(lock);
        let alone = Self::lock_file(&root)?;
        match alone.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                events.report(FetchEvent::WaitingForCache);
                alone
                    .lock()
                    .map_err(FetchError::io(root.join(CACHE_LOCK)))?;
            }
            Err(TryLockError::Error(cause)) => {
                return Err(FetchError::Io {
                    path: root.join(CACHE_LOCK),
                    cause,
                });
            }
        }
        let blobs = root.join(BLOBS);
        Self::remove_tree(&blobs)?;
        for record in [PROVEN, USED, USED_UNREADABLE] {
            Self::remove_file(&root.join(record))?;
        }
        fs::create_dir_all(&blobs).map_err(FetchError::io(&blobs))
    }

    /// A fetcher over this cache, calling the platform and reading addresses through `calls`.
    #[must_use]
    pub const fn fetcher<'a>(&'a self, calls: Calls<'a>, options: FetchOptions) -> Fetcher<'a> {
        Fetcher::new(self, calls, options)
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// Where the blob `hash` lies, `blobs/<first two>/<hash>`; a caller outside the crate gets a path only through
    /// `proven_blobs`.
    pub(crate) fn blob_path(&self, hash: &ContentHash) -> PathBuf {
        let name = hash.to_string();
        let shard = name.get(..2).unwrap_or(name.as_str()).to_string();
        self.root.join(BLOBS).join(shard).join(name)
    }

    pub(crate) fn part(&self, hash: &ContentHash) -> PathBuf {
        let mut path = self.blob_path(hash).into_os_string();
        path.push(".part");
        PathBuf::from(path)
    }

    /// Taken exclusive for one read-merge-write of `proven.toml` or `used.toml`.
    pub(crate) fn records_lock(&self) -> Result<File, FetchError> {
        let path = self.root.join(RECORDS_LOCK);
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(FetchError::io(&path))?;
        file.lock().map_err(FetchError::io(&path))?;
        Ok(file)
    }

    /// A cache over `root` whose lock the caller already holds, as an eviction holds it alone.
    pub(crate) fn held_alone(root: &Path, lock: File) -> Self {
        Self {
            root: root.to_path_buf(),
            lock,
        }
    }

    pub(crate) fn lock_file(root: &Path) -> Result<File, FetchError> {
        let path = root.join(CACHE_LOCK);
        OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(FetchError::io(path))
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::thread;

    use super::*;
    use crate::proven::ProvenRecord;
    use crate::stand_in::{Heard, Places, Published, StandIn, fetch, file};

    fn version(id: &str, files: &[&'static str]) -> Result<Published, Box<dyn Error>> {
        Published::new(
            id,
            "1.0.0",
            files.iter().map(|name| file(name, name)).collect(),
        )
    }

    #[test]
    fn two_merges_at_once_keep_both_and_a_waiting_clear_takes_the_cache_after_them()
    -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let other = places.beside()?;
        let stand_in = StandIn::new(vec![
            version("mirren:one", &["mod.toml", "a.glb", "b.glb"])?,
            version("mirren:two", &["c.glb", "d.glb", "mod.toml"])?,
        ]);
        thread::scope(|scope| {
            let one = scope
                .spawn(|| fetch(&places, &stand_in, &["mirren:one"], &Heard::default()).map(drop));
            let two = scope
                .spawn(|| fetch(&other, &stand_in, &["mirren:two"], &Heard::default()).map(drop));
            assert!(matches!(one.join(), Ok(Ok(()))));
            assert!(matches!(two.join(), Ok(Ok(()))));
        });
        assert_eq!(ProvenRecord::read(&places.cache()?).blobs().len(), 5);

        let held = places.cache()?;
        let heard = Heard::default();
        let cleared = thread::scope(|scope| -> Result<(), Box<dyn Error>> {
            let clearing = scope.spawn(|| places.cache().and_then(|cache| cache.clear(&heard)));
            while heard.events()?.is_empty() {
                thread::yield_now();
            }
            assert!(!clearing.is_finished());
            drop(held);
            assert!(matches!(clearing.join(), Ok(Ok(()))));
            Ok(())
        });
        cleared?;
        assert_eq!(heard.events()?, [FetchEvent::WaitingForCache]);
        assert_eq!(
            places.cache()?.summary()?,
            CacheSummary { files: 0, bytes: 0 }
        );
        assert!(!places.cache.join(PROVEN).exists());
        Ok(())
    }

    #[test]
    fn the_summary_counts_files_and_bytes() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let one = version("mirren:one", &["mod.toml", "a.glb"])?;
        let list = one.list_bytes.len() as u64;
        let stand_in = StandIn::new(vec![one]);
        fetch(&places, &stand_in, &["mirren:one"], &Heard::default())?;
        assert_eq!(
            places.cache()?.summary()?,
            CacheSummary {
                files: 3,
                bytes: 8 + 5 + list
            }
        );
        Ok(())
    }
}
