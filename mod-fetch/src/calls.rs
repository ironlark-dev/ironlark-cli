use std::fmt;
use std::io::Read;
use std::num::NonZeroUsize;

use ironlark_mod_files::ContentHash;

use serde::Deserialize;

use crate::{AddressAnswer, AddressRequest, FetchEvents, PlanAnswer, PlanRequest};

/// The platform's two routes, called by the caller's own HTTP client.
pub trait Platform: Send + Sync {
    /// Asks which version of each wanted mod to take, with its file list's address.
    ///
    /// # Errors
    /// The `CallError` the caller's answer maps to.
    fn plan(&self, request: &PlanRequest) -> Result<PlanAnswer, CallError>;

    /// Asks read addresses for files of versions a plan named.
    ///
    /// # Errors
    /// The `CallError` the caller's answer maps to.
    fn addresses(&self, request: &AddressRequest) -> Result<AddressAnswer, CallError>;
}

/// Reads the object behind a short-lived read address, by the caller's own HTTP client.
pub trait AddressReader: Send + Sync {
    /// Reads the object at `address` from byte `from` on; `size` is the object's whole size, or the most a file list
    /// may hold, so the reader can bound how long the rest may take.
    ///
    /// # Errors
    /// `AddressEnded` when the address is no longer accepted, else the `CallError` the answer maps to.
    fn read(&self, address: &ReadAddress, from: u64, size: u64) -> Result<AddressRead, CallError>;
}

/// Gives read addresses for files by hash; the only way the crate asks for addresses.
///
/// The caller's own means: the platform's address request for a version's files, a build registry for a build's.
pub trait FileAddresses: Send + Sync {
    /// An answer for each hash asked, in the order asked.
    ///
    /// # Errors
    /// The `CallError` the caller's answer maps to.
    fn addresses(&self, hashes: &[ContentHash]) -> Result<Vec<FileAddress>, CallError>;

    /// The most hashes one call of `addresses` takes.
    fn hashes_per_request(&self) -> NonZeroUsize;
}

/// The answer for one hash: an address to read it at, or none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileAddress {
    /// The file asked.
    pub hash: ContentHash,
    /// The answer for it.
    pub code: FileCode,
}

/// The answer for one hash; a caller maps any answer it does not know to `Unavailable`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileCode {
    /// The file is read at this address.
    Ready(ReadAddress),
    /// No address is given for the file.
    Unavailable,
}

/// A file to fetch by its hash and size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileToFetch {
    /// The hash of the file's bytes.
    pub hash: ContentHash,
    /// Its size in bytes.
    pub size: u64,
}

/// A build fetch's three parts from its caller: who gives the addresses, who reads them, and where facts go.
#[derive(Clone, Copy)]
pub struct FileCalls<'a> {
    /// Gives each file's read address.
    pub addresses: &'a dyn FileAddresses,
    /// Reads behind read addresses.
    pub reader: &'a dyn AddressReader,
    /// Where each fact of the fetch is reported.
    pub events: &'a dyn FetchEvents,
}

/// A short-lived read address; a credential while it lives, so it prints without its query.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct ReadAddress {
    text: String,
}

impl ReadAddress {
    /// The whole address, query and signature included, for the request alone.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    #[cfg(test)]
    pub(crate) fn new(text: impl Into<String>) -> Self {
        Self { text: text.into() }
    }
}

impl fmt::Display for ReadAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let shown = self
            .text
            .split_once('?')
            .map_or(self.text.as_str(), |(bare, _)| bare);
        f.write_str(shown)
    }
}

impl fmt::Debug for ReadAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ReadAddress({self})")
    }
}

/// An answered read: where its bytes start, and the bytes.
pub struct AddressRead {
    /// Where the body starts, as the answer says.
    pub start: ReadStart,
    /// The object's bytes from `start` on.
    pub body: Box<dyn Read + Send>,
}

/// Where an answered read starts: the whole object, or from a byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadStart {
    /// The body is the object from its first byte.
    Whole,
    /// The body starts at this byte of the object.
    From(u64),
}

/// What a call answered when it did not answer as asked, in the crate's terms.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CallError {
    /// The platform refused, with a code from an open set when its answer carried one.
    #[error("refused: {message}")]
    Refused {
        /// The refusal code, or none when the answer carried none.
        code: Option<String>,
        /// The platform's words.
        message: String,
    },
    /// The address is no longer accepted.
    #[error("the address is no longer accepted")]
    AddressEnded,
    /// A fault on the far side; a later call may succeed.
    #[error("the platform failed: {cause}")]
    Failed {
        /// What failed, in the caller's words.
        cause: String,
    },
    /// No answer came.
    #[error("cannot reach {cause}")]
    Unreachable {
        /// Where, and why no answer came.
        cause: String,
    },
}
