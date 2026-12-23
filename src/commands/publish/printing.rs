use std::collections::{BTreeMap, HashSet};

use super::hashing::Hashed;
use super::walk::{Cause, Walked};
use crate::output::Shown;
use crate::platform::FileToSend;
use crate::sizes::{Bytes, Count, Files};

const ENTRIES_MAX: usize = 12;
const COLUMNS: usize = 80;
const CONTINUATION: &str = "  ";

impl Hashed<'_> {
    /// `4 files, 341.3 KB; sending 1 file, 461 B (3 already stored)`.
    pub fn sending_line(&self, sending: &[FileToSend]) -> String {
        let sending_bytes: u64 = sending.iter().map(|file| file.size).sum();
        let stored = self.sources.len().saturating_sub(sending.len());
        format!(
            "{}, {}; sending {}, {} ({} already stored)",
            Files(self.list.files().len() as u64),
            Bytes(self.list.total_bytes()),
            Files(sending.len() as u64),
            Bytes(sending_bytes),
            Count(stored as u64)
        )
    }
}

impl Hashed<'_> {
    /// Prints `would send 4 files, 341.3 KB:` on standard error, then each listed file under it with its size and
    /// hash.
    pub fn print_listed(&self) {
        eprintln!(
            "would send {}, {}:",
            Files(self.list.files().len() as u64),
            Bytes(self.list.total_bytes())
        );
        for file in self.list.files() {
            eprintln!(
                "{CONTINUATION}{}  {}  {}",
                Shown(file.path.as_str()),
                Bytes(file.size),
                file.hash
            );
        }
    }
}

impl Walked {
    /// What was not sent, grouped by first path part, sorted and wrapped; nothing when all was sent.
    pub fn left_out_line(&self) -> Option<String> {
        if self.left_out.is_empty() {
            return None;
        }
        let holding_sent: HashSet<&str> = self
            .sent
            .iter()
            .filter_map(|file| file.path.as_str().split_once('/'))
            .map(|(folder, _)| folder)
            .collect();

        let mut folders: BTreeMap<&str, usize> = BTreeMap::new();
        let mut entries: Vec<String> = Vec::new();
        for entry in &self.left_out {
            let path = Shown(&entry.path);
            match entry.path.split_once('/') {
                Some((folder, _))
                    if !holding_sent.contains(folder) && entry.cause != Cause::NotReadable =>
                {
                    *folders.entry(folder).or_insert(0) += 1;
                }
                _ => entries.push(match entry.cause {
                    Cause::NoKind => path.to_string(),
                    Cause::Link => format!("{path} (link)"),
                    Cause::NameNotUtf8 => format!("{path} (name is not UTF-8)"),
                    Cause::NotReadable => format!("{path}/ (not readable)"),
                }),
            }
        }
        entries.extend(
            folders
                .into_iter()
                .map(|(folder, count)| format!("{}/ ({})", Shown(folder), Files(count as u64))),
        );
        entries.sort_unstable();
        if entries.len() > ENTRIES_MAX {
            let more = entries.len() - ENTRIES_MAX;
            entries.truncate(ENTRIES_MAX);
            entries.push(format!("and {} more", Count(more as u64)));
        }
        Some(Self::wrapped(&entries))
    }

    fn wrapped(entries: &[String]) -> String {
        let mut text = String::from("not sent:");
        let mut width = text.chars().count();
        let last = entries.len().saturating_sub(1);
        for (index, entry) in entries.iter().enumerate() {
            let comma = usize::from(index < last);
            let length = entry.chars().count() + comma;
            if width + 1 + length > COLUMNS && width > CONTINUATION.len() {
                text.push('\n');
                text.push_str(CONTINUATION);
                width = CONTINUATION.len();
            } else {
                text.push(' ');
                width += 1;
            }
            text.push_str(entry);
            if comma == 1 {
                text.push(',');
            }
            width += length;
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_wrap_at_eighty_columns_under_their_line() {
        let entries: Vec<String> = [
            ".cargo/ (1 file)",
            ".gitignore",
            "Cargo.lock",
            "Cargo.toml",
            "README.md",
            "client/ (6 files)",
            "protocol.proto",
            "server/ (6 files)",
            "target/ (2,118 files)",
        ]
        .map(str::to_string)
        .to_vec();
        assert_eq!(
            Walked::wrapped(&entries),
            "not sent: .cargo/ (1 file), .gitignore, Cargo.lock, Cargo.toml, README.md,\n  client/ (6 files), protocol.proto, server/ (6 files), target/ (2,118 files)"
        );
    }
}
