use std::path::PathBuf;

use semver::VersionReq;

use crate::{ContentKind, ModId, Version, Wanted};

/// Receives what a fetch does as it does it; the tool prints each, the launcher shows each in its window.
pub trait FetchEvents: Send + Sync {
    /// Called from the fetching threads, in the order the facts happen on each.
    fn report(&self, event: FetchEvent);
}

/// One fact of a fetch, for the person watching it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchEvent {
    /// A version chosen by the platform, because none was asked by number.
    Taking {
        /// The mod.
        mod_id: ModId,
        /// The version taken.
        version: Version,
    },
    /// A wanted mod the platform cannot give: no such mod or version, or taken down.
    Unavailable {
        /// The mod as it was asked.
        wanted: Wanted,
    },
    /// A version with a type of content that the account of the caller does not accept. The fetch does not take it.
    ContentKindNotAllowed {
        /// The mod.
        mod_id: ModId,
        /// The version.
        version: Version,
        /// The types of content of the version.
        content_kinds: Vec<ContentKind>,
    },
    /// A version its author does not offer, fetched because its number was asked.
    NotOffered {
        /// The mod.
        mod_id: ModId,
        /// The version not offered.
        version: Version,
    },
    /// The cached files a fetch looks at before it reads: each is trusted by its record or hashed again, which takes
    /// time for large files; `Progress` follows while it lasts.
    Proving {
        /// Files looked at.
        files: u64,
        /// Their bytes.
        bytes: u64,
    },
    /// What the fetch reads into the cache, and how many files are already there.
    Fetching {
        /// Distinct files to read.
        files: u64,
        /// Their bytes.
        bytes: u64,
        /// Distinct files the cache already holds.
        already_here: u64,
    },
    /// Partial files a fetch takes up from their length, and the bytes they already hold.
    Resuming {
        /// Partial files taken up.
        files: u64,
        /// The bytes they already hold.
        bytes: u64,
    },
    /// Bytes read so far of the total, at most once per `progress_every`.
    Progress {
        /// Bytes read so far.
        done: u64,
        /// Bytes to read in all.
        total: u64,
    },
    /// The cache's record of when each version was last used did not read; it was moved to `path` and started
    /// again, so the next eviction finds no use to keep a version by.
    UseRecordSetAside {
        /// Where the unreadable record now lies.
        path: std::path::PathBuf,
    },
    /// Another fetch holds the content folder; this one waits for it.
    WaitingForFolder {
        /// The content folder.
        path: PathBuf,
    },
    /// Another fetch uses the cache; clearing it waits for that fetch.
    WaitingForCache,
    /// A half-placed mod settled when the folder was opened: placed at a version, or absent.
    Settled {
        /// The mod.
        mod_id: ModId,
        /// Where it was settled.
        to: SettledTo,
    },
    /// A version placed into the content folder.
    Placed {
        /// The mod.
        mod_id: ModId,
        /// The version placed.
        version: Version,
    },
    /// A placed version needs a mod the content folder does not hold in its range.
    NeedNotHere {
        /// The mod with the need.
        mod_id: ModId,
        /// The mod it needs.
        needs: ModId,
        /// The versions that would meet it.
        version_range: VersionReq,
    },
}

/// Where a half-placed mod was settled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettledTo {
    /// Placed at this version.
    Placed(Version),
    /// Not in the folder.
    Absent,
}
