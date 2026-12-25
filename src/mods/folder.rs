use std::borrow::Cow;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use semver::Version;
use serde::Deserialize;

use super::root::MANIFEST;
use super::{ModError, ModId, ModVersion, Name};
use crate::error::{Refusal, Result};

/// The folder holding `mod.toml`, named for the mod; where it sits says nothing about its author.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModFolder {
    pub dir: PathBuf,
    pub name: Name,
}

#[derive(Deserialize)]
struct Manifest {
    #[serde(rename = "mod")]
    about: Option<About>,
}

#[derive(Deserialize)]
struct About {
    version: Option<String>,
}

impl ModFolder {
    pub fn find(start: &Path) -> std::result::Result<Self, ModError> {
        let dir = Self::holding_manifest(start)?;
        let text = dir
            .file_name()
            .map_or(Cow::Borrowed(""), OsStr::to_string_lossy);
        let name = Name::parse(&text)?;
        Ok(Self { dir, name })
    }

    /// The nearest directory at or above `start` that holds `mod.toml`.
    pub fn holding_manifest(start: &Path) -> std::result::Result<PathBuf, ModError> {
        start
            .ancestors()
            .find(|dir| dir.join(MANIFEST).is_file())
            .map(Path::to_path_buf)
            .ok_or_else(|| ModError::NoManifest {
                from: start.to_path_buf(),
            })
    }

    /// The mod the current directory is in.
    pub fn here() -> Result<Self> {
        let start = std::env::current_dir().context("find the directory this was run in")?;
        Self::find(&start)
            .map_err(|error| Refusal::new(error.to_string()).at(start.display()).into())
    }

    /// This mod's version under `author`, as an upload names it; a `mod.toml` that is a link is refused, since a walk never follows one.
    pub fn mod_version(&self, author: Name) -> Result<ModVersion> {
        let manifest = self.dir.join(MANIFEST);
        if fs::symlink_metadata(&manifest).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
            return Err(
                Refusal::new("`mod.toml` is a link; the platform takes the file")
                    .at(manifest.display())
                    .into(),
            );
        }
        Ok(ModVersion::new(
            ModId::new(author, self.name.clone()),
            self.version()?,
        ))
    }

    /// `[mod] version` of `mod.toml`: a semantic version without build metadata, as the platform takes it.
    fn version(&self) -> Result<Version> {
        let path = self.dir.join(MANIFEST);
        let refuse = |what: String| Refusal::new(what).at(path.display());
        let text = fs::read_to_string(&path).map_err(|error| {
            anyhow::Error::new(error).context(format!("read {}", path.display()))
        })?;
        let manifest: Manifest = toml::from_str(&text)
            .map_err(|error| refuse(format!("not readable as TOML: {error}")))?;
        let Some(written) = manifest.about.and_then(|about| about.version) else {
            return Err(refuse("no `[mod] version`; the platform needs one".to_string()).into());
        };
        let version = Version::parse(&written).map_err(|error| {
            refuse(format!(
                "`[mod] version` {written:?} is not a semantic version: {error}"
            ))
        })?;
        if !version.build.is_empty() {
            return Err(refuse(format!(
                "`[mod] version` {written:?} carries build metadata, which the platform does not take"
            ))
            .into());
        }
        Ok(version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> tempfile::TempDir {
        match tempfile::TempDir::new() {
            Ok(root) => root,
            Err(error) => panic!("{error}"),
        }
    }

    fn placed(root: &tempfile::TempDir, name: &str, manifest: &str) -> ModFolder {
        let dir = root.path().join("Not.A.Name").join(name);
        if let Err(error) = fs::create_dir_all(dir.join("server/src"))
            .and_then(|()| fs::write(dir.join(MANIFEST), manifest))
        {
            panic!("{error}");
        }
        match ModFolder::find(&dir.join("server/src")) {
            Ok(found) => found,
            Err(error) => panic!("{error}"),
        }
    }

    fn version_of(manifest: &str) -> std::result::Result<String, String> {
        let root = root();
        placed(&root, "echo", manifest)
            .version()
            .map(|version| version.to_string())
            .map_err(|error| error.to_string())
    }

    #[test]
    fn the_folder_names_the_mod_and_its_parent_is_never_read() {
        let root = root();
        let found = placed(&root, "door-lock", "[mod]\nversion = \"0.1.0\"\n");
        assert_eq!(found.name.as_str(), "door-lock");
    }

    #[test]
    fn a_folder_whose_name_is_not_a_name_is_refused() {
        let root = root();
        let dir = root.path().join("Door Lock");
        if let Err(error) =
            fs::create_dir_all(&dir).and_then(|()| fs::write(dir.join(MANIFEST), "[mod]\n"))
        {
            panic!("{error}");
        }
        assert!(matches!(
            ModFolder::find(&dir),
            Err(ModError::MalformedName { .. })
        ));
    }

    #[test]
    fn the_version_is_read_from_the_manifest() {
        assert_eq!(
            version_of("[mod]\nversion = \"0.4.1-beta.2\"\n"),
            Ok("0.4.1-beta.2".to_string())
        );
    }

    #[test]
    fn a_version_missing_malformed_or_with_build_metadata_is_refused() {
        for manifest in [
            "[mod]\n",
            "",
            "[mod]\nversion = \"one\"\n",
            "[mod]\nversion = \"0.1.0+build.5\"\n",
            "[mod\n",
        ] {
            assert!(version_of(manifest).is_err(), "{manifest:?}");
        }
    }
}
