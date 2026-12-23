use std::collections::HashMap;

use ironlark_mod_files::{ContentHash, FileList, ListedFile, ModPath};
use serde_json::{Value, json};

use crate::stand_in::{Reply, Request};

/// One file of an offered version.
pub struct FileText {
    pub path: &'static str,
    pub text: String,
}

pub fn text(path: &'static str, text: &str) -> FileText {
    FileText {
        path,
        text: text.to_string(),
    }
}

/// A version the stand-in platform offers, its file list and its files' bytes by hash.
#[derive(Clone)]
pub struct Offered {
    pub mod_id: &'static str,
    pub version: &'static str,
    pub list: Vec<u8>,
    pub files: HashMap<ContentHash, String>,
    pub needs: Vec<Value>,
}

impl Offered {
    pub fn new(mod_id: &'static str, version: &'static str, files: &[FileText]) -> Self {
        let listed = files
            .iter()
            .map(|file| match ModPath::parse(file.path) {
                Ok(path) => ListedFile {
                    path,
                    size: file.text.len() as u64,
                    hash: ContentHash::of(file.text.as_bytes()),
                },
                Err(refusal) => panic!("{refusal}"),
            })
            .collect();
        let list = match FileList::new(listed) {
            Ok(list) => list,
            Err(refusal) => panic!("{refusal}"),
        };
        Self {
            mod_id,
            version,
            list: list.to_bytes(),
            files: files
                .iter()
                .map(|file| (ContentHash::of(file.text.as_bytes()), file.text.clone()))
                .collect(),
            needs: Vec::new(),
        }
    }

    pub fn needing(mut self, mod_id: &str, range: &str) -> Self {
        self.needs
            .push(json!({"mod_id": mod_id, "version_range": range}));
        self
    }

    pub fn list_hash(&self) -> ContentHash {
        ContentHash::of(&self.list)
    }
}

/// The platform's two fetch routes over what is offered, sending every read to `store`.
pub struct Catalogue {
    pub offered: Vec<Offered>,
    pub store: String,
    pub hashes_per_address_request: u64,
}

impl Catalogue {
    pub fn answer(&self, request: &Request) -> Option<Reply> {
        let Ok(asked) = serde_json::from_str::<Value>(&request.body) else {
            return None;
        };
        match (request.method.as_str(), request.path.as_str()) {
            ("POST", "/v1/mod-fetch-plans") => Some(self.plan(&asked)),
            ("POST", "/v1/mod-file-addresses") => Some(self.addresses(&asked)),
            _ => None,
        }
    }

    fn chosen(&self, mod_id: &str, version: Option<&str>) -> Option<&Offered> {
        let mut offered = self.offered.iter().filter(|one| one.mod_id == mod_id);
        match version {
            Some(version) => offered.find(|one| one.version == version),
            None => offered.max_by_key(|one| one.version),
        }
    }

    fn plan(&self, asked: &Value) -> Reply {
        let placed: HashMap<&str, &str> = asked["placed"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|one| Some((one["mod_id"].as_str()?, one["version"].as_str()?)))
            .collect();
        let items: Vec<Value> = asked["wanted"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|wanted| {
                let Some(mod_id) = wanted["mod_id"].as_str() else {
                    return json!({"wanted": wanted, "code": "unavailable"});
                };
                let version = wanted["version"].as_str().or_else(|| placed.get(mod_id).copied());
                let Some(one) = self.chosen(mod_id, version) else {
                    return json!({"wanted": wanted, "code": "unavailable"});
                };
                json!({
                        "wanted": wanted, "code": "ready", "version": one.version,
                        "list_hash": one.list_hash().to_string(),
                        "total_bytes": one.files.values().map(String::len).sum::<usize>(),
                        "content_kinds": [], "offering": "offered", "needs": one.needs,
                        "list_address": format!("{}/blobs/{}?X-Amz-Signature=00", self.store, one.list_hash()),
                })
            })
            .collect();
        Reply::json(
            200,
            &json!({"hashes_per_address_request": self.hashes_per_address_request,
                    "addresses_end_at": "2099-01-01T00:00:00Z", "items": items})
            .to_string(),
        )
    }

    fn addresses(&self, asked: &Value) -> Reply {
        let versions: Vec<Value> = asked["versions"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|version| {
                let files: Vec<Value> = version["hashes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(|hash| json!({"hash": hash, "code": "ready",
                        "address": format!("{}/blobs/{hash}?X-Amz-Signature=00", self.store)}))
                    .collect();
                json!({"mod_id": version["mod_id"], "version": version["version"], "files_to_fetch": files})
            })
            .collect();
        Reply::json(
            200,
            &json!({"addresses_end_at": "2099-01-01T00:00:00Z", "versions": versions}).to_string(),
        )
    }

    /// The store's answer to a read of a blob, honouring a range as `bytes=<from>-`.
    pub fn read(&self, request: &Request) -> Reply {
        let Some(hash) = request
            .path
            .split_once('?')
            .and_then(|(bare, _)| bare.strip_prefix("/blobs/"))
        else {
            return Reply::json(404, "");
        };
        let Some(bytes) = self.offered.iter().find_map(|one| {
            if one.list_hash().to_string() == hash {
                String::from_utf8(one.list.clone()).ok()
            } else {
                one.files
                    .iter()
                    .find(|(name, _)| name.to_string() == hash)
                    .map(|(_, text)| text.clone())
            }
        }) else {
            return Reply::json(404, "");
        };
        let from = request.range.as_deref().and_then(|range| {
            range
                .strip_prefix("bytes=")?
                .strip_suffix('-')?
                .parse::<usize>()
                .ok()
        });
        let Some(from) = from else {
            return Reply::json(200, &bytes);
        };
        Reply::json(206, bytes.get(from..).unwrap_or("")).with_header(
            "content-range",
            &format!(
                "bytes {from}-{}/{}",
                bytes.len().saturating_sub(1),
                bytes.len()
            ),
        )
    }
}
