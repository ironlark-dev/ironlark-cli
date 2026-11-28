use std::path::PathBuf;

use toml_edit::{DocumentMut, Item, Table, value};

use crate::files::File;
use crate::mods::{INITIAL_VERSION, Realms};

const HALF_NOTE: &str = "\n\
    # A half's section declares that half; list engine hooks by name, own hooks as tables.\n";

const HALF_GAP: &str = "\n";

/// The version and one section per half; the SDK refuses a half with no section.
pub fn file(realms: Realms) -> File {
    // Indexing an empty document would produce an inline table, not a `[mod]` header.
    let mut about = Table::new();
    about["version"] = value(INITIAL_VERSION);

    let mut manifest = DocumentMut::new();
    manifest["mod"] = Item::Table(about);
    manifest["declares"] = Item::Table(declares(realms));

    File {
        path: PathBuf::from("mod.toml"),
        contents: manifest.to_string(),
    }
}

/// Implicit, so no bare `[declares]` header invites keys above the half sections.
fn declares(realms: Realms) -> Table {
    let mut declares = Table::new();
    declares.set_implicit(true);
    for (position, realm) in realms.as_slice().iter().enumerate() {
        let above = if position == 0 { HALF_NOTE } else { HALF_GAP };
        declares.insert(realm.as_str(), Item::Table(half(above)));
    }
    declares
}

fn half(above: &str) -> Table {
    let mut half = Table::new();
    half.decor_mut().set_prefix(above);
    half
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mods::Realm;
    use std::path::Path;

    fn parsed(realms: Realms) -> DocumentMut {
        let manifest = file(realms);
        assert_eq!(manifest.path, Path::new("mod.toml"));
        match manifest.contents.parse::<DocumentMut>() {
            Ok(document) => document,
            Err(error) => panic!("the manifest is not TOML: {error}\n{}", manifest.contents),
        }
    }

    #[test]
    fn a_mod_starts_at_the_version_its_needs_ranges_are_matched_against() {
        assert_eq!(
            parsed(Realms::Server)["mod"]["version"].as_str(),
            Some(INITIAL_VERSION)
        );
    }

    #[test]
    fn exactly_the_realms_asked_for_are_declared() {
        for realms in Realms::ALL {
            let manifest = parsed(realms);
            for realm in [Realm::Server, Realm::Client] {
                let declared = manifest["declares"].get(realm.as_str()).is_some();
                let expected = realms.as_slice().contains(&realm);
                assert_eq!(declared, expected, "{realms} declared {realm}: {declared}");
            }
        }
    }

    #[test]
    fn no_bare_declares_header_stands_above_the_half_sections() {
        let contents = file(Realms::Both).contents;
        assert!(!contents.contains("[declares]\n"), "{contents}");
        assert!(contents.contains("[declares.server]"), "{contents}");
        assert!(contents.contains("[declares.client]"), "{contents}");
    }

    #[test]
    fn a_new_mod_declares_nothing_but_its_realms() {
        let manifest = parsed(Realms::Both);
        assert!(manifest["mod"].get("description").is_none());
        assert_eq!(
            manifest["declares"]
                .as_table_like()
                .map(toml_edit::TableLike::len),
            Some(2),
            "{}",
            file(Realms::Both).contents
        );
    }
}
