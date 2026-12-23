use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::Context as _;

use crate::error::{Refusal, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub path: PathBuf,
    pub contents: String,
}

fn staging_for(destination: &Path) -> Option<PathBuf> {
    let parent = parent_of(destination)?;
    let name = destination.file_name()?.to_str()?;
    Some(parent.join(format!(".{name}.incomplete")))
}

fn parent_of(destination: &Path) -> Option<PathBuf> {
    match destination.parent() {
        Some(parent) if parent.as_os_str().is_empty() => Some(PathBuf::from(".")),
        Some(parent) => Some(parent.to_path_buf()),
        None => None,
    }
}

pub fn write_all(destination: &Path, files: &[File]) -> Result<()> {
    let (Some(parent), Some(staging)) = (parent_of(destination), staging_for(destination)) else {
        return Err(Refusal::new("this is not a path a mod can be written to")
            .at(destination.display())
            .into());
    };

    fs::create_dir_all(&parent)
        .with_context(|| format!("create the directory {}", parent.display()))?;

    // A live run and a dead one's leftovers look the same, so neither is removed.
    if staging.exists() {
        return Err(Refusal::new(
            "a half-written mod is in the way; remove it, or wait for the run that is writing it",
        )
        .at(staging.display())
        .into());
    }

    let outcome = stage(&staging, destination, files);
    if outcome.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    outcome
}

pub fn write_file(destination: &Path, contents: &[u8]) -> Result<()> {
    write_through_staging(destination, |staging| fs::write(staging, contents))
}

/// On Unix the file is readable by its owner alone from the moment it exists.
pub fn write_private_file(destination: &Path, contents: &[u8]) -> Result<()> {
    write_through_staging(destination, |staging| write_private(staging, contents))
}

#[cfg(unix)]
fn write_private(staging: &Path, contents: &[u8]) -> io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt;
    match fs::remove_file(staging) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(staging)?
        .write_all(contents)
}

#[cfg(not(unix))]
fn write_private(staging: &Path, contents: &[u8]) -> io::Result<()> {
    fs::write(staging, contents)
}

fn write_through_staging(
    destination: &Path,
    write: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<()> {
    let (Some(parent), Some(staging)) = (parent_of(destination), staging_for(destination)) else {
        return Err(Refusal::new("this is not a path a file can be written to")
            .at(destination.display())
            .into());
    };

    fs::create_dir_all(&parent)
        .with_context(|| format!("create the directory {}", parent.display()))?;
    if let Err(error) = write(&staging) {
        let _ = fs::remove_file(&staging);
        return Err(anyhow::Error::new(error)
            .context(format!("write {}", staging.display()))
            .into());
    }

    let moved = fs::rename(&staging, destination)
        .with_context(|| format!("move the finished file to {}", destination.display()));
    match moved {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = fs::remove_file(&staging);
            Err(error.into())
        }
    }
}

pub fn tree(root: &str, files: &[File]) -> String {
    let mut lines = vec![root.to_string()];
    draw(&mut lines, &branches(files), "");
    lines.join("\n")
}

struct Branch {
    name: String,
    below: Vec<Self>,
}

fn branches(files: &[File]) -> Vec<Branch> {
    let mut top: Vec<Branch> = Vec::new();
    for file in files {
        let mut level = &mut top;
        for part in file.path.components() {
            let name = part.as_os_str().to_string_lossy().into_owned();
            let existing = level.iter().position(|branch| branch.name == name);
            let index = existing.unwrap_or_else(|| {
                level.push(Branch {
                    name,
                    below: Vec::new(),
                });
                level.len() - 1
            });
            level = &mut level[index].below;
        }
    }
    top
}

fn draw(lines: &mut Vec<String>, branches: &[Branch], indent: &str) {
    for (position, branch) in branches.iter().enumerate() {
        let last = position + 1 == branches.len();
        let (elbow, below) = if last {
            ("\u{2514}\u{2500} ", "   ")
        } else {
            ("\u{251c}\u{2500} ", "\u{2502}  ")
        };
        let mark = if branch.below.is_empty() { "" } else { "/" };
        lines.push(format!("{indent}{elbow}{}{mark}", branch.name));
        draw(lines, &branch.below, &format!("{indent}{below}"));
    }
}

fn stage(staging: &Path, destination: &Path, files: &[File]) -> Result<()> {
    fs::create_dir_all(staging)
        .with_context(|| format!("create the directory {}", staging.display()))?;

    for file in files {
        let path = staging.join(&file.path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create the directory {}", parent.display()))?;
        }
        fs::write(&path, &file.contents)
            .with_context(|| format!("write {}", file.path.display()))?;
    }

    // Not every platform renames onto an empty directory; `remove_dir` also fails if it is not empty.
    if destination.exists() {
        fs::remove_dir(destination)
            .with_context(|| format!("clear the directory {}", destination.display()))?;
    }

    fs::rename(staging, destination).with_context(|| {
        format!(
            "move the finished mod to {} from {}",
            destination.display(),
            staging.display()
        )
    })?;

    Ok(())
}
