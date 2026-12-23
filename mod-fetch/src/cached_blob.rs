use std::path::{Path, PathBuf};

use crate::blob::BlobCheck;
use crate::buffer::BUFFER_BYTES;
use crate::proven::ProvenRecord;
use crate::{Cache, FetchError, FileToFetch, Stop};

/// A cached file as a caller may link or read it: proven, or not in the cache.
#[derive(Debug)]
pub enum CachedBlob<'a> {
    /// Its bytes are the ones its hash names.
    Proven(BlobAt<'a>),
    /// The cache does not hold it, or held other bytes, now deleted.
    NotCached,
}

/// Where a proven blob lies, valid only while the cache that proved it is held.
#[derive(Debug)]
pub struct BlobAt<'a> {
    _cache: &'a Cache,
    path: PathBuf,
}

impl BlobAt<'_> {
    /// The blob's path, to link or read while this lives.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Cache {
    /// Each file as cached, one `CachedBlob` for each in its order, proven as a fetch proves it: trusted when its size
    /// and time are those of its last proof, else hashed again and deleted when it differs; the proofs are recorded
    /// once.
    ///
    /// # Errors
    /// `Stopped` on a stop, `Io` when a blob cannot be read or removed.
    pub fn proven_blobs(
        &self,
        files: &[FileToFetch],
        stop: &Stop,
    ) -> Result<Vec<CachedBlob<'_>>, FetchError> {
        let record = ProvenRecord::read(self);
        let mut buffer = vec![0; BUFFER_BYTES];
        let mut blobs = Vec::with_capacity(files.len());
        let mut proven = Vec::new();
        let mut deleted = Vec::new();
        let mut outcome = Ok(());
        for file in files {
            let check = match self.check_blob(&record, &file.hash, file.size, &mut buffer, stop) {
                Ok(check) => check,
                Err(error) => {
                    outcome = Err(error);
                    break;
                }
            };
            blobs.push(match check {
                BlobCheck::Proven => self.blob_at(file),
                BlobCheck::ProvenNow(blob) => {
                    proven.push(blob);
                    self.blob_at(file)
                }
                BlobCheck::Deleted => {
                    deleted.push(file.hash);
                    CachedBlob::NotCached
                }
                BlobCheck::Absent => CachedBlob::NotCached,
            });
        }
        ProvenRecord::merge(self, &proven, &deleted)?;
        outcome.map(|()| blobs)
    }

    fn blob_at(&self, file: &FileToFetch) -> CachedBlob<'_> {
        CachedBlob::Proven(BlobAt {
            _cache: self,
            path: self.blob_path(&file.hash),
        })
    }
}
