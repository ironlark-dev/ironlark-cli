use crate::record::{BlockState, Record};
use crate::{Cache, ContentFolder, FetchError, ModId};

/// The steps of one removal, where a test stops the process to prove the next open settles it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoveStep {
    Recorded,
    MovedOut,
    Removed,
}

impl RemoveStep {
    #[cfg(test)]
    pub fn reached(self) {
        crate::stand_in::CrashPoint::Remove(self).reached();
    }

    #[cfg(not(test))]
    pub const fn reached(self) {
        let _ = self;
    }
}

impl ContentFolder {
    /// Removes a mod a fetch placed in this folder; the cache keeps its files for eviction to judge. The record says
    /// the mod is being removed before its folder leaves `workshop/` whole, so a crash at any step is finished by the
    /// next open. A mod the folder does not hold is already removed.
    ///
    /// # Errors
    /// `FolderNotPlaced` for a mod's folder no fetch placed, `FolderInUse` when a program holds files in it, `Io` when
    /// the disk refuses.
    pub fn remove(&self, mod_id: &ModId) -> Result<(), FetchError> {
        let mut record = Record::read(self.path())?;
        let held = match record.block(mod_id).map(|block| block.state.clone()) {
            Some(BlockState::Placed(held) | BlockState::Removing(held)) => held,
            Some(BlockState::Placing { .. }) => {
                return Err(FetchError::PlacingUnfinished {
                    mod_id: mod_id.clone(),
                });
            }
            None if self.in_workshop(mod_id).exists() => {
                return Err(FetchError::FolderNotPlaced {
                    path: self.in_workshop(mod_id),
                });
            }
            None => return Ok(()),
        };
        record.set(mod_id, BlockState::Removing(held.clone()));
        record.write()?;
        RemoveStep::Recorded.reached();
        if let Err(error) = self.move_out(mod_id) {
            record.set(mod_id, BlockState::Placed(held));
            return Err(record.write().map_or_else(|written| written, |()| error));
        }
        RemoveStep::MovedOut.reached();
        self.remove_placing(mod_id)?;
        RemoveStep::Removed.reached();
        record.remove(mod_id);
        record.write()
    }

    /// Moves a mod's folder out of `workshop/` whole, to `placing/<author>/<name>/old`, when it is there.
    pub(crate) fn move_out(&self, mod_id: &ModId) -> Result<(), FetchError> {
        let workshop = self.in_workshop(mod_id);
        let old = self.placing_old(mod_id);
        if !workshop.exists() {
            return Ok(());
        }
        Cache::remove_tree(&old)?;
        Self::rename(&workshop, &old)
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use super::*;
    use crate::holding_child::Forks;
    use crate::stand_in::{HALT_AT, HALTED, Heard, Places, Published, StandIn, fetch, file};
    use crate::{FetchEvent, SettledTo};

    const CHILD_ROOT: &str = "IRONLARK_FETCH_TEST_REMOVE_ROOT";

    fn echo() -> Result<Published, Box<dyn Error>> {
        Published::new(
            "mirren:echo",
            "0.1.4",
            vec![
                file("mod.toml", "[mod]\nversion = \"0.1.4\"\n"),
                file("models/door.glb", "door"),
            ],
        )
    }

    fn mod_id() -> Result<ModId, Box<dyn Error>> {
        Ok("mirren:echo".parse()?)
    }

    /// The mod is gone from the folder and its record, and its files stay in the cache.
    fn removed(places: &Places) -> Result<(), Box<dyn Error>> {
        assert!(!places.in_workshop("mirren:echo").exists());
        assert!(!places.placing("mirren:echo").exists());
        assert!(
            !places.record()?.contains("mirren:echo"),
            "{}",
            places.record()?
        );
        assert!(places.cache()?.blob_path(&echo()?.list_hash).exists());
        Ok(())
    }

    #[test]
    fn a_placed_mod_is_removed_and_its_files_stay_in_the_cache() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        fetch(
            &places,
            &StandIn::new(vec![echo()?]),
            &["mirren:echo"],
            &Heard::default(),
        )?;
        let cache = places.cache()?;
        let folder = ContentFolder::open(&places.folder, &cache, &Heard::default())?;
        folder.remove(&mod_id()?)?;
        removed(&places)?;
        folder.remove(&mod_id()?)?;
        removed(&places)
    }

    #[test]
    fn a_folder_no_fetch_placed_is_left_as_it_is() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        fs::create_dir_all(places.in_workshop("mirren:echo"))?;
        let cache = places.cache()?;
        let folder = ContentFolder::open(&places.folder, &cache, &Heard::default())?;
        let outcome = folder.remove(&mod_id()?);
        assert!(
            matches!(outcome, Err(FetchError::FolderNotPlaced { .. })),
            "{outcome:?}"
        );
        assert!(places.in_workshop("mirren:echo").is_dir());
        Ok(())
    }

    #[test]
    fn the_placed_mods_read_without_waiting_for_the_folders_holder() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        fetch(
            &places,
            &StandIn::new(vec![echo()?]),
            &["mirren:echo"],
            &Heard::default(),
        )?;
        let cache = places.cache()?;
        let held = ContentFolder::open(&places.folder, &cache, &Heard::default())?;
        let read = ContentFolder::read_placed(&places.folder)?;
        assert_eq!(read, held.placed());
        assert_eq!(read.len(), 1);
        Ok(())
    }

    #[test]
    fn a_removal_killed_in_another_process_is_finished_by_the_next_open()
    -> Result<(), Box<dyn Error>> {
        if let Some(root) = std::env::var_os(CHILD_ROOT) {
            let places = Places::at(std::path::Path::new(&root));
            let cache = places.cache()?;
            let folder = ContentFolder::open(&places.folder, &cache, &Heard::default())?;
            folder.remove(&mod_id()?)?;
            return Ok(());
        }
        let this = format!(
            "{}::a_removal_killed_in_another_process_is_finished_by_the_next_open",
            module_path!().trim_start_matches("ironlark_mod_fetch::")
        );
        for step in [
            RemoveStep::Recorded,
            RemoveStep::MovedOut,
            RemoveStep::Removed,
        ] {
            let places = Places::new()?;
            fetch(
                &places,
                &StandIn::new(vec![echo()?]),
                &["mirren:echo"],
                &Heard::default(),
            )?;
            let halted = places.root.join("halted");
            let starting = Forks::starting();
            let mut child = Command::new(std::env::current_exe()?)
                .args([this.as_str(), "--exact", "--test-threads=1"])
                .env(CHILD_ROOT, &places.root)
                .env(HALT_AT, format!("Remove{step:?}"))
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
            assert!(
                !places.in_workshop("mirren:echo").join("mod.toml").exists()
                    || step == RemoveStep::Recorded
            );
            let heard = Heard::default();
            ContentFolder::open(&places.folder, &places.cache()?, &heard)?;
            assert!(
                heard.events()?.iter().any(|event| matches!(
                    event,
                    FetchEvent::Settled {
                        to: SettledTo::Absent,
                        ..
                    }
                )),
                "{step:?}"
            );
            removed(&places).map_err(|error| format!("killed at {step:?}: {error}"))?;
        }
        Ok(())
    }
}
