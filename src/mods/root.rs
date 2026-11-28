use std::path::{Path, PathBuf};

use super::{ModError, ModId, Name};

pub const MANIFEST: &str = "mod.toml";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModRoot {
    pub dir: PathBuf,
    pub id: ModId,
}

impl ModRoot {
    pub fn find(start: &Path) -> Result<Self, ModError> {
        let dir = start
            .ancestors()
            .find(|dir| dir.join(MANIFEST).is_file())
            .ok_or_else(|| ModError::NoManifest {
                from: start.to_path_buf(),
            })?
            .to_path_buf();
        let id = id_of(&dir)?;
        Ok(Self { dir, id })
    }

    pub fn workshop(&self) -> Option<&Path> {
        self.dir.parent().and_then(Path::parent)
    }
}

fn id_of(dir: &Path) -> Result<ModId, ModError> {
    let segment = |path: Option<&Path>| -> Result<Name, ModError> {
        let text = path
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .ok_or_else(|| ModError::Unplaced {
                dir: dir.to_path_buf(),
            })?;
        Name::parse(text)
    };
    Ok(ModId::new(segment(dir.parent())?, segment(Some(dir))?))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn workshop() -> tempfile::TempDir {
        match tempfile::TempDir::new() {
            Ok(dir) => dir,
            Err(error) => panic!("{error}"),
        }
    }

    fn place(root: &Path, relative: &str) -> PathBuf {
        let dir = root.join(relative);
        if let Err(error) = fs::create_dir_all(dir.join("server/src"))
            .and_then(|()| fs::write(dir.join(MANIFEST), "[mod]\n"))
        {
            panic!("{error}");
        }
        dir
    }

    #[test]
    fn a_mod_is_found_from_anywhere_inside_it() {
        let root = workshop();
        let dir = place(root.path(), "username/door-lock");
        let found = ModRoot::find(&dir.join("server/src"));
        assert_eq!(
            found.as_ref().map(|found| found.id.to_string()),
            Ok("username:door-lock".to_string())
        );
        assert_eq!(
            found
                .ok()
                .and_then(|found| found.workshop().map(Path::to_path_buf)),
            Some(root.path().to_path_buf())
        );
    }

    #[test]
    fn a_directory_that_is_not_a_name_is_refused() {
        let root = workshop();
        let dir = place(root.path(), "User Name/door");
        assert!(matches!(
            ModRoot::find(&dir),
            Err(ModError::MalformedName { .. })
        ));
    }

    #[test]
    fn outside_any_mod_is_refused() {
        let root = workshop();
        assert!(matches!(
            ModRoot::find(root.path()),
            Err(ModError::NoManifest { .. })
        ));
    }
}
