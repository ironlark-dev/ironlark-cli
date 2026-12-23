use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use ironlark_mod_files::ContentHash;

use crate::cache::{BLOBS, CACHE_LOCK};
use crate::content_folder::{FolderLists, NamedLists};
use crate::durable::DurablePath;
use crate::proven::ProvenRecord;
use crate::used::{UseRecord, UsedVersions};
use crate::{Cache, ContentFolder, FetchError};

/// A partial file younger than this may still be taken up by a fetch, so the sweep leaves it.
const PARTIAL_FILE_KEPT_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// What an eviction keeps whatever its last use: the versions placed in content folders, which the crate reads, and
/// what only the caller knows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeepSet {
    /// Content folders whose placed versions stay, such as the player's mods folder; one that does not exist keeps
    /// nothing, and one that cannot be read fails the eviction.
    pub content_folders: Vec<PathBuf>,
    /// Versions that stay by their list hash, such as the pinned baseline mods and a start in progress.
    pub list_hashes: Vec<ContentHash>,
    /// Files that stay by their hash, such as the installed build's and those of an update not yet installed.
    pub files: Vec<ContentHash>,
}

/// What an eviction did, or that it was put off because another held the cache or a kept folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Eviction {
    /// It ran.
    Done {
        /// Versions removed whole, least recently used first.
        removed_versions: u64,
        /// Bytes their files held.
        removed_bytes: u64,
        /// Cached files nothing kept names, removed in the same pass: an earlier build's, a list no version names,
        /// a partial file no fetch took up for a week.
        swept_files: u64,
        /// Bytes those files held.
        swept_bytes: u64,
        /// Files that would not delete; they stay counted, and the next eviction tries them again.
        refused_files: u64,
        /// Bytes of mod files left that an eviction may remove, the measure the limit is held to; kept versions,
        /// kept files and partial files are never part of it.
        left_bytes: u64,
        /// Why it ended.
        end: EvictionEnd,
        /// How the record of each version's last use read.
        use_record: UseRecord,
    },
    /// Another held the cache or a kept folder, so nothing was removed.
    PutOff,
}

/// Why an eviction that ran ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvictionEnd {
    /// The mod files it may remove are at most the limit.
    AtLimit,
    /// Every version it may remove is gone and files that would not delete keep it above the limit.
    NothingLeftToRemove,
}

/// An eviction's answer, and the cache, open and held shared again whatever the answer.
#[derive(Debug)]
pub struct Evicted {
    /// What it did, or why it stopped; what it removed before an error is written to the records.
    pub eviction: Result<Eviction, FetchError>,
    /// The cache, given back.
    pub cache: Cache,
}

/// A version the eviction may remove: its list and the files it names.
struct Candidate {
    list_hash: ContentHash,
    files: Vec<ContentHash>,
}

/// What one pass removed, counted as it goes.
#[derive(Default)]
struct Removal {
    files: u64,
    bytes: u64,
    refused: u64,
    deleted: Vec<ContentHash>,
    shards: HashSet<PathBuf>,
}

impl Cache {
    /// Removes the least recently used versions, each whole, until the mod files it may remove are at most
    /// `limit_bytes`, never a kept one or a file a kept or remaining version names; then removes, in the same pass,
    /// every cached file nothing kept names. It takes the cache alone, then each kept folder, without waiting, and
    /// is put off when either is held; giving the cache back, it waits only for another eviction or clear to end.
    ///
    /// # Errors
    /// `Io` only when the cache cannot be opened again; every other failure is the answer's `eviction`.
    pub fn evict(self, limit_bytes: u64, keep: &KeepSet) -> Result<Evicted, FetchError> {
        let root = self.root().to_path_buf();
        drop(self);
        let eviction = Self::evict_alone(&root, limit_bytes, keep);
        Ok(Evicted {
            eviction,
            cache: Self::open(&root)?,
        })
    }

    fn evict_alone(root: &Path, limit_bytes: u64, keep: &KeepSet) -> Result<Eviction, FetchError> {
        let alone = Self::lock_file(root)?;
        match alone.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(Eviction::PutOff),
            Err(TryLockError::Error(cause)) => {
                return Err(FetchError::Io {
                    path: root.join(CACHE_LOCK),
                    cause,
                });
            }
        }
        let mut folders: Vec<NamedLists> = Vec::with_capacity(keep.content_folders.len());
        for folder in &keep.content_folders {
            match ContentFolder::named_lists(folder)? {
                FolderLists::Named(named) => folders.push(named),
                FolderLists::HeldElsewhere => return Ok(Eviction::PutOff),
            }
        }
        let held = Self::held_alone(root, alone);
        let mut kept_lists: HashSet<ContentHash> = keep.list_hashes.iter().copied().collect();
        kept_lists.extend(folders.iter().flat_map(|named| named.lists.iter().copied()));
        held.remove_unkept(limit_bytes, &kept_lists, &keep.files)
    }

    /// Removes candidates least recently used first while their files are over the limit, then sweeps.
    fn remove_unkept(
        &self,
        limit_bytes: u64,
        kept_lists: &HashSet<ContentHash>,
        kept_files: &[ContentHash],
    ) -> Result<Eviction, FetchError> {
        let UsedVersions {
            versions,
            record: use_record,
        } = self.used_versions()?;
        let mut kept: HashSet<ContentHash> = kept_files.iter().copied().collect();
        for list_hash in kept_lists {
            kept.insert(*list_hash);
            kept.extend(self.files_named(list_hash)?);
        }
        let mut candidates = Vec::new();
        for version in versions
            .iter()
            .filter(|version| !kept_lists.contains(&version.list_hash))
        {
            candidates.push(Candidate {
                list_hash: version.list_hash,
                files: self.files_named(&version.list_hash)?,
            });
        }
        let mut naming: HashMap<ContentHash, u64> = HashMap::new();
        for candidate in &candidates {
            for hash in candidate.files.iter().chain([&candidate.list_hash]) {
                if !kept.contains(hash) {
                    *naming.entry(*hash).or_insert(0) += 1;
                }
            }
        }
        let sizes: HashMap<ContentHash, u64> = naming
            .keys()
            .filter_map(|hash| {
                fs::metadata(self.blob_path(hash))
                    .ok()
                    .map(|metadata| (*hash, metadata.len()))
            })
            .collect();
        let mut left_bytes: u64 = sizes.values().sum();
        let mut removal = Removal::default();
        let mut removed_versions = 0;
        let mut forgotten = Vec::new();
        let mut remaining = candidates.iter();
        let end = loop {
            if left_bytes <= limit_bytes {
                break EvictionEnd::AtLimit;
            }
            let Some(candidate) = remaining.next() else {
                break EvictionEnd::NothingLeftToRemove;
            };
            let list_held = self.blob_path(&candidate.list_hash).exists();
            for hash in candidate.files.iter().chain([&candidate.list_hash]) {
                let Some(count) = naming.get_mut(hash) else {
                    continue;
                };
                *count = count.saturating_sub(1);
                if *count > 0 {
                    continue;
                }
                if let Some(size) = sizes.get(hash)
                    && removal.remove(self, hash, *size)
                {
                    left_bytes = left_bytes.saturating_sub(*size);
                }
            }
            if !self.blob_path(&candidate.list_hash).exists() {
                forgotten.push(candidate.list_hash);
                if list_held {
                    removed_versions += 1;
                }
            }
        };
        let removed_bytes = removal.bytes;
        let mut live = kept;
        for candidate in remaining {
            live.insert(candidate.list_hash);
            live.extend(candidate.files.iter().copied());
        }
        self.write_removal(&mut removal, &forgotten)?;
        let mut sweep = Removal::default();
        let swept = sweep.sweep(self, &live);
        let written = self.write_removal(&mut sweep, &[]);
        swept?;
        written?;
        Ok(Eviction::Done {
            removed_versions,
            removed_bytes,
            swept_files: sweep.files,
            swept_bytes: sweep.bytes,
            refused_files: removal.refused + sweep.refused,
            left_bytes,
            end,
            use_record,
        })
    }

    /// The files a cached list names, none when the list is not cached.
    fn files_named(&self, list_hash: &ContentHash) -> Result<Vec<ContentHash>, FetchError> {
        Ok(self.cached_list(list_hash)?.map_or_else(Vec::new, |list| {
            list.files().iter().map(|file| file.hash).collect()
        }))
    }

    /// Syncs the folders a removal changed, then drops its files from the proofs and `forgotten` from the uses.
    fn write_removal(
        &self,
        removal: &mut Removal,
        forgotten: &[ContentHash],
    ) -> Result<(), FetchError> {
        for shard in removal.shards.drain() {
            DurablePath::new(&shard).sync_as_folder()?;
        }
        ProvenRecord::merge(self, &[], &removal.deleted)?;
        self.forget_used(forgotten)
    }
}

impl Removal {
    /// Deletes the blob `hash` of `size` bytes and counts it, or counts it refused; true when it is gone.
    fn remove(&mut self, cache: &Cache, hash: &ContentHash, size: u64) -> bool {
        let path = cache.blob_path(hash);
        if Cache::remove_file(&path).is_err() {
            self.refused += 1;
            return false;
        }
        self.files += 1;
        self.bytes += size;
        self.deleted.push(*hash);
        if let Some(shard) = path.parent() {
            self.shards.insert(shard.to_path_buf());
        }
        true
    }

    /// Removes every blob `live` does not name, and every partial file no fetch holds that is older than a week;
    /// a file named otherwise is not the cache's and stays.
    fn sweep(&mut self, cache: &Cache, live: &HashSet<ContentHash>) -> Result<(), FetchError> {
        let blobs = cache.root().join(BLOBS);
        for shard in fs::read_dir(&blobs).map_err(FetchError::io(&blobs))? {
            let shard = shard.map_err(FetchError::io(&blobs))?.path();
            if !shard.is_dir() {
                continue;
            }
            for entry in fs::read_dir(&shard).map_err(FetchError::io(&shard))? {
                let entry = entry.map_err(FetchError::io(&shard))?;
                let metadata = entry.metadata().map_err(FetchError::io(entry.path()))?;
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                if let Some(hash) = name.strip_suffix(".part") {
                    if hash.parse::<ContentHash>().is_ok() {
                        self.sweep_partial(&entry.path(), &metadata);
                    }
                    continue;
                }
                let Ok(hash) = name.parse::<ContentHash>() else {
                    continue;
                };
                if !live.contains(&hash) {
                    self.remove(cache, &hash, metadata.len());
                }
            }
        }
        Ok(())
    }

    /// Removes a partial file older than `PARTIAL_FILE_KEPT_FOR` while holding its lock, so no fetch has it.
    fn sweep_partial(&mut self, path: &Path, metadata: &fs::Metadata) {
        let stale = metadata
            .modified()
            .ok()
            .and_then(|modified| SystemTime::now().duration_since(modified).ok())
            .is_some_and(|age| age > PARTIAL_FILE_KEPT_FOR);
        if !stale {
            return;
        }
        let Ok(part) = OpenOptions::new().write(true).open(path) else {
            return;
        };
        match part.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return,
            Err(TryLockError::Error(_)) => {
                self.refused += 1;
                return;
            }
        }
        match Cache::remove_file(path) {
            Ok(()) => {
                self.files += 1;
                self.bytes += metadata.len();
                if let Some(shard) = path.parent() {
                    self.shards.insert(shard.to_path_buf());
                }
            }
            Err(_) => self.refused += 1,
        }
        drop(part);
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fmt::Write;
    use std::fs::File;
    use std::time::{Duration, Instant, UNIX_EPOCH};

    use super::*;
    use crate::FetchEvent;
    use crate::cache::{USED, USED_UNREADABLE};
    use crate::holding_child::{Forks, Hold, HoldingChild};
    use crate::stand_in::{Heard, Places, Published, StandIn, fetch, file};
    use crate::used::OnUnreadable;

    fn version(id: &str, unique: &str, shared: &str) -> Result<Published, Box<dyn Error>> {
        Published::new(
            id,
            "1.0.0",
            vec![
                file("mod.toml", id),
                file("big.glb", unique),
                file("shared.glb", shared),
            ],
        )
    }

    /// Sets each version's last use, oldest first, as the use record holds it.
    fn used_in_order(places: &Places, versions: &[&Published]) -> Result<(), Box<dyn Error>> {
        let mut text = "layout = 1\n".to_string();
        for (last_use, one) in (1_u64..).zip(versions) {
            let _ = write!(
                text,
                "\n[[version]]\nlist_hash = \"{}\"\nlast_use = {last_use}\n",
                one.list_hash
            );
        }
        fs::write(places.cache.join(USED), text)?;
        Ok(())
    }

    /// The bytes a version's files and list hold in the cache, `shared.glb` left out when another version names it.
    fn bytes_of(published: &Published, shared: bool) -> u64 {
        let files: u64 = published
            .files
            .iter()
            .filter(|(hash, _)| !shared || **hash != ContentHash::of(b"shared by one and two"))
            .map(|(_, bytes)| bytes.len() as u64)
            .sum();
        files + published.list_bytes.len() as u64
    }

    fn done(evicted: &Evicted) -> Result<Eviction, Box<dyn Error>> {
        match &evicted.eviction {
            Ok(eviction @ Eviction::Done { .. }) => Ok(*eviction),
            other => Err(format!("not done: {other:?}").into()),
        }
    }

    fn aged(path: &Path) -> Result<(), Box<dyn Error>> {
        File::options()
            .write(true)
            .open(path)?
            .set_modified(UNIX_EPOCH + Duration::from_secs(1))?;
        Ok(())
    }

    #[test]
    fn the_least_recently_used_go_first_and_kept_versions_files_and_folders_stay()
    -> Result<(), Box<dyn Error>> {
        let one = version("mirren:one", &"a".repeat(1000), "shared by one and two")?;
        let two = version("mirren:two", &"b".repeat(1000), "shared by one and two")?;
        let three = version("mirren:three", &"c".repeat(1000), "three alone")?;
        let stand_in = StandIn::new(vec![one.clone(), two.clone(), three.clone()]);
        let places = Places::new()?;
        fetch(
            &places,
            &stand_in,
            &["mirren:one", "mirren:two", "mirren:three"],
            &Heard::default(),
        )?;
        let elsewhere = places.beside()?;
        fetch(&elsewhere, &stand_in, &["mirren:three"], &Heard::default())?;
        let build = ContentHash::of(b"a build file");
        places.cache()?.store_whole(&build, b"a build file")?;
        used_in_order(&places, &[&one, &two, &three])?;

        let removable = bytes_of(&one, true) + bytes_of(&two, false) + bytes_of(&three, false);
        let keep_build = KeepSet {
            files: vec![build],
            ..KeepSet::default()
        };
        let evicted = Forks::held_off(|| {
            places
                .cache()
                .and_then(|cache| cache.evict(removable - 1, &keep_build))
        })?;
        assert_eq!(
            done(&evicted)?,
            Eviction::Done {
                removed_versions: 1,
                removed_bytes: bytes_of(&one, true),
                swept_files: 0,
                swept_bytes: 0,
                refused_files: 0,
                left_bytes: removable - bytes_of(&one, true),
                end: EvictionEnd::AtLimit,
                use_record: UseRecord::Read,
            }
        );
        let cache = &evicted.cache;
        assert!(
            !cache
                .blob_path(&ContentHash::of("a".repeat(1000).as_bytes()))
                .exists()
        );
        assert!(
            cache
                .blob_path(&ContentHash::of(b"shared by one and two"))
                .exists()
        );
        assert!(cache.blob_path(&build).exists());
        drop(evicted);

        fetch(
            &places.beside()?,
            &stand_in,
            &["mirren:one"],
            &Heard::default(),
        )?;
        used_in_order(&places, &[&one, &two, &three])?;
        let keep = KeepSet {
            content_folders: vec![elsewhere.folder],
            list_hashes: vec![one.list_hash],
            files: vec![build],
        };
        let evicted = Forks::held_off(|| places.cache().and_then(|cache| cache.evict(0, &keep)))?;
        assert!(
            matches!(
                done(&evicted)?,
                Eviction::Done {
                    removed_versions: 1,
                    left_bytes: 0,
                    end: EvictionEnd::AtLimit,
                    ..
                }
            ),
            "{:?}",
            evicted.eviction
        );
        let cache = evicted.cache;
        assert!(
            !cache
                .blob_path(&ContentHash::of("b".repeat(1000).as_bytes()))
                .exists()
        );
        assert!(!cache.blob_path(&two.list_hash).exists());
        for kept in [
            ContentHash::of(b"shared by one and two"),
            ContentHash::of("a".repeat(1000).as_bytes()),
            ContentHash::of("c".repeat(1000).as_bytes()),
            build,
        ] {
            assert!(cache.blob_path(&kept).exists(), "{kept}");
        }
        Ok(())
    }

    #[test]
    fn a_build_larger_than_the_limit_removes_no_mod_version() -> Result<(), Box<dyn Error>> {
        let one = version("mirren:one", "a", "s")?;
        let stand_in = StandIn::new(vec![one.clone()]);
        let places = Places::new()?;
        fetch(&places, &stand_in, &["mirren:one"], &Heard::default())?;
        let big = "a build file larger than the limit".repeat(100);
        let build = ContentHash::of(big.as_bytes());
        places.cache()?.store_whole(&build, big.as_bytes())?;
        let keep = KeepSet {
            files: vec![build],
            ..KeepSet::default()
        };
        let evicted = Forks::held_off(|| {
            places
                .cache()
                .and_then(|cache| cache.evict(bytes_of(&one, false), &keep))
        })?;
        assert!(
            matches!(
                done(&evicted)?,
                Eviction::Done {
                    removed_versions: 0,
                    swept_files: 0,
                    end: EvictionEnd::AtLimit,
                    ..
                }
            ),
            "{:?}",
            evicted.eviction
        );
        assert!(evicted.cache.blob_path(&one.list_hash).exists());
        assert!(evicted.cache.blob_path(&build).exists());
        Ok(())
    }

    #[test]
    fn the_sweep_removes_what_nothing_keeps_and_leaves_pins_and_partial_files_in_use()
    -> Result<(), Box<dyn Error>> {
        let one = version("mirren:one", "a", "s")?;
        let stand_in = StandIn::new(vec![one.clone()]);
        let places = Places::new()?;
        fetch(&places, &stand_in, &["mirren:one"], &Heard::default())?;
        let cache = places.cache()?;
        let orphan = ContentHash::of(b"an earlier build's file");
        cache.store_whole(&orphan, b"an earlier build's file")?;
        let pinned = ContentHash::of(b"the installed build's file");
        cache.store_whole(&pinned, b"the installed build's file")?;
        let stale = cache.part(&ContentHash::of(b"a fetch nobody took up"));
        let held = cache.part(&ContentHash::of(b"a fetch in flight"));
        let fresh = cache.part(&ContentHash::of(b"a fetch just stopped"));
        for part in [&stale, &held, &fresh] {
            if let Some(shard) = part.parent() {
                fs::create_dir_all(shard)?;
            }
            fs::write(part, "some bytes")?;
        }
        aged(&stale)?;
        aged(&held)?;
        drop(cache);
        let child = HoldingChild::start(
            Hold::Part(ContentHash::of(b"a fetch in flight")),
            &places.cache,
        )?;
        let keep = KeepSet {
            files: vec![pinned],
            ..KeepSet::default()
        };
        let evicted = Forks::held_off(|| {
            places
                .cache()
                .and_then(|cache| cache.evict(u64::MAX, &keep))
        });
        child.release()?;
        let evicted = evicted?;
        let swept = b"an earlier build's file".len() as u64 + "some bytes".len() as u64;
        assert!(
            matches!(
                done(&evicted)?,
                Eviction::Done { removed_versions: 0, swept_files: 2, swept_bytes, refused_files: 0, .. }
                    if swept_bytes == swept
            ),
            "{:?}",
            evicted.eviction
        );
        let cache = evicted.cache;
        assert!(!cache.blob_path(&orphan).exists());
        assert!(!stale.exists());
        assert!(cache.blob_path(&pinned).exists());
        assert!(held.exists());
        assert!(fresh.exists());
        assert!(cache.blob_path(&one.list_hash).exists());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_will_not_delete_is_counted_and_the_cache_comes_back()
    -> Result<(), Box<dyn Error>> {
        use std::os::unix::fs::PermissionsExt;

        let one = version("mirren:one", "a", "s")?;
        let stand_in = StandIn::new(vec![one.clone()]);
        let places = Places::new()?;
        fetch(&places, &stand_in, &["mirren:one"], &Heard::default())?;
        used_in_order(&places, &[&one])?;
        let shard = places
            .cache()?
            .blob_path(&one.list_hash)
            .parent()
            .map(Path::to_path_buf)
            .ok_or("a blob has a folder")?;
        fs::set_permissions(&shard, fs::Permissions::from_mode(0o555))?;
        let evicted = Forks::held_off(|| {
            places
                .cache()
                .and_then(|cache| cache.evict(0, &KeepSet::default()))
        });
        fs::set_permissions(&shard, fs::Permissions::from_mode(0o755))?;
        let evicted = evicted?;
        assert!(
            matches!(done(&evicted)?, Eviction::Done { refused_files, removed_versions: 0, .. } if refused_files > 0),
            "{:?}",
            evicted.eviction
        );
        let used = evicted.cache.used_versions()?;
        assert_eq!(
            used.versions.len(),
            1,
            "a version whose list stays is not forgotten"
        );
        let evicted = Forks::held_off(|| evicted.cache.evict(0, &KeepSet::default()))?;
        assert!(matches!(
            done(&evicted)?,
            Eviction::Done {
                removed_versions: 1,
                refused_files: 0,
                ..
            }
        ));
        Ok(())
    }

    #[test]
    fn an_unreadable_use_record_is_set_aside_and_said() -> Result<(), Box<dyn Error>> {
        let one = version("mirren:one", "a", "s")?;
        let stand_in = StandIn::new(vec![one]);
        let places = Places::new()?;
        fetch(&places, &stand_in, &["mirren:one"], &Heard::default())?;
        fs::write(places.cache.join(USED), "not a record")?;
        let evicted = Forks::held_off(|| {
            places
                .cache()
                .and_then(|cache| cache.evict(u64::MAX, &KeepSet::default()))
        })?;
        assert!(
            matches!(done(&evicted)?, Eviction::Done { use_record: UseRecord::SetAside, swept_files, .. } if swept_files > 0),
            "{:?}",
            evicted.eviction
        );
        assert_eq!(
            fs::read_to_string(places.cache.join(USED_UNREADABLE))?,
            "not a record"
        );
        drop(evicted);

        fs::write(places.cache.join(USED), "not a record either")?;
        let heard = Heard::default();
        fetch(&places.beside()?, &stand_in, &["mirren:one"], &heard)?;
        assert!(
            heard
                .events()?
                .iter()
                .any(|event| matches!(event, FetchEvent::UseRecordSetAside { .. }))
        );
        assert_eq!(places.cache()?.used_versions()?.versions.len(), 1);
        Ok(())
    }

    #[test]
    fn a_later_use_counts_later_whatever_the_clock_says() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let cache = places.cache()?;
        let [first, second] = [ContentHash::of(b"first"), ContentHash::of(b"second")];
        cache.mark_used(&[first], OnUnreadable::SetAside)?;
        cache.mark_used(&[second], OnUnreadable::SetAside)?;
        cache.mark_used(&[first], OnUnreadable::SetAside)?;
        let order: Vec<ContentHash> = cache
            .used_versions()?
            .versions
            .iter()
            .map(|version| version.list_hash)
            .collect();
        assert_eq!(order, [second, first]);
        Ok(())
    }

    #[test]
    fn a_kept_folder_that_cannot_be_read_fails_the_eviction_and_the_cache_comes_back()
    -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let not_a_folder = places.root.join("not a folder");
        fs::write(&not_a_folder, "")?;
        let keep = KeepSet {
            content_folders: vec![not_a_folder],
            ..KeepSet::default()
        };
        let evicted = Forks::held_off(|| places.cache().and_then(|cache| cache.evict(0, &keep)))?;
        assert!(
            matches!(evicted.eviction, Err(FetchError::Io { .. })),
            "{:?}",
            evicted.eviction
        );
        assert!(evicted.cache.summary().is_ok());
        Ok(())
    }

    #[test]
    fn an_eviction_against_a_fetch_in_flight_in_another_process_is_put_off_at_once()
    -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        drop(places.cache()?);
        let child = HoldingChild::start(Hold::CacheShared, &places.cache)?;
        let began = Instant::now();
        let evicted = Forks::held_off(|| {
            places
                .cache()
                .and_then(|cache| cache.evict(0, &KeepSet::default()))
        })?;
        assert!(
            matches!(evicted.eviction, Ok(Eviction::PutOff)),
            "{:?}",
            evicted.eviction
        );
        assert!(began.elapsed() < Duration::from_secs(5));
        drop(evicted);
        child.release()
    }

    #[test]
    fn an_eviction_in_another_process_puts_this_one_off() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        drop(places.cache()?);
        let child = HoldingChild::start(Hold::CacheAlone, &places.cache)?;
        let eviction = Cache::evict_alone(&places.cache, 0, &KeepSet::default());
        assert!(matches!(eviction, Ok(Eviction::PutOff)), "{eviction:?}");
        child.release()
    }

    #[test]
    fn an_eviction_while_this_process_holds_a_kept_folder_is_put_off_at_once()
    -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![version("mirren:one", "a", "s")?]);
        fetch(&places, &stand_in, &["mirren:one"], &Heard::default())?;
        let cache = places.cache()?;
        let folder = ContentFolder::open(&places.folder, &cache, &Heard::default())?;
        drop(cache);
        let keep = KeepSet {
            content_folders: vec![places.folder.clone()],
            ..KeepSet::default()
        };
        let evicted = Forks::held_off(|| places.cache().and_then(|cache| cache.evict(0, &keep)))?;
        assert!(
            matches!(evicted.eviction, Ok(Eviction::PutOff)),
            "{:?}",
            evicted.eviction
        );
        drop(folder);
        Ok(())
    }
}
