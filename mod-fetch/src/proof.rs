use std::fs::File;
use std::io::ErrorKind;

use ironlark_mod_files::ContentHash;

use crate::blob::{Deletion, HashedFile};
use crate::buffer::BUFFER_BYTES;
use crate::proven::{BlobStamp, ProvenBlob, ProvenRecord};
use crate::{Cache, FetchError, Stop};

/// A cached file proven again: the bytes its hash names, other bytes, which are deleted, or no file at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proof {
    /// Its bytes hash to its name.
    Holds,
    /// Its bytes do not; the blob was deleted.
    Differs,
    /// The cache holds no such file.
    Absent,
}

impl Cache {
    /// Proves cached files by their hash, one `Proof` for each hash in its order, deleting each that differs, and
    /// records the proofs once.
    ///
    /// # Errors
    /// `Stopped` on a stop, `Io` when a blob cannot be read or removed; the proofs made before it are recorded.
    pub fn prove(&self, hashes: &[ContentHash], stop: &Stop) -> Result<Vec<Proof>, FetchError> {
        let mut buffer = vec![0; BUFFER_BYTES];
        let mut proofs = Vec::with_capacity(hashes.len());
        let mut proven = Vec::new();
        let mut deleted = Vec::new();
        let mut outcome = Ok(());
        for hash in hashes {
            match self.prove_one(hash, &mut buffer, stop) {
                Ok(Proved::Holds(stamp)) => {
                    proven.extend(stamp.map(|proof| ProvenBlob { hash: *hash, proof }));
                    proofs.push(Proof::Holds);
                }
                Ok(Proved::Differs) => {
                    deleted.push(*hash);
                    proofs.push(Proof::Differs);
                }
                Ok(Proved::Absent) => proofs.push(Proof::Absent),
                Err(error) => {
                    outcome = Err(error);
                    break;
                }
            }
        }
        ProvenRecord::merge(self, &proven, &deleted)?;
        outcome.map(|()| proofs)
    }

    fn prove_one(
        &self,
        hash: &ContentHash,
        buffer: &mut [u8],
        stop: &Stop,
    ) -> Result<Proved, FetchError> {
        let path = self.blob_path(hash);
        let mut file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Proved::Absent),
            Err(cause) => return Err(FetchError::Io { path, cause }),
        };
        let metadata = file.metadata().map_err(FetchError::io(&path))?;
        let hashed = HashedFile::of(&mut file, &path, buffer, stop)?;
        drop(file);
        if hashed.hash == *hash {
            return Ok(Proved::Holds(BlobStamp::of(&metadata)));
        }
        Ok(match self.delete_unchanged(hash, &metadata)? {
            Deletion::Deleted => Proved::Differs,
            Deletion::StoredAgain => Proved::Holds(None),
            Deletion::Absent => Proved::Absent,
        })
    }
}

/// One blob proven, with the stamp to record when it holds and its time could be read.
enum Proved {
    Holds(Option<BlobStamp>),
    Differs,
    Absent,
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;
    use std::thread;

    use super::*;
    use crate::holding_child::{Hold, HoldingChild};
    use crate::stand_in::{Heard, Places, Published, StandIn, fetch, file};

    #[test]
    fn a_blob_proves_and_a_changed_one_differs_and_is_deleted() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![Published::new(
            "mirren:echo",
            "0.1.4",
            vec![file("mod.toml", "[mod]\n"), file("server.wasm", "server")],
        )?]);
        fetch(&places, &stand_in, &["mirren:echo"], &Heard::default())?;
        let cache = places.cache()?;
        let hash = ContentHash::of(b"server");
        assert_eq!(cache.prove(&[hash], &Stop::new())?, [Proof::Holds]);
        fs::write(cache.blob_path(&hash), "sErver")?;
        assert_eq!(cache.prove(&[hash], &Stop::new())?, [Proof::Differs]);
        assert!(!cache.blob_path(&hash).exists());
        Ok(())
    }

    #[test]
    fn a_blob_not_in_the_cache_is_absent() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let proofs = places
            .cache()?
            .prove(&[ContentHash::of(b"never cached")], &Stop::new())?;
        assert_eq!(proofs, [Proof::Absent]);
        Ok(())
    }

    #[test]
    fn a_failed_blob_another_process_stored_again_is_not_deleted() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![Published::new(
            "mirren:echo",
            "0.1.4",
            vec![file("mod.toml", "[mod]\n"), file("server.wasm", "server")],
        )?]);
        fetch(&places, &stand_in, &["mirren:echo"], &Heard::default())?;
        let cache = places.cache()?;
        let hash = ContentHash::of(b"server");
        fs::write(cache.blob_path(&hash), "sErver")?;
        let hashed = fs::metadata(cache.blob_path(&hash))?;
        let child = HoldingChild::start(Hold::Storing("server"), &places.cache)?;
        let deletion = thread::scope(|scope| -> Result<Deletion, Box<dyn Error>> {
            let deleting = scope.spawn(|| cache.delete_unchanged(&hash, &hashed));
            child.release()?;
            Ok(deleting.join().map_err(|_| "the deletion panicked")??)
        })?;
        assert!(matches!(deletion, Deletion::StoredAgain));
        assert_eq!(fs::read(cache.blob_path(&hash))?, b"server");
        assert_eq!(cache.prove(&[hash], &Stop::new())?, [Proof::Holds]);
        Ok(())
    }
}
