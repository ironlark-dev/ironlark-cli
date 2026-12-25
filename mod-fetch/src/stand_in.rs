use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::fs;
use std::io::{self, Cursor, Read};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use ironlark_mod_files::{ContentHash, FileList, ListedFile, ModPath};
use tempfile::TempDir;

use crate::held::Held;
use crate::placing::PlaceStep;
use crate::removing::RemoveStep;
use crate::settle::SettleStep;
use crate::wire::{AnsweredFile, AnsweredItem, AnsweredNeed, VersionAddresses};
use crate::{
    AddressAnswer, AddressRead, AddressReader, AddressRequest, Cache, CallError, Calls,
    ContentFolder, ContentKind, FetchError, FetchEvent, FetchEvents, FetchOptions, FileAddress,
    FileAddresses, FileCode, LayFile, ModId, PlaceOutcome, PlanAnswer, PlanRequest, Platform,
    ReadAddress, ReadStart, Stop, Wanted,
};

/// Every path the crate synced, in order, across every test; each test reads the paths under its own folder.
pub static SYNCED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// The child process of a kill test halts at this step, named as `Debug` writes it.
pub const HALT_AT: &str = "IRONLARK_FETCH_TEST_HALT_AT";

/// The file a halted child writes once it reached its step.
pub const HALTED: &str = "IRONLARK_FETCH_TEST_HALTED";

thread_local! {
    pub static CRASH_AT: Cell<Option<CrashPoint>> = const { Cell::new(None) };
}

/// A step of a place or a settle where a test stops the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashPoint {
    Place(PlaceStep),
    Remove(RemoveStep),
    Settle(SettleStep),
}

impl CrashPoint {
    /// Panics when this thread's test stops here; halts for ever when this process is a kill test's child stopping here.
    pub fn reached(self) {
        CRASH_AT.with(|crash| {
            assert!(crash.get() != Some(self), "the process stops at {self:?}");
        });
        let named = match self {
            Self::Place(step) => format!("{step:?}"),
            Self::Remove(step) => format!("Remove{step:?}"),
            Self::Settle(step) => format!("Settle{step:?}"),
        };
        if std::env::var_os(HALT_AT).is_some_and(|halt| halt == named.as_str()) {
            if let Some(halted) = std::env::var_os(HALTED) {
                let _ = fs::write(halted, &named);
            }
            loop {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    }
}

/// One file of a published version.
pub struct TestFile {
    pub path: &'static str,
    pub bytes: Vec<u8>,
}

pub fn file(path: &'static str, text: &str) -> TestFile {
    TestFile {
        path,
        bytes: text.as_bytes().to_vec(),
    }
}

/// A version the stand-in platform offers, with its list and files.
#[derive(Clone)]
pub struct Published {
    pub mod_id: ModId,
    pub version: crate::Version,
    pub list_bytes: Vec<u8>,
    pub list_hash: ContentHash,
    pub files: HashMap<ContentHash, Vec<u8>>,
    pub paths: Vec<PathOf>,
    pub needs: Vec<NeedOf>,
}

/// Where a published file goes, by its hash.
#[derive(Clone)]
pub struct PathOf {
    pub path: String,
    pub hash: ContentHash,
}

/// A need a published version declares.
#[derive(Clone)]
pub struct NeedOf {
    pub id: String,
    pub range: String,
}

impl Published {
    pub fn needing(mut self, id: &str, range: &str) -> Self {
        self.needs.push(NeedOf {
            id: id.to_string(),
            range: range.to_string(),
        });
        self
    }

    pub fn new(id: &str, number: &str, files: Vec<TestFile>) -> Result<Self, Box<dyn Error>> {
        let listed = files
            .iter()
            .map(|one| {
                Ok(ListedFile {
                    path: ModPath::parse(one.path)?,
                    size: one.bytes.len() as u64,
                    hash: ContentHash::of(&one.bytes),
                })
            })
            .collect::<Result<Vec<_>, Box<dyn Error>>>()?;
        let list_bytes = FileList::new(listed)?.to_bytes();
        Self::with_list(id, number, list_bytes, files)
    }

    pub fn with_list(
        id: &str,
        number: &str,
        list_bytes: Vec<u8>,
        files: Vec<TestFile>,
    ) -> Result<Self, Box<dyn Error>> {
        Ok(Self {
            mod_id: id.parse()?,
            version: number.parse()?,
            list_hash: ContentHash::of(&list_bytes),
            list_bytes,
            paths: files
                .iter()
                .map(|one| PathOf {
                    path: one.path.to_string(),
                    hash: ContentHash::of(&one.bytes),
                })
                .collect(),
            files: files
                .into_iter()
                .map(|one| (ContentHash::of(&one.bytes), one.bytes))
                .collect(),
            needs: Vec::new(),
        })
    }
}

/// A body that requests `stop` once it gave `after` bytes of `hash`.
pub struct StopAfter {
    pub hash: ContentHash,
    pub after: usize,
    pub stop: Stop,
}

/// Where a store that ignores a range starts its answer instead.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum IgnoredRange {
    Whole,
    Elsewhere,
}

/// A store that breaks off a read after `after` bytes, for the next `times` reads of a file.
#[derive(Clone, Copy)]
pub struct Cut {
    pub after: usize,
    pub times: usize,
}

/// What the stand-in platform and store do wrong, set by each test.
#[derive(Default)]
pub struct Faults {
    pub item_code: HashMap<String, String>,
    pub content_kinds: HashMap<String, Vec<ContentKind>>,
    pub wrong_mod_id: bool,
    pub offering: Option<String>,
    pub range: Option<String>,
    pub wrong_bytes: HashMap<ContentHash, usize>,
    pub endless: HashSet<ContentHash>,
    pub end_first_address: HashSet<ContentHash>,
    pub end_every_address: HashSet<ContentHash>,
    pub ignored_range: Option<IgnoredRange>,
    pub stop_after: Option<StopAfter>,
    pub slow: HashSet<ContentHash>,
    pub cuts: HashMap<ContentHash, Cut>,
}

/// A read the store answered, by what was read, from which byte, and the size the reader was told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeardRead {
    pub hash: String,
    pub from: u64,
    pub size: u64,
}

/// The platform and the store in memory, with every call it heard.
pub struct StandIn {
    pub published: Mutex<Vec<Published>>,
    pub faults: Mutex<Faults>,
    pub plans: AtomicUsize,
    pub address_requests: Mutex<Vec<AddressRequest>>,
    pub reads: Mutex<Vec<HeardRead>>,
    pub file_address_calls: Mutex<Vec<Vec<ContentHash>>>,
    issued: AtomicUsize,
    ended: Mutex<HashSet<String>>,
    hashes_per_address_request: u64,
}

impl StandIn {
    pub fn new(published: Vec<Published>) -> Self {
        Self::batched(published, 256)
    }

    pub fn batched(published: Vec<Published>, hashes_per_address_request: u64) -> Self {
        Self {
            published: Mutex::new(published),
            faults: Mutex::new(Faults::default()),
            plans: AtomicUsize::new(0),
            address_requests: Mutex::new(Vec::new()),
            reads: Mutex::new(Vec::new()),
            file_address_calls: Mutex::new(Vec::new()),
            issued: AtomicUsize::new(0),
            ended: Mutex::new(HashSet::new()),
            hashes_per_address_request,
        }
    }

    /// A poisoned lock inside a call, as the call's failure.
    fn failed(error: &FetchError) -> CallError {
        CallError::Failed {
            cause: error.to_string(),
        }
    }

    pub fn faults(&self) -> Result<MutexGuard<'_, Faults>, FetchError> {
        self.faults.held()
    }

    pub fn address_requests(&self) -> Result<Vec<AddressRequest>, FetchError> {
        Ok(self.address_requests.held()?.clone())
    }

    pub fn reads(&self) -> Result<Vec<HeardRead>, FetchError> {
        Ok(self.reads.held()?.clone())
    }

    pub fn file_reads(&self) -> Result<usize, FetchError> {
        let lists: HashSet<String> = self
            .published
            .held()?
            .iter()
            .map(|one| one.list_hash.to_string())
            .collect();
        Ok(self
            .reads()?
            .iter()
            .filter(|read| !lists.contains(&read.hash))
            .count())
    }

    pub fn reads_of(&self, hash: &ContentHash) -> Result<Vec<HeardRead>, FetchError> {
        let hash = hash.to_string();
        Ok(self
            .reads()?
            .into_iter()
            .filter(|read| read.hash == hash)
            .collect())
    }

    fn address(&self, kind: &str, hash: &ContentHash) -> ReadAddress {
        let serial = self.issued.fetch_add(1, Ordering::SeqCst);
        ReadAddress::new(format!("mem://{kind}/{hash}?signature={serial}"))
    }

    fn chosen(
        &self,
        asked: &Wanted,
        request: &PlanRequest<'_>,
    ) -> Result<Option<Published>, CallError> {
        let published = self
            .published
            .held()
            .map_err(|error| Self::failed(&error))?
            .clone();
        let mut offered = published.iter().filter(|one| one.mod_id == asked.mod_id);
        let placed = request
            .placed
            .iter()
            .find(|one| one.mod_id == asked.mod_id)
            .map(|one| &one.version);
        Ok(match asked.version.as_ref().or(placed) {
            Some(number) => offered.find(|one| one.version == *number).cloned(),
            None => offered
                .max_by(|left, right| left.version.cmp(&right.version))
                .cloned(),
        })
    }

    fn answered(
        &self,
        asked: &Wanted,
        request: &PlanRequest<'_>,
        faults: &Faults,
    ) -> Result<AnsweredItem, CallError> {
        let mut echoed = asked.clone();
        if faults.wrong_mod_id {
            echoed.mod_id =
                "someone:else"
                    .parse()
                    .map_err(|error: FetchError| CallError::Failed {
                        cause: error.to_string(),
                    })?;
        }
        let unanswered = |code: &str| AnsweredItem {
            wanted: echoed.clone(),
            code: code.to_string(),
            version: None,
            list_hash: None,
            total_bytes: None,
            content_kinds: None,
            offering: None,
            needs: None,
            list_address: None,
        };
        let content_kinds = faults
            .content_kinds
            .get(&asked.mod_id.to_string())
            .cloned()
            .unwrap_or_default();
        if let Some(code) = faults.item_code.get(&asked.mod_id.to_string()) {
            if code == "content_kind_not_allowed" {
                return Ok(AnsweredItem {
                    version: self.chosen(asked, request)?.map(|one| one.version),
                    content_kinds: Some(content_kinds),
                    ..unanswered(code)
                });
            }
            return Ok(unanswered(code));
        }
        let Some(one) = self.chosen(asked, request)? else {
            return Ok(unanswered("unavailable"));
        };
        Ok(AnsweredItem {
            wanted: echoed.clone(),
            code: "ready".to_string(),
            version: Some(one.version.clone()),
            list_hash: Some(one.list_hash),
            total_bytes: Some(one.files.values().map(|bytes| bytes.len() as u64).sum()),
            content_kinds: Some(content_kinds),
            offering: Some(
                faults
                    .offering
                    .clone()
                    .unwrap_or_else(|| "offered".to_string()),
            ),
            needs: Some(
                one.needs
                    .iter()
                    .map(|need| {
                        Ok(AnsweredNeed {
                            mod_id: need.id.parse().map_err(|error: FetchError| {
                                CallError::Failed {
                                    cause: error.to_string(),
                                }
                            })?,
                            version_range: faults
                                .range
                                .clone()
                                .unwrap_or_else(|| need.range.clone()),
                        })
                    })
                    .collect::<Result<_, CallError>>()?,
            ),
            list_address: Some(self.address("list", &one.list_hash)),
        })
    }

    fn file_address(&self, hash: &ContentHash, offered: bool) -> Result<AnsweredFile, CallError> {
        if !offered {
            return Ok(AnsweredFile {
                hash: *hash,
                code: "unavailable".to_string(),
                address: None,
            });
        }
        let address = self.address("blob", hash);
        let first = !self
            .reads
            .held()
            .map_err(|error| Self::failed(&error))?
            .iter()
            .any(|read| read.hash == hash.to_string());
        let faults = self.faults.held().map_err(|error| Self::failed(&error))?;
        let ends = faults.end_every_address.contains(hash)
            || (first && faults.end_first_address.contains(hash));
        drop(faults);
        if ends {
            self.ended
                .held()
                .map_err(|error| Self::failed(&error))?
                .insert(address.as_str().to_string());
        }
        Ok(AnsweredFile {
            hash: *hash,
            code: "ready".to_string(),
            address: Some(address),
        })
    }
}

impl Platform for StandIn {
    fn plan(&self, request: &PlanRequest<'_>) -> Result<PlanAnswer, CallError> {
        self.plans.fetch_add(1, Ordering::SeqCst);
        let faults = self.faults.held().map_err(|error| Self::failed(&error))?;
        let items = request
            .wanted
            .iter()
            .map(|asked| self.answered(asked, request, &faults))
            .collect::<Result<_, _>>()?;
        Ok(PlanAnswer {
            hashes_per_address_request: self.hashes_per_address_request,
            items,
        })
    }

    fn addresses(&self, request: &AddressRequest) -> Result<AddressAnswer, CallError> {
        self.address_requests
            .held()
            .map_err(|error| Self::failed(&error))?
            .push(request.clone());
        let published = self
            .published
            .held()
            .map_err(|error| Self::failed(&error))?
            .clone();
        let versions = request
            .versions
            .iter()
            .map(|asked| {
                let one = published
                    .iter()
                    .find(|one| one.mod_id == asked.mod_id && one.version == asked.version);
                Ok(VersionAddresses {
                    mod_id: asked.mod_id.clone(),
                    version: asked.version.clone(),
                    files_to_fetch: asked
                        .hashes
                        .iter()
                        .map(|hash| {
                            self.file_address(
                                hash,
                                one.is_some_and(|one| one.files.contains_key(hash)),
                            )
                        })
                        .collect::<Result<_, _>>()?,
                })
            })
            .collect::<Result<_, CallError>>()?;
        Ok(AddressAnswer { versions })
    }
}

impl FileAddresses for StandIn {
    fn addresses(&self, hashes: &[ContentHash]) -> Result<Vec<FileAddress>, CallError> {
        self.file_address_calls
            .held()
            .map_err(|error| Self::failed(&error))?
            .push(hashes.to_vec());
        let published = self
            .published
            .held()
            .map_err(|error| Self::failed(&error))?
            .clone();
        hashes
            .iter()
            .map(|hash| {
                let offered = published.iter().any(|one| one.files.contains_key(hash));
                let code = self
                    .file_address(hash, offered)?
                    .address
                    .map_or(FileCode::Unavailable, FileCode::Ready);
                Ok(FileAddress { hash: *hash, code })
            })
            .collect()
    }

    fn hashes_per_request(&self) -> NonZeroUsize {
        usize::try_from(self.hashes_per_address_request)
            .ok()
            .and_then(NonZeroUsize::new)
            .unwrap_or(NonZeroUsize::MIN)
    }
}

impl AddressReader for StandIn {
    fn read(&self, address: &ReadAddress, from: u64, size: u64) -> Result<AddressRead, CallError> {
        let text = address.as_str();
        let no_such = || CallError::Failed {
            cause: "no such object".to_string(),
        };
        let hash_text = text
            .split_once('?')
            .and_then(|(bare, _)| bare.rsplit_once('/'))
            .map(|(_, hash)| hash.to_string())
            .ok_or_else(no_such)?;
        self.reads
            .held()
            .map_err(|error| Self::failed(&error))?
            .push(HeardRead {
                hash: hash_text.clone(),
                from,
                size,
            });
        if self
            .ended
            .held()
            .map_err(|error| Self::failed(&error))?
            .remove(text)
        {
            return Err(CallError::AddressEnded);
        }
        let hash = hash_text.parse::<ContentHash>().map_err(|_| no_such())?;
        let mut bytes = self
            .published
            .held()
            .map_err(|error| Self::failed(&error))?
            .iter()
            .find_map(|one| {
                if one.list_hash == hash {
                    Some(one.list_bytes.clone())
                } else {
                    one.files.get(&hash).cloned()
                }
            })
            .ok_or_else(no_such)?;
        let mut faults = self.faults.held().map_err(|error| Self::failed(&error))?;
        if let Some(left) = faults.wrong_bytes.get_mut(&hash)
            && *left > 0
        {
            *left -= 1;
            if let Some(first) = bytes.first_mut() {
                *first ^= 0xff;
            }
        }
        let start = match faults.ignored_range {
            Some(IgnoredRange::Whole) if from > 0 => ReadStart::Whole,
            Some(IgnoredRange::Elsewhere) => ReadStart::From(from + 1),
            _ => ReadStart::From(from),
        };
        let skip = match start {
            ReadStart::Whole => 0,
            ReadStart::From(byte) => byte,
        };
        let rest = usize::try_from(skip)
            .ok()
            .and_then(|skip| bytes.get(skip..))
            .map_or_else(Vec::new, <[u8]>::to_vec);
        let cut = faults
            .cuts
            .get_mut(&hash)
            .filter(|cut| cut.times > 0)
            .map(|cut| {
                cut.times -= 1;
                cut.after
            });
        let body: Box<dyn Read + Send> = if let Some(after) = cut {
            Box::new(Cursor::new(rest).take(after as u64).chain(BrokenBody))
        } else if faults.endless.contains(&hash) {
            Box::new(Cursor::new(rest).chain(io::repeat(b'x')))
        } else if let Some(stopping) = faults.stop_after.take_if(|stopping| stopping.hash == hash) {
            Box::new(StoppingBody {
                bytes: Cursor::new(rest),
                after: stopping.after,
                stop: stopping.stop,
            })
        } else if faults.slow.contains(&hash) {
            Box::new(SlowBody {
                bytes: Cursor::new(rest),
            })
        } else {
            Box::new(Cursor::new(rest))
        };
        Ok(AddressRead { start, body })
    }
}

/// A connection that breaks off.
struct BrokenBody;

impl Read for BrokenBody {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::from(io::ErrorKind::ConnectionReset))
    }
}

/// A body that requests a stop once it has given `after` bytes.
struct StoppingBody {
    bytes: Cursor<Vec<u8>>,
    after: usize,
    stop: Stop,
}

impl Read for StoppingBody {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if usize::try_from(self.bytes.position()).is_ok_and(|given| given >= self.after) {
            self.stop.request();
        }
        let room = buffer.len().min(64 * 1024);
        match buffer.get_mut(..room) {
            Some(window) => self.bytes.read(window),
            None => Ok(0),
        }
    }
}

/// A body that gives a few bytes at a time, slowly, so two fetches overlap on it.
struct SlowBody {
    bytes: Cursor<Vec<u8>>,
}

impl Read for SlowBody {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        std::thread::sleep(Duration::from_millis(20));
        let room = buffer.len().min(4);
        match buffer.get_mut(..room) {
            Some(window) => self.bytes.read(window),
            None => Ok(0),
        }
    }
}

/// Every event a fetch reported, in order.
#[derive(Default)]
pub struct Heard {
    events: Mutex<Vec<FetchEvent>>,
}

impl Heard {
    pub fn events(&self) -> Result<Vec<FetchEvent>, FetchError> {
        Ok(self.events.held()?.clone())
    }
}

impl FetchEvents for Heard {
    fn report(&self, event: FetchEvent) {
        if let Ok(mut events) = self.events.lock() {
            events.push(event);
        }
    }
}

/// A cache and a content folder in a folder of their own, temporary unless a kill test's child is handed one.
pub struct Places {
    _temporary: Option<TempDir>,
    pub root: PathBuf,
    pub cache: PathBuf,
    pub folder: PathBuf,
}

impl Places {
    pub fn new() -> Result<Self, io::Error> {
        let temporary = TempDir::new()?;
        let root = temporary.path().to_path_buf();
        Ok(Self {
            _temporary: Some(temporary),
            cache: root.join("cache"),
            folder: root.join("content"),
            root,
        })
    }

    pub fn at(root: &Path) -> Self {
        Self {
            _temporary: None,
            root: root.to_path_buf(),
            cache: root.join("cache"),
            folder: root.join("content"),
        }
    }

    /// A content folder of its own over this place's cache.
    pub fn beside(&self) -> Result<Self, io::Error> {
        let mut places = Self::new()?;
        places.cache.clone_from(&self.cache);
        Ok(places)
    }

    pub fn cache(&self) -> Result<Cache, FetchError> {
        Cache::open(&self.cache)
    }

    pub fn in_workshop(&self, id: &str) -> PathBuf {
        self.folder.join("workshop").join(id.replace(':', "/"))
    }

    pub fn placing(&self, id: &str) -> PathBuf {
        self.folder.join("placing").join(id.replace(':', "/"))
    }

    pub fn record(&self) -> Result<String, io::Error> {
        fs::read_to_string(self.folder.join("placed-mods.toml"))
    }

    /// The paths synced under this place's folder, in the order they were synced.
    pub fn synced(&self) -> Result<Vec<PathBuf>, FetchError> {
        Ok(SYNCED
            .held()?
            .iter()
            .filter(|path| path.starts_with(&self.root))
            .cloned()
            .collect())
    }
}

pub const FILES_AT_ONCE: NonZeroUsize = match NonZeroUsize::new(4) {
    Some(count) => count,
    None => NonZeroUsize::MIN,
};

pub const fn options() -> FetchOptions {
    FetchOptions {
        files_at_once: FILES_AT_ONCE,
        progress_every: Duration::from_secs(3600),
    }
}

/// Opens the folder, plans, fetches and places, as the tool does.
pub fn fetch(
    places: &Places,
    stand_in: &StandIn,
    asked: &[&str],
    heard: &Heard,
) -> Result<PlaceOutcome, FetchError> {
    fetch_with(places, stand_in, asked, heard, options(), &Stop::new())
}

pub fn fetch_with(
    places: &Places,
    stand_in: &StandIn,
    asked: &[&str],
    heard: &Heard,
    options: FetchOptions,
    stop: &Stop,
) -> Result<PlaceOutcome, FetchError> {
    let cache = places.cache()?;
    let folder = ContentFolder::open(&places.folder, &cache, heard)?;
    let calls = Calls {
        platform: stand_in,
        reader: stand_in,
        events: heard,
    };
    let fetcher = cache.fetcher(calls, options);
    let wanted = asked
        .iter()
        .map(|text| Wanted::parse(text))
        .collect::<Result<Vec<_>, _>>()?;
    let plan = fetcher.plan_into(&folder, &wanted)?;
    plan.fetch_to_cache(stop)?;
    plan.place_into(&folder, LayFile::Copy, stop)
}

/// The files under a placed mod's folder, by path, as bytes.
pub fn laid(folder: &Path) -> Result<HashMap<String, Vec<u8>>, io::Error> {
    let mut found = HashMap::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.is_dir() {
                pending.push(path);
            } else if let Ok(relative) = path.strip_prefix(folder) {
                found.insert(
                    relative.to_string_lossy().replace('\\', "/"),
                    fs::read(&path)?,
                );
            }
        }
    }
    Ok(found)
}

/// What a published version lays out, by path.
pub fn expected(published: &Published) -> HashMap<String, Vec<u8>> {
    published
        .paths
        .iter()
        .filter_map(|one| {
            published
                .files
                .get(&one.hash)
                .map(|bytes| (one.path.clone(), bytes.clone()))
        })
        .collect()
}
