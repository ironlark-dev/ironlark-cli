use std::collections::{BTreeSet, HashMap, VecDeque};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Instant;

use ironlark_mod_files::{ContentHash, Hasher};

use crate::addresses::PlanAddresses;
use crate::blob::BlobCheck;
use crate::buffer::BUFFER_BYTES;
use crate::durable::DurablePath;
use crate::held::Held;
use crate::proven::{BlobStamp, ProvenBlob, ProvenRecord};
use crate::{
    Cache, FetchError, FetchEvent, FetchOptions, FetchPlan, FileCalls, FileCode, FileToFetch, Stop,
};

#[derive(Clone, Copy)]
enum Attempt {
    First,
    Refetch,
}

/// How a read of the rest of a file ended: every byte arrived, or the body went on past the file's size.
pub enum ReadEnd {
    Complete,
    PastSize,
}

impl FetchPlan<'_> {
    /// Reads every file the plan's versions list and the cache lacks, through the platform's address request, then
    /// records the versions' use.
    pub(crate) fn fetch_lacking(&self, stop: &Stop) -> Result<(), FetchError> {
        let fetcher = self.fetcher();
        let calls = fetcher.calls();
        let files = self.files();
        let addresses = PlanAddresses::new(calls.platform, self.versions(), &files, self.batch());
        let parts = FileCalls {
            addresses: &addresses,
            reader: calls.reader,
            events: calls.events,
        };
        let wanted: Vec<FileToFetch> = files
            .iter()
            .map(|file| FileToFetch {
                hash: file.hash,
                size: file.size,
            })
            .collect();
        fetcher
            .cache()
            .read_lacking(parts, &wanted, fetcher.options(), stop)?;
        self.record_use()
    }
}

impl Cache {
    /// Fetches files by hash from the addresses the caller supplies, with every rule of a version's files: each
    /// partial file locked through its proof and rename, resumed from its length, proven by its hash.
    ///
    /// # Errors
    /// `SameHashTwoSizes` for one hash asked with two sizes, `FileUnavailable` for a hash the addresses answer
    /// unavailable, `Stopped` on a stop, else as `FetchPlan::fetch_to_cache`.
    pub fn fetch_files(
        &self,
        calls: FileCalls<'_>,
        files: &[FileToFetch],
        options: FetchOptions,
        stop: &Stop,
    ) -> Result<(), FetchError> {
        let mut sizes: HashMap<ContentHash, u64> = HashMap::with_capacity(files.len());
        let mut distinct: Vec<FileToFetch> = Vec::with_capacity(files.len());
        for file in files {
            match sizes.insert(file.hash, file.size) {
                None => distinct.push(*file),
                Some(size) if size == file.size => {}
                Some(_) => return Err(FetchError::SameHashTwoSizes { hash: file.hash }),
            }
        }
        self.read_lacking(calls, &distinct, options, stop)
    }

    /// Reads every file of `files` the cache lacks, `files_at_once` at a time, then syncs each folder a blob was
    /// stored in and merges the proofs.
    fn read_lacking(
        &self,
        calls: FileCalls<'_>,
        files: &[FileToFetch],
        options: FetchOptions,
        stop: &Stop,
    ) -> Result<(), FetchError> {
        let cache = self;
        let record = ProvenRecord::read(cache);
        let mut proven = Vec::new();
        let mut deleted = Vec::new();
        let mut lacking = VecDeque::new();
        let mut here: u64 = 0;
        let mut buffer = vec![0; BUFFER_BYTES];
        let looked_at: u64 = files.iter().map(|file| file.size).sum();
        calls.events.report(FetchEvent::Proving {
            files: files.len() as u64,
            bytes: looked_at,
        });
        let mut looked: u64 = 0;
        let mut reported = Instant::now();
        for file in files {
            stop.check()?;
            let check = cache.check_blob(&record, &file.hash, file.size, &mut buffer, stop)?;
            looked += file.size;
            if reported.elapsed() >= options.progress_every {
                reported = Instant::now();
                calls.events.report(FetchEvent::Progress {
                    done: looked,
                    total: looked_at,
                });
            }
            match check {
                BlobCheck::Proven => here += 1,
                BlobCheck::ProvenNow(blob) => {
                    here += 1;
                    proven.push(blob);
                }
                BlobCheck::Absent => lacking.push_back(*file),
                BlobCheck::Deleted => {
                    deleted.push(file.hash);
                    lacking.push_back(*file);
                }
            }
        }
        drop(buffer);
        let total: u64 = lacking.iter().map(|file| file.size).sum();
        calls.events.report(FetchEvent::Fetching {
            files: lacking.len() as u64,
            bytes: total,
            already_here: here,
        });
        let reading = Reading {
            cache,
            calls,
            options,
            batch: calls.addresses.hashes_per_request().get(),
            stop,
            queue: Mutex::new(lacking),
            book: Mutex::new(HashMap::new()),
            done: AtomicU64::new(0),
            total,
            last_progress: Mutex::new(Instant::now()),
            proven: Mutex::new(proven),
            shards: Mutex::new(BTreeSet::new()),
        };
        reading.report_resuming();
        let readers = options.files_at_once.get().min(reading.queued().max(1));
        let outcome = thread::scope(|scope| {
            let workers: Vec<_> = (0..readers)
                .map(|_| scope.spawn(|| reading.worker()))
                .collect();
            workers.into_iter().try_for_each(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|_| Err(FetchError::poisoned()))
            })
        });
        let shards = reading
            .shards
            .into_inner()
            .map_err(|_| FetchError::poisoned())?;
        shards
            .iter()
            .try_for_each(|shard| DurablePath::new(shard).sync_as_folder())?;
        let proven = reading
            .proven
            .into_inner()
            .map_err(|_| FetchError::poisoned())?;
        ProvenRecord::merge(cache, &proven, &deleted)?;
        outcome
    }
}

/// The read workers' shared state: the queue of files, the address book, the progress, and what they proved.
pub struct Reading<'p> {
    pub cache: &'p Cache,
    pub calls: FileCalls<'p>,
    options: FetchOptions,
    pub batch: usize,
    pub stop: &'p Stop,
    pub queue: Mutex<VecDeque<FileToFetch>>,
    pub book: Mutex<HashMap<ContentHash, FileCode>>,
    done: AtomicU64,
    total: u64,
    last_progress: Mutex<Instant>,
    proven: Mutex<Vec<ProvenBlob>>,
    shards: Mutex<BTreeSet<PathBuf>>,
}

impl Reading<'_> {
    /// Partial files the queue will take up from their length, and the bytes they hold.
    fn report_resuming(&self) {
        let cache = self.cache;
        let mut files = 0;
        let mut bytes = 0;
        if let Ok(queue) = self.queue.lock() {
            for file in queue.iter() {
                let length =
                    fs::metadata(cache.part(&file.hash)).map_or(0, |metadata| metadata.len());
                if length > 0 && length < file.size {
                    files += 1;
                    bytes += length;
                }
            }
        }
        if files > 0 {
            self.calls
                .events
                .report(FetchEvent::Resuming { files, bytes });
        }
    }

    fn queued(&self) -> usize {
        self.queue.lock().map_or(0, |queue| queue.len())
    }

    fn worker(&self) -> Result<(), FetchError> {
        let mut buffer = vec![0; BUFFER_BYTES];
        loop {
            let next = self.queue.held()?.pop_front();
            let Some(file) = next else {
                return Ok(());
            };
            if let Err(error) = self.fetch_one(&file, &mut buffer) {
                if let Ok(mut queue) = self.queue.lock() {
                    queue.clear();
                }
                return Err(error);
            }
        }
    }

    /// One file under its partial file's lock, held from the first byte to the rename after its proof.
    fn fetch_one(&self, file: &FileToFetch, buffer: &mut [u8]) -> Result<(), FetchError> {
        self.stop.check()?;
        let cache = self.cache;
        let blob = cache.blob_path(&file.hash);
        if blob.is_file() {
            return Ok(());
        }
        let part_path = cache.part(&file.hash);
        let mut part = Cache::take_part(&part_path)?;
        if blob.is_file() {
            return Cache::drop_unused_part(&part_path, &part);
        }
        let mut position = part.metadata().map_err(FetchError::io(&part_path))?.len();
        if position >= file.size {
            part.set_len(0).map_err(FetchError::io(&part_path))?;
            position = 0;
        }
        let mut hasher = Hasher::new();
        position = Self::hash_prefix(&mut part, position, &mut hasher, buffer)
            .map_err(FetchError::io(&part_path))?;
        self.advance(position);
        let mut attempt = Attempt::First;
        loop {
            let end = if position == file.size {
                ReadEnd::Complete
            } else {
                self.read_into(
                    &mut part,
                    &part_path,
                    file,
                    &mut hasher,
                    &mut position,
                    buffer,
                )?
            };
            if matches!(end, ReadEnd::Complete) && hasher.finish() == file.hash {
                return self.publish(part, &part_path, file, &blob);
            }
            part.set_len(0)
                .and_then(|()| part.rewind())
                .map_err(FetchError::io(&part_path))?;
            hasher = Hasher::new();
            position = 0;
            match attempt {
                Attempt::First => attempt = Attempt::Refetch,
                Attempt::Refetch => return Err(FetchError::FileDiffers { hash: file.hash }),
            }
        }
    }

    /// Hashes the bytes a partial file already holds, from the same handle; the length it hashed is where the read resumes.
    fn hash_prefix(
        part: &mut File,
        length: u64,
        hasher: &mut Hasher,
        buffer: &mut [u8],
    ) -> io::Result<u64> {
        part.seek(SeekFrom::Start(0))?;
        let mut held = 0;
        let mut prefix = part.take(length);
        loop {
            let count = match prefix.read(buffer) {
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                counted => counted?,
            };
            let Some(piece) = buffer.get(..count).filter(|piece| !piece.is_empty()) else {
                return Ok(held);
            };
            hasher.update(piece);
            held += piece.len() as u64;
        }
    }

    /// Syncs the proven bytes and renames them under their hash; the folder is synced once, after every read.
    fn publish(
        &self,
        part: File,
        part_path: &Path,
        file: &FileToFetch,
        blob: &Path,
    ) -> Result<(), FetchError> {
        DurablePath::new(part_path).sync_file(&part)?;
        let metadata = part.metadata().map_err(FetchError::io(part_path))?;
        fs::rename(part_path, blob).map_err(FetchError::io(blob))?;
        if let Some(shard) = blob.parent() {
            self.shards.held()?.insert(shard.to_path_buf());
        }
        if let Some(proof) = BlobStamp::of(&metadata) {
            self.proven.held()?.push(ProvenBlob {
                hash: file.hash,
                proof,
            });
        }
        drop(part);
        Ok(())
    }

    /// Counts bytes read and reports `Progress` at most once per `progress_every`.
    pub fn advance(&self, bytes: u64) {
        let done = self.done.fetch_add(bytes, Ordering::Relaxed) + bytes;
        let every = self.options.progress_every;
        let Ok(mut last) = self.last_progress.lock() else {
            return;
        };
        if last.elapsed() >= every {
            *last = Instant::now();
            drop(last);
            self.calls.events.report(FetchEvent::Progress {
                done,
                total: self.total,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::time::Duration;

    use super::*;
    use crate::stand_in::{
        Heard, Places, Published, StandIn, StopAfter, expected, fetch, fetch_with, file, laid,
        options,
    };
    use crate::{Calls, ContentFolder, FetchOptions, LayFile, Wanted};

    fn echo(number: &str, server: &str) -> Result<Published, Box<dyn Error>> {
        Published::new(
            "mirren:echo",
            number,
            vec![
                file("mod.toml", &format!("[mod]\nversion = \"{number}\"\n")),
                file("echo_server.wasm", server),
                file("models/door.glb", "door"),
                file("models/copy.glb", "door"),
            ],
        )
    }

    #[test]
    fn a_cold_fetch_places_every_file_and_a_second_reads_nothing() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let published = echo("0.1.4", "server")?;
        let stand_in = StandIn::new(vec![published.clone()]);
        let heard = Heard::default();
        assert_eq!(
            fetch(&places, &stand_in, &["mirren:echo"], &heard)?.placed_now,
            1
        );
        assert_eq!(
            laid(&places.in_workshop("mirren:echo"))?,
            expected(&published)
        );
        assert_eq!(stand_in.file_reads()?, 3);
        assert!(heard.events()?.contains(&FetchEvent::Fetching {
            files: 3,
            bytes: 4 + 6 + 24,
            already_here: 0
        }));

        assert_eq!(
            fetch(&places, &stand_in, &["mirren:echo"], &Heard::default())?.placed_now,
            0
        );
        assert_eq!(stand_in.file_reads()?, 3, "a second fetch read a file");
        assert_eq!(stand_in.reads()?.len(), 4, "a cached list was read again");
        Ok(())
    }

    #[test]
    fn each_folder_a_blob_was_stored_in_is_synced_once_after_the_reads()
    -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![echo("0.1.4", "server")?]);
        fetch(&places, &stand_in, &["mirren:echo"], &Heard::default())?;
        let blobs = places.cache.join("blobs");
        let synced = places.synced()?;
        let shards: Vec<_> = synced
            .iter()
            .filter(|path| path.parent() == Some(blobs.as_path()))
            .collect();
        let distinct: BTreeSet<_> = shards.iter().collect();
        assert_eq!(
            shards.len(),
            distinct.len(),
            "a shard folder was synced twice"
        );
        assert_ne!(shards.len(), 0);
        Ok(())
    }

    #[test]
    fn one_changed_file_reads_one_file() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![echo("0.1.4", "server")?]);
        fetch(&places, &stand_in, &["mirren:echo"], &Heard::default())?;
        let second = echo("0.1.6", "server, changed")?;
        stand_in.published.held()?.push(second.clone());
        let before = stand_in.file_reads()?;
        fetch(
            &places,
            &stand_in,
            &["mirren:echo@0.1.6"],
            &Heard::default(),
        )?;
        assert_eq!(
            stand_in.file_reads()? - before,
            2,
            "mod.toml and the server file"
        );
        assert_eq!(laid(&places.in_workshop("mirren:echo"))?, expected(&second));
        Ok(())
    }

    #[test]
    fn a_plan_whose_lists_are_cached_moves_no_byte() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![echo("0.1.4", "server")?]);
        fetch(&places, &stand_in, &["mirren:echo"], &Heard::default())?;
        let reads = stand_in.reads()?.len();
        let cache = places.cache()?;
        let heard = Heard::default();
        let calls = Calls {
            platform: &stand_in,
            reader: &stand_in,
            events: &heard,
        };
        cache
            .fetcher(calls, options())
            .plan(&[Wanted::parse("mirren:echo")?])?;
        assert_eq!(stand_in.reads()?.len(), reads);
        Ok(())
    }

    #[test]
    fn a_stop_during_a_read_leaves_a_partial_file_the_next_run_resumes()
    -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let big = "x".repeat(3 * 1024 * 1024);
        let published = Published::new(
            "mirren:echo",
            "0.1.4",
            vec![file("mod.toml", "[mod]\n"), file("map.glb", &big)],
        )?;
        let stand_in = StandIn::new(vec![published.clone()]);
        let hash = ContentHash::of(big.as_bytes());
        let stop = Stop::new();
        stand_in.faults()?.stop_after = Some(StopAfter {
            hash,
            after: 1024 * 1024 + 1,
            stop: stop.clone(),
        });
        let outcome = fetch_with(
            &places,
            &stand_in,
            &["mirren:echo"],
            &Heard::default(),
            options(),
            &stop,
        );
        assert!(matches!(outcome, Err(FetchError::Stopped)), "{outcome:?}");
        let held = fs::metadata(places.cache()?.part(&hash))?.len();
        assert!(held > 0 && held < big.len() as u64, "{held}");
        fetch(&places, &stand_in, &["mirren:echo"], &Heard::default())?;
        assert!(
            stand_in
                .reads_of(&hash)?
                .iter()
                .any(|read| read.from == held)
        );
        assert_eq!(
            laid(&places.in_workshop("mirren:echo"))?,
            expected(&published)
        );
        Ok(())
    }

    #[test]
    fn two_fetches_needing_one_hash_read_it_once_and_both_use_the_blob()
    -> Result<(), Box<dyn Error>> {
        let first = Places::new()?;
        let second_folder = first.folder.with_file_name("second");
        let stand_in = StandIn::new(vec![echo("0.1.4", "a slow server body")?]);
        let hash = ContentHash::of(b"a slow server body");
        stand_in.faults()?.slow.insert(hash);
        let outcomes = thread::scope(|scope| {
            let one = scope
                .spawn(|| fetch(&first, &stand_in, &["mirren:echo"], &Heard::default()).map(drop));
            let two = scope.spawn(|| {
                let cache = first.cache()?;
                let heard = Heard::default();
                let folder = ContentFolder::open(&second_folder, &cache, &heard)?;
                let calls = Calls {
                    platform: &stand_in,
                    reader: &stand_in,
                    events: &heard,
                };
                let fetcher = cache.fetcher(calls, options());
                let plan = fetcher.plan_into(&folder, &[Wanted::parse("mirren:echo")?])?;
                plan.fetch_to_cache(&Stop::new())?;
                plan.place_into(&folder, LayFile::Copy, &Stop::new())
                    .map(drop)
            });
            [one.join(), two.join()]
        });
        for outcome in outcomes {
            assert!(matches!(outcome, Ok(Ok(()))), "{outcome:?}");
        }
        assert_eq!(stand_in.reads_of(&hash)?.len(), 1);
        assert_eq!(
            fs::read(first.cache()?.blob_path(&hash))?,
            b"a slow server body"
        );
        Ok(())
    }

    #[test]
    fn progress_is_reported_no_more_often_than_asked() -> Result<(), Box<dyn Error>> {
        let big = "y".repeat(4 * 1024 * 1024);
        let stand_in = StandIn::new(vec![Published::new(
            "mirren:echo",
            "0.1.4",
            vec![file("mod.toml", "[mod]\n"), file("map.glb", &big)],
        )?]);
        let progress_with = |every: Duration| -> Result<usize, Box<dyn Error>> {
            let places = Places::new()?;
            let heard = Heard::default();
            let options = FetchOptions {
                progress_every: every,
                ..options()
            };
            fetch_with(
                &places,
                &stand_in,
                &["mirren:echo"],
                &heard,
                options,
                &Stop::new(),
            )?;
            Ok(heard
                .events()?
                .iter()
                .filter(|event| matches!(event, FetchEvent::Progress { .. }))
                .count())
        };
        assert_eq!(progress_with(Duration::from_secs(3600))?, 0);
        assert!(progress_with(Duration::ZERO)? > 0);
        Ok(())
    }
}

#[cfg(test)]
mod build_tests {
    use std::error::Error;

    use super::*;
    use crate::stand_in::{Heard, Places, Published, StandIn, StopAfter, fetch, file, options};

    fn calls<'a>(stand_in: &'a StandIn, heard: &'a Heard) -> FileCalls<'a> {
        FileCalls {
            addresses: stand_in,
            reader: stand_in,
            events: heard,
        }
    }

    #[test]
    fn build_files_are_fetched_by_hash_in_the_batches_the_addresses_take()
    -> Result<(), Box<dyn Error>> {
        let names = ["a", "b", "c", "d", "e"];
        let build = Published::new(
            "ironlark:build",
            "1.0.0",
            names
                .iter()
                .map(|name| file(Box::leak(format!("{name}.bin").into_boxed_str()), name))
                .collect(),
        )?;
        let stand_in = StandIn::batched(vec![build], 2);
        let places = Places::new()?;
        let files: Vec<FileToFetch> = names
            .iter()
            .map(|name| FileToFetch {
                hash: ContentHash::of(name.as_bytes()),
                size: 1,
            })
            .collect();
        let cache = places.cache()?;
        cache.fetch_files(
            calls(&stand_in, &Heard::default()),
            &files,
            options(),
            &Stop::new(),
        )?;
        for one in &files {
            assert_eq!(fs::read(cache.blob_path(&one.hash))?.len(), 1);
        }
        let asked = stand_in.file_address_calls.held()?.clone();
        assert!(asked.iter().all(|hashes| hashes.len() <= 2), "{asked:?}");
        assert!(asked.len() >= 3);
        Ok(())
    }

    #[test]
    fn a_build_file_and_a_mod_file_of_one_hash_are_read_once() -> Result<(), Box<dyn Error>> {
        let body = "a slow file both need";
        let stand_in = StandIn::new(vec![Published::new(
            "mirren:echo",
            "0.1.4",
            vec![file("mod.toml", "[mod]\n"), file("both.bin", body)],
        )?]);
        let hash = ContentHash::of(body.as_bytes());
        stand_in.faults()?.slow.insert(hash);
        let places = Places::new()?;
        let outcomes = thread::scope(|scope| {
            let build = scope.spawn(|| {
                let cache = places.cache()?;
                let wanted = [FileToFetch {
                    hash,
                    size: body.len() as u64,
                }];
                cache.fetch_files(
                    calls(&stand_in, &Heard::default()),
                    &wanted,
                    options(),
                    &Stop::new(),
                )
            });
            let mod_fetch = scope
                .spawn(|| fetch(&places, &stand_in, &["mirren:echo"], &Heard::default()).map(drop));
            [build.join(), mod_fetch.join()]
        });
        for outcome in outcomes {
            assert!(matches!(outcome, Ok(Ok(()))), "{outcome:?}");
        }
        assert_eq!(stand_in.reads_of(&hash)?.len(), 1);
        Ok(())
    }

    fn build(names: &[&'static str]) -> Result<Published, Box<dyn Error>> {
        Published::new(
            "ironlark:build",
            "1.0.0",
            names.iter().map(|name| file(name, name)).collect(),
        )
    }

    fn wanted(body: &str) -> FileToFetch {
        FileToFetch {
            hash: ContentHash::of(body.as_bytes()),
            size: body.len() as u64,
        }
    }

    #[test]
    fn a_build_file_the_addresses_answer_unavailable_is_named() -> Result<(), Box<dyn Error>> {
        let stand_in = StandIn::new(vec![build(&["a.bin"])?]);
        let places = Places::new()?;
        let missing = wanted("not in the build");
        let outcome = places.cache()?.fetch_files(
            calls(&stand_in, &Heard::default()),
            &[wanted("a.bin"), missing],
            options(),
            &Stop::new(),
        );
        assert!(
            matches!(outcome, Err(FetchError::FileUnavailable { hash }) if hash == missing.hash),
            "{outcome:?}"
        );
        Ok(())
    }

    #[test]
    fn one_hash_asked_with_two_sizes_fetches_nothing() -> Result<(), Box<dyn Error>> {
        let stand_in = StandIn::new(vec![build(&["a.bin"])?]);
        let places = Places::new()?;
        let one = wanted("a.bin");
        let wrong = FileToFetch {
            size: one.size + 1,
            ..one
        };
        let outcome = places.cache()?.fetch_files(
            calls(&stand_in, &Heard::default()),
            &[one, wrong],
            options(),
            &Stop::new(),
        );
        assert!(
            matches!(outcome, Err(FetchError::SameHashTwoSizes { hash }) if hash == one.hash),
            "{outcome:?}"
        );
        assert_eq!(stand_in.file_reads()?, 0);
        Ok(())
    }

    #[test]
    fn a_build_fetch_stopped_mid_file_resumes_and_wrong_bytes_are_read_again()
    -> Result<(), Box<dyn Error>> {
        let big = "y".repeat(3 * 1024 * 1024);
        let stand_in = StandIn::new(vec![Published::new(
            "ironlark:build",
            "1.0.0",
            vec![file("big.bin", &big), file("b.bin", "b.bin")],
        )?]);
        let places = Places::new()?;
        let file = wanted(&big);
        let stop = Stop::new();
        stand_in.faults()?.stop_after = Some(StopAfter {
            hash: file.hash,
            after: 1024 * 1024 + 1,
            stop: stop.clone(),
        });
        let heard = Heard::default();
        let outcome =
            places
                .cache()?
                .fetch_files(calls(&stand_in, &heard), &[file], options(), &stop);
        assert!(matches!(outcome, Err(FetchError::Stopped)), "{outcome:?}");
        assert!(
            heard
                .events()?
                .iter()
                .any(|event| matches!(event, FetchEvent::Proving { files: 1, .. }))
        );
        let held = fs::metadata(places.cache()?.part(&file.hash))?.len();
        assert!(held > 0 && held < file.size, "{held}");
        let other = wanted("b.bin");
        stand_in.faults()?.wrong_bytes.insert(other.hash, 1);
        let cache = places.cache()?;
        cache.fetch_files(
            calls(&stand_in, &Heard::default()),
            &[file, other],
            options(),
            &Stop::new(),
        )?;
        assert!(
            stand_in
                .reads_of(&file.hash)?
                .iter()
                .any(|read| read.from == held)
        );
        assert_eq!(stand_in.reads_of(&other.hash)?.len(), 2);
        assert_eq!(fs::read(cache.blob_path(&file.hash))?.len(), big.len());
        Ok(())
    }

    #[test]
    fn a_proven_blob_is_lent_with_the_cache_and_a_changed_one_is_not_cached()
    -> Result<(), Box<dyn Error>> {
        let stand_in = StandIn::new(vec![build(&["a.bin", "b.bin"])?]);
        let places = Places::new()?;
        let cache = places.cache()?;
        let [one, two] = [wanted("a.bin"), wanted("b.bin")];
        cache.fetch_files(
            calls(&stand_in, &Heard::default()),
            &[one, two],
            options(),
            &Stop::new(),
        )?;
        fs::write(cache.blob_path(&two.hash), "B.bin")?;
        std::fs::File::options()
            .write(true)
            .open(cache.blob_path(&two.hash))?
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1))?;
        let blobs = cache.proven_blobs(&[one, two], &Stop::new())?;
        let [crate::CachedBlob::Proven(at), crate::CachedBlob::NotCached] = blobs.as_slice() else {
            return Err(format!("{blobs:?}").into());
        };
        assert_eq!(fs::read(at.path())?, b"a.bin");
        assert!(!cache.blob_path(&two.hash).exists());
        Ok(())
    }
}
