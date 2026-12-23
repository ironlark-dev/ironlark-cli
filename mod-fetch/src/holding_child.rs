use std::error::Error;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{PoisonError, RwLock, RwLockWriteGuard};

use ironlark_mod_files::ContentHash;

use crate::Cache;

/// What the child holds, as its parent names it.
const HOLDS: &str = "IRONLARK_FETCH_TEST_CHILD_HOLDS";

/// The cache the child holds a lock of.
const CACHE: &str = "IRONLARK_FETCH_TEST_CHILD_CACHE";

/// The line the child prints once it holds what it was asked to.
const HELD: &str = "held";

/// Held for writing while a test starts a process: until the new program has run, the child may still hold a copy of
/// every file this process has open, locks included, so a test that needs no lock held elsewhere holds it for reading.
static FORKING: RwLock<()> = RwLock::new(());

/// The tests' guard between starting a process and asking whether another holds a lock.
pub struct Forks;

/// A process start under way, until the caller has seen the child run its own program.
pub struct Starting {
    _held: RwLockWriteGuard<'static, ()>,
}

impl Forks {
    /// Holds off every `held_off` run until the returned start is dropped.
    pub fn starting() -> Starting {
        Starting {
            _held: FORKING.write().unwrap_or_else(PoisonError::into_inner),
        }
    }

    /// Runs `run` while no process is being started, so no child holds a copy of a lock this process let go.
    pub fn held_off<T>(run: impl FnOnce() -> T) -> T {
        let held = FORKING.read().unwrap_or_else(PoisonError::into_inner);
        let ran = run();
        drop(held);
        ran
    }
}

/// What a child process holds while its parent runs against it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// The cache open, as a fetch in flight holds it.
    CacheShared,
    /// The cache alone, as an eviction or a clear holds it.
    CacheAlone,
    /// The partial file of a hash and nothing else, which no fetch does: a sweep must leave it all the same.
    Part(ContentHash),
    /// The partial file of the hash of `bytes`, under which it stores those bytes as the blob, as a fetch does
    /// before it lets go.
    Storing(&'static str),
}

impl Hold {
    fn word(self) -> String {
        match self {
            Self::CacheShared => "cache-shared".to_string(),
            Self::CacheAlone => "cache-alone".to_string(),
            Self::Part(hash) => format!("part:{hash}"),
            Self::Storing(bytes) => format!("storing:{bytes}"),
        }
    }
}

/// A child of this test binary holding a lock of a cache until it is released or dropped.
pub struct HoldingChild {
    child: Child,
    output: BufReader<ChildStdout>,
}

impl HoldingChild {
    /// Starts the child and waits until it holds `hold` on the cache at `root`.
    pub fn start(hold: Hold, root: &Path) -> Result<Self, Box<dyn Error>> {
        let starting = Forks::starting();
        let mut child = Command::new(std::env::current_exe()?)
            .args([
                "holding_child::a_child_holds_what_its_parent_asks",
                "--exact",
                "--nocapture",
            ])
            .env(HOLDS, hold.word())
            .env(CACHE, root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let Some(stdout) = child.stdout.take() else {
            return Err("the child has no standard output".into());
        };
        let mut holding = Self {
            child,
            output: BufReader::new(stdout),
        };
        let mut line = String::new();
        while holding.output.read_line(&mut line)? > 0 {
            if line.trim_end() == HELD {
                drop(starting);
                return Ok(holding);
            }
            line.clear();
        }
        Err(format!("the child ended before it held {hold:?}").into())
    }

    /// Lets the child go and waits for it to end.
    pub fn release(mut self) -> Result<(), Box<dyn Error>> {
        drop(self.child.stdin.take());
        self.output.read_to_end(&mut Vec::new())?;
        let status = self.child.wait()?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("the child ended with {status}").into())
        }
    }
}

impl Drop for HoldingChild {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What the child keeps open until its parent lets it go.
enum Held {
    Cache { _cache: Cache },
    Lock { _lock: File },
    Part { _cache: Cache, _part: File },
}

/// Holds what the parent asks while its standard input stays open; does nothing when no parent asked.
#[test]
fn a_child_holds_what_its_parent_asks() -> Result<(), Box<dyn Error>> {
    let Some(asked) = std::env::var_os(HOLDS) else {
        return Ok(());
    };
    let Some(root) = std::env::var_os(CACHE) else {
        return Err("a child is told its cache".into());
    };
    let taken = take(&asked, &PathBuf::from(root))?;
    println!("{HELD}");
    io::stdout().flush()?;
    io::stdin().read_to_end(&mut Vec::new())?;
    drop(taken);
    Ok(())
}

fn take(hold: &OsString, root: &Path) -> Result<Held, Box<dyn Error>> {
    let Some(hold) = hold.to_str() else {
        return Err("a hold is text".into());
    };
    if hold == "cache-shared" {
        return Ok(Held::Cache {
            _cache: Cache::open(root)?,
        });
    }
    if hold == "cache-alone" {
        let lock = Cache::lock_file(root)?;
        lock.lock()?;
        return Ok(Held::Lock { _lock: lock });
    }
    if let Some(hash) = hold.strip_prefix("part:") {
        let path = Cache::open(root)?.part(&hash.parse()?);
        return Ok(Held::Lock {
            _lock: Cache::take_part(&path)?,
        });
    }
    let Some(bytes) = hold.strip_prefix("storing:") else {
        return Err(format!("no such hold: {hold}").into());
    };
    let cache = Cache::open(root)?;
    let hash = ContentHash::of(bytes.as_bytes());
    let part = Cache::take_part(&cache.part(&hash))?;
    let blob = cache.blob_path(&hash);
    let mut fresh = blob.clone().into_os_string();
    fresh.push(".stored");
    fs::write(&fresh, bytes)?;
    fs::rename(&fresh, &blob)?;
    Ok(Held::Part {
        _cache: cache,
        _part: part,
    })
}
