use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use ironlark_mod_files::ContentHash;
use serde_json::Value;
use tempfile::TempDir;

use crate::stand_in::{Reply, Request};

pub const UPLOAD: &str = "0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b";
pub const MANIFEST: &str = "[mod]\nversion = \"0.1.0\"\n";

pub const KINDS: &str = r#"{"kinds":[
    {"role":"mod_toml","place":"root","name":"mod.toml"},
    {"role":"map_toml","place":"root","name":"map.toml"},
    {"role":"protocol","place":"root","name":"protocol.pb"},
    {"role":"code","place":"root","extension":"wasm"},
    {"role":"model","place":"anywhere","extension":"glb"},
    {"role":"model","place":"anywhere","extension":"vrm"},
    {"role":"sound","place":"anywhere","extension":"wav"},
    {"role":"sound","place":"anywhere","extension":"ogg"}]}"#;

const SESSION_ACCOUNT: &str = r#"{"account":{"name":"Username","email":"username@example.invalid"},"author":{"handle":"username"}}"#;
const TOKEN_ACCOUNT: &str =
    r#"{"author":{"handle":"username"},"token":{"label":"ci","ends_at":"2099-01-01T00:00:00Z"}}"#;

pub struct Fixture {
    pub path: &'static str,
    pub text: &'static str,
}

const fn fixture(path: &'static str, text: &'static str) -> Fixture {
    Fixture { path, text }
}

/// The files of the mod `echo` the tests publish; `models/copy.glb` holds the bytes of `models/door.glb`.
pub const SENT: [Fixture; 6] = [
    fixture("mod.toml", MANIFEST),
    fixture("echo_server.wasm", "server component\n"),
    fixture("echo_client.wasm", "client component\n"),
    fixture("protocol.pb", "protocol\n"),
    fixture("models/door.glb", "door\n"),
    fixture("models/copy.glb", "door\n"),
];

const NOT_SENT: [Fixture; 7] = [
    fixture(".gitignore", "/target\n"),
    fixture("Cargo.toml", "[package]\n"),
    fixture("README.md", "echo\n"),
    fixture("protocol.proto", "syntax = \"proto3\";\n"),
    fixture("server/src/lib.rs", "\n"),
    fixture("target/debug/a", "a"),
    fixture("target/debug/b", "b"),
];

/// A built mod `echo`, under a parent folder whose name is no author's.
pub struct ModFolder {
    _root: TempDir,
    dir: PathBuf,
}

impl ModFolder {
    pub fn echo() -> Self {
        let root = match TempDir::new() {
            Ok(root) => root,
            Err(error) => panic!("no temporary directory: {error}"),
        };
        let folder = Self {
            dir: root.path().join("Not.A.Name").join("echo"),
            _root: root,
        };
        for file in SENT.iter().chain(&NOT_SENT) {
            folder.write(file.path, file.text);
        }
        folder
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn write(&self, path: &str, text: &str) {
        let file = self.dir.join(path);
        let written = file
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&file, text));
        if let Err(error) = written {
            panic!("could not write {path}: {error}");
        }
    }
}

pub fn hash_of(text: &str) -> String {
    ContentHash::of(text.as_bytes()).to_string()
}

pub fn upload(state: &str) -> String {
    format!(
        r#"{{"upload_id":"{UPLOAD}","mod_id":"username:echo","version":"0.1.0","declared_content_kinds":[],"state":"{state}"}}"#
    )
}

/// An open upload awaiting every distinct hash of the request but those in `arrived`, at the store's addresses.
pub fn opened(request: &Request, store: &str, arrived: &[String]) -> Reply {
    let Ok(asked) = serde_json::from_str::<Value>(&request.body) else {
        return Reply::json(
            400,
            r#"{"error":"Bad Request","code":"body_invalid","message":"no JSON"}"#,
        );
    };
    let mut awaited = BTreeSet::new();
    for file in asked["files"].as_array().into_iter().flatten() {
        let Some(hash) = file["hash"].as_str() else {
            continue;
        };
        let Some(size) = file["size"].as_u64() else {
            continue;
        };
        if !arrived.iter().any(|done| done == hash) {
            awaited.insert(format!(
                r#"{{"hash":"{hash}","size":{size},"address":"{store}/incoming/{UPLOAD}/{hash}?X-Amz-Signature=00","content_type":"application/octet-stream"}}"#
            ));
        }
    }
    let files: Vec<String> = awaited.into_iter().collect();
    Reply::json(
        201,
        &format!(
            r#"{{"upload_id":"{UPLOAD}","mod_id":"username:echo","version":"0.1.0","declared_content_kinds":[],"state":"open","open_ends_at":"2099-01-01T00:00:00Z","addresses_end_at":"2099-01-01T00:00:00Z","files_to_send":[{}]}}"#,
            files.join(",")
        ),
    )
}

/// The platform as a publish meets it when nothing goes wrong: the upload ends accepted at the first read.
pub fn platform(request: &Request, store: &str) -> Reply {
    let seal = format!("/v1/mod-uploads/{UPLOAD}/seal");
    let read = format!("/v1/mod-uploads/{UPLOAD}");
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/v1/account") if is_token(request) => Reply::json(200, TOKEN_ACCOUNT),
        ("GET", "/v1/account") => Reply::json(200, SESSION_ACCOUNT),
        ("GET", "/v1/mod-file-kinds") => Reply::json(200, KINDS),
        ("POST", "/v1/mod-uploads") => opened(request, store, &[]),
        ("POST", path) if path == seal => Reply::json(200, &upload("sealed")),
        ("GET", path) if path == read => Reply::json(200, &upload("accepted")),
        _ => Reply::json(
            404,
            r#"{"error":"Not Found","code":"not_found","message":"no such route"}"#,
        ),
    }
}

fn is_token(request: &Request) -> bool {
    request
        .authorization
        .as_deref()
        .is_some_and(|value| value.starts_with("Bearer ilk_"))
}
