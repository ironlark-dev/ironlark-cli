use crate::{ContentHash, ModPath};

/// One file as the file list names it: where it goes, how many bytes, and their hash.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ListedFile {
    pub path: ModPath,
    pub size: u64,
    pub hash: ContentHash,
}
