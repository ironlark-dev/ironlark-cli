use std::path::PathBuf;

use toml_edit::{DocumentMut, Item, Table, value};

use crate::files::File;
use crate::mods::INITIAL_VERSION;

/// The version of a new mod. The code of each half names its hooks, thus the manifest has no line for
/// them.
pub fn file() -> File {
    // Indexing an empty document would produce an inline table, not a `[mod]` header.
    let mut about = Table::new();
    about["version"] = value(INITIAL_VERSION);

    let mut manifest = DocumentMut::new();
    manifest["mod"] = Item::Table(about);

    File {
        path: PathBuf::from("mod.toml"),
        contents: manifest.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn parsed() -> DocumentMut {
        let manifest = file();
        assert_eq!(manifest.path, Path::new("mod.toml"));
        match manifest.contents.parse::<DocumentMut>() {
            Ok(document) => document,
            Err(error) => panic!("the manifest is not TOML: {error}\n{}", manifest.contents),
        }
    }

    #[test]
    fn a_mod_starts_at_the_version_its_needs_ranges_are_matched_against() {
        assert_eq!(parsed()["mod"]["version"].as_str(), Some(INITIAL_VERSION));
    }

    #[test]
    fn a_new_mod_declares_nothing() {
        let manifest = parsed();
        assert!(manifest["mod"].get("description").is_none());
        assert!(manifest.get("declares").is_none(), "{}", file().contents);
    }
}
