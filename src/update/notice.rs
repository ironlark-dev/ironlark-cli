use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use semver::Version;
use serde::{Deserialize, Serialize};

use super::release::{RUNNING, Release};
use crate::files;

const EVERY: Duration = Duration::from_secs(24 * 60 * 60);
const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Default, Serialize, Deserialize)]
struct Checked {
    at: u64,
    latest: Option<String>,
}

pub struct Notice {
    cache: PathBuf,
    lookup: Option<JoinHandle<()>>,
}

impl Notice {
    pub fn start(enabled: bool) -> Option<Self> {
        let ours = std::env::current_exe()
            .and_then(std::fs::canonicalize)
            .is_ok_and(|exe| super::replaceable(&exe));
        if !enabled || !ours || !io::stderr().is_terminal() {
            return None;
        }
        let cache = dirs::cache_dir()?.join("ironlark").join("cli-update.toml");
        let lookup = due(&read(&cache), now()).then(|| {
            let path = cache.clone();
            thread::spawn(move || look_up(&path))
        });
        Some(Self { cache, lookup })
    }

    pub fn show(self) {
        if let Some(lookup) = self.lookup
            && lookup.is_finished()
        {
            let _ = lookup.join();
        }
        if let Some(latest) = newer(&read(&self.cache)) {
            eprintln!(
                "\nironlark-cli {latest} is available (this is {RUNNING}); update with: ironlark-cli self update"
            );
        }
    }
}

fn look_up(cache: &Path) {
    let latest = Release::latest(TIMEOUT)
        .ok()
        .map(|release| release.version.to_string());
    let checked = Checked { at: now(), latest };
    if let Ok(text) = toml::to_string(&checked) {
        let _ = files::write_file(cache, text.as_bytes());
    }
}

const fn due(checked: &Checked, now: u64) -> bool {
    now.saturating_sub(checked.at) >= EVERY.as_secs()
}

fn newer(checked: &Checked) -> Option<Version> {
    let latest = Version::parse(checked.latest.as_deref()?).ok()?;
    let running = Version::parse(RUNNING).ok()?;
    (latest > running).then_some(latest)
}

fn read(cache: &Path) -> Checked {
    std::fs::read_to_string(cache)
        .ok()
        .and_then(|text| toml::from_str(&text).ok())
        .unwrap_or_default()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lookup_is_due_once_a_day() {
        let checked = Checked {
            at: 1_000,
            latest: None,
        };
        assert!(!due(&checked, 1_000 + EVERY.as_secs() - 1));
        assert!(due(&checked, 1_000 + EVERY.as_secs()));
        assert!(due(&Checked::default(), now()));
    }

    #[test]
    fn only_a_newer_release_is_offered() {
        let offered = |latest: &str| {
            newer(&Checked {
                at: 0,
                latest: Some(latest.to_string()),
            })
        };
        assert!(offered("999.0.0").is_some());
        assert!(offered(RUNNING).is_none());
        assert!(offered("0.0.1").is_none());
        assert!(offered("not a version").is_none());
    }

    #[test]
    fn a_cache_survives_a_round_trip() {
        let dir = match tempfile::TempDir::new() {
            Ok(dir) => dir,
            Err(error) => panic!("{error}"),
        };
        let cache = dir.path().join("cli-update.toml");
        let text = toml::to_string(&Checked {
            at: 7,
            latest: Some("1.2.3".to_string()),
        });
        if let Err(error) = std::fs::write(&cache, text.unwrap_or_default()) {
            panic!("{error}");
        }
        let checked = read(&cache);
        assert_eq!((checked.at, checked.latest.as_deref()), (7, Some("1.2.3")));
    }
}
