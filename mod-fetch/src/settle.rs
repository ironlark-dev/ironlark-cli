use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use ironlark_mod_files::ListedFile;

use crate::blob::HashedFile;
use crate::buffer::BUFFER_BYTES;
use crate::durable::DurablePath;
use crate::file_syncs::FileSyncs;
use crate::record::{BlockState, Held, Record};
use crate::{Cache, ContentFolder, FetchError, FetchEvent, FetchEvents, ModId, SettledTo, Stop};

/// The steps of a settle, where a test stops the process to prove the next open settles what it left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettleStep {
    MovedAside,
    Moved,
    Recorded,
}

impl SettleStep {
    #[cfg(test)]
    pub fn reached(self) {
        crate::stand_in::CrashPoint::Settle(self).reached();
    }

    #[cfg(not(test))]
    pub const fn reached(self) {
        let _ = self;
    }
}

impl ContentFolder {
    /// Settles every block `placing` from what is on disk alone, in `place_one`'s order: every move, then the record,
    /// then the removal of `placing/`; finishes every block `removing`; and drops every block `placed` whose folder is
    /// gone.
    pub(crate) fn settle(
        &self,
        record: &mut Record,
        cache: &Cache,
        events: &dyn FetchEvents,
    ) -> Result<(), FetchError> {
        let blocks = record.blocks().to_vec();
        let mut settled = Vec::new();
        let mut leftovers = Vec::new();
        for block in &blocks {
            let mod_id = &block.mod_id;
            match &block.state {
                BlockState::Placing { in_place, placing } => {
                    let to = self.settle_placing(mod_id, in_place.as_ref(), placing, cache)?;
                    SettleStep::Moved.reached();
                    settled.push(FetchEvent::Settled {
                        mod_id: mod_id.clone(),
                        to: to.as_ref().map_or(SettledTo::Absent, |held| {
                            SettledTo::Placed(held.version.clone())
                        }),
                    });
                    match to {
                        Some(held) => record.set(mod_id, BlockState::Placed(held)),
                        None => record.remove(mod_id),
                    }
                    leftovers.push(mod_id);
                }
                BlockState::Placed(_) if self.in_workshop(mod_id).is_dir() => {
                    if self.placing(mod_id).exists() {
                        leftovers.push(mod_id);
                    }
                }
                BlockState::Placed(_) => {
                    record.remove(mod_id);
                    leftovers.push(mod_id);
                }
                BlockState::Removing(_) => {
                    self.move_out(mod_id)?;
                    settled.push(FetchEvent::Settled {
                        mod_id: mod_id.clone(),
                        to: SettledTo::Absent,
                    });
                    record.remove(mod_id);
                    leftovers.push(mod_id);
                }
            }
        }
        if record.blocks() != blocks.as_slice() {
            record.write()?;
        }
        SettleStep::Recorded.reached();
        for mod_id in leftovers {
            self.remove_placing(mod_id)?;
        }
        for event in settled {
            events.report(event);
        }
        Ok(())
    }

    /// Finishes or undoes the moves of one half-placed mod and leaves `placing/` in place; the version it is left
    /// placed at, or none when it is absent.
    fn settle_placing(
        &self,
        mod_id: &ModId,
        in_place: Option<&Held>,
        placing: &Held,
        cache: &Cache,
    ) -> Result<Option<Held>, FetchError> {
        let workshop = self.in_workshop(mod_id);
        let new = self.placing_new(mod_id);
        let old = self.placing_old(mod_id);
        Ok(if Self::proven_laid_out(&new, placing, cache)? {
            if workshop.exists() && !old.exists() {
                Self::rename(&workshop, &old)?;
                SettleStep::MovedAside.reached();
            }
            Self::rename(&new, &workshop)?;
            Some(placing.clone())
        } else if old.exists() && !workshop.exists() {
            Self::rename(&old, &workshop)?;
            in_place.cloned()
        } else if old.exists() {
            Some(placing.clone())
        } else if workshop.exists() {
            Some(in_place.unwrap_or(placing).clone())
        } else {
            None
        })
    }

    /// True when `new/` holds every file of the list with the bytes its hash names, each file and folder then synced;
    /// a list the cache no longer proves is false. It runs only after a run that did not end cleanly.
    fn proven_laid_out(new: &Path, placing: &Held, cache: &Cache) -> Result<bool, FetchError> {
        if !new.is_dir() {
            return Ok(false);
        }
        let Some(list) = cache.cached_list(&placing.list_hash)? else {
            return Ok(false);
        };
        let sized = list.files().iter().all(|file| {
            fs::symlink_metadata(Self::laid_path(new, file))
                .is_ok_and(|metadata| metadata.is_file() && metadata.len() == file.size)
        });
        if !sized {
            return Ok(false);
        }
        let folders = Self::laid_folders(new, &list);
        let mut buffer = vec![0; BUFFER_BYTES];
        FileSyncs::around(list.files().len() + folders.len(), |syncs| {
            for file in list.files() {
                if !Self::proven_laid_file(Self::laid_path(new, file), file, &mut buffer, syncs)? {
                    return Ok(false);
                }
            }
            folders.iter().try_for_each(|folder| syncs.folder(folder))?;
            Ok(true)
        })
    }

    /// A read-only file is a link to data that is safe on the disk, and Windows gives no write access to it.
    fn proven_laid_file(
        laid: PathBuf,
        file: &ListedFile,
        buffer: &mut [u8],
        syncs: &FileSyncs,
    ) -> Result<bool, FetchError> {
        let mut opened = match DurablePath::new(&laid).open_to_sync() {
            Ok(opened) => opened,
            Err(FetchError::Io { path, cause }) if cause.kind() == ErrorKind::PermissionDenied => {
                let mut opened = File::open(&laid).map_err(FetchError::io(&laid))?;
                let metadata = opened.metadata().map_err(FetchError::io(&laid))?;
                if !metadata.permissions().readonly() {
                    return Err(FetchError::Io { path, cause });
                }
                return Self::holds(&mut opened, &laid, file, buffer);
            }
            Err(error) => return Err(error),
        };
        if !Self::holds(&mut opened, &laid, file, buffer)? {
            return Ok(false);
        }
        syncs.open_file(opened, laid)?;
        Ok(true)
    }

    fn holds(
        opened: &mut File,
        laid: &Path,
        file: &ListedFile,
        buffer: &mut [u8],
    ) -> Result<bool, FetchError> {
        let hashed = HashedFile::of(opened, laid, buffer, &Stop::new())?;
        Ok(hashed.hash == file.hash && hashed.size == file.size)
    }

    /// Removes `placing/<author>/<name>/`, and the author's folder and `placing/` once they hold nothing.
    pub(crate) fn remove_placing(&self, mod_id: &ModId) -> Result<(), FetchError> {
        let placing = self.placing(mod_id);
        Cache::remove_tree(&placing)?;
        for emptied in placing.ancestors().skip(1).take(2) {
            if fs::remove_dir(emptied).is_err() {
                break;
            }
        }
        Ok(())
    }

    /// Renames `from` to `to`, making the folder `to` goes into when it is missing, and syncs both folders.
    pub(crate) fn rename(from: &Path, to: &Path) -> Result<(), FetchError> {
        if let Some(parent) = to.parent()
            && !parent.is_dir()
        {
            fs::create_dir_all(parent).map_err(FetchError::io(parent))?;
            DurablePath::new(parent).sync_folder()?;
        }
        fs::rename(from, to).map_err(|cause| Self::refused_move(from, cause))?;
        DurablePath::new(to).sync_folder()?;
        if from.parent() != to.parent() {
            DurablePath::new(from).sync_folder()?;
        }
        Ok(())
    }

    /// A move Windows refuses because a program holds files in the folder, as a running game does.
    fn refused_move(from: &Path, cause: std::io::Error) -> FetchError {
        const SHARING_VIOLATION: i32 = 32;
        let in_use = cfg!(windows)
            && (cause.kind() == ErrorKind::PermissionDenied
                || cause.raw_os_error() == Some(SHARING_VIOLATION));
        if in_use {
            return FetchError::FolderInUse {
                path: from.to_path_buf(),
            };
        }
        FetchError::Io {
            path: from.to_path_buf(),
            cause,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use super::*;
    use crate::holding_child::Forks;
    use crate::placing::PlaceStep;
    use crate::stand_in::{
        CRASH_AT, CrashPoint, HALT_AT, HALTED, Heard, Places, Published, StandIn, expected, fetch,
        file, laid,
    };

    const CHILD_ROOT: &str = "IRONLARK_FETCH_TEST_CHILD_ROOT";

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

    fn published() -> Result<StandIn, Box<dyn Error>> {
        Ok(StandIn::new(vec![echo("0.1.4")?, echo("0.1.6")?]))
    }

    /// Runs `run` with this thread stopping at `point`; the run must stop there.
    fn stopped_at<T>(point: CrashPoint, run: impl FnOnce() -> T) -> Result<(), Box<dyn Error>> {
        CRASH_AT.with(|crash| crash.set(Some(point)));
        let crashed = catch_unwind(AssertUnwindSafe(run));
        CRASH_AT.with(|crash| crash.set(None));
        if crashed.is_ok() {
            return Err(format!("no stop at {point:?}").into());
        }
        Ok(())
    }

    /// Places `echo@from` when given, then stops the process at `step` while placing `echo@0.1.6`.
    fn crash_at(step: PlaceStep, from: Option<&str>) -> Result<(Places, StandIn), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = published()?;
        if let Some(from) = from {
            fetch(
                &places,
                &stand_in,
                &[&format!("mirren:echo@{from}")],
                &Heard::default(),
            )?;
        }
        stopped_at(CrashPoint::Place(step), || {
            fetch(
                &places,
                &stand_in,
                &["mirren:echo@0.1.6"],
                &Heard::default(),
            )
        })?;
        Ok((places, stand_in))
    }

    /// Opens the folder again, with no network, and returns where the mod was settled.
    fn reopened(places: &Places) -> Result<Vec<FetchEvent>, Box<dyn Error>> {
        let heard = Heard::default();
        ContentFolder::open(&places.folder, &places.cache()?, &heard)?;
        Ok(heard.events()?)
    }

    /// The version a settle left, `absent`, or nothing when no mod was settled.
    fn settled_to(events: &[FetchEvent]) -> Option<String> {
        events.iter().find_map(|event| match event {
            FetchEvent::Settled {
                to: SettledTo::Placed(version),
                ..
            } => Some(version.to_string()),
            FetchEvent::Settled {
                to: SettledTo::Absent,
                ..
            } => Some("absent".to_string()),
            _ => None,
        })
    }

    /// The folder holds `echo@to` alone, by its record and its files, and no `placing/` is left.
    fn left_at(places: &Places, to: &str) -> Result<(), Box<dyn Error>> {
        assert_eq!(
            laid(&places.in_workshop("mirren:echo"))?,
            expected(&echo(to)?),
            "{to}"
        );
        assert!(!places.placing("mirren:echo").exists(), "{to}");
        let record = places.record()?;
        assert!(record.contains(&format!("version = \"{to}\"")), "{record}");
        assert!(!record.contains("placing"), "{record}");
        Ok(())
    }

    #[test]
    fn every_crash_point_of_a_place_is_settled_by_the_next_open_from_disk_alone()
    -> Result<(), Box<dyn Error>> {
        for (step, to) in [
            (PlaceStep::Recorded, "0.1.4"),
            (PlaceStep::LayingOut, "0.1.4"),
            (PlaceStep::LaidOut, "0.1.6"),
            (PlaceStep::MovedAside, "0.1.6"),
            (PlaceStep::MovedIn, "0.1.6"),
        ] {
            let (places, stand_in) = crash_at(step, Some("0.1.4"))?;
            let plans = stand_in.plans.load(std::sync::atomic::Ordering::SeqCst);
            assert_eq!(
                settled_to(&reopened(&places)?),
                Some(to.to_string()),
                "{step:?}"
            );
            assert_eq!(
                stand_in.plans.load(std::sync::atomic::Ordering::SeqCst),
                plans,
                "{step:?} called the platform"
            );
            left_at(&places, to)?;
        }
        Ok(())
    }

    #[test]
    fn a_crash_after_the_record_says_placed_leaves_only_placing_to_remove()
    -> Result<(), Box<dyn Error>> {
        let (places, _) = crash_at(PlaceStep::RecordedPlaced, Some("0.1.4"))?;
        assert!(places.placing("mirren:echo").exists());
        assert_eq!(settled_to(&reopened(&places)?), None);
        left_at(&places, "0.1.6")
    }

    #[test]
    fn a_first_place_cut_short_is_absent_or_placed_by_what_is_on_disk() -> Result<(), Box<dyn Error>>
    {
        for (step, to) in [
            (PlaceStep::Recorded, None),
            (PlaceStep::LayingOut, None),
            (PlaceStep::LaidOut, Some("0.1.6")),
            (PlaceStep::MovedIn, Some("0.1.6")),
        ] {
            let (places, _) = crash_at(step, None)?;
            assert_eq!(
                settled_to(&reopened(&places)?),
                Some(to.unwrap_or("absent").to_string()),
                "{step:?}"
            );
            assert_eq!(
                places.in_workshop("mirren:echo").exists(),
                to.is_some(),
                "{step:?}"
            );
            assert!(!places.placing("mirren:echo").exists(), "{step:?}");
        }
        Ok(())
    }

    #[test]
    fn every_crash_point_of_a_settle_is_settled_by_the_open_after_it() -> Result<(), Box<dyn Error>>
    {
        for (place, list_gone, settle, to) in [
            (PlaceStep::LaidOut, false, SettleStep::MovedAside, "0.1.6"),
            (PlaceStep::LaidOut, false, SettleStep::Moved, "0.1.6"),
            (PlaceStep::LaidOut, false, SettleStep::Recorded, "0.1.6"),
            (PlaceStep::MovedAside, true, SettleStep::Moved, "0.1.4"),
            (PlaceStep::MovedAside, true, SettleStep::Recorded, "0.1.4"),
        ] {
            let (places, _) = crash_at(place, Some("0.1.4"))?;
            if list_gone {
                fs::remove_file(places.cache()?.blob_path(&echo("0.1.6")?.list_hash))?;
            }
            stopped_at(CrashPoint::Settle(settle), || reopened(&places))?;
            reopened(&places)?;
            left_at(&places, to).map_err(|error| format!("{place:?} then {settle:?}: {error}"))?;
        }
        Ok(())
    }

    #[test]
    fn a_laid_file_of_the_right_size_but_other_bytes_is_not_trusted() -> Result<(), Box<dyn Error>>
    {
        let (places, _) = crash_at(PlaceStep::LaidOut, Some("0.1.4"))?;
        let laid_server = places
            .placing("mirren:echo")
            .join("new")
            .join("echo_server.wasm");
        fs::write(&laid_server, "0.0.0")?;
        assert_eq!(settled_to(&reopened(&places)?), Some("0.1.4".to_string()));
        left_at(&places, "0.1.4")
    }

    #[test]
    fn a_half_placed_version_the_platform_no_longer_gives_is_settled_without_a_call()
    -> Result<(), Box<dyn Error>> {
        let (places, stand_in) = crash_at(PlaceStep::MovedAside, Some("0.1.4"))?;
        stand_in
            .published
            .lock()
            .map_err(|_| "poisoned")?
            .retain(|one| one.version.to_string() != "0.1.6");
        let plans = stand_in.plans.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(settled_to(&reopened(&places)?), Some("0.1.6".to_string()));
        assert_eq!(
            stand_in.plans.load(std::sync::atomic::Ordering::SeqCst),
            plans
        );
        fetch(
            &places,
            &stand_in,
            &["mirren:echo@0.1.4"],
            &Heard::default(),
        )?;
        Ok(())
    }

    #[test]
    fn a_half_place_whose_list_left_the_cache_rolls_back() -> Result<(), Box<dyn Error>> {
        let (places, _) = crash_at(PlaceStep::LaidOut, Some("0.1.4"))?;
        fs::remove_file(places.cache()?.blob_path(&echo("0.1.6")?.list_hash))?;
        assert_eq!(settled_to(&reopened(&places)?), Some("0.1.4".to_string()));
        left_at(&places, "0.1.4")
    }

    #[test]
    fn a_placed_mod_whose_folder_was_removed_is_dropped_from_the_record()
    -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![echo("0.1.4")?]);
        fetch(&places, &stand_in, &["mirren:echo"], &Heard::default())?;
        fs::remove_dir_all(places.in_workshop("mirren:echo"))?;
        assert_eq!(settled_to(&reopened(&places)?), None);
        assert!(!places.record()?.contains("mirren:echo"));
        Ok(())
    }

    /// In the parent, kills a child process at each step of a place and opens the folder after it; in the child,
    /// places `echo@0.1.6` over 0.1.4 and halts at the step it is given.
    #[test]
    fn a_place_killed_in_another_process_is_settled_by_the_next_open() -> Result<(), Box<dyn Error>>
    {
        if let Some(root) = std::env::var_os(CHILD_ROOT) {
            let places = Places::at(Path::new(&root));
            let _ = fetch(
                &places,
                &published()?,
                &["mirren:echo@0.1.6"],
                &Heard::default(),
            );
            return Ok(());
        }
        let this = format!(
            "{}::a_place_killed_in_another_process_is_settled_by_the_next_open",
            module_path!().trim_start_matches("ironlark_mod_fetch::")
        );
        for (step, to) in [
            (PlaceStep::LayingOut, "0.1.4"),
            (PlaceStep::LaidOut, "0.1.6"),
            (PlaceStep::MovedAside, "0.1.6"),
            (PlaceStep::MovedIn, "0.1.6"),
            (PlaceStep::RecordedPlaced, "0.1.6"),
        ] {
            let places = Places::new()?;
            fetch(
                &places,
                &published()?,
                &["mirren:echo@0.1.4"],
                &Heard::default(),
            )?;
            let halted = places.root.join("halted");
            let starting = Forks::starting();
            let mut child = Command::new(std::env::current_exe()?)
                .args([this.as_str(), "--exact", "--test-threads=1"])
                .env(CHILD_ROOT, &places.root)
                .env(HALT_AT, format!("{step:?}"))
                .env(HALTED, &halted)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            let began = Instant::now();
            while !halted.exists() && began.elapsed() < Duration::from_secs(60) {
                std::thread::sleep(Duration::from_millis(10));
            }
            drop(starting);
            child.kill()?;
            child.wait()?;
            if !halted.exists() {
                return Err(format!("the child never reached {step:?}").into());
            }
            reopened(&places)?;
            left_at(&places, to).map_err(|error| format!("killed at {step:?}: {error}"))?;
        }
        Ok(())
    }
}
