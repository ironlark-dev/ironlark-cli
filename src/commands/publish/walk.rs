use std::fs::{self, DirEntry, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use ironlark_mod_files::{FileKinds, ModPath};

use crate::error::{Refusal, Result};
use crate::output::Shown;
use crate::sizes::Bytes;

/// A file the platform accepts: where it goes in the mod, and where it is on this machine.
pub struct Found {
    pub path: ModPath,
    pub local: PathBuf,
}

impl Found {
    /// Opens the file for reading; on Unix a link put in its place after the walk is refused, not followed.
    pub fn open(&self) -> io::Result<File> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NOFOLLOW);
        options.open(&self.local)
    }
}

/// An entry not sent, and why.
pub struct LeftOut {
    pub path: String,
    pub cause: Cause,
}

/// Why an entry is not sent: of no accepted kind, a link, a name that is not UTF-8, or a folder that cannot be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    NoKind,
    Link,
    NameNotUtf8,
    NotReadable,
}

pub struct Walked {
    pub sent: Vec<Found>,
    pub left_out: Vec<LeftOut>,
}

struct Pending {
    dir: PathBuf,
    prefix: String,
}

impl Walked {
    /// Every entry under `root`, never following a link, each file classified by the kinds the platform accepts.
    pub fn of(root: &Path, kinds: &FileKinds) -> Result<Self> {
        let mut walked = Self {
            sent: Vec::new(),
            left_out: Vec::new(),
        };
        let mut pending = vec![Pending {
            dir: root.to_path_buf(),
            prefix: String::new(),
        }];
        while let Some(Pending { dir, prefix }) = pending.pop() {
            let entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(_) if !prefix.is_empty() => {
                    walked.leave_out(prefix.trim_end_matches('/').to_string(), Cause::NotReadable);
                    continue;
                }
                Err(error) => {
                    return Err(anyhow::Error::new(error)
                        .context(format!("read the folder {}", dir.display()))
                        .into());
                }
            };
            for entry in entries {
                let entry = entry.with_context(|| format!("read the folder {}", dir.display()))?;
                let kind = entry
                    .file_type()
                    .with_context(|| format!("read {}", entry.path().display()))?;
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    walked.leave_out(
                        format!("{prefix}{}", name.to_string_lossy()),
                        Cause::NameNotUtf8,
                    );
                    continue;
                };
                let path = format!("{prefix}{name}");
                if kind.is_symlink() {
                    walked.leave_out(path, Cause::Link);
                } else if kind.is_dir() {
                    pending.push(Pending {
                        dir: entry.path(),
                        prefix: format!("{path}/"),
                    });
                } else if kind.is_file() {
                    walked.classify(path, &entry, kinds)?;
                } else {
                    walked.leave_out(path, Cause::NoKind);
                }
            }
        }
        Ok(walked)
    }

    fn classify(&mut self, path: String, entry: &DirEntry, kinds: &FileKinds) -> Result<()> {
        match ModPath::try_from(path) {
            Ok(path) if kinds.kind_of(&path).is_some() => {
                self.sent.push(Found {
                    path,
                    local: entry.path(),
                });
                Ok(())
            }
            Ok(path) => {
                self.leave_out(path.into_string(), Cause::NoKind);
                Ok(())
            }
            Err(refusal) if kinds.kind_of_text(refusal.path()).is_some() => {
                Err(Refusal::new(refusal.to_string()).into())
            }
            Err(refusal) => {
                self.leave_out(refusal.path().to_string(), Cause::NoKind);
                Ok(())
            }
        }
    }

    /// Refuses, before anything is read whole or opened on the platform, a file larger than its kind takes.
    pub fn refuse_oversized(&self, kinds: &FileKinds) -> Result<()> {
        for found in &self.sent {
            let Some(limit) = kinds.file_bytes_of(&found.path) else {
                continue;
            };
            let size = fs::symlink_metadata(&found.local)
                .with_context(|| format!("read {}", found.local.display()))?
                .len();
            if size > limit {
                return Err(Refusal::new(format!(
                    "{} is {}, more than the {} its kind takes",
                    Shown(found.path.as_str()),
                    Bytes(size),
                    Bytes(limit)
                ))
                .into());
            }
        }
        Ok(())
    }

    fn leave_out(&mut self, path: String, cause: Cause) {
        self.left_out.push(LeftOut { path, cause });
    }
}
