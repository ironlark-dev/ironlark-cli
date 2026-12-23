use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use ironlark_mod_files::ContentHash;

use crate::record::{BlockState, Record};
use crate::{Cache, FetchError, FetchEvent, FetchEvents, ModId, PlacedVersion, Version, Wanted};

const WORKSHOP: &str = "workshop";
const PLACING: &str = "placing";
const LOCK: &str = "placed-mods.lock";
const NEW: &str = "new";
const OLD: &str = "old";

/// A content folder a fetch places mods into, held alone from `open` until dropped.
#[derive(Debug)]
pub struct ContentFolder {
    path: PathBuf,
    placed: Vec<PlacedMod>,
    _lock: File,
}

/// The list hashes a content folder's record names, held under its lock while this lives.
pub struct NamedLists {
    _lock: Option<File>,
    pub lists: Vec<ContentHash>,
}

/// A kept content folder as an eviction finds it: its lists, held, or held by another.
pub enum FolderLists {
    Named(NamedLists),
    HeldElsewhere,
}

/// A mod a fetch placed into a content folder, as its record names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedMod {
    /// The mod.
    pub mod_id: ModId,
    /// The version in `workshop/<author>/<name>/`.
    pub version: Version,
    /// The hash of that version's file list.
    pub list_hash: ContentHash,
}

impl ContentFolder {
    /// Takes the folder's lock (waiting), then settles every half-placed mod from disk. Locks are taken in one order:
    /// the cache's before the folder's.
    ///
    /// # Errors
    /// `LinkInFolder` for a linked folder, `RecordUnreadable` or `RecordLayoutUnknown` for its record,
    /// `Io` when the disk refuses.
    pub fn open(path: &Path, cache: &Cache, events: &dyn FetchEvents) -> Result<Self, FetchError> {
        let workshop = path.join(WORKSHOP);
        fs::create_dir_all(&workshop).map_err(FetchError::io(&workshop))?;
        let lock_path = path.join(LOCK);
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
            .map_err(FetchError::io(&lock_path))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                events.report(FetchEvent::WaitingForFolder {
                    path: path.to_path_buf(),
                });
                lock.lock().map_err(FetchError::io(&lock_path))?;
            }
            Err(TryLockError::Error(cause)) => {
                return Err(FetchError::Io {
                    path: lock_path,
                    cause,
                });
            }
        }
        let mut folder = Self {
            path: path.to_path_buf(),
            placed: Vec::new(),
            _lock: lock,
        };
        folder.refuse_links()?;
        let mut record = Record::read(path)?;
        folder.settle(&mut record, cache, events)?;
        folder.placed = record.placed();
        Ok(folder)
    }

    /// Every list hash the folder's record names, placed or being placed, under the folder's lock taken without
    /// waiting; an empty set for a folder that does not exist, and an error for one that cannot be seen.
    pub(crate) fn named_lists(path: &Path) -> Result<FolderLists, FetchError> {
        match fs::metadata(path) {
            Ok(found) if found.is_dir() => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(FolderLists::Named(NamedLists {
                    _lock: None,
                    lists: Vec::new(),
                }));
            }
            Ok(_) => {
                return Err(FetchError::Io {
                    path: path.to_path_buf(),
                    cause: io::Error::other("not a folder"),
                });
            }
            Err(cause) => {
                return Err(FetchError::Io {
                    path: path.to_path_buf(),
                    cause,
                });
            }
        }
        let lock_path = path.join(LOCK);
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
            .map_err(FetchError::io(&lock_path))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(FolderLists::HeldElsewhere),
            Err(TryLockError::Error(cause)) => {
                return Err(FetchError::Io {
                    path: lock_path,
                    cause,
                });
            }
        }
        let lists = Record::read(path)?
            .blocks()
            .iter()
            .flat_map(|block| match &block.state {
                BlockState::Placed(held) | BlockState::Removing(held) => vec![held.list_hash],
                BlockState::Placing { in_place, placing } => in_place
                    .iter()
                    .map(|held| held.list_hash)
                    .chain([placing.list_hash])
                    .collect(),
            })
            .collect();
        Ok(FolderLists::Named(NamedLists {
            _lock: Some(lock),
            lists,
        }))
    }

    /// The mods placed in the folder at `path`, read without its lock, so without waiting for a fetch or a removal
    /// that holds it, and without settling anything. The record is replaced whole by a rename, so this reads the whole
    /// record from before or after any write; a mod being placed or removed is left out.
    ///
    /// # Errors
    /// `RecordUnreadable`, `RecordLayoutUnknown`, or `Io` when the record cannot be read.
    pub fn read_placed(path: &Path) -> Result<Vec<PlacedMod>, FetchError> {
        Record::read(path).map(|record| record.placed())
    }

    /// The mods placed in the folder as it was opened, half-placed ones settled.
    #[must_use]
    pub fn placed(&self) -> &[PlacedMod] {
        &self.placed
    }

    /// The placed version of each wanted mod this folder holds, for the plan to keep when no number is asked.
    pub(crate) fn placed_versions_of(&self, wanted: &[Wanted]) -> Vec<PlacedVersion> {
        wanted
            .iter()
            .filter_map(|one| {
                self.placed
                    .iter()
                    .find(|placed| placed.mod_id == one.mod_id)
                    .map(|placed| PlacedVersion {
                        mod_id: placed.mod_id.clone(),
                        version: placed.version.clone(),
                    })
            })
            .collect()
    }

    /// Refuses a wanted mod whose folder exists in `workshop/` and that no fetch placed; after the settle of `open`
    /// every block is placed, so the mods placed are the record's blocks.
    pub(crate) fn refuse_unplaced(&self, wanted: &[Wanted]) -> Result<(), FetchError> {
        for one in wanted {
            let workshop = self.in_workshop(&one.mod_id);
            let placed = self.placed.iter().any(|placed| placed.mod_id == one.mod_id);
            if !placed && workshop.exists() {
                return Err(FetchError::FolderNotPlaced { path: workshop });
            }
        }
        Ok(())
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// `workshop/<author>/<name>`, where the game reads the mod.
    pub(crate) fn in_workshop(&self, mod_id: &ModId) -> PathBuf {
        self.path.join(WORKSHOP).join(mod_id.folder())
    }

    /// `placing/<author>/<name>`, beside `workshop/` on the same file system, never read by the game.
    pub(crate) fn placing(&self, mod_id: &ModId) -> PathBuf {
        self.path.join(PLACING).join(mod_id.folder())
    }

    pub(crate) fn placing_new(&self, mod_id: &ModId) -> PathBuf {
        self.placing(mod_id).join(NEW)
    }

    pub(crate) fn placing_old(&self, mod_id: &ModId) -> PathBuf {
        self.placing(mod_id).join(OLD)
    }

    /// Refuses when `workshop/`, `placing/` or an author folder under either is a symbolic link.
    pub(crate) fn refuse_links(&self) -> Result<(), FetchError> {
        for top in [WORKSHOP, PLACING] {
            let top = self.path.join(top);
            Self::refuse_link(&top)?;
            let Ok(authors) = fs::read_dir(&top) else {
                continue;
            };
            for author in authors {
                let author = author.map_err(FetchError::io(&top))?.path();
                Self::refuse_link(&author)?;
            }
        }
        Ok(())
    }

    fn refuse_link(path: &Path) -> Result<(), FetchError> {
        match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.file_type().is_symlink() => Err(FetchError::LinkInFolder {
                path: path.to_path_buf(),
            }),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use super::*;
    use crate::stand_in::{Heard, Places, Published, StandIn, fetch, file};

    /// Passes each event on and says it came, so a test sees the wait begin.
    struct Relay<'a> {
        heard: &'a Heard,
        waiting: mpsc::Sender<()>,
    }

    impl FetchEvents for Relay<'_> {
        fn report(&self, event: FetchEvent) {
            let _ = self.waiting.send(());
            self.heard.report(event);
        }
    }

    fn opened(places: &Places) -> Result<ContentFolder, FetchError> {
        ContentFolder::open(&places.folder, &places.cache()?, &Heard::default())
    }

    #[test]
    fn a_second_opener_reports_that_it_waits_and_waits() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let cache = places.cache()?;
        let first = opened(&places)?;
        let (waiting, heard_wait) = mpsc::channel();
        thread::scope(|scope| -> Result<(), Box<dyn Error>> {
            let second = scope.spawn(|| {
                let heard = Heard::default();
                let relay = Relay {
                    heard: &heard,
                    waiting,
                };
                ContentFolder::open(&places.folder, &cache, &relay).map(drop)?;
                heard.events()
            });
            heard_wait.recv_timeout(Duration::from_secs(10))?;
            thread::sleep(Duration::from_millis(50));
            assert!(!second.is_finished(), "the second opener did not wait");
            drop(first);
            let joined = second.join();
            assert!(
                matches!(&joined, Ok(Ok(events)) if matches!(events.as_slice(), [FetchEvent::WaitingForFolder { .. }])),
                "{joined:?}"
            );
            Ok(())
        })
    }

    #[test]
    fn a_record_of_another_layout_or_that_does_not_parse_is_refused() -> Result<(), Box<dyn Error>>
    {
        let places = Places::new()?;
        fs::create_dir_all(&places.folder)?;
        let record = places.folder.join("placed-mods.toml");
        for (written, layout_unknown) in [
            ("layout = 2\n", true),
            ("layout = 1\n[[mod]\n", false),
            ("layout = 1\n[[mod]]\nid = \"mirren:echo\"\n", false),
            (
                "layout = 1\n[[mod]]\nid = \"mirren:echo\"\nversion = \"0.1.4\"\n",
                false,
            ),
            (
                "layout = 1\n[[mod]]\nid = \"mirren:echo\"\nstate = \"held\"\n",
                true,
            ),
            ("layout = 1\nowner = \"someone\"\n", true),
        ] {
            fs::write(&record, written)?;
            let outcome = opened(&places);
            if layout_unknown {
                assert!(
                    matches!(outcome, Err(FetchError::RecordLayoutUnknown { .. })),
                    "{written}"
                );
            } else {
                assert!(
                    matches!(outcome, Err(FetchError::RecordUnreadable { .. })),
                    "{written}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn the_record_writes_one_block_per_mod_with_dotted_keys_for_a_place_under_way()
    -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![Published::new(
            "mirren:echo",
            "0.1.4",
            vec![file("mod.toml", "[mod]\n")],
        )?]);
        fetch(&places, &stand_in, &["mirren:echo"], &Heard::default())?;
        let written = places.record()?;
        assert!(written.starts_with(
            "layout = 1\n\n[[mod]]\nid = \"mirren:echo\"\nversion = \"0.1.4\"\nlist_hash = \""
        ));
        assert!(!written.contains("placing"));
        let mut record = Record::read(&places.folder)?;
        let held = crate::record::Held {
            version: "0.1.6".parse()?,
            list_hash: ironlark_mod_files::ContentHash::of(b"list"),
        };
        let mod_id: ModId = "mirren:echo".parse()?;
        let in_place = record
            .placed()
            .into_iter()
            .next()
            .map(|placed| crate::record::Held {
                version: placed.version,
                list_hash: placed.list_hash,
            });
        record.set(
            &mod_id,
            crate::record::BlockState::Placing {
                in_place,
                placing: held,
            },
        );
        record.write()?;
        let written = places.record()?;
        assert!(written.contains("version = \"0.1.4\"\n"));
        assert!(written.contains(&format!(
            "placing.version = \"0.1.6\"\nplacing.list_hash = \"{}\"\n",
            ironlark_mod_files::ContentHash::of(b"list")
        )));
        assert_eq!(Record::read(&places.folder)?.blocks(), record.blocks());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_author_folder_is_refused() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let elsewhere = places.folder.with_file_name("elsewhere");
        fs::create_dir_all(places.folder.join("workshop"))?;
        fs::create_dir_all(&elsewhere)?;
        std::os::unix::fs::symlink(&elsewhere, places.folder.join("workshop").join("mirren"))?;
        assert!(
            matches!(opened(&places), Err(FetchError::LinkInFolder { path }) if path.ends_with("workshop/mirren"))
        );
        Ok(())
    }
}
