use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use semver::Version;
use serde::{Deserialize, Serialize};

use super::release::{RUNNING, Release};
use crate::files;

const EVERY: Duration = Duration::from_secs(24 * 60 * 60);
const TIMEOUT: Duration = Duration::from_secs(5);
/// How long a finished command waits for a lookup still under way, on the one run a day that makes one.
const GRACE: Duration = Duration::from_millis(1500);
/// A lookup cut short anyway is tried again after this, not on every run.
const RETRY: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Default, Serialize, Deserialize)]
struct Checked {
    at: u64,
    latest: Option<String>,
}

pub struct Notice {
    cache: PathBuf,
    lookup: Option<Receiver<()>>,
}

impl Notice {
    /// Only a copy `self update` would replace hears of a newer release.
    pub fn start(enabled: bool) -> Option<Self> {
        if !enabled || !io::stderr().is_terminal() {
            return None;
        }
        let exe = std::env::current_exe()
            .and_then(std::fs::canonicalize)
            .ok()?;
        if super::judge(&exe) != super::Installation::Ours {
            return None;
        }
        super::sweep(&exe);
        let cache = dirs::cache_dir()?.join("ironlark").join("cli-update.toml");
        let checked = read(&cache);
        let lookup = due(&checked, now()).then(|| {
            write(
                &cache,
                &Checked {
                    at: retry_from(now()),
                    latest: checked.latest,
                },
            );
            let path = cache.clone();
            let (done, finished) = mpsc::channel();
            thread::spawn(move || {
                look_up(&path);
                let _ = done.send(());
            });
            finished
        });
        Some(Self { cache, lookup })
    }

    pub fn show(self) {
        if let Some(lookup) = self.lookup {
            let _ = lookup.recv_timeout(GRACE);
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
    write(cache, &Checked { at: now(), latest });
}

fn write(cache: &Path, checked: &Checked) {
    if let Ok(text) = toml::to_string(checked) {
        let _ = files::write_file(cache, text.as_bytes());
    }
}

/// The time to record before a lookup, so one cut short is due again after `RETRY`.
const fn retry_from(now: u64) -> u64 {
    now.saturating_sub(EVERY.as_secs() - RETRY.as_secs())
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
    fn a_lookup_cut_short_is_tried_again_after_an_hour_not_on_every_run() {
        let started = 1_000_000;
        let checked = Checked {
            at: retry_from(started),
            latest: None,
        };
        assert!(!due(&checked, started));
        assert!(!due(&checked, started + RETRY.as_secs() - 1));
        assert!(due(&checked, started + RETRY.as_secs()));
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
