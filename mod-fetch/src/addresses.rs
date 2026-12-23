use std::collections::HashMap;
use std::num::NonZeroUsize;

use ironlark_mod_files::ContentHash;

use crate::held::Held;
use crate::plan::{PlannedFile, PlannedVersion};
use crate::reading::Reading;
use crate::wire::READY;
use crate::wire::VersionHashes;
use crate::{
    AddressRequest, CallError, FetchError, FileAddress, FileAddresses, FileCode, FileToFetch,
    Platform, ReadAddress,
};

impl Reading<'_> {
    /// The file's address from the batch asked; when it has none, asks one batch for it and the next queued files.
    pub fn batch_address(&self, file: &FileToFetch) -> Result<ReadAddress, FetchError> {
        let mut book = self.book.held()?;
        if !book.contains_key(&file.hash) {
            let mut asked = vec![file.hash];
            for queued in self.queue.held()?.iter() {
                if asked.len() >= self.batch {
                    break;
                }
                if !book.contains_key(&queued.hash) {
                    asked.push(queued.hash);
                }
            }
            self.ask(&asked, &mut book)?;
        }
        Self::entry(&book, file)
    }

    /// A new address for one file whose address ended.
    pub fn fresh_address(&self, file: &FileToFetch) -> Result<ReadAddress, FetchError> {
        let mut book = self.book.held()?;
        self.ask(&[file.hash], &mut book)?;
        Self::entry(&book, file)
    }

    fn entry(
        book: &HashMap<ContentHash, FileCode>,
        file: &FileToFetch,
    ) -> Result<ReadAddress, FetchError> {
        match book.get(&file.hash) {
            Some(FileCode::Ready(address)) => Ok(address.clone()),
            Some(FileCode::Unavailable) => Err(FetchError::FileUnavailable { hash: file.hash }),
            None => Err(FetchError::AnswerMismatch),
        }
    }

    /// One call of the caller's addresses for `hashes`; an answer out of step with them is refused.
    fn ask(
        &self,
        hashes: &[ContentHash],
        book: &mut HashMap<ContentHash, FileCode>,
    ) -> Result<(), FetchError> {
        let answered = self
            .calls
            .addresses
            .addresses(hashes)
            .map_err(FetchError::Call)?;
        if answered.len() != hashes.len() {
            return Err(FetchError::AnswerMismatch);
        }
        for (hash, answer) in hashes.iter().zip(answered) {
            if answer.hash != *hash {
                return Err(FetchError::AnswerMismatch);
            }
            book.insert(*hash, answer.code);
        }
        Ok(())
    }
}

/// The platform's address request for a plan's files, grouped by the version that lists each.
pub struct PlanAddresses<'a> {
    platform: &'a dyn Platform,
    versions: &'a [PlannedVersion],
    listed_by: HashMap<ContentHash, usize>,
    batch: NonZeroUsize,
}

impl<'a> PlanAddresses<'a> {
    pub fn new(
        platform: &'a dyn Platform,
        versions: &'a [PlannedVersion],
        files: &[PlannedFile],
        batch: usize,
    ) -> Self {
        Self {
            platform,
            versions,
            listed_by: files.iter().map(|file| (file.hash, file.version)).collect(),
            batch: NonZeroUsize::new(batch).unwrap_or(NonZeroUsize::MIN),
        }
    }

    fn mismatch() -> CallError {
        CallError::Failed {
            cause: "the platform's answer does not match the request".to_string(),
        }
    }
}

impl FileAddresses for PlanAddresses<'_> {
    fn addresses(&self, hashes: &[ContentHash]) -> Result<Vec<FileAddress>, CallError> {
        let mut grouped: Vec<VersionHashes> = Vec::new();
        let mut slots: HashMap<usize, usize> = HashMap::new();
        for hash in hashes {
            let index = *self.listed_by.get(hash).ok_or_else(Self::mismatch)?;
            let planned = self.versions.get(index).ok_or_else(Self::mismatch)?;
            let slot = *slots.entry(index).or_insert_with(|| {
                grouped.push(VersionHashes {
                    mod_id: planned.mod_id.clone(),
                    version: planned.version.clone(),
                    hashes: Vec::new(),
                });
                grouped.len() - 1
            });
            if let Some(group) = grouped.get_mut(slot) {
                group.hashes.push(*hash);
            }
        }
        let request = AddressRequest { versions: grouped };
        let answer = self.platform.addresses(&request)?;
        if answer.versions.len() != request.versions.len() {
            return Err(Self::mismatch());
        }
        let mut codes: HashMap<ContentHash, FileCode> = HashMap::with_capacity(hashes.len());
        for (asked, answered) in request.versions.iter().zip(answer.versions) {
            let echoed = asked.mod_id == answered.mod_id && asked.version == answered.version;
            if !echoed || asked.hashes.len() != answered.files_to_fetch.len() {
                return Err(Self::mismatch());
            }
            for (hash, fetched) in asked.hashes.iter().zip(answered.files_to_fetch) {
                if fetched.hash != *hash {
                    return Err(Self::mismatch());
                }
                let code = match fetched.address {
                    Some(address) if fetched.code == READY => FileCode::Ready(address),
                    _ => FileCode::Unavailable,
                };
                codes.insert(*hash, code);
            }
        }
        hashes
            .iter()
            .map(|hash| {
                codes
                    .remove(hash)
                    .map(|code| FileAddress { hash: *hash, code })
                    .ok_or_else(Self::mismatch)
            })
            .collect()
    }

    fn hashes_per_request(&self) -> NonZeroUsize {
        self.batch
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::*;
    use crate::FetchError;
    use crate::stand_in::{Heard, Places, Published, StandIn, fetch, file};

    fn echo() -> Result<Published, Box<dyn Error>> {
        Published::new(
            "mirren:echo",
            "0.1.4",
            vec![
                file("mod.toml", "[mod]\n"),
                file("echo_server.wasm", "server"),
            ],
        )
    }

    #[test]
    fn an_ended_address_is_asked_again_for_that_hash_alone() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![echo()?]);
        let hash = ContentHash::of(b"server");
        stand_in.faults()?.end_first_address.insert(hash);
        fetch(&places, &stand_in, &["mirren:echo"], &Heard::default())?;
        let alone = stand_in.address_requests()?.iter().any(|request| {
            request.versions.len() == 1
                && request
                    .versions
                    .iter()
                    .all(|version| version.hashes == [hash])
        });
        assert!(alone);

        let places = Places::new()?;
        let stand_in = StandIn::new(vec![echo()?]);
        stand_in.faults()?.end_every_address.insert(hash);
        let outcome = fetch(&places, &stand_in, &["mirren:echo"], &Heard::default());
        assert!(matches!(outcome, Err(FetchError::AddressEnded { hash: ended }) if ended == hash));
        Ok(())
    }

    #[test]
    fn addresses_are_asked_in_batches_the_plan_names() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let mut all = vec![file("mod.toml", "[mod]\n")];
        all.extend(
            ["a", "b", "c", "d", "e"]
                .map(|name| file(Box::leak(format!("{name}.glb").into_boxed_str()), name)),
        );
        let stand_in = StandIn::batched(vec![Published::new("mirren:echo", "0.1.4", all)?], 2);
        fetch(&places, &stand_in, &["mirren:echo"], &Heard::default())?;
        let requests = stand_in.address_requests()?;
        assert!(requests.iter().all(|request| {
            request
                .versions
                .iter()
                .map(|version| version.hashes.len())
                .sum::<usize>()
                <= 2
        }));
        assert!(requests.len() >= 3);
        Ok(())
    }
}
