use std::collections::HashMap;
use std::fs::{self, Metadata};
use std::time::UNIX_EPOCH;

use ironlark_mod_files::ContentHash;
use serde::{Deserialize, Serialize};

use crate::FetchError;
use crate::cache::{Cache, PROVEN};
use crate::durable::DurablePath;

const LAYOUT: u32 = 1;

/// A blob's size and modified time at its last proof; equal ones let it be used without hashing it again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlobStamp {
    pub size: u64,
    pub modified: u64,
}

impl BlobStamp {
    /// The proof `metadata` would record; none when its time cannot be read in nanoseconds since 1970.
    pub fn of(metadata: &Metadata) -> Option<Self> {
        let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(Self {
            size: metadata.len(),
            modified: u64::try_from(modified.as_nanos()).ok()?,
        })
    }
}

/// A blob proven by this run, to be merged into `proven.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProvenBlob {
    pub hash: ContentHash,
    pub proof: BlobStamp,
}

/// `proven.toml` as read; one that does not parse, or of another layout, proves nothing.
#[derive(Debug, Default)]
pub struct ProvenRecord {
    blobs: HashMap<ContentHash, BlobStamp>,
}

#[derive(Serialize, Deserialize)]
struct Written {
    layout: u32,
    #[serde(default)]
    blob: Vec<WrittenBlob>,
}

#[derive(Serialize, Deserialize)]
struct WrittenBlob {
    hash: ContentHash,
    size: u64,
    modified_unix_nanoseconds: u64,
}

impl ProvenRecord {
    pub fn read(cache: &Cache) -> Self {
        let Ok(text) = fs::read_to_string(cache.root().join(PROVEN)) else {
            return Self::default();
        };
        match toml::from_str::<Written>(&text) {
            Ok(written) if written.layout == LAYOUT => Self {
                blobs: written
                    .blob
                    .into_iter()
                    .map(|blob| {
                        let proof = BlobStamp {
                            size: blob.size,
                            modified: blob.modified_unix_nanoseconds,
                        };
                        (blob.hash, proof)
                    })
                    .collect(),
            },
            _ => Self::default(),
        }
    }

    #[cfg(test)]
    pub(crate) const fn blobs(&self) -> &HashMap<ContentHash, BlobStamp> {
        &self.blobs
    }

    /// True when the blob's size and time are those of its last proof.
    pub fn proves(&self, hash: &ContentHash, metadata: &Metadata) -> bool {
        BlobStamp::of(metadata).is_some_and(|now| self.blobs.get(hash) == Some(&now))
    }

    /// Merges new proofs and drops deleted blobs, under `records.lock`, re-reading the record first.
    pub fn merge(
        cache: &Cache,
        proven: &[ProvenBlob],
        deleted: &[ContentHash],
    ) -> Result<(), FetchError> {
        if proven.is_empty() && deleted.is_empty() {
            return Ok(());
        }
        let held = cache.records_lock()?;
        let mut record = Self::read(cache);
        for hash in deleted {
            record.blobs.remove(hash);
        }
        record
            .blobs
            .extend(proven.iter().map(|blob| (blob.hash, blob.proof)));
        let mut blob: Vec<WrittenBlob> = record
            .blobs
            .into_iter()
            .map(|(hash, proof)| WrittenBlob {
                hash,
                size: proof.size,
                modified_unix_nanoseconds: proof.modified,
            })
            .collect();
        blob.sort_unstable_by_key(|written| written.hash);
        let text = toml::to_string(&Written {
            layout: LAYOUT,
            blob,
        })
        .map_err(|error| FetchError::Io {
            path: cache.root().join(PROVEN),
            cause: std::io::Error::other(error),
        })?;
        DurablePath::new(&cache.root().join(PROVEN)).replace(text.as_bytes())?;
        drop(held);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::*;
    use crate::stand_in::{Heard, Places, Published, StandIn, fetch, file};

    #[test]
    fn a_record_of_another_layout_or_that_does_not_parse_proves_nothing_and_the_run_succeeds()
    -> Result<(), Box<dyn Error>> {
        for written in ["layout = 2\n[[blob]]\n", "not toml at all ["] {
            let places = Places::new()?;
            let stand_in = StandIn::new(vec![Published::new(
                "mirren:echo",
                "0.1.4",
                vec![file("mod.toml", "[mod]\n")],
            )?]);
            fetch(&places, &stand_in, &["mirren:echo"], &Heard::default())?;
            fs::write(places.cache.join(PROVEN), written)?;
            assert!(ProvenRecord::read(&places.cache()?).blobs.is_empty());
            fs::remove_dir_all(places.in_workshop("mirren:echo"))?;
            let reads = stand_in.file_reads()?;
            fetch(&places, &stand_in, &["mirren:echo"], &Heard::default())?;
            assert_eq!(stand_in.file_reads()?, reads);
            assert_eq!(ProvenRecord::read(&places.cache()?).blobs.len(), 1);
        }
        Ok(())
    }
}
