mod account;
mod author;
mod content_kinds;
mod fetch;
mod fetching;
mod files;
mod mod_folder;
mod offering;
mod publish;
mod stand_in;
mod token;
mod upload;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

pub(crate) const SESSION: &str = "session-0f9e8d7c6b5a4938";
pub(crate) const TOKEN: &str =
    "ilk_author_username_00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
pub(crate) const ELSEWHERE: &str = "https://example.invalid";

/// The tool with a home and a configuration directory of its own, its `--config` file elsewhere, and no update check.
pub(crate) struct Tool {
    directory: TempDir,
}

impl Tool {
    pub(crate) fn new(platform: &str) -> Self {
        Self::configured(&format!("platform = \"{platform}\"\n"))
    }

    pub(crate) fn without_platform() -> Self {
        Self::configured("")
    }

    /// Signed in to `platform`, and to one other platform the test leaves alone.
    pub(crate) fn signed_in(platform: &str) -> Self {
        let tool = Self::new(platform);
        let file = format!(
            "[[signin]]\nplatform = \"{ELSEWHERE}\"\nsession = \"elsewhere\"\n\n[[signin]]\nplatform = \"{platform}\"\nsession = \"{SESSION}\"\n"
        );
        let path = tool.signin_path();
        let written = path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&path, file));
        if let Err(error) = written {
            panic!("could not write the sign-in file: {error}");
        }
        tool.set_signin_mode(0o600);
        tool
    }

    fn configured(platform_line: &str) -> Self {
        let directory = match TempDir::new() {
            Ok(directory) => directory,
            Err(error) => panic!("no temporary directory: {error}"),
        };
        let config = format!("{platform_line}\n[update]\ncheck = false\n");
        let project = directory.path().join("project");
        let written = fs::create_dir_all(&project)
            .and_then(|()| fs::write(project.join("config.toml"), config));
        if let Err(error) = written {
            panic!("could not write the configuration: {error}");
        }
        Self { directory }
    }

    /// Where the tool keeps fetched files: its cache folder under `HOME`.
    pub(crate) fn mod_cache(&self) -> PathBuf {
        self.directory
            .path()
            .join("home")
            .join(".cache")
            .join("ironlark")
            .join("mod-files")
    }

    /// A content folder of its own for a fetch.
    pub(crate) fn content(&self) -> PathBuf {
        self.directory.path().join("content")
    }

    /// Where the tool keeps sessions: its configuration directory under `XDG_CONFIG_HOME`.
    pub(crate) fn signin_path(&self) -> PathBuf {
        self.directory
            .path()
            .join("config")
            .join("ironlark")
            .join("signin.toml")
    }

    /// Beside the `--config` file, where the sign-in file must never appear.
    pub(crate) fn beside_config(&self) -> PathBuf {
        self.directory.path().join("project").join("signin.toml")
    }

    pub(crate) fn signin_file(&self) -> String {
        match fs::read_to_string(self.signin_path()) {
            Ok(text) => text,
            Err(error) => panic!("could not read the sign-in file: {error}"),
        }
    }

    #[cfg(unix)]
    pub(crate) fn set_signin_mode(&self, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        if let Err(error) =
            fs::set_permissions(self.signin_path(), fs::Permissions::from_mode(mode))
        {
            panic!("could not set the sign-in file's mode: {error}");
        }
    }

    #[cfg(not(unix))]
    pub(crate) fn set_signin_mode(&self, _mode: u32) {}

    pub(crate) fn run(&self, args: &[&str]) -> Output {
        self.run_as(args, None, None)
    }

    pub(crate) fn run_with_token(&self, args: &[&str], token: &str) -> Output {
        self.run_as(args, Some(token), None)
    }

    /// Run from inside `folder`, as a person runs a command in their mod.
    pub(crate) fn run_in(&self, folder: &Path, args: &[&str]) -> Output {
        self.run_as(args, None, Some(folder))
    }

    pub(crate) fn run_in_with_token(&self, folder: &Path, args: &[&str], token: &str) -> Output {
        self.run_as(args, Some(token), Some(folder))
    }

    fn run_as(&self, args: &[&str], token: Option<&str>, folder: Option<&Path>) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ironlark-cli"));
        if let Some(folder) = folder {
            command.current_dir(folder);
        }
        command
            .args(["--no-input", "--config"])
            .arg(self.directory.path().join("project").join("config.toml"))
            .args(args)
            .env("HOME", self.directory.path().join("home"))
            .env("XDG_CONFIG_HOME", self.directory.path().join("config"))
            .env_remove("XDG_CACHE_HOME")
            .env_remove("IRONLARK_AUTHOR")
            .env_remove("IRONLARK_LOGGING__FILTER")
            .env_remove("IRONLARK_AUTHOR_TOKEN")
            .env_remove("RUST_LOG");
        if let Some(token) = token {
            command.env("IRONLARK_AUTHOR_TOKEN", token);
        }
        match command.output() {
            Ok(output) => output,
            Err(error) => panic!("the tool did not run: {error}"),
        }
    }
}

pub(crate) fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

pub(crate) fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

pub(crate) fn refusal(message: &str) -> String {
    format!(r#"{{"error":"refused","message":"{message}"}}"#)
}

pub(crate) fn coded(code: &str, message: &str) -> String {
    format!(r#"{{"error":"Conflict","code":"{code}","message":"{message}"}}"#)
}

/// Raw bytes reach a log in rows of 16, so a leaked secret shows up in pieces of 10 or more.
pub(crate) fn shows_part_of(text: &str, secret: &str) -> bool {
    secret.as_bytes().windows(10).any(|piece| {
        text.as_bytes()
            .windows(piece.len())
            .any(|seen| seen == piece)
    })
}

/// The exit code, and standard error to read when it is not the one expected.
pub(crate) fn assert_exit(output: &Output, code: i32) {
    assert_eq!(output.status.code(), Some(code), "{}", stderr(output));
}
