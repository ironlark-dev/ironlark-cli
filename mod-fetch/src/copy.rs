use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;

use ironlark_mod_files::Hasher;

use crate::buffer::STOP_CHECK_BYTES;
use crate::reading::{ReadEnd, Reading};
use crate::{CallError, FetchError, FileToFetch, ReadStart};

/// Cuts in a row a read may meet without gaining `GAIN_BYTES_MIN` before the store is taken as stopped.
pub const CUTS_IN_A_ROW_MAX: u32 = 3;

/// The bytes a cut read must have gained, or the rest of the file when less, to count as progress.
pub const GAIN_BYTES_MIN: u64 = 64 * 1024;

/// The partial file a read appends to, and its path for an error.
struct Target<'a> {
    file: &'a mut File,
    path: &'a Path,
}

enum CopyBreak {
    Cut,
    Fetch(FetchError),
}

impl Reading<'_> {
    /// Reads the rest of a file from `position`. A cut read is taken up again from where it stopped on the same
    /// address, a stop checked between attempts, until it is cut `CUTS_IN_A_ROW_MAX` times in a row without
    /// progress; an ended address is asked afresh for that file alone.
    pub fn read_into(
        &self,
        part: &mut File,
        part_path: &Path,
        file: &FileToFetch,
        hasher: &mut Hasher,
        position: &mut u64,
        buffer: &mut [u8],
    ) -> Result<ReadEnd, FetchError> {
        let reader = self.calls.reader;
        let mut address = self.batch_address(file)?;
        let mut fresh = false;
        let mut gained_on_address = false;
        let mut cuts = 0;
        loop {
            self.stop.check()?;
            let before = *position;
            let read = match reader.read(&address, before, file.size) {
                Ok(read) => read,
                Err(CallError::AddressEnded) if fresh && !gained_on_address => {
                    return Err(FetchError::AddressEnded { hash: file.hash });
                }
                Err(CallError::AddressEnded) => {
                    address = self.fresh_address(file)?;
                    fresh = true;
                    gained_on_address = false;
                    continue;
                }
                Err(CallError::Failed { .. }) => {
                    cuts += 1;
                    if cuts >= CUTS_IN_A_ROW_MAX {
                        return Err(FetchError::StoreStopped { hash: file.hash });
                    }
                    continue;
                }
                Err(other) => return Err(FetchError::Call(other)),
            };
            let started_right = match read.start {
                ReadStart::Whole => before == 0,
                ReadStart::From(byte) => byte == before,
            };
            if !started_right {
                return Err(FetchError::RangeIgnored { from: before });
            }
            let mut target = Target {
                file: part,
                path: part_path,
            };
            match self.copy(read.body, &mut target, hasher, position, file.size, buffer) {
                Ok(end) => return Ok(end),
                Err(CopyBreak::Fetch(error)) => return Err(error),
                Err(CopyBreak::Cut) => {
                    let gained = *position - before;
                    gained_on_address |= gained > 0;
                    if gained >= GAIN_BYTES_MIN.min(file.size - before) {
                        cuts = 0;
                    } else {
                        cuts += 1;
                    }
                    if cuts >= CUTS_IN_A_ROW_MAX {
                        return Err(FetchError::StoreStopped { hash: file.hash });
                    }
                }
            }
        }
    }

    /// Appends at most `size - position` bytes, hashing them as they are written; one byte more ends the read as past its size.
    fn copy(
        &self,
        mut body: Box<dyn Read + Send>,
        target: &mut Target<'_>,
        hasher: &mut Hasher,
        position: &mut u64,
        size: u64,
        buffer: &mut [u8],
    ) -> Result<ReadEnd, CopyBreak> {
        let mut since_check = 0;
        loop {
            let left = size - *position;
            if left == 0 {
                let mut probe = [0; 1];
                return match body.read(&mut probe) {
                    Ok(0) | Err(_) => Ok(ReadEnd::Complete),
                    Ok(_) => Ok(ReadEnd::PastSize),
                };
            }
            let room = usize::try_from(left).map_or(buffer.len(), |left| left.min(buffer.len()));
            let Some(window) = buffer.get_mut(..room) else {
                return Ok(ReadEnd::Complete);
            };
            let count = match body.read(window) {
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(_) | Ok(0) => return Err(CopyBreak::Cut),
                Ok(count) => count,
            };
            let Some(piece) = window.get(..count) else {
                return Ok(ReadEnd::Complete);
            };
            target.file.write_all(piece).map_err(|cause| {
                CopyBreak::Fetch(FetchError::Io {
                    path: target.path.to_path_buf(),
                    cause,
                })
            })?;
            hasher.update(piece);
            *position += count as u64;
            self.advance(count as u64);
            since_check += count;
            if since_check >= STOP_CHECK_BYTES {
                since_check = 0;
                self.stop.check().map_err(CopyBreak::Fetch)?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;

    use ironlark_mod_files::ContentHash;

    use super::*;
    use crate::FetchEvent;
    use crate::stand_in::{
        Cut, Heard, IgnoredRange, Places, Published, StandIn, expected, fetch, file, laid,
    };

    const LONG: &str = "a server that is long enough to cut";

    fn echo(server: &str) -> Result<Published, Box<dyn Error>> {
        Published::new(
            "mirren:echo",
            "0.1.4",
            vec![
                file("mod.toml", "[mod]\n"),
                file("echo_server.wasm", server),
            ],
        )
    }

    fn partial(places: &Places, hash: &ContentHash, bytes: &str) -> Result<(), Box<dyn Error>> {
        let part = places.cache()?.part(hash);
        if let Some(shard) = part.parent() {
            fs::create_dir_all(shard)?;
        }
        fs::write(&part, bytes)?;
        Ok(())
    }

    /// The address requests that asked for `hash`.
    fn asked_for(stand_in: &StandIn, hash: &ContentHash) -> Result<usize, FetchError> {
        Ok(stand_in
            .address_requests()?
            .iter()
            .filter(|request| {
                request
                    .versions
                    .iter()
                    .any(|version| version.hashes.contains(hash))
            })
            .count())
    }

    #[test]
    fn a_partial_file_resumes_from_its_length_and_proves() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let published = echo(LONG)?;
        let stand_in = StandIn::new(vec![published.clone()]);
        let hash = ContentHash::of(LONG.as_bytes());
        partial(&places, &hash, "a server that is")?;
        let heard = Heard::default();
        fetch(&places, &stand_in, &["mirren:echo"], &heard)?;
        assert!(
            stand_in
                .reads_of(&hash)?
                .iter()
                .any(|read| read.from == 16 && read.size == LONG.len() as u64)
        );
        assert!(heard.events()?.contains(&FetchEvent::Resuming {
            files: 1,
            bytes: 16
        }));
        assert_eq!(
            laid(&places.in_workshop("mirren:echo"))?,
            expected(&published)
        );
        Ok(())
    }

    #[test]
    fn a_store_that_ignores_a_range_is_refused() -> Result<(), Box<dyn Error>> {
        for ignored in [IgnoredRange::Whole, IgnoredRange::Elsewhere] {
            let places = Places::new()?;
            let stand_in = StandIn::new(vec![echo(LONG)?]);
            partial(&places, &ContentHash::of(LONG.as_bytes()), "a server")?;
            stand_in.faults()?.ignored_range = Some(ignored);
            let outcome = fetch(&places, &stand_in, &["mirren:echo"], &Heard::default());
            assert!(
                matches!(outcome, Err(FetchError::RangeIgnored { from: 0 | 8 })),
                "{outcome:?}"
            );
            assert!(!places.in_workshop("mirren:echo").exists());
        }
        Ok(())
    }

    #[test]
    fn an_endless_body_stops_one_byte_past_the_size_and_is_refused_after_one_refetch()
    -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![echo("server")?]);
        let hash = ContentHash::of(b"server");
        stand_in.faults()?.endless.insert(hash);
        let outcome = fetch(&places, &stand_in, &["mirren:echo"], &Heard::default());
        assert!(
            matches!(outcome, Err(FetchError::FileDiffers { hash: refused }) if refused == hash)
        );
        assert_eq!(stand_in.reads_of(&hash)?.len(), 2);
        assert!(!places.cache()?.blob_path(&hash).exists());
        assert!(!places.in_workshop("mirren:echo").exists());
        Ok(())
    }

    #[test]
    fn a_partial_file_at_or_past_its_size_is_truncated_and_read_whole() -> Result<(), Box<dyn Error>>
    {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![echo("server")?]);
        let hash = ContentHash::of(b"server");
        partial(&places, &hash, "far too many bytes")?;
        fetch(&places, &stand_in, &["mirren:echo"], &Heard::default())?;
        assert!(stand_in.reads_of(&hash)?.iter().any(|read| read.from == 0));
        Ok(())
    }

    #[test]
    fn wrong_bytes_are_refetched_once_and_refused_the_second_time() -> Result<(), Box<dyn Error>> {
        let published = echo("server")?;
        let hash = ContentHash::of(b"server");
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![published.clone()]);
        stand_in.faults()?.wrong_bytes.insert(hash, 1);
        fetch(&places, &stand_in, &["mirren:echo"], &Heard::default())?;
        assert_eq!(
            laid(&places.in_workshop("mirren:echo"))?,
            expected(&published)
        );

        let places = Places::new()?;
        let stand_in = StandIn::new(vec![published]);
        stand_in.faults()?.wrong_bytes.insert(hash, 2);
        let outcome = fetch(&places, &stand_in, &["mirren:echo"], &Heard::default());
        assert!(
            matches!(outcome, Err(FetchError::FileDiffers { .. })),
            "{outcome:?}"
        );
        assert!(!places.in_workshop("mirren:echo").exists());
        Ok(())
    }

    #[test]
    fn a_cut_read_is_taken_up_from_where_it_stopped_on_the_same_address()
    -> Result<(), Box<dyn Error>> {
        let big = "z".repeat(3 * 1024 * 1024);
        let places = Places::new()?;
        let published = echo(&big)?;
        let stand_in = StandIn::new(vec![published.clone()]);
        let hash = ContentHash::of(big.as_bytes());
        stand_in.faults()?.cuts.insert(
            hash,
            Cut {
                after: 1024 * 1024,
                times: 2,
            },
        );
        fetch(&places, &stand_in, &["mirren:echo"], &Heard::default())?;
        let froms: Vec<u64> = stand_in
            .reads_of(&hash)?
            .iter()
            .map(|read| read.from)
            .collect();
        assert_eq!(froms, [0, 1024 * 1024, 2 * 1024 * 1024]);
        assert_eq!(
            asked_for(&stand_in, &hash)?,
            1,
            "a cut read asked a new address"
        );
        assert_eq!(
            laid(&places.in_workshop("mirren:echo"))?,
            expected(&published)
        );
        Ok(())
    }

    #[test]
    fn a_store_that_drips_a_byte_a_read_is_taken_as_stopped_after_a_few_cuts()
    -> Result<(), Box<dyn Error>> {
        let big = "d".repeat(1024 * 1024);
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![echo(&big)?]);
        let hash = ContentHash::of(big.as_bytes());
        stand_in.faults()?.cuts.insert(
            hash,
            Cut {
                after: 1,
                times: usize::MAX,
            },
        );
        let outcome = fetch(&places, &stand_in, &["mirren:echo"], &Heard::default());
        assert!(
            matches!(outcome, Err(FetchError::StoreStopped { hash: stopped }) if stopped == hash),
            "{outcome:?}"
        );
        assert_eq!(stand_in.reads_of(&hash)?.len(), CUTS_IN_A_ROW_MAX as usize);
        assert_eq!(asked_for(&stand_in, &hash)?, 1);
        let held = fs::metadata(places.cache()?.part(&hash))?.len();
        assert_eq!(
            held,
            u64::from(CUTS_IN_A_ROW_MAX),
            "the bytes that came are kept for the next run"
        );
        Ok(())
    }
}
