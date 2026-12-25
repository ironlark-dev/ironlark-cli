use std::collections::HashSet;

use ironlark_mod_files::{ContentHash, FileList};
use semver::VersionReq;

use crate::{
    ContentFolder, ContentKind, FetchError, FetchEvent, Fetcher, LayFile, ModId, PlaceOutcome,
    Stop, Version, Wanted,
};

/// What the platform answered for each wanted mod, with every ready version's file list proven.
pub struct FetchPlan<'a> {
    fetcher: &'a Fetcher<'a>,
    items: Vec<PlanItem>,
    versions: Vec<PlannedVersion>,
    batch: usize,
}

/// One wanted mod and the platform's answer for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanItem {
    /// The mod as it was asked.
    pub wanted: Wanted,
    /// The platform's answer.
    pub code: ItemCode,
}

/// The platform's answer for one wanted mod: an open set, where any code but `ready` gives nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemCode {
    /// The version to take, and its facts.
    Ready(ReadyVersion),
    /// No such mod or version, or taken down.
    Unavailable,
    /// The version contains a type of content that the account of the caller does not accept.
    ContentKindNotAllowed {
        /// The types of content of the version.
        content_kinds: Vec<ContentKind>,
    },
    /// A code this crate does not know, treated as `Unavailable`.
    Other(String),
}

/// The version a plan takes for one wanted mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadyVersion {
    /// The version's number.
    pub version: Version,
    /// The hash of its file list.
    pub list_hash: ContentHash,
    /// The sum of its files' sizes.
    pub total_bytes: u64,
    /// The types of content that it contains. The list is empty for a version without such content.
    pub content_kinds: Vec<ContentKind>,
    /// Whether its author offers it.
    pub offering: Offering,
    /// The mods it needs, each with a version range.
    pub needs: Vec<Need>,
}

/// A mod a version needs, and the versions that meet it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need {
    /// The mod needed.
    pub mod_id: ModId,
    /// The semantic version range that meets the need.
    pub version_range: VersionReq,
}

/// Whether a version's author offers it: an open set, where any word but `offered` is not offered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Offering {
    /// Its author offers it.
    Offered,
    /// A word this crate does not know, as the platform wrote it; the version is not offered.
    Other(String),
}

impl Offering {
    const OFFERED: &str = "offered";

    pub(crate) fn of(word: String) -> Self {
        if word == Self::OFFERED {
            Self::Offered
        } else {
            Self::Other(word)
        }
    }
}

/// What a fetch to the cache would read, counted by the files the cache holds now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilesToFetch {
    /// Distinct files not in the cache.
    pub files: u64,
    /// Their bytes.
    pub bytes: u64,
    /// Distinct files the cache holds already.
    pub already_here: u64,
}

pub struct PlannedVersion {
    pub mod_id: ModId,
    pub version: Version,
    pub list_hash: ContentHash,
    pub list: FileList,
    pub needs: Vec<Need>,
}

/// One distinct file of a plan, with the first planned version that lists it.
#[derive(Debug, Clone, Copy)]
pub struct PlannedFile {
    pub hash: ContentHash,
    pub size: u64,
    pub version: usize,
}

impl<'a> FetchPlan<'a> {
    pub(crate) const fn new(
        fetcher: &'a Fetcher<'a>,
        items: Vec<PlanItem>,
        versions: Vec<PlannedVersion>,
        batch: usize,
    ) -> Self {
        Self {
            fetcher,
            items,
            versions,
            batch,
        }
    }

    /// The answer for each wanted mod, in the order asked.
    #[must_use]
    pub fn items(&self) -> &[PlanItem] {
        &self.items
    }

    /// The files and bytes a fetch to the cache would read now, before a byte moves.
    #[must_use]
    pub fn files_to_fetch(&self) -> FilesToFetch {
        let mut count = FilesToFetch {
            files: 0,
            bytes: 0,
            already_here: 0,
        };
        for file in self.files() {
            if self.fetcher.cache().blob_path(&file.hash).is_file() {
                count.already_here += 1;
            } else {
                count.files += 1;
                count.bytes += file.size;
            }
        }
        count
    }

    /// Reads every file the cache lacks, proving each against its hash, resuming partial ones.
    ///
    /// # Errors
    /// `Unavailable` when an item is not ready, `Stopped` on a stop, else the read's error.
    pub fn fetch_to_cache(&self, stop: &Stop) -> Result<(), FetchError> {
        self.refuse_unavailable()?;
        self.fetch_lacking(stop)
    }

    /// Places every ready version not already placed into `folder`, laid out by `lay`.
    ///
    /// # Errors
    /// `Unavailable` when an item is not ready, `FolderNotPlaced` for a folder no fetch placed,
    /// `Stopped` on a stop, `PlacingUnfinished` when a mod is left half placed, else the disk's error.
    pub fn place_into(
        &self,
        folder: &ContentFolder,
        lay: LayFile,
        stop: &Stop,
    ) -> Result<PlaceOutcome, FetchError> {
        self.refuse_unavailable()?;
        self.place(folder, lay, stop)
    }

    pub(crate) const fn fetcher(&self) -> &Fetcher<'a> {
        self.fetcher
    }

    pub(crate) fn versions(&self) -> &[PlannedVersion] {
        &self.versions
    }

    pub(crate) const fn batch(&self) -> usize {
        self.batch
    }

    /// Each distinct file of every planned version, once.
    pub(crate) fn files(&self) -> Vec<PlannedFile> {
        let mut seen: HashSet<ContentHash> = HashSet::new();
        let mut files = Vec::new();
        for (index, planned) in self.versions.iter().enumerate() {
            for file in planned.list.files() {
                if seen.insert(file.hash) {
                    files.push(PlannedFile {
                        hash: file.hash,
                        size: file.size,
                        version: index,
                    });
                }
            }
        }
        files
    }

    fn refuse_unavailable(&self) -> Result<(), FetchError> {
        let mut refused = self
            .items
            .iter()
            .filter(|item| !matches!(item.code, ItemCode::Ready(_)))
            .peekable();
        if refused.peek().is_none() {
            return Ok(());
        }
        for item in refused {
            match &item.code {
                ItemCode::Unavailable | ItemCode::Other(_) => {
                    self.fetcher.calls().events.report(FetchEvent::Unavailable {
                        wanted: item.wanted.clone(),
                    });
                }
                ItemCode::Ready(_) | ItemCode::ContentKindNotAllowed { .. } => {}
            }
        }
        Err(FetchError::Unavailable)
    }
}
