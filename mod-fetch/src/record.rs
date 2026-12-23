use std::fmt::Write;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use ironlark_mod_files::ContentHash;
use serde::Deserialize;

use crate::durable::DurablePath;
use crate::{FetchError, ModId, PlacedMod, Version};

pub const RECORD: &str = "placed-mods.toml";
const LAYOUT: u32 = 1;

/// A version and its list, as a block names what is in place or being placed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Held {
    pub version: Version,
    pub list_hash: ContentHash,
}

/// A mod's state in the record: placed at a version, being placed over what is in place, if anything, or being
/// removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockState {
    Placed(Held),
    Placing {
        in_place: Option<Held>,
        placing: Held,
    },
    Removing(Held),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub mod_id: ModId,
    pub state: BlockState,
}

/// `placed-mods.toml`: what a content folder holds, one block per mod a fetch placed or is placing.
#[derive(Debug, Default)]
pub struct Record {
    path: PathBuf,
    blocks: Vec<Block>,
}

#[derive(Deserialize)]
struct LayoutOnly {
    layout: u32,
}

#[derive(Deserialize)]
struct Written {
    #[serde(default, rename = "mod")]
    mods: Vec<WrittenMod>,
    #[serde(flatten)]
    rest: toml::Table,
}

/// One block as written: what is in place, and `placing.*` while a place is under way.
#[derive(Deserialize)]
struct WrittenMod {
    id: ModId,
    #[serde(default)]
    version: Option<Version>,
    #[serde(default)]
    list_hash: Option<ContentHash>,
    #[serde(default)]
    placing: Option<Held>,
    #[serde(default)]
    removing: Option<Held>,
    #[serde(flatten)]
    rest: toml::Table,
}

impl WrittenMod {
    fn block(self) -> Option<Block> {
        let in_place = match (self.version, self.list_hash) {
            (Some(version), Some(list_hash)) => Some(Held { version, list_hash }),
            (None, None) => None,
            _ => return None,
        };
        let state = match (in_place, self.placing, self.removing) {
            (in_place, Some(placing), None) => BlockState::Placing { in_place, placing },
            (Some(held), None, None) => BlockState::Placed(held),
            (None, None, Some(held)) => BlockState::Removing(held),
            _ => return None,
        };
        Some(Block {
            mod_id: self.id,
            state,
        })
    }
}

impl Block {
    /// The block in the record's own form: the version in place, then `placing.*` while a place is under way.
    fn write_into(&self, text: &mut String) {
        let _ = writeln!(text, "\n[[mod]]\nid = \"{}\"", self.mod_id);
        let (in_place, placing) = match &self.state {
            BlockState::Placed(held) => (Some(held), None),
            BlockState::Placing { in_place, placing } => (in_place.as_ref(), Some(placing)),
            BlockState::Removing(held) => {
                let _ = writeln!(
                    text,
                    "removing.version = \"{}\"\nremoving.list_hash = \"{}\"",
                    held.version, held.list_hash
                );
                return;
            }
        };
        if let Some(held) = in_place {
            let _ = writeln!(
                text,
                "version = \"{}\"\nlist_hash = \"{}\"",
                held.version, held.list_hash
            );
        }
        if let Some(held) = placing {
            let _ = writeln!(
                text,
                "placing.version = \"{}\"\nplacing.list_hash = \"{}\"",
                held.version, held.list_hash
            );
        }
    }
}

impl Record {
    /// The record of the folder at `folder`; none yet is an empty record.
    pub fn read(folder: &Path) -> Result<Self, FetchError> {
        let path = folder.join(RECORD);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(Self {
                    path,
                    blocks: Vec::new(),
                });
            }
            Err(error) if error.kind() == ErrorKind::InvalidData => {
                return Err(FetchError::RecordUnreadable { path });
            }
            Err(cause) => return Err(FetchError::Io { path, cause }),
        };
        let unreadable = || FetchError::RecordUnreadable { path: path.clone() };
        let layout = toml::from_str::<LayoutOnly>(&text).map_err(|_| unreadable())?;
        if layout.layout != LAYOUT {
            return Err(FetchError::RecordLayoutUnknown { path });
        }
        let written = toml::from_str::<Written>(&text).map_err(|_| unreadable())?;
        let unknown = written.rest.keys().any(|key| key != "layout")
            || written.mods.iter().any(|block| !block.rest.is_empty());
        if unknown {
            return Err(FetchError::RecordLayoutUnknown { path });
        }
        let blocks = written
            .mods
            .into_iter()
            .map(|written| written.block().ok_or_else(unreadable))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { path, blocks })
    }

    /// Writes the record whole, so a crash leaves the record before or after this write.
    pub fn write(&self) -> Result<(), FetchError> {
        let mut blocks: Vec<&Block> = self.blocks.iter().collect();
        blocks.sort_unstable_by(|left, right| left.mod_id.cmp(&right.mod_id));
        let mut text = format!("layout = {LAYOUT}\n");
        for block in blocks {
            block.write_into(&mut text);
        }
        DurablePath::new(&self.path).replace(text.as_bytes())
    }

    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    pub fn block(&self, mod_id: &ModId) -> Option<&Block> {
        self.blocks.iter().find(|block| block.mod_id == *mod_id)
    }

    /// Sets the block of its mod.
    pub fn set(&mut self, mod_id: &ModId, state: BlockState) {
        self.remove(mod_id);
        self.blocks.push(Block {
            mod_id: mod_id.clone(),
            state,
        });
    }

    /// Removes the block of its mod: the mod is absent.
    pub fn remove(&mut self, mod_id: &ModId) {
        self.blocks.retain(|block| block.mod_id != *mod_id);
    }

    /// The mods placed at a version, as a person or a script reads the record.
    pub fn placed(&self) -> Vec<PlacedMod> {
        self.blocks
            .iter()
            .filter_map(|block| match &block.state {
                BlockState::Placed(held) => Some(PlacedMod {
                    mod_id: block.mod_id.clone(),
                    version: held.version.clone(),
                    list_hash: held.list_hash,
                }),
                BlockState::Placing { .. } | BlockState::Removing(_) => None,
            })
            .collect()
    }
}
