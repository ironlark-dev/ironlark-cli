use std::fs;
use std::io::{ErrorKind, Read};

use ironlark_mod_files::{ContentHash, FileList};

use crate::copy::CUTS_IN_A_ROW_MAX;
use crate::{
    Cache, CachedBlob, CallError, FetchError, Fetcher, FileToFetch, ModId, ReadAddress, ReadStart,
    Stop,
};

/// The most bytes a file list may hold, above the largest list the platform accepts at its default limits.
pub const LIST_BYTES_MAX: u64 = 16 * 1024 * 1024;

#[derive(Clone, Copy)]
enum Attempt {
    First,
    Refetch,
}

impl Fetcher<'_> {
    /// The file list named `list_hash`, read from `address`, proven and cached; the caller syncs its folder.
    pub(crate) fn file_list(
        &self,
        list_hash: &ContentHash,
        address: &ReadAddress,
    ) -> Result<FileList, FetchError> {
        let mut attempt = Attempt::First;
        loop {
            let bytes = self.read_list(list_hash, address)?;
            if let Some(list) = Cache::proven_list(&bytes, list_hash) {
                self.cache().store_whole(list_hash, &bytes)?;
                return Ok(list);
            }
            match attempt {
                Attempt::First => attempt = Attempt::Refetch,
                Attempt::Refetch => {
                    return Err(FetchError::ListDiffers {
                        list_hash: *list_hash,
                    });
                }
            }
        }
    }

    /// At most one byte past `LIST_BYTES_MAX`, so a longer list is seen as longer without being held whole; a cut
    /// read starts again from zero, until it is cut `CUTS_IN_A_ROW_MAX` times.
    fn read_list(
        &self,
        list_hash: &ContentHash,
        address: &ReadAddress,
    ) -> Result<Vec<u8>, FetchError> {
        let mut cuts = 0;
        loop {
            let read = match self.calls().reader.read(address, 0, LIST_BYTES_MAX) {
                Ok(read) => Some(read),
                Err(CallError::AddressEnded) => {
                    return Err(FetchError::AddressEnded { hash: *list_hash });
                }
                Err(CallError::Failed { .. }) => None,
                Err(other) => return Err(FetchError::Call(other)),
            };
            if let Some(read) = read {
                if !matches!(read.start, ReadStart::Whole | ReadStart::From(0)) {
                    return Err(FetchError::RangeIgnored { from: 0 });
                }
                let mut bytes = Vec::new();
                if read
                    .body
                    .take(LIST_BYTES_MAX + 1)
                    .read_to_end(&mut bytes)
                    .is_ok()
                {
                    return Ok(bytes);
                }
            }
            cuts += 1;
            if cuts >= CUTS_IN_A_ROW_MAX {
                return Err(FetchError::StoreStopped { hash: *list_hash });
            }
        }
    }
}

impl Cache {
    /// The file list of `mod_id`'s version named `list_hash`, from the cache alone, proven as a fetch proves a file:
    /// trusted when its size and time are those of its last proof, else hashed again and deleted when it differs.
    ///
    /// # Errors
    /// `NotCached` when the cache does not hold it or held other bytes, `Io` when it cannot be read.
    pub fn list(&self, mod_id: &ModId, list_hash: &ContentHash) -> Result<FileList, FetchError> {
        let not_cached = || FetchError::NotCached {
            mod_id: mod_id.clone(),
        };
        let blob = self.blob_path(list_hash);
        let size = match fs::metadata(&blob) {
            Ok(metadata) if metadata.len() <= LIST_BYTES_MAX => metadata.len(),
            Ok(_) => return Err(not_cached()),
            Err(error) if error.kind() == ErrorKind::NotFound => return Err(not_cached()),
            Err(cause) => return Err(FetchError::Io { path: blob, cause }),
        };
        let file = FileToFetch {
            hash: *list_hash,
            size,
        };
        let blobs = self.proven_blobs(&[file], &Stop::new())?;
        let [CachedBlob::Proven(at)] = blobs.as_slice() else {
            return Err(not_cached());
        };
        let bytes = fs::read(at.path()).map_err(FetchError::io(at.path()))?;
        FileList::read(&bytes).map_err(|_| not_cached())
    }

    /// The cached list named `list_hash` when it proves; one that does not, or is longer than any list may be, is
    /// deleted.
    pub(crate) fn cached_list(
        &self,
        list_hash: &ContentHash,
    ) -> Result<Option<FileList>, FetchError> {
        let blob = self.blob_path(list_hash);
        let Ok(length) = fs::metadata(&blob).map(|metadata| metadata.len()) else {
            return Ok(None);
        };
        if length <= LIST_BYTES_MAX
            && let Ok(bytes) = fs::read(&blob)
            && let Some(list) = Self::proven_list(&bytes, list_hash)
        {
            return Ok(Some(list));
        }
        Self::remove_file(&blob)?;
        Ok(None)
    }

    /// The list in `bytes` when they are at most `LIST_BYTES_MAX`, hash to its name, and read as a file list.
    fn proven_list(bytes: &[u8], list_hash: &ContentHash) -> Option<FileList> {
        let fits = u64::try_from(bytes.len()).is_ok_and(|length| length <= LIST_BYTES_MAX);
        if !fits || ContentHash::of(bytes) != *list_hash {
            return None;
        }
        FileList::read(bytes).ok()
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs::File;
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;
    use crate::stand_in::{Heard, Places, Published, StandIn, fetch, file};

    #[test]
    fn a_cached_list_reads_when_it_proves_and_not_when_it_changed() -> Result<(), Box<dyn Error>> {
        let published = Published::new(
            "mirren:echo",
            "0.1.4",
            vec![file("mod.toml", "[mod]\n"), file("map.toml", "map")],
        )?;
        let places = Places::new()?;
        fetch(
            &places,
            &StandIn::new(vec![published.clone()]),
            &["mirren:echo"],
            &Heard::default(),
        )?;
        let cache = places.cache()?;
        let list = cache.list(&published.mod_id, &published.list_hash)?;
        assert_eq!(list.files().len(), 2);

        let absent = cache.list(&published.mod_id, &ContentHash::of(b"no such list"));
        assert!(
            matches!(absent, Err(FetchError::NotCached { .. })),
            "{absent:?}"
        );

        let blob = cache.blob_path(&published.list_hash);
        let mut changed = fs::read(&blob)?;
        if let Some(first) = changed.first_mut() {
            *first ^= 1;
        }
        fs::write(&blob, changed)?;
        File::options()
            .write(true)
            .open(&blob)?
            .set_modified(UNIX_EPOCH + Duration::from_secs(1))?;
        let outcome = cache.list(&published.mod_id, &published.list_hash);
        assert!(
            matches!(outcome, Err(FetchError::NotCached { .. })),
            "{outcome:?}"
        );
        assert!(!blob.exists());
        Ok(())
    }
}
