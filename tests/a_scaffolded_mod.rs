use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

struct Sandbox {
    root: TempDir,
}

impl Sandbox {
    fn new() -> Self {
        let root = match TempDir::new() {
            Ok(root) => root,
            Err(error) => panic!("no temporary directory: {error}"),
        };
        let sandbox = Self { root };
        if let Err(error) = std::fs::write(sandbox.config(), "") {
            panic!("could not write an empty configuration: {error}");
        }
        if let Err(error) = std::fs::create_dir(sandbox.workshop()) {
            panic!("could not create a workshop: {error}");
        }
        sandbox
    }

    fn config(&self) -> PathBuf {
        self.root.path().join("config.toml")
    }

    fn workshop(&self) -> PathBuf {
        self.root.path().join("workshop")
    }

    fn run(&self, arguments: &[&str], path: &Path) -> std::process::Output {
        let outcome = Command::new(env!("CARGO_BIN_EXE_ironlark-cli"))
            .args(["--no-input", "--config"])
            .arg(self.config())
            .args(arguments)
            .arg(path)
            .env_remove("CARGO_TARGET_DIR")
            .env_remove("RUSTFLAGS")
            .output();
        match outcome {
            Ok(output) => output,
            Err(error) => panic!("the tool did not run: {error}"),
        }
    }

    fn create(&self, id: &str, realms: &str) -> std::process::Output {
        let outcome = Command::new(env!("CARGO_BIN_EXE_ironlark-cli"))
            .args(["--no-input", "--config"])
            .arg(self.config())
            .args(["mod", "create", id, "--realms", realms, "--workshop"])
            .arg(self.workshop())
            .output();
        match outcome {
            Ok(output) => output,
            Err(error) => panic!("the tool did not run: {error}"),
        }
    }
}

#[test]
fn a_malformed_name_is_refused_before_anything_is_written() {
    let sandbox = Sandbox::new();
    let output = sandbox.create("username:door-", "server");
    let complaint = String::from_utf8_lossy(&output.stderr);

    assert_eq!(output.status.code(), Some(1), "{complaint}");
    assert!(complaint.contains("cannot end with `-`"), "{complaint}");
    assert!(
        !sandbox.workshop().join("username").exists(),
        "a refused name left a directory behind"
    );
}

#[test]
#[ignore = "builds a mod against the published SDK: needs the network and the wasm32-wasip2 target"]
fn a_created_mod_builds_checks_and_lands_where_the_host_looks() {
    let sandbox = Sandbox::new();
    let output = sandbox.create("username:door-lock", "server,client");
    assert!(
        output.status.success(),
        "the tool refused to write a mod: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let root = sandbox.workshop().join("username").join("door-lock");
    if let Err(error) = std::fs::write(root.join("protocol.proto"), PROTOCOL) {
        panic!("{error}");
    }

    let built = sandbox.run(&["mod", "build", "--path"], &root);
    let noise = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "the mod does not build:\n{noise}");
    assert!(
        !noise.contains("warning"),
        "the mod builds with warnings:\n{noise}"
    );
    for file in [
        "door_lock_server.wasm",
        "door_lock_client.wasm",
        "protocol.pb",
    ] {
        assert!(root.join(file).is_file(), "no {file} beside mod.toml");
    }

    let checked = sandbox.run(&["mod", "check", "--path"], &root);
    assert!(
        checked.status.success(),
        "the mod fails its check:\n{}",
        String::from_utf8_lossy(&checked.stderr)
    );

    assert_eq!(
        published_options(&root),
        include_str!("../proto/ironlark/options.proto"),
        "the options schema differs from the published SDK's"
    );
}

const PROTOCOL: &str = r#"syntax = "proto3";
package mods.username_door_lock;
import "ironlark/options.proto";
message Opened {
  option (ironlark.signal) = CLIENTS;
  bool open = 1;
}
"#;

fn published_options(root: &Path) -> String {
    let output = match Command::new("cargo")
        .args(["metadata", "--format-version", "1"])
        .current_dir(root)
        .output()
    {
        Ok(output) => output,
        Err(error) => panic!("cargo metadata did not run: {error}"),
    };
    let metadata: serde_json::Value = match serde_json::from_slice(&output.stdout) {
        Ok(metadata) => metadata,
        Err(error) => panic!("unreadable metadata: {error}"),
    };
    let manifest = metadata["packages"]
        .as_array()
        .and_then(|packages| {
            packages
                .iter()
                .find(|package| package["name"] == "ironlark-macros")
        })
        .and_then(|package| package["manifest_path"].as_str())
        .map(PathBuf::from);
    let Some(manifest) = manifest else {
        panic!("the mod does not depend on ironlark-macros");
    };
    let schema = manifest
        .with_file_name("proto")
        .join("ironlark")
        .join("options.proto");
    match std::fs::read_to_string(&schema) {
        Ok(text) => text,
        Err(error) => panic!("no {}: {error}", schema.display()),
    }
}
