mod seeds;

use std::path::PathBuf;

use toml_edit::{Array, DocumentMut, InlineTable, Item, Value, value};

use super::{parse, stencil};
use crate::error::{Error, Result};
use crate::files::File;
use crate::mods::{INITIAL_VERSION, ModId, Realm, Realms};

const SDK_CRATE: &str = "ironlark";
const SDK_VERSION: &str = "0.2";

/// The SDK's toolchain floor, so resolution refuses a dependency that moved past it.
const SDK_RUST_VERSION: &str = "1.85";

const LOG_CRATE: &str = "log";
const LOG_VERSION: &str = "0.4";

pub fn files(mod_id: &ModId, realms: Realms) -> Result<Vec<File>> {
    let mut files = vec![
        File {
            path: PathBuf::from("Cargo.toml"),
            contents: workspace(realms)?,
        },
        File {
            path: PathBuf::from(".cargo").join("config.toml"),
            contents: parse::toml("cargo configuration", seeds::CARGO_CONFIG)?.to_string(),
        },
    ];

    for realm in realms.as_slice() {
        let directory = PathBuf::from(realm.as_str());
        files.push(File {
            path: directory.join("Cargo.toml"),
            contents: half_manifest(*realm, mod_id)?,
        });
        files.push(File {
            path: directory.join("src").join("lib.rs"),
            contents: half_source(*realm, mod_id)?,
        });
    }

    Ok(files)
}

fn workspace(realms: Realms) -> Result<String> {
    let mut workspace = parse::toml("workspace manifest", seeds::WORKSPACE)?;

    let mut members = Array::new();
    for realm in realms.as_slice() {
        members.push(realm.as_str());
    }
    workspace["workspace"]["members"] = value(members);
    workspace["workspace"]["package"]["version"] = value(INITIAL_VERSION);
    workspace["workspace"]["package"]["rust-version"] = value(SDK_RUST_VERSION);
    add_dependencies(
        &mut workspace,
        &["workspace", "dependencies"],
        &[
            (SDK_CRATE, value(SDK_VERSION)),
            (LOG_CRATE, value(LOG_VERSION)),
        ],
    )?;

    Ok(workspace.to_string())
}

fn half_manifest(realm: Realm, mod_id: &ModId) -> Result<String> {
    let mut manifest = parse::toml("half manifest", seeds::HALF_MANIFEST)?;
    manifest["package"]["name"] = value(crate_name(realm, mod_id));

    add_dependencies(
        &mut manifest,
        &["dependencies"],
        &[
            (SDK_CRATE, value(inherited())),
            (LOG_CRATE, value(inherited())),
        ],
    )?;

    Ok(manifest.to_string())
}

fn inherited() -> InlineTable {
    let mut inherited = InlineTable::new();
    inherited.insert("workspace", Value::from(true));
    inherited
}

fn add_dependencies(
    document: &mut DocumentMut,
    path: &[&str],
    dependencies: &[(&str, Item)],
) -> Result<()> {
    let mut table = document.as_item_mut();
    for step in path {
        table = table.get_mut(step).ok_or_else(|| {
            Error::Internal(anyhow::anyhow!("no `{step}` table to add a dependency to"))
        })?;
    }
    let table = table
        .as_table_like_mut()
        .ok_or_else(|| Error::Internal(anyhow::anyhow!("`{}` is not a table", path.join("."))))?;
    for (name, dependency) in dependencies {
        table.insert(name, dependency.clone());
    }
    Ok(())
}

/// `<mod>-<realm>`; cargo builds it as `<mod>_<realm>.wasm` with every `-` as `_`.
fn crate_name(realm: Realm, mod_id: &ModId) -> String {
    format!("{}-{}", mod_id.name(), realm.as_str())
}

const fn realm_trait(realm: Realm) -> &'static str {
    match realm {
        Realm::Server => "ServerMod",
        Realm::Client => "ClientMod",
    }
}

const fn export_macro(realm: Realm) -> &'static str {
    match realm {
        Realm::Server => "export_server",
        Realm::Client => "export_client",
    }
}

fn half_source(realm: Realm, mod_id: &ModId) -> Result<String> {
    let purpose = match realm {
        Realm::Server => seeds::SERVER_PURPOSE,
        Realm::Client => seeds::CLIENT_PURPOSE,
    };
    stencil::fill(
        seeds::HALF_SOURCE,
        &[
            ("PURPOSE", purpose),
            ("REALM", realm.as_str()),
            ("TRAIT", realm_trait(realm)),
            ("EXPORT", export_macro(realm)),
            ("MOD_ID", &mod_id.to_string()),
            ("SDK_CRATE", SDK_CRATE),
        ],
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::mods::Name;

    fn mod_id() -> ModId {
        let name = |text: &str| match Name::parse(text) {
            Ok(name) => name,
            Err(error) => panic!("the fixture '{text}' is not a name: {error}"),
        };
        ModId::new(name("username"), name("echo"))
    }

    fn written(realms: Realms) -> Vec<File> {
        match files(&mod_id(), realms) {
            Ok(files) => files,
            Err(error) => panic!("Rust could not write a mod: {error}"),
        }
    }

    fn contents(files: &[File], path: &str) -> String {
        files
            .iter()
            .find(|file| file.path == Path::new(path))
            .map_or_else(
                || {
                    panic!(
                        "no {path} among {:?}",
                        files.iter().map(|file| &file.path).collect::<Vec<_>>()
                    )
                },
                |file| file.contents.clone(),
            )
    }

    fn parsed(files: &[File], path: &str) -> DocumentMut {
        match contents(files, path).parse::<DocumentMut>() {
            Ok(document) => document,
            Err(error) => panic!("{path} is not TOML: {error}"),
        }
    }

    #[test]
    fn a_server_mod_has_no_client_half() {
        let files = written(Realms::Server);
        assert!(
            !files.iter().any(|file| file.path.starts_with("client")),
            "a client half was written for a server-only mod"
        );
        assert_eq!(
            parsed(&files, "Cargo.toml")["workspace"]["members"]
                .as_array()
                .map(toml_edit::Array::len),
            Some(1)
        );
    }

    #[test]
    fn both_realms_are_members_of_the_one_workspace() {
        let files = written(Realms::Both);
        let workspace = parsed(&files, "Cargo.toml");
        let members: Vec<_> = workspace["workspace"]["members"]
            .as_array()
            .map(|members| members.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        assert_eq!(members, vec!["server", "client"]);

        assert_eq!(
            parsed(&files, "server/Cargo.toml")["package"]["name"].as_str(),
            Some("echo-server")
        );
        assert_eq!(
            parsed(&files, "client/Cargo.toml")["package"]["name"].as_str(),
            Some("echo-client")
        );
    }

    #[test]
    fn every_dependency_is_the_workspace_s_to_state_and_each_half_inherits_it() {
        let files = written(Realms::Both);
        let workspace = parsed(&files, "Cargo.toml");
        for (crate_name, version) in [(SDK_CRATE, SDK_VERSION), (LOG_CRATE, LOG_VERSION)] {
            assert_eq!(
                workspace["workspace"]["dependencies"][crate_name].as_str(),
                Some(version),
                "{crate_name} is not a workspace dependency"
            );
            for realm in ["server", "client"] {
                assert_eq!(
                    parsed(&files, &format!("{realm}/Cargo.toml"))["dependencies"][crate_name]
                        ["workspace"]
                        .as_bool(),
                    Some(true),
                    "the {realm} half does not inherit {crate_name}"
                );
            }
        }
    }

    #[test]
    fn the_workspace_starts_at_the_same_version_the_manifest_does() {
        let workspace = parsed(&written(Realms::Server), "Cargo.toml");
        assert_eq!(
            workspace["workspace"]["package"]["version"].as_str(),
            Some(INITIAL_VERSION)
        );
    }

    #[test]
    fn the_toolchain_floor_is_the_sdk_s_and_the_resolver_enforces_it() {
        let workspace = parsed(&written(Realms::Server), "Cargo.toml");
        assert_eq!(
            workspace["workspace"]["package"]["rust-version"].as_str(),
            Some(SDK_RUST_VERSION)
        );
        assert_eq!(workspace["workspace"]["resolver"].as_str(), Some("3"));
    }

    #[test]
    fn the_wasm_target_is_pinned() {
        assert_eq!(
            parsed(&written(Realms::Server), ".cargo/config.toml")["build"]["target"].as_str(),
            Some("wasm32-wasip2")
        );
    }

    #[test]
    fn a_half_is_built_as_a_component_and_nothing_else() {
        let files = written(Realms::Both);
        for realm in ["server", "client"] {
            let manifest = parsed(&files, &format!("{realm}/Cargo.toml"));
            let kinds: Vec<_> = manifest["lib"]["crate-type"]
                .as_array()
                .map(|kinds| kinds.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            assert_eq!(kinds, vec!["cdylib"], "the {realm} half");
        }
    }

    #[test]
    fn a_panic_nobody_chose_is_denied_in_the_author_s_build() {
        let workspace = parsed(&written(Realms::Server), "Cargo.toml");
        let lints = &workspace["workspace"]["lints"]["clippy"];
        assert_eq!(lints["unwrap_used"].as_str(), Some("deny"));
        assert_eq!(lints["expect_used"].as_str(), Some("deny"));
        assert_eq!(
            parsed(&written(Realms::Server), "server/Cargo.toml")["lints"]["workspace"].as_bool(),
            Some(true)
        );
    }

    #[test]
    fn each_half_implements_its_realm_and_hands_itself_to_the_host() {
        let files = written(Realms::Both);

        let server = contents(&files, "server/src/lib.rs");
        assert!(server.contains("impl ServerMod for Mod"), "{server}");
        assert!(
            server.contains("ironlark::export_server!(Mod);"),
            "{server}"
        );

        let client = contents(&files, "client/src/lib.rs");
        assert!(client.contains("impl ClientMod for Mod"), "{client}");
        assert!(
            client.contains("ironlark::export_client!(Mod);"),
            "{client}"
        );

        for (realm, source) in [("server", &server), ("client", &client)] {
            assert!(
                source.contains(r#"#[ironlark::hooks("../mod.toml")]"#),
                "the {realm} half does not read the manifest"
            );
            assert!(
                source.contains(&format!("use ironlark::{realm}::prelude::*;")),
                "the {realm} half does not take its own prelude"
            );
        }
    }

    #[test]
    fn no_placeholder_survives_into_a_written_file() {
        for realms in Realms::ALL {
            for file in written(realms) {
                assert_eq!(
                    super::stencil::surviving_placeholder(&file.contents),
                    None,
                    "{:?} still carries a placeholder",
                    file.path
                );
            }
        }
    }
}
