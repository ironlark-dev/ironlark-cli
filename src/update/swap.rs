use std::fs;
use std::io;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const STAGED: &str = ".ironlark-cli-new-";
const OUTGOING: &str = ".ironlark-cli-old-";
const PROBE: &str = ".ironlark-cli-probe-";

const MANAGED: [&str; 6] = ["/usr/", "/opt/", "/bin/", "/sbin/", "/nix/store/", "/snap/"];

/// A leftover younger than this may belong to an update still running.
const SWEEP_AFTER: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, thiserror::Error)]
pub enum Fault {
    #[error("{0}")]
    Io(#[from] io::Error),

    #[error("the new build did not answer `--version` with {expected}: {found}")]
    DoesNotStart { expected: String, found: String },
}

pub fn replaceable(exe: &Path) -> bool {
    let text = exe.to_string_lossy().replace('\\', "/");
    if MANAGED.iter().any(|prefix| text.starts_with(prefix)) || text.contains("/Program Files") {
        return false;
    }
    exe.parent().is_some_and(writable)
}

pub struct Swap<'a> {
    pub exe: &'a Path,
    pub binary: &'a [u8],
    pub version: &'a str,
}

impl Swap<'_> {
    pub fn run(&self) -> Result<(), Fault> {
        let dir = self
            .exe
            .parent()
            .ok_or_else(|| io::Error::other("the executable has no directory"))?;
        let staged = dir.join(unique(STAGED));
        let outcome = self.place(dir, &staged);
        if staged.exists() {
            let _ = fs::remove_file(&staged);
        }
        outcome
    }

    fn place(&self, dir: &Path, staged: &Path) -> Result<(), Fault> {
        fs::write(staged, self.binary)?;
        make_executable(staged)?;
        let outgoing = dir.join(unique(OUTGOING));
        fs::rename(self.exe, &outgoing)?;
        if let Err(error) = fs::rename(staged, self.exe) {
            let _ = fs::rename(&outgoing, self.exe);
            return Err(error.into());
        }
        if let Err(error) = self.starts() {
            let _ = fs::rename(&outgoing, self.exe);
            return Err(error);
        }
        // Windows keeps the running file open; a later sweep removes it.
        let _ = fs::remove_file(&outgoing);
        Ok(())
    }

    fn starts(&self) -> Result<(), Fault> {
        let expected = format!("ironlark-cli {}", self.version);
        let output = Command::new(self.exe).arg("--version").output()?;
        let found = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if output.status.success() && found == expected {
            return Ok(());
        }
        Err(Fault::DoesNotStart { expected, found })
    }
}

pub fn sweep(exe: &Path) {
    let Some(entries) = exe.parent().and_then(|dir| fs::read_dir(dir).ok()) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let ours = [STAGED, OUTGOING, PROBE]
            .iter()
            .any(|prefix| name.starts_with(prefix));
        if ours && older_than(&entry.path(), SWEEP_AFTER) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn older_than(path: &Path, age: Duration) -> bool {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .is_some_and(|elapsed| elapsed > age)
}

fn writable(dir: &Path) -> bool {
    let probe = dir.join(unique(PROBE));
    let written = fs::write(&probe, b"").is_ok();
    let _ = fs::remove_file(&probe);
    written
}

fn unique(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    format!("{prefix}{}-{nanos}", std::process::id())
}

#[cfg(unix)]
fn make_executable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> tempfile::TempDir {
        match tempfile::TempDir::new() {
            Ok(dir) => dir,
            Err(error) => panic!("no temporary directory: {error}"),
        }
    }

    fn script(body: &str) -> Vec<u8> {
        format!("#!/bin/sh\n{body}\n").into_bytes()
    }

    fn install(dir: &Path, body: &str) -> std::path::PathBuf {
        let exe = dir.join("ironlark-cli");
        if let Err(error) = fs::write(&exe, script(body)).and_then(|()| make_executable(&exe)) {
            panic!("could not install: {error}");
        }
        exe
    }

    fn contents(path: &Path) -> Vec<u8> {
        fs::read(path).unwrap_or_default()
    }

    #[test]
    fn a_package_managed_copy_is_left_alone() {
        for path in [
            "/usr/bin/ironlark-cli",
            "/nix/store/x/bin/ironlark-cli",
            "C:\\Program Files\\ironlark\\ironlark-cli.exe",
        ] {
            assert!(!replaceable(Path::new(path)), "{path}");
        }
        let dir = scratch();
        assert!(replaceable(&install(dir.path(), "exit 0")));
    }

    #[cfg(unix)]
    #[test]
    fn a_build_that_starts_takes_the_place_and_nothing_is_left_behind() {
        let dir = scratch();
        let exe = install(dir.path(), "exit 1");
        let new = script("echo ironlark-cli 2.0.0");
        let swap = Swap {
            exe: &exe,
            binary: &new,
            version: "2.0.0",
        };
        assert!(swap.run().is_ok());
        assert_eq!(contents(&exe), new);
        let left = fs::read_dir(dir.path())
            .map(Iterator::count)
            .unwrap_or_default();
        assert_eq!(left, 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_build_that_does_not_answer_puts_the_old_one_back() {
        let dir = scratch();
        let exe = install(dir.path(), "echo ironlark-cli 1.0.0");
        let before = contents(&exe);
        let new = script("echo ironlark-cli 1.9.9");
        let swap = Swap {
            exe: &exe,
            binary: &new,
            version: "2.0.0",
        };
        assert!(matches!(swap.run(), Err(Fault::DoesNotStart { .. })));
        assert_eq!(contents(&exe), before);
        let left = fs::read_dir(dir.path())
            .map(Iterator::count)
            .unwrap_or_default();
        assert_eq!(left, 1);
    }

    #[test]
    fn a_sweep_spares_a_fresh_leftover() {
        let dir = scratch();
        let exe = install(dir.path(), "exit 0");
        let fresh = dir.path().join(unique(OUTGOING));
        if let Err(error) = fs::write(&fresh, b"") {
            panic!("{error}");
        }
        sweep(&exe);
        assert!(fresh.exists());
        assert!(exe.exists());
    }
}
