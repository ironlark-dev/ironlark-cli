use std::collections::HashMap;
use std::io::{ErrorKind, Read};
use std::num::NonZero;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use anyhow::anyhow;
use ironlark_mod_files::{ContentHash, FileList, Hasher, ListedFile};

use super::walk::Found;
use crate::error::{Error, Refusal, Result};
use crate::output::Shown;

const READ_BYTES: usize = 1024 * 1024;
const THREADS_MAX: usize = 8;

/// The file list of the found files, and where on this machine each distinct hash is read from.
pub struct Hashed<'a> {
    pub list: FileList,
    pub sources: HashMap<ContentHash, &'a Found>,
}

struct HashedFile<'a> {
    listed: ListedFile,
    found: &'a Found,
}

impl<'a> Hashed<'a> {
    /// The tree rules over the paths first, then each file read once, on as many threads as the machine offers.
    pub fn of(found: &'a [Found]) -> Result<Self> {
        FileList::check_tree(found.iter().map(|file| &file.path))
            .map_err(|refusal| Refusal::new(refusal.to_string()))?;
        let threads = thread::available_parallelism()
            .map_or(1, NonZero::get)
            .clamp(1, THREADS_MAX)
            .min(found.len().max(1));
        let next = AtomicUsize::new(0);
        let hashed = thread::scope(|scope| {
            let workers: Vec<_> = (0..threads)
                .map(|_| scope.spawn(|| Self::worker(found, &next)))
                .collect();
            workers
                .into_iter()
                .map(|worker| {
                    worker
                        .join()
                        .map_err(|_| Error::Internal(anyhow!("a hashing thread stopped")))?
                })
                .collect::<Result<Vec<_>>>()
        })?;

        let mut listed = Vec::with_capacity(found.len());
        let mut sources = HashMap::with_capacity(found.len());
        for file in hashed.into_iter().flatten() {
            sources.entry(file.listed.hash).or_insert(file.found);
            listed.push(file.listed);
        }
        let list = FileList::new(listed).map_err(|refusal| Refusal::new(refusal.to_string()))?;
        Ok(Self { list, sources })
    }

    /// Takes files until none is left; a file it cannot read ends every worker's taking.
    fn worker(found: &'a [Found], next: &AtomicUsize) -> Result<Vec<HashedFile<'a>>> {
        let mut buffer = vec![0; READ_BYTES];
        let mut hashed = Vec::new();
        while let Some(file) = found.get(next.fetch_add(1, Ordering::Relaxed)) {
            match Self::hash(file, &mut buffer) {
                Ok(listed) => hashed.push(HashedFile {
                    listed,
                    found: file,
                }),
                Err(error) => {
                    next.store(found.len(), Ordering::Relaxed);
                    return Err(error);
                }
            }
        }
        Ok(hashed)
    }

    fn hash(file: &Found, buffer: &mut [u8]) -> Result<ListedFile> {
        let unreadable = |cause: std::io::Error| -> Error {
            Refusal::new(format!(
                "{} cannot be read: {cause}",
                Shown(file.path.as_str())
            ))
            .into()
        };
        let mut opened = file.open().map_err(unreadable)?;
        let mut hasher = Hasher::new();
        let mut size: u64 = 0;
        loop {
            let count = match opened.read(buffer) {
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                counted => counted.map_err(unreadable)?,
            };
            let Some(piece) = buffer.get(..count).filter(|piece| !piece.is_empty()) else {
                break;
            };
            hasher.update(piece);
            size += piece.len() as u64;
        }
        Ok(ListedFile {
            path: file.path.clone(),
            size,
            hash: hasher.finish(),
        })
    }
}
