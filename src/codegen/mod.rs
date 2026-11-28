mod manifest;
mod parse;
mod rust;
mod stencil;

use crate::error::Result;
use crate::files::File;
use crate::mods::{ModId, Realms};

pub fn files(mod_id: &ModId, realms: Realms) -> Result<Vec<File>> {
    let mut files = vec![manifest::file(realms)];
    files.extend(rust::files(mod_id, realms)?);
    Ok(files)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::mods::Name;

    fn mod_id() -> ModId {
        let name = |text: &str| match Name::parse(text) {
            Ok(name) => name,
            Err(error) => panic!("the fixture '{text}' is not a name: {error}"),
        };
        ModId::new(name("username"), name("echo"))
    }

    fn files_of(realms: Realms) -> Vec<File> {
        match files(&mod_id(), realms) {
            Ok(files) => files,
            Err(error) => panic!("could not write a mod: {error}"),
        }
    }

    #[test]
    fn every_mod_carries_one_manifest() {
        let manifests = files_of(Realms::Both)
            .iter()
            .filter(|file| file.path == Path::new("mod.toml"))
            .count();
        assert_eq!(manifests, 1);
    }

    #[test]
    fn every_path_stays_inside_the_mod() {
        for realms in Realms::ALL {
            for file in files_of(realms) {
                assert!(file.path.is_relative(), "{:?} is absolute", file.path);
                assert!(
                    !file.path.components().any(|part| part.as_os_str() == ".."),
                    "{:?} leaves the mod",
                    file.path
                );
                assert_ne!(file.path, PathBuf::new());
            }
        }
    }

    #[test]
    fn no_two_files_share_a_path() {
        for realms in Realms::ALL {
            let written = files_of(realms);
            let mut paths: Vec<_> = written.iter().map(|file| &file.path).collect();
            let before = paths.len();
            paths.sort();
            paths.dedup();
            assert_eq!(paths.len(), before, "a path was written twice");
        }
    }
}
