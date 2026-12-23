use std::fs;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use serde::{Deserialize, Serialize};

use crate::config;
use crate::error::{Refusal, Result};
use crate::files;
use crate::platform::{Address, Session};

pub const FILE_NAME: &str = "signin.toml";

/// The sessions this tool holds, one per platform, kept apart from the configuration.
pub struct SigninFile {
    path: PathBuf,
    contents: Contents,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Contents {
    signin: Vec<Signin>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Signin {
    platform: String,
    session: Session,
}

impl SigninFile {
    /// The file in the tool's configuration directory, whatever `--config` names.
    pub fn open() -> Result<Self> {
        let path = config::default_path()
            .and_then(|config| config.parent().map(|directory| directory.join(FILE_NAME)))
            .ok_or_else(|| anyhow::anyhow!("find the directory for the sign-in file"))?;
        Self::read(&path)
    }

    /// A missing file holds no sessions; one that other users can open is refused.
    pub fn read(path: &Path) -> Result<Self> {
        let contents = match fs::File::open(path) {
            Ok(file) => parse(file, path)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Contents::default(),
            Err(error) => {
                return Err(anyhow::Error::new(error)
                    .context(format!("open {}", path.display()))
                    .into());
            }
        };
        Ok(Self {
            path: path.to_path_buf(),
            contents,
        })
    }

    pub fn session(&self, address: &Address) -> Option<&Session> {
        self.contents
            .signin
            .iter()
            .find(|signin| signin.platform == address.as_str())
            .map(|signin| &signin.session)
    }

    pub fn into_session(self, address: &Address) -> Option<Session> {
        self.contents
            .signin
            .into_iter()
            .find(|signin| signin.platform == address.as_str())
            .map(|signin| signin.session)
    }

    /// Keeps the session for the platform and hands back the one it replaces.
    pub fn keep(&mut self, address: &Address, session: Session) -> Option<Session> {
        let replaced = self.forget(address);
        self.contents.signin.push(Signin {
            platform: address.as_str().to_string(),
            session,
        });
        replaced
    }

    pub fn forget(&mut self, address: &Address) -> Option<Session> {
        let index = self
            .contents
            .signin
            .iter()
            .position(|signin| signin.platform == address.as_str())?;
        Some(self.contents.signin.remove(index).session)
    }

    /// A file left with no session is removed.
    pub fn write(&self) -> Result<()> {
        if self.contents.signin.is_empty() {
            return match fs::remove_file(&self.path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    Err(anyhow::Error::new(error)
                        .context(format!("remove {}", self.path.display()))
                        .into())
                }
                _ => Ok(()),
            };
        }
        let text =
            toml::to_string_pretty(&self.contents).context("render the sign-in file as TOML")?;
        files::write_private_file(&self.path, text.as_bytes())
    }
}

fn parse(mut file: fs::File, path: &Path) -> Result<Contents> {
    refuse_if_shared(&file, path)?;
    let mut text = String::new();
    file.read_to_string(&mut text)
        .with_context(|| format!("read {}", path.display()))?;
    toml::from_str(&text).map_err(|error| {
        Refusal::new(format!("the sign-in file is not usable: {error}"))
            .at(path.display())
            .into()
    })
}

#[cfg(unix)]
fn refuse_if_shared(file: &fs::File, path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = file
        .metadata()
        .with_context(|| format!("look at {}", path.display()))?
        .permissions()
        .mode();
    if mode & OTHER_USERS != 0 {
        return Err(Refusal::new(format!(
            "other users can open the sign-in file; make it yours alone with `chmod 600 {}`",
            path.display()
        ))
        .into());
    }
    Ok(())
}

#[cfg(unix)]
const OTHER_USERS: u32 = 0o077;

#[cfg(not(unix))]
fn refuse_if_shared(_file: &fs::File, _path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Credential;

    fn address(text: &str) -> Address {
        match Address::parse(text) {
            Ok(address) => address,
            Err(reason) => panic!("{text}: {reason}"),
        }
    }

    fn session(text: &str) -> Session {
        match serde_json::from_value(serde_json::Value::from(text)) {
            Ok(session) => session,
            Err(error) => panic!("{error}"),
        }
    }

    fn bearer_kept(path: &Path, address: &Address) -> Option<String> {
        let session = read(path).into_session(address)?;
        Some(Credential::Session(&session).bearer())
    }

    fn directory() -> tempfile::TempDir {
        match tempfile::TempDir::new() {
            Ok(directory) => directory,
            Err(error) => panic!("no temporary directory: {error}"),
        }
    }

    fn read(path: &Path) -> SigninFile {
        match SigninFile::read(path) {
            Ok(file) => file,
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn two_platforms_keep_their_own_session_through_a_write_and_a_read() {
        let directory = directory();
        let path = directory.path().join(FILE_NAME);
        let first = address("https://example.invalid");
        let second = address("http://127.0.0.1:8080");

        let mut file = read(&path);
        assert!(file.keep(&first, session("first")).is_none());
        assert!(file.keep(&second, session("second")).is_none());
        let replaced = file.keep(&first, session("first again"));
        assert_eq!(
            replaced.map(|session| Credential::Session(&session).bearer()),
            Some("Bearer first".to_string())
        );
        if let Err(error) = file.write() {
            panic!("{error}");
        }

        assert_eq!(
            bearer_kept(&path, &first).as_deref(),
            Some("Bearer first again")
        );
        assert_eq!(
            bearer_kept(&path, &second).as_deref(),
            Some("Bearer second")
        );

        let mut file = read(&path);
        assert!(file.forget(&first).is_some());
        if let Err(error) = file.write() {
            panic!("{error}");
        }
        assert_eq!(bearer_kept(&path, &first), None);
        assert_eq!(
            bearer_kept(&path, &second).as_deref(),
            Some("Bearer second")
        );
    }

    #[test]
    fn the_file_is_removed_once_no_session_is_left() {
        let directory = directory();
        let path = directory.path().join(FILE_NAME);
        let only = address("https://example.invalid");
        let mut file = read(&path);
        file.keep(&only, session("opaque"));
        if let Err(error) = file.write() {
            panic!("{error}");
        }
        let mut file = read(&path);
        assert!(file.forget(&only).is_some());
        if let Err(error) = file.write() {
            panic!("{error}");
        }
        assert!(!path.exists(), "{} is still there", path.display());
    }

    #[test]
    fn a_missing_file_holds_no_session() {
        let directory = directory();
        let file = read(&directory.path().join(FILE_NAME));
        assert!(
            file.into_session(&address("https://example.invalid"))
                .is_none()
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_written_for_its_owner_alone_and_refused_once_others_can_open_it() {
        use std::os::unix::fs::PermissionsExt;

        let directory = directory();
        let path = directory.path().join(FILE_NAME);
        let mut file = read(&path);
        file.keep(&address("https://example.invalid"), session("opaque"));
        if let Err(error) = file.write() {
            panic!("{error}");
        }
        let mode = fs::metadata(&path).map(|metadata| metadata.permissions().mode());
        assert!(
            matches!(mode, Ok(mode) if mode & 0o777 == 0o600),
            "{mode:?}"
        );

        if let Err(error) = fs::set_permissions(&path, fs::Permissions::from_mode(0o644)) {
            panic!("{error}");
        }
        match SigninFile::read(&path) {
            Err(crate::error::Error::Refused(refusal)) => {
                assert!(refusal.to_string().contains("chmod 600"), "{refusal}");
            }
            Err(other) => panic!("{other}"),
            Ok(_) => panic!("a file others can open was read"),
        }
    }
}
