use std::fs::{self, File, Metadata, OpenOptions, TryLockError};
use std::io::{self, ErrorKind, Read, Write};
use std::path::Path;

use ironlark_mod_files::{ContentHash, Hasher};

use crate::proven::{BlobStamp, ProvenBlob, ProvenRecord};
use crate::{Cache, FetchError, Stop};

/// What a cached blob is once looked at: trusted by its record, proven now, never there, or deleted for failing.
pub enum BlobCheck {
    Proven,
    ProvenNow(ProvenBlob),
    Absent,
    Deleted,
}

/// A blob's bytes hashed in one pass of a bounded buffer.
pub struct HashedFile {
    pub hash: ContentHash,
    pub size: u64,
}

impl HashedFile {
    /// Hashes a whole open file with `buffer`, reading it once and looking at `stop` before each read.
    pub fn of(
        file: &mut File,
        path: &Path,
        buffer: &mut [u8],
        stop: &Stop,
    ) -> Result<Self, FetchError> {
        let mut hasher = Hasher::new();
        let mut size = 0;
        loop {
            stop.check()?;
            let count = match file.read(buffer) {
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                counted => counted.map_err(FetchError::io(path))?,
            };
            let Some(piece) = buffer.get(..count).filter(|piece| !piece.is_empty()) else {
                break;
            };
            hasher.update(piece);
            size += piece.len() as u64;
        }
        Ok(Self {
            hash: hasher.finish(),
            size,
        })
    }
}

/// What a deletion of a failed blob found when it looked again under the blob's lock.
pub enum Deletion {
    /// The file hashed was still there, and is gone.
    Deleted,
    /// A fetch had stored the blob again, proven, so it stays.
    StoredAgain,
    /// Nothing is there.
    Absent,
}

impl Cache {
    /// A cached blob as the run may use it: trusted when its size and time are its record's, else proven now, and
    /// deleted when it fails.
    pub(crate) fn check_blob(
        &self,
        record: &ProvenRecord,
        hash: &ContentHash,
        size: u64,
        buffer: &mut [u8],
        stop: &Stop,
    ) -> Result<BlobCheck, FetchError> {
        let path = self.blob_path(hash);
        let mut opened = match File::open(&path) {
            Ok(opened) => opened,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(BlobCheck::Absent),
            Err(cause) => return Err(FetchError::Io { path, cause }),
        };
        let metadata = opened.metadata().map_err(FetchError::io(&path))?;
        if metadata.len() == size && record.proves(hash, &metadata) {
            return Ok(BlobCheck::Proven);
        }
        let hashed = HashedFile::of(&mut opened, &path, buffer, stop)?;
        drop(opened);
        if hashed.hash == *hash && hashed.size == size {
            return Ok(BlobStamp::of(&metadata).map_or(BlobCheck::Proven, |proof| {
                BlobCheck::ProvenNow(ProvenBlob { hash: *hash, proof })
            }));
        }
        Ok(match self.delete_unchanged(hash, &metadata)? {
            Deletion::Deleted => BlobCheck::Deleted,
            Deletion::StoredAgain => BlobCheck::Proven,
            Deletion::Absent => BlobCheck::Absent,
        })
    }

    /// Deletes the blob `hash` that failed its proof, under its partial file's lock, which every writer of a blob
    /// holds, and only while it is still the file that was hashed (`hashed` is that file's metadata).
    pub(crate) fn delete_unchanged(
        &self,
        hash: &ContentHash,
        hashed: &Metadata,
    ) -> Result<Deletion, FetchError> {
        let part_path = self.part(hash);
        let part = Self::take_part(&part_path)?;
        let path = self.blob_path(hash);
        let deletion = match fs::metadata(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => Deletion::Absent,
            Err(cause) => return Err(FetchError::Io { path, cause }),
            Ok(now) if BlobStamp::of(&now) == BlobStamp::of(hashed) => {
                Self::remove_file(&path)?;
                Deletion::Deleted
            }
            Ok(_) => Deletion::StoredAgain,
        };
        Self::drop_unused_part(&part_path, &part)?;
        Ok(deletion)
    }

    /// Removes a file of the cache, a read-only one included; one another fetch removed first is as removed.
    pub(crate) fn remove_file(path: &Path) -> Result<(), FetchError> {
        #[cfg(windows)]
        if let Ok(metadata) = fs::metadata(path) {
            let mut permissions = metadata.permissions();
            permissions.set_readonly(false);
            let _ = fs::set_permissions(path, permissions);
        }
        match fs::remove_file(path) {
            Err(cause) if cause.kind() != ErrorKind::NotFound => Err(FetchError::Io {
                path: path.to_path_buf(),
                cause,
            }),
            _ => Ok(()),
        }
    }

    /// Copies a blob to `laid`, a new file that takes its folder's permissions, not the blob's.
    pub(crate) fn copy_blob(blob: &Path, laid: &Path) -> Result<(), FetchError> {
        let mut from = File::open(blob).map_err(FetchError::io(blob))?;
        let mut to = File::create_new(laid).map_err(FetchError::io(laid))?;
        io::copy(&mut from, &mut to)
            .map(drop)
            .map_err(FetchError::io(laid))
    }

    /// Removes a folder and everything in it; one already gone is as removed.
    pub(crate) fn remove_tree(path: &Path) -> Result<(), FetchError> {
        match fs::remove_dir_all(path) {
            Err(cause) if cause.kind() != ErrorKind::NotFound => Err(FetchError::Io {
                path: path.to_path_buf(),
                cause,
            }),
            _ => Ok(()),
        }
    }

    /// Stores bytes already proven in memory, a file list, as the blob `hash`, under its partial file's lock; the
    /// caller syncs the blob's folder.
    pub(crate) fn store_whole(&self, hash: &ContentHash, bytes: &[u8]) -> Result<(), FetchError> {
        let part_path = self.part(hash);
        let mut part = Self::take_part(&part_path)?;
        let blob = self.blob_path(hash);
        if blob.is_file() {
            return Self::drop_unused_part(&part_path, &part);
        }
        part.set_len(0)
            .and_then(|()| part.write_all(bytes))
            .and_then(|()| part.sync_data())
            .map_err(FetchError::io(&part_path))?;
        fs::rename(&part_path, &blob).map_err(FetchError::io(&blob))
    }

    /// Opens `<hash>.part` and holds its lock, waiting while another fetch holds it.
    pub(crate) fn take_part(path: &Path) -> Result<File, FetchError> {
        if let Some(shard) = path.parent() {
            fs::create_dir_all(shard).map_err(FetchError::io(shard))?;
        }
        // Not append: Windows refuses `set_len` on an append-only handle.
        let part = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(path)
            .map_err(FetchError::io(path))?;
        match part.try_lock() {
            Ok(()) => Ok(part),
            Err(TryLockError::WouldBlock) => {
                part.lock().map_err(FetchError::io(path))?;
                Ok(part)
            }
            Err(TryLockError::Error(cause)) => Err(FetchError::Io {
                path: path.to_path_buf(),
                cause,
            }),
        }
    }

    /// Removes, under its lock, an empty partial file a waiter made after another fetch had stored the blob.
    pub(crate) fn drop_unused_part(path: &Path, part: &File) -> Result<(), FetchError> {
        let length = part.metadata().map_err(FetchError::io(path))?.len();
        if length == 0 {
            return Self::remove_file(path);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::time::{Duration, SystemTime};

    use super::*;
    use crate::stand_in::{Heard, Places, Published, StandIn, expected, fetch, file, laid};

    fn echo() -> Result<Published, Box<dyn Error>> {
        Published::new(
            "mirren:echo",
            "0.1.4",
            vec![
                file("mod.toml", "[mod]\n"),
                file("echo_server.wasm", "server"),
            ],
        )
    }

    #[test]
    fn a_cached_blob_whose_time_changed_is_proven_again_and_one_changed_in_content_is_fetched_again()
    -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let published = echo()?;
        let stand_in = StandIn::new(vec![published.clone()]);
        fetch(&places, &stand_in, &["mirren:echo"], &Heard::default())?;
        let hash = ContentHash::of(b"server");
        let blob = places.cache()?.blob_path(&hash);
        File::options()
            .write(true)
            .open(&blob)?
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1))?;
        let reads = stand_in.file_reads()?;
        fs::remove_dir_all(places.in_workshop("mirren:echo"))?;
        fetch(&places, &stand_in, &["mirren:echo"], &Heard::default())?;
        assert_eq!(
            stand_in.file_reads()?,
            reads,
            "a blob that proves was read again"
        );

        fs::write(&blob, "sErver")?;
        fs::remove_dir_all(places.in_workshop("mirren:echo"))?;
        fetch(&places, &stand_in, &["mirren:echo"], &Heard::default())?;
        assert_eq!(stand_in.file_reads()?, reads + 1);
        assert_eq!(
            laid(&places.in_workshop("mirren:echo"))?,
            expected(&published)
        );
        Ok(())
    }

    #[test]
    fn a_blob_another_fetch_removed_first_counts_as_removed() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let cache = places.cache()?;
        let gone = cache.blob_path(&ContentHash::of(b"gone"));
        assert!(Cache::remove_file(&gone).is_ok());
        Ok(())
    }

    #[test]
    fn a_partial_file_made_after_the_blob_was_stored_is_removed() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let cache = places.cache()?;
        let hash = ContentHash::of(b"list");
        cache.store_whole(&hash, b"list")?;
        cache.store_whole(&hash, b"list")?;
        assert!(cache.blob_path(&hash).is_file());
        assert!(!cache.part(&hash).exists());
        Ok(())
    }
}
