use std::fs::File;
use std::io::{self, Read};

use ironlark_mod_files::{ContentHash, Hasher};

use crate::platform::FileToSend;

/// How reading a file into its send ended: its bytes still being read, every byte matched, or it changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reading {
    Ongoing,
    Matched,
    Changed,
}

/// A file's bytes as a send body, hashed as they are read; the last piece is held back unless the hash matches.
pub struct FileBody {
    file: File,
    hasher: Hasher,
    left: u64,
    expected: ContentHash,
    pub reading: Reading,
}

impl FileBody {
    pub fn new(file: File, sent: &FileToSend) -> Self {
        let reading = match sent.size {
            0 if sent.hash == ContentHash::of(b"") => Reading::Matched,
            0 => Reading::Changed,
            _ => Reading::Ongoing,
        };
        Self {
            file,
            hasher: Hasher::new(),
            left: sent.size,
            expected: sent.hash,
            reading,
        }
    }

    fn changed(&mut self) -> io::Error {
        self.reading = Reading::Changed;
        io::Error::other("the file changed while it was being sent")
    }
}

impl Read for FileBody {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 {
            return Ok(0);
        }
        let room = usize::try_from(self.left).map_or(buffer.len(), |left| left.min(buffer.len()));
        let Some(window) = buffer.get_mut(..room) else {
            return Ok(0);
        };
        let count = self.file.read(window)?;
        let Some(piece) = window.get(..count).filter(|piece| !piece.is_empty()) else {
            return Err(self.changed());
        };
        self.hasher.update(piece);
        self.left -= piece.len() as u64;
        if self.left == 0 {
            if self.hasher.finish() != self.expected {
                return Err(self.changed());
            }
            self.reading = Reading::Matched;
        }
        Ok(count)
    }
}
