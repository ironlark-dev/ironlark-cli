use std::io;
use std::path::PathBuf;

use ironlark_mod_files::ContentHash;

use crate::{CallError, ModId};

/// Why a fetch, a plan or a lay-out stopped; the cache and the folder are left consistent in every case.
#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    /// A plan's item answered `unavailable` or an unknown code; nothing was fetched or placed.
    #[error("a wanted mod is unavailable")]
    Unavailable,
    /// A wanted mod's folder exists and no fetch placed it.
    #[error("{} was not placed by a fetch", path.display())]
    FolderNotPlaced {
        /// The mod's folder under `workshop/`.
        path: PathBuf,
    },
    /// An id the crate cannot read.
    #[error("`{text}` is not a mod's id")]
    ModIdInvalid {
        /// The id's text as given.
        text: String,
    },
    /// A version the crate cannot read.
    #[error("`{text}` is not a semantic version")]
    VersionInvalid {
        /// The version's text as given.
        text: String,
    },
    /// A version to lay out whose file list or a file is not in the cache, or failed its proof there.
    #[error("{mod_id} is not in the cache")]
    NotCached {
        /// The mod.
        mod_id: ModId,
    },
    /// A mod asked more than once in one plan or one lay-out.
    #[error("{mod_id} is asked twice")]
    AskedTwice {
        /// The mod.
        mod_id: ModId,
    },
    /// A file the caller's addresses answered unavailable; nothing of it was read.
    #[error("file {hash} is unavailable")]
    FileUnavailable {
        /// The file.
        hash: ContentHash,
    },
    /// One file asked twice with two sizes; nothing was fetched.
    #[error("file {hash} is asked with two sizes")]
    SameHashTwoSizes {
        /// The file.
        hash: ContentHash,
    },
    /// The platform or a read address answered so.
    #[error(transparent)]
    Call(CallError),
    /// The plan's items do not match what was asked in count or in id.
    #[error("the platform's answer does not match the request")]
    AnswerMismatch,
    /// A read did not start where it was asked.
    #[error("the file storage ignored a read from byte {from}")]
    RangeIgnored {
        /// The byte the read was asked to start at.
        from: u64,
    },
    /// After one refetch from zero, a file list is still not the bytes its hash names.
    #[error("file list {list_hash} did not match its name twice")]
    ListDiffers {
        /// The list's name.
        list_hash: ContentHash,
    },
    /// After one refetch from zero, a file is still not the bytes its hash names.
    #[error("file {hash} did not match its name twice")]
    FileDiffers {
        /// The file's name.
        hash: ContentHash,
    },
    /// A fresh address for one hash ended before any byte of it arrived.
    #[error("an address for {hash} ended before any byte of it arrived")]
    AddressEnded {
        /// The file the address was for.
        hash: ContentHash,
    },
    /// A read was cut short again and again without the bytes it needs.
    #[error("the file storage stopped answering for {hash}")]
    StoreStopped {
        /// The file being read.
        hash: ContentHash,
    },
    /// A mod's folder cannot be moved because a program holds files in it.
    #[error("{} is in use", path.display())]
    FolderInUse {
        /// The folder.
        path: PathBuf,
    },
    /// A folder the fetcher writes into is a symbolic link.
    #[error("{} is a link", path.display())]
    LinkInFolder {
        /// The linked folder.
        path: PathBuf,
    },
    /// The content folder's record does not parse.
    #[error("{} cannot be read", path.display())]
    RecordUnreadable {
        /// The record.
        path: PathBuf,
    },
    /// The content folder's record is of a layout this crate does not know.
    #[error("{} is of an unknown layout", path.display())]
    RecordLayoutUnknown {
        /// The record.
        path: PathBuf,
    },
    /// The run stopped with a mod left half placed; the next open of the folder settles it.
    #[error("a fetch stopped while placing {mod_id}")]
    PlacingUnfinished {
        /// The mod left half placed.
        mod_id: ModId,
    },
    /// A `Stop` was requested.
    #[error("stopped")]
    Stopped,
    /// The disk refused.
    #[error("{}: {cause}", path.display())]
    Io {
        /// The path the disk refused.
        path: PathBuf,
        /// What the disk said.
        cause: io::Error,
    },
}

impl FetchError {
    pub(crate) fn poisoned() -> Self {
        Self::Io {
            path: PathBuf::new(),
            cause: io::Error::other("a fetching thread stopped in a panic"),
        }
    }

    pub(crate) fn io(path: impl Into<PathBuf>) -> impl FnOnce(io::Error) -> Self {
        let path = path.into();
        move |cause| Self::Io { path, cause }
    }
}
