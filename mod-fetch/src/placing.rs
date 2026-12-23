use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ironlark_mod_files::{ContentHash, FileList, ListedFile};

use crate::blob::BlobCheck;
use crate::buffer::BUFFER_BYTES;
use crate::file_syncs::FileSyncs;
use crate::plan::PlannedVersion;
use crate::proven::ProvenRecord;
use crate::record::{BlockState, Held, Record};
use crate::{
    Cache, ContentFolder, FetchError, FetchEvent, FetchPlan, MissingNeed, PlacedMod, Stop,
};

/// How a version's files are laid into a folder: copies, or hard links to the cache's blobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayFile {
    /// Each file a copy of its blob; the tool always copies, since a person may write in their folder.
    Copy,
    /// Each file a hard link to its blob, for a folder removed after use. A lay-out also marks the blob read-only
    /// where it may, which every name of the file shares; that only guards against a slip, and the proof of a blob
    /// before each use is what catches a changed file.
    Link,
}

/// What a place left in the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceOutcome {
    /// Every wanted mod now in place at its planned version.
    pub in_place: Vec<PlacedMod>,
    /// How many of them this place moved into the folder.
    pub placed_now: u64,
    /// Needs of the versions in place that the folder does not meet.
    pub needs_missing: Vec<MissingNeed>,
}

/// The steps of one place, where a test stops the process to prove the next open settles it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceStep {
    Recorded,
    LayingOut,
    LaidOut,
    MovedAside,
    MovedIn,
    RecordedPlaced,
}

impl PlaceStep {
    #[cfg(test)]
    pub fn reached(self) {
        crate::stand_in::CrashPoint::Place(self).reached();
    }

    #[cfg(not(test))]
    pub const fn reached(self) {
        let _ = self;
    }
}

impl FetchPlan<'_> {
    /// Places each ready version not already in place, one at a time, the record written around every move.
    pub(crate) fn place(
        &self,
        folder: &ContentFolder,
        lay: LayFile,
        stop: &Stop,
    ) -> Result<PlaceOutcome, FetchError> {
        folder.refuse_links()?;
        let mut record = Record::read(folder.path())?;
        for planned in self.versions() {
            let workshop = folder.in_workshop(&planned.mod_id);
            if record.block(&planned.mod_id).is_none() && workshop.exists() {
                return Err(FetchError::FolderNotPlaced { path: workshop });
            }
        }
        let cache = self.fetcher().cache();
        let proofs = ProvenRecord::read(cache);
        let mut placing = Placing {
            folder,
            lay,
            stop,
            proofs: &proofs,
            proven: Vec::new(),
            deleted: Vec::new(),
            buffer: vec![0; BUFFER_BYTES],
        };
        let mut placed_now = 0;
        let mut outcome = Ok(());
        for planned in self.versions() {
            let in_place = matches!(
                record.block(&planned.mod_id).map(|block| &block.state),
                Some(BlockState::Placed(held))
                    if held.version == planned.version && held.list_hash == planned.list_hash
            );
            if in_place {
                continue;
            }
            outcome = placing.place_one(self, planned, &mut record);
            if outcome.is_err() {
                break;
            }
            placed_now += 1;
        }
        ProvenRecord::merge(cache, &placing.proven, &placing.deleted)?;
        outcome?;
        self.record_use()?;
        Ok(PlaceOutcome {
            in_place: self
                .versions()
                .iter()
                .map(|planned| PlacedMod {
                    mod_id: planned.mod_id.clone(),
                    version: planned.version.clone(),
                    list_hash: planned.list_hash,
                })
                .collect(),
            placed_now,
            needs_missing: self.missing_needs(folder, &record),
        })
    }
}

impl ContentFolder {
    /// Where a listed file lies under a lay-out's root.
    pub(crate) fn laid_path(root: &Path, file: &ListedFile) -> PathBuf {
        let mut path = root.to_path_buf();
        for part in file.path.parts() {
            path.push(part);
        }
        path
    }

    /// The root and every folder under it that holds a listed file, deepest first.
    pub(crate) fn laid_folders(root: &Path, list: &FileList) -> Vec<PathBuf> {
        let mut folders = BTreeSet::from([root.to_path_buf()]);
        for file in list.files() {
            let laid = Self::laid_path(root, file);
            folders.extend(
                laid.ancestors()
                    .skip(1)
                    .take_while(|folder| folder.starts_with(root) && *folder != root)
                    .map(Path::to_path_buf),
            );
        }
        let mut folders: Vec<PathBuf> = folders.into_iter().collect();
        folders.sort_by_key(|folder| std::cmp::Reverse(folder.components().count()));
        folders
    }
}

/// One run of placing into a folder, with the proofs it makes of cached blobs on the way.
struct Placing<'a> {
    folder: &'a ContentFolder,
    lay: LayFile,
    stop: &'a Stop,
    proofs: &'a ProvenRecord,
    proven: Vec<crate::proven::ProvenBlob>,
    deleted: Vec<ContentHash>,
    buffer: Vec<u8>,
}

impl Placing<'_> {
    /// Lays out `new/` and syncs it, moves the old version aside, moves `new/` in, records it placed, then deletes the old one.
    fn place_one(
        &mut self,
        plan: &FetchPlan<'_>,
        planned: &PlannedVersion,
        record: &mut Record,
    ) -> Result<(), FetchError> {
        let mod_id = &planned.mod_id;
        let before = record.block(mod_id).map(|block| block.state.clone());
        let in_place = match &before {
            Some(BlockState::Placed(held)) => Some(held.clone()),
            _ => None,
        };
        let held = Held {
            version: planned.version.clone(),
            list_hash: planned.list_hash,
        };
        record.set(
            mod_id,
            BlockState::Placing {
                in_place,
                placing: held.clone(),
            },
        );
        record.write()?;
        PlaceStep::Recorded.reached();

        if let Err(error) = self.lay_out(plan, planned) {
            return Err(self.roll_back(mod_id, before, record, error));
        }
        PlaceStep::LaidOut.reached();

        let workshop = self.folder.in_workshop(mod_id);
        let old = self.folder.placing_old(mod_id);
        if workshop.exists()
            && let Err(error) = ContentFolder::rename(&workshop, &old)
        {
            return Err(self.roll_back(mod_id, before, record, error));
        }
        PlaceStep::MovedAside.reached();

        let new = self.folder.placing_new(mod_id);
        if let Err(error) = ContentFolder::rename(&new, &workshop) {
            if old.exists() && ContentFolder::rename(&old, &workshop).is_err() {
                return Err(FetchError::PlacingUnfinished {
                    mod_id: mod_id.clone(),
                });
            }
            return Err(self.roll_back(mod_id, before, record, error));
        }
        PlaceStep::MovedIn.reached();

        record.set(mod_id, BlockState::Placed(held));
        record.write().map_err(|_| FetchError::PlacingUnfinished {
            mod_id: mod_id.clone(),
        })?;
        PlaceStep::RecordedPlaced.reached();

        self.folder
            .remove_placing(mod_id)
            .map_err(|_| FetchError::PlacingUnfinished {
                mod_id: mod_id.clone(),
            })?;
        plan.fetcher().calls().events.report(FetchEvent::Placed {
            mod_id: mod_id.clone(),
            version: planned.version.clone(),
        });
        Ok(())
    }

    /// Every file of the list at its path under `new/`, from its proven blob, a stop checked between files; every
    /// laid file and every folder holding one is synced before this returns.
    fn lay_out(
        &mut self,
        plan: &FetchPlan<'_>,
        planned: &PlannedVersion,
    ) -> Result<(), FetchError> {
        let cache = plan.fetcher().cache();
        self.folder.remove_placing(&planned.mod_id)?;
        let new = self.folder.placing_new(&planned.mod_id);
        let folders = ContentFolder::laid_folders(&new, &planned.list);
        for folder in folders.iter().rev() {
            fs::create_dir_all(folder).map_err(FetchError::io(folder))?;
        }
        let files = planned.list.files();
        FileSyncs::around(files.len() + folders.len(), |syncs| {
            let mut copies = Vec::with_capacity(files.len());
            for file in files {
                self.stop.check()?;
                match cache.check_blob(
                    self.proofs,
                    &file.hash,
                    file.size,
                    &mut self.buffer,
                    self.stop,
                )? {
                    BlobCheck::Proven => {}
                    BlobCheck::ProvenNow(blob) => self.proven.push(blob),
                    BlobCheck::Deleted => {
                        self.deleted.push(file.hash);
                        return Err(FetchError::FileDiffers { hash: file.hash });
                    }
                    BlobCheck::Absent => {
                        return Err(FetchError::Io {
                            path: cache.blob_path(&file.hash),
                            cause: io::Error::from(io::ErrorKind::NotFound),
                        });
                    }
                }
                let laid = ContentFolder::laid_path(&new, file);
                if let Some(copy) = self.lay(&cache.blob_path(&file.hash), laid)? {
                    copies.push(copy);
                }
                PlaceStep::LayingOut.reached();
            }
            for copy in copies {
                syncs.file(copy)?;
            }
            folders.iter().try_for_each(|folder| syncs.folder(folder))
        })
    }

    /// A copy made afresh, so it takes the folder's own permissions and not the blob's, to be synced once every file
    /// is laid, which keeps the syncs from waiting on the copies still being made; or a hard link to the blob, whose
    /// data is already on the disk.
    fn lay(&self, blob: &Path, laid: PathBuf) -> Result<Option<PathBuf>, FetchError> {
        match self.lay {
            LayFile::Copy => Cache::copy_blob(blob, &laid).map(|()| Some(laid)),
            LayFile::Link => fs::hard_link(blob, &laid)
                .map(|()| None)
                .map_err(FetchError::io(&laid)),
        }
    }

    /// Removes `placing/<author>/<name>/` and gives the block back its state before the place; the folder is as it was.
    fn roll_back(
        &self,
        mod_id: &crate::ModId,
        before: Option<BlockState>,
        record: &mut Record,
        error: FetchError,
    ) -> FetchError {
        match before {
            Some(state) => record.set(mod_id, state),
            None => record.remove(mod_id),
        }
        match self
            .folder
            .remove_placing(mod_id)
            .and_then(|()| record.write())
        {
            Ok(()) => error,
            Err(_) => FetchError::PlacingUnfinished {
                mod_id: mod_id.clone(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::*;
    use crate::stand_in::{
        Heard, Places, Published, StandIn, expected, fetch, file, laid, options,
    };
    use crate::{Calls, LayFile, Wanted};

    fn echo(number: &str) -> Result<Published, Box<dyn Error>> {
        Published::new(
            "mirren:echo",
            number,
            vec![
                file("mod.toml", &format!("[mod]\nversion = \"{number}\"\n")),
                file("echo_server.wasm", number),
                file("models/door.glb", "door"),
            ],
        )
    }

    /// Places 0.1.4, then plans and fetches 0.1.6 and hands the plan to `then` before the place.
    fn replacing(
        then: impl FnOnce(&Places, &FetchPlan<'_>, &ContentFolder) -> Result<PlaceOutcome, FetchError>,
    ) -> Result<(Places, Result<PlaceOutcome, FetchError>), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![echo("0.1.4")?, echo("0.1.6")?]);
        fetch(
            &places,
            &stand_in,
            &["mirren:echo@0.1.4"],
            &Heard::default(),
        )?;
        let heard = Heard::default();
        let cache = places.cache()?;
        let outcome = (|| {
            let folder = ContentFolder::open(&places.folder, &cache, &heard)?;
            let calls = Calls {
                platform: &stand_in,
                reader: &stand_in,
                events: &heard,
            };
            let fetcher = cache.fetcher(calls, options());
            let plan = fetcher.plan_into(&folder, &[Wanted::parse("mirren:echo@0.1.6")?])?;
            plan.fetch_to_cache(&Stop::new())?;
            then(&places, &plan, &folder)
        })();
        Ok((places, outcome))
    }

    fn untouched(places: &Places) -> Result<(), Box<dyn Error>> {
        assert_eq!(
            laid(&places.in_workshop("mirren:echo"))?,
            expected(&echo("0.1.4")?)
        );
        assert!(!places.placing("mirren:echo").exists());
        let record = places.record()?;
        assert!(record.contains("version = \"0.1.4\""));
        assert!(!record.contains("placing"));
        Ok(())
    }

    #[test]
    fn a_lay_out_that_fails_restores_the_record_and_leaves_the_workshop_untouched()
    -> Result<(), Box<dyn Error>> {
        let (places, outcome) = replacing(|places, plan, folder| {
            fs::remove_file(places.cache()?.blob_path(&ContentHash::of(b"0.1.6")))
                .map_err(FetchError::io("blob"))?;
            plan.place_into(folder, LayFile::Copy, &Stop::new())
        })?;
        assert!(matches!(outcome, Err(FetchError::Io { .. })), "{outcome:?}");
        untouched(&places)
    }

    #[test]
    fn a_stop_during_a_lay_out_rolls_it_back() -> Result<(), Box<dyn Error>> {
        let (places, outcome) = replacing(|_, plan, folder| {
            let stop = Stop::new();
            stop.request();
            plan.place_into(folder, LayFile::Copy, &stop)
        })?;
        assert!(matches!(outcome, Err(FetchError::Stopped)), "{outcome:?}");
        untouched(&places)
    }

    #[test]
    fn a_folder_no_fetch_placed_is_refused_before_any_call() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![echo("0.1.4")?]);
        let own = places.in_workshop("mirren:echo");
        fs::create_dir_all(&own)?;
        fs::write(own.join("mine.txt"), "mine")?;
        let outcome = fetch(&places, &stand_in, &["mirren:echo"], &Heard::default());
        assert!(
            matches!(&outcome, Err(FetchError::FolderNotPlaced { path }) if *path == own),
            "{outcome:?}"
        );
        assert_eq!(stand_in.plans.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert_eq!(stand_in.reads()?.len(), 0);
        assert_eq!(laid(&own)?.len(), 1);
        assert!(!places.placing("mirren:echo").exists());
        Ok(())
    }

    #[test]
    fn a_folder_made_between_the_plan_and_the_place_is_refused_by_the_place()
    -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![echo("0.1.4")?]);
        let heard = Heard::default();
        let cache = places.cache()?;
        let folder = ContentFolder::open(&places.folder, &cache, &heard)?;
        let calls = Calls {
            platform: &stand_in,
            reader: &stand_in,
            events: &heard,
        };
        let fetcher = cache.fetcher(calls, options());
        let plan = fetcher.plan_into(&folder, &[Wanted::parse("mirren:echo")?])?;
        plan.fetch_to_cache(&Stop::new())?;
        let own = places.in_workshop("mirren:echo");
        fs::create_dir_all(&own)?;
        let outcome = plan.place_into(&folder, LayFile::Copy, &Stop::new());
        assert!(
            matches!(&outcome, Err(FetchError::FolderNotPlaced { path }) if *path == own),
            "{outcome:?}"
        );
        Ok(())
    }

    #[test]
    fn every_laid_file_and_folder_is_synced_before_the_record_says_placed()
    -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let published = echo("0.1.4")?;
        let stand_in = StandIn::new(vec![published.clone()]);
        fetch(&places, &stand_in, &["mirren:echo"], &Heard::default())?;
        let synced = places.synced()?;
        let record = places.folder.join("placed-mods.toml.new");
        let Some(placed_at) = synced.iter().rposition(|path| *path == record) else {
            return Err("the record was never synced".into());
        };
        let new = places.placing("mirren:echo").join("new");
        let mut owed: Vec<PathBuf> = published
            .paths
            .iter()
            .map(|one| new.join(&one.path))
            .collect();
        if cfg!(unix) {
            owed.extend([new.clone(), new.join("models")]);
        }
        for path in owed {
            let at = synced.iter().position(|synced| *synced == path);
            assert!(
                at.is_some_and(|at| at < placed_at),
                "{} was not synced before the record",
                path.display()
            );
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_takes_the_folders_permissions_and_not_the_blobs() -> Result<(), Box<dyn Error>> {
        let (places, outcome) = replacing(|places, plan, folder| {
            let blob = places.cache()?.blob_path(&ContentHash::of(b"0.1.6"));
            let mut permissions = fs::metadata(&blob)
                .map_err(FetchError::io("blob"))?
                .permissions();
            permissions.set_readonly(true);
            fs::set_permissions(&blob, permissions).map_err(FetchError::io("blob"))?;
            plan.place_into(folder, LayFile::Copy, &Stop::new())
        })?;
        outcome?;
        let laid = places.in_workshop("mirren:echo").join("echo_server.wasm");
        assert!(!fs::metadata(laid)?.permissions().readonly());
        Ok(())
    }

    #[test]
    fn a_need_the_folder_does_not_meet_is_reported() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![
            echo("0.1.4")?
                .needing("ironlark:std", "^0.1")
                .needing("ironlark:maps", "^1"),
            Published::new("ironlark:maps", "1.2.0", vec![file("mod.toml", "[mod]\n")])?,
        ]);
        let heard = Heard::default();
        let outcome = fetch(
            &places,
            &stand_in,
            &["mirren:echo", "ironlark:maps"],
            &heard,
        )?;
        let missing: Vec<String> = outcome
            .needs_missing
            .iter()
            .map(|need| need.needs.to_string())
            .collect();
        assert_eq!(missing, ["ironlark:std"]);
        assert!(heard.events()?.iter().any(|event| matches!(event, FetchEvent::NeedNotHere { version_range, .. } if version_range.to_string() == "^0.1")));
        Ok(())
    }
}
