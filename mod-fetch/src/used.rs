use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use ironlark_mod_files::ContentHash;
use serde::{Deserialize, Serialize};

use crate::cache::{Cache, USED, USED_UNREADABLE};
use crate::durable::DurablePath;
use crate::{FetchError, FetchEvent, FetchPlan};

const LAYOUT: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Written {
    layout: u32,
    #[serde(default)]
    version: Vec<WrittenVersion>,
}

#[derive(Serialize, Deserialize)]
struct WrittenVersion {
    list_hash: ContentHash,
    last_use: u64,
}

/// A version in the use record: its list, and the number of its last use, higher for a later use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsedVersion {
    pub list_hash: ContentHash,
    pub last_use: u64,
}

/// The use record as an eviction found it: read, absent ones included, or unreadable and so set aside as
/// `used.toml.unreadable` and started again empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UseRecord {
    /// It read, or there was none.
    Read,
    /// It did not read; it was moved aside and every version's last use is lost.
    SetAside,
}

/// What a write of uses does with a record that does not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnUnreadable {
    /// Moves it aside and starts a clear one; the caller reports that.
    SetAside,
    /// Leaves it and writes nothing, for a caller that cannot report it; the next fetch or eviction sets it aside.
    Leave,
}

/// What a write of uses did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Marked {
    /// The uses are recorded, in the record as it read or in a clear one after setting it aside.
    Recorded(UseRecord),
    /// The record did not read and was left as it is.
    LeftUnreadable,
}

/// The use record's versions, least recently used first, and whether the record read.
pub struct UsedVersions {
    pub versions: Vec<UsedVersion>,
    pub record: UseRecord,
}

/// The record as read: the last use of each version, or not readable.
enum Uses {
    Read(BTreeMap<ContentHash, u64>),
    Unreadable,
}

impl Cache {
    /// Records one use of each version named by its list hash, numbered after every use recorded, under
    /// `records.lock`.
    pub(crate) fn mark_used(
        &self,
        lists: &[ContentHash],
        on_unreadable: OnUnreadable,
    ) -> Result<Marked, FetchError> {
        if lists.is_empty() {
            return Ok(Marked::Recorded(UseRecord::Read));
        }
        let held = self.records_lock()?;
        let mut record = UseRecord::Read;
        let mut used = match self.uses() {
            Uses::Read(used) => used,
            Uses::Unreadable => match on_unreadable {
                OnUnreadable::Leave => return Ok(Marked::LeftUnreadable),
                OnUnreadable::SetAside => {
                    self.set_aside_uses()?;
                    record = UseRecord::SetAside;
                    BTreeMap::new()
                }
            },
        };
        let next = used.values().max().map_or(1, |last| last.saturating_add(1));
        for list in lists {
            used.insert(*list, next);
        }
        self.write_used(used)?;
        drop(held);
        Ok(Marked::Recorded(record))
    }

    /// Every version in the use record, least recently used first, after setting aside a record that does not read.
    pub(crate) fn used_versions(&self) -> Result<UsedVersions, FetchError> {
        let held = self.records_lock()?;
        let mut record = UseRecord::Read;
        let used = match self.uses() {
            Uses::Read(used) => used,
            Uses::Unreadable => {
                self.set_aside_uses()?;
                record = UseRecord::SetAside;
                BTreeMap::new()
            }
        };
        drop(held);
        let mut versions: Vec<UsedVersion> = used
            .into_iter()
            .map(|(list_hash, last_use)| UsedVersion {
                list_hash,
                last_use,
            })
            .collect();
        versions.sort_by_key(|version| version.last_use);
        Ok(UsedVersions { versions, record })
    }

    /// Drops the versions named from the use record, under `records.lock`; an unreadable record is left as it is.
    pub(crate) fn forget_used(&self, lists: &[ContentHash]) -> Result<(), FetchError> {
        if lists.is_empty() {
            return Ok(());
        }
        let held = self.records_lock()?;
        let Uses::Read(mut used) = self.uses() else {
            return Ok(());
        };
        for list in lists {
            used.remove(list);
        }
        self.write_used(used)?;
        drop(held);
        Ok(())
    }

    fn uses(&self) -> Uses {
        let text = match fs::read_to_string(self.root().join(USED)) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => return Uses::Read(BTreeMap::new()),
            Err(_) => return Uses::Unreadable,
        };
        match toml::from_str::<Written>(&text) {
            Ok(written) if written.layout == LAYOUT => Uses::Read(
                written
                    .version
                    .into_iter()
                    .map(|version| (version.list_hash, version.last_use))
                    .collect(),
            ),
            _ => Uses::Unreadable,
        }
    }

    /// Moves an unreadable `used.toml` to `used.toml.unreadable`, over an older one.
    fn set_aside_uses(&self) -> Result<(), FetchError> {
        let aside: PathBuf = self.root().join(USED_UNREADABLE);
        fs::rename(self.root().join(USED), &aside).map_err(FetchError::io(&aside))?;
        DurablePath::new(&aside).sync_folder()
    }

    fn write_used(&self, used: BTreeMap<ContentHash, u64>) -> Result<(), FetchError> {
        let path = self.root().join(USED);
        let text = toml::to_string(&Written {
            layout: LAYOUT,
            version: used
                .into_iter()
                .map(|(list_hash, last_use)| WrittenVersion {
                    list_hash,
                    last_use,
                })
                .collect(),
        })
        .map_err(|error| FetchError::Io {
            path: path.clone(),
            cause: std::io::Error::other(error),
        })?;
        DurablePath::new(&path).replace(text.as_bytes())
    }
}

impl FetchPlan<'_> {
    /// Records one use of each of the plan's versions, and reports a use record that did not read and was set aside.
    pub(crate) fn record_use(&self) -> Result<(), FetchError> {
        let fetcher = self.fetcher();
        let lists: Vec<ContentHash> = self
            .versions()
            .iter()
            .map(|planned| planned.list_hash)
            .collect();
        let marked = fetcher.cache().mark_used(&lists, OnUnreadable::SetAside)?;
        if marked == Marked::Recorded(UseRecord::SetAside) {
            fetcher
                .calls()
                .events
                .report(FetchEvent::UseRecordSetAside {
                    path: fetcher.cache().root().join(USED_UNREADABLE),
                });
        }
        Ok(())
    }
}
