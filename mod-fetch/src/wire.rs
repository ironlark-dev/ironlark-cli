use ironlark_mod_files::ContentHash;
use serde::{Deserialize, Serialize};

use crate::{ContentKind, ModId, PlacedVersion, ReadAddress, Version, Wanted};

/// The code of a plan item or a file address that is ready to read.
pub const READY: &str = "ready";

/// The body of `POST /v1/mod-fetch-plans`; the caller writes it as JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanRequest<'a> {
    pub(crate) wanted: &'a [Wanted],
    pub(crate) placed: Vec<&'a PlacedVersion>,
}

/// The answer of `POST /v1/mod-fetch-plans`; the caller reads it from JSON.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PlanAnswer {
    pub(crate) hashes_per_address_request: u64,
    pub(crate) items: Vec<AnsweredItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AnsweredItem {
    pub wanted: Wanted,
    pub code: String,
    #[serde(default)]
    pub version: Option<Version>,
    #[serde(default)]
    pub list_hash: Option<ContentHash>,
    #[serde(default)]
    pub total_bytes: Option<u64>,
    #[serde(default)]
    pub content_kinds: Option<Vec<ContentKind>>,
    #[serde(default)]
    pub offering: Option<String>,
    #[serde(default)]
    pub needs: Option<Vec<AnsweredNeed>>,
    #[serde(default)]
    pub list_address: Option<ReadAddress>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AnsweredNeed {
    pub mod_id: ModId,
    pub version_range: String,
}

/// The body of `POST /v1/mod-file-addresses`; the caller writes it as JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AddressRequest {
    pub(crate) versions: Vec<VersionHashes>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VersionHashes {
    pub mod_id: ModId,
    pub version: Version,
    pub hashes: Vec<ContentHash>,
}

/// The answer of `POST /v1/mod-file-addresses`; the caller reads it from JSON.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AddressAnswer {
    pub(crate) versions: Vec<VersionAddresses>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct VersionAddresses {
    pub mod_id: ModId,
    pub version: Version,
    pub files_to_fetch: Vec<AnsweredFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AnsweredFile {
    pub hash: ContentHash,
    pub code: String,
    #[serde(default)]
    pub address: Option<ReadAddress>,
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::*;

    #[test]
    fn a_plan_request_is_the_routes_json() -> Result<(), Box<dyn Error>> {
        let wanted = [
            Wanted::parse("mirren:echo")?,
            Wanted::parse("ironlark:badgrass@1.0.0")?,
        ];
        let placed = PlacedVersion {
            mod_id: "mirren:echo".parse()?,
            version: "0.1.0".parse()?,
        };
        let request = PlanRequest {
            wanted: &wanted,
            placed: vec![&placed],
        };
        assert_eq!(
            serde_json::to_string(&request)?,
            r#"{"wanted":[{"mod_id":"mirren:echo","version":null},{"mod_id":"ironlark:badgrass","version":"1.0.0"}],"placed":[{"mod_id":"mirren:echo","version":"0.1.0"}]}"#
        );
        Ok(())
    }

    #[test]
    fn an_answer_with_fields_this_crate_does_not_read_is_read() -> Result<(), Box<dyn Error>> {
        let json = r#"{"hashes_per_address_request":256,"addresses_end_at":"2099-01-01T00:00:00Z","items":[
            {"wanted":{"mod_id":"mirren:echo","version":null},"code":"ready","version":"0.1.4",
             "list_hash":"af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262","total_bytes":0,
             "content_kinds":[],"offering":"offered","needs":[],"list_address":"http://127.0.0.1:9000/l"},
            {"wanted":{"mod_id":"mirren:gone","version":"9.9.9"},"code":"unavailable"}]}"#;
        let answer: PlanAnswer = serde_json::from_str(json)?;
        assert_eq!(answer.items.len(), 2);
        Ok(())
    }
}
