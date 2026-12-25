use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const STAGED: &str = ".ironlark-cli-new-";
const OUTGOING: &str = ".ironlark-cli-old-";
const PROBE: &str = ".ironlark-cli-probe-";

/// A leftover younger than this may belong to an update still running.
const SWEEP_AFTER: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, thiserror::Error)]
pub enum Fault {
    #[error("{0}")]
    Io(#[from] io::Error),

    #[error("the new build did not answer `--version` with {expected}: {found}")]
    DoesNotStart { expected: String, found: String },

    #[error(
        "{cause}; the previous copy could not be put back and is kept at {kept}: move it to {exe}"
    )]
    Stranded {
        cause: Box<Self>,
        kept: PathBuf,
        exe: PathBuf,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum Unfit {
    #[error("this directory cannot be written")]
    Unwritable,

    #[error("another user owns this copy; run the update as that user")]
    NotOwner,
}

/// Refuses before downloading: the directory must take a new file, made by the copy's own owner.
pub fn fit(exe: &Path) -> Result<(), Unfit> {
    let dir = exe.parent().ok_or(Unfit::Unwritable)?;
    let probe = dir.join(unique(PROBE));
    if fs::write(&probe, b"").is_err() {
        return Err(Unfit::Unwritable);
    }
    let same_owner = same_owner(&probe, exe);
    let _ = fs::remove_file(&probe);
    if same_owner {
        Ok(())
    } else {
        Err(Unfit::NotOwner)
    }
}

#[cfg(unix)]
fn same_owner(made: &Path, exe: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (fs::metadata(made), fs::metadata(exe)) {
        (Ok(made), Ok(exe)) => made.uid() == exe.uid(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn same_owner(_made: &Path, _exe: &Path) -> bool {
    true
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
            return Err(self.restore(&outgoing, error.into()));
        }
        if let Err(error) = self.starts() {
            return Err(self.restore(&outgoing, error));
        }
        // Windows keeps the running file open; a later sweep removes it.
        let _ = fs::remove_file(&outgoing);
        Ok(())
    }

    fn restore(&self, outgoing: &Path, cause: Fault) -> Fault {
        match fs::rename(outgoing, self.exe) {
            Ok(()) => cause,
            Err(_) => Fault::Stranded {
                cause: Box::new(cause),
                kept: outgoing.to_path_buf(),
                exe: self.exe.to_path_buf(),
            },
        }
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

fn unique(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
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

    /// Set in the child that `alone` starts, where the test runs its body.
    #[cfg(unix)]
    const ALONE: &str = "IRONLARK_CLI_TEST_ALONE";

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
        match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => panic!("could not read {}: {error}", path.display()),
        }
    }

    fn left_in(dir: &Path) -> usize {
        match fs::read_dir(dir) {
            Ok(entries) => entries.count(),
            Err(error) => panic!("could not list {}: {error}", dir.display()),
        }
    }

    /// Runs `test` alone in a child of this test binary: a process forked by another test keeps every file open for
    /// writing here open until it starts its own program, and Linux refuses to start a file held open for writing.
    #[cfg(unix)]
    fn alone(test: &str, body: impl FnOnce()) {
        if std::env::var_os(ALONE).is_some() {
            body();
            return;
        }
        let Some((_, module)) = module_path!().split_once("::") else {
            panic!("no module path under the crate: {}", module_path!());
        };
        let binary = match std::env::current_exe() {
            Ok(binary) => binary,
            Err(error) => panic!("no test binary: {error}"),
        };
        let output = match Command::new(binary)
            .args([format!("{module}::{test}").as_str(), "--exact"])
            .env(ALONE, "1")
            .output()
        {
            Ok(output) => output,
            Err(error) => panic!("the test binary did not start: {error}"),
        };
        let printed = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && printed.contains(" 1 passed;"),
            "{printed}{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn a_copy_in_a_writable_directory_of_its_owner_is_fit() {
        let dir = scratch();
        let exe = install(dir.path(), "exit 0");
        assert!(fit(&exe).is_ok());
        assert_eq!(left_in(dir.path()), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_build_that_starts_takes_the_place_and_nothing_is_left_behind() {
        alone(
            "a_build_that_starts_takes_the_place_and_nothing_is_left_behind",
            || {
                let dir = scratch();
                let exe = install(dir.path(), "exit 1");
                let new = script("echo ironlark-cli 2.0.0");
                let swap = Swap {
                    exe: &exe,
                    binary: &new,
                    version: "2.0.0",
                };
                let ran = swap.run();
                assert!(ran.is_ok(), "{ran:?}");
                assert_eq!(contents(&exe), new);
                assert_eq!(left_in(dir.path()), 1);
            },
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_build_that_does_not_answer_puts_the_old_one_back() {
        alone("a_build_that_does_not_answer_puts_the_old_one_back", || {
            let dir = scratch();
            let old = "echo ironlark-cli 1.0.0";
            let exe = install(dir.path(), old);
            let new = script("echo ironlark-cli 1.9.9");
            let swap = Swap {
                exe: &exe,
                binary: &new,
                version: "2.0.0",
            };
            let ran = swap.run();
            assert!(matches!(ran, Err(Fault::DoesNotStart { .. })), "{ran:?}");
            assert_eq!(contents(&exe), script(old));
            assert_eq!(left_in(dir.path()), 1);
        });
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
