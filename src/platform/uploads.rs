use ironlark_mod_files::{ContentHash, FileKinds, FileList, ListedFile};
use serde::Serialize;
use ureq::http::Method;

use super::answers::{FileKindsAnswer, Upload, UploadList};
use super::{Credential, Platform, UploadId};
use crate::error::{Error, Refusal, Result};
use crate::http;
use crate::logger;
use crate::mods::ModVersion;

const KINDS_UNREADABLE: &str =
    "the platform accepts file kinds this tool cannot read; update ironlark-cli";

/// What opening an upload asks for, written once: the version, its content kinds, and the files as the file list names
/// them.
pub struct UploadRequest {
    body: Vec<u8>,
}

#[derive(Serialize)]
struct Written<'a> {
    mod_id: String,
    version: String,
    content_kinds: &'a [String],
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    without_content_kinds: &'a [String],
    list_layout: u32,
    list_hash: ContentHash,
    files: &'a [ListedFile],
}

impl UploadRequest {
    pub fn new(
        mod_version: &ModVersion,
        content_kinds: &[String],
        without_content_kinds: &[String],
        list: &FileList,
    ) -> Result<Self> {
        let body = http::to_json(&Written {
            mod_id: mod_version.mod_id().to_string(),
            version: mod_version.version().to_string(),
            content_kinds,
            without_content_kinds,
            list_layout: FileList::LAYOUT,
            list_hash: list.hash(),
            files: list.files(),
        })?;
        Ok(Self { body })
    }
}

impl Platform<'_> {
    /// The kinds of file the platform accepts; a kind this tool cannot read refuses, so no file is left out unseen.
    pub fn file_kinds(&self, caller: Credential<'_>) -> Result<FileKinds> {
        let body = self.call(Method::GET, "/v1/mod-file-kinds", Some(caller), None)?;
        let json: serde_json::Value = serde_json::from_slice(&body).map_err(|error| {
            Error::Internal(anyhow::Error::new(error).context("read the platform's file kinds"))
        })?;
        serde_json::from_value::<FileKindsAnswer>(json)
            .map(|answer| answer.kinds)
            .map_err(|error| {
                tracing::debug!(target: logger::target::CLI, %error, "file kinds not read");
                Refusal::new(KINDS_UNREADABLE).into()
            })
    }

    /// Opens an upload, or opens again the one in flight with the same files for fresh send addresses.
    pub fn open_upload(&self, caller: Credential<'_>, request: &UploadRequest) -> Result<Upload> {
        let dated = self.read_dated::<Upload>(
            Method::POST,
            "/v1/mod-uploads",
            Some(caller),
            Some(&request.body),
        )?;
        let mut upload = dated.read;
        upload.time_from(dated.answered_at.as_ref());
        Ok(upload)
    }

    pub fn seal_upload(&self, caller: Credential<'_>, upload_id: &UploadId) -> Result<Upload> {
        let route = format!("/v1/mod-uploads/{upload_id}/seal");
        self.read(Method::POST, &route, Some(caller), None)
    }

    pub fn upload(&self, caller: Credential<'_>, upload_id: &UploadId) -> Result<Upload> {
        let route = format!("/v1/mod-uploads/{upload_id}");
        self.read(Method::GET, &route, Some(caller), None)
    }

    /// The uploads of this version in flight, zero or one.
    pub fn uploads(&self, caller: Credential<'_>, mod_version: &ModVersion) -> Result<Vec<Upload>> {
        let route = format!(
            "/v1/mod-uploads?mod_id={}&version={}",
            mod_version.mod_id(),
            mod_version.version()
        );
        let list: UploadList = self.read(Method::GET, &route, Some(caller), None)?;
        Ok(list.uploads)
    }

    pub fn cancel_upload(&self, caller: Credential<'_>, upload_id: &UploadId) -> Result<Upload> {
        let route = format!("/v1/mod-uploads/{upload_id}/cancel");
        self.read(Method::POST, &route, Some(caller), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authors::Token;
    use crate::http::stand_in::{Reply, StandIn};
    use crate::mods::ModVersion;
    use crate::platform::Address;

    const TOKEN: &str =
        "ilk_author_username_00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    #[test]
    fn an_open_sends_the_request_as_json_with_the_token() {
        let platform = StandIn::answering(|_| {
            Reply::json(
                201,
                r#"{"upload_id":"0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b","state":"open","files_to_send":[]}"#,
            )
        });
        let Ok(address) = Address::parse(platform.address()) else {
            panic!("the stand-in's address was refused");
        };
        let Ok(token) = Token::parse(TOKEN) else {
            panic!("the fixture is not a token");
        };
        let Ok(mod_version) = ModVersion::parse("username:echo@0.1.0") else {
            panic!("the fixture is not a mod version");
        };
        let list = match FileList::new(Vec::new()) {
            Ok(list) => list,
            Err(refusal) => panic!("{refusal}"),
        };
        let request = match UploadRequest::new(&mod_version, &[], &[], &list) {
            Ok(request) => request,
            Err(error) => panic!("{error}"),
        };
        if let Err(error) = Platform::new(&address).open_upload(Credential::Token(&token), &request)
        {
            panic!("{error}");
        }

        let heard = platform.heard();
        let [open] = heard.as_slice() else {
            panic!("heard {} requests", heard.len());
        };
        assert_eq!(open.content_type.as_deref(), Some("application/json"));
        assert_eq!(open.authorization, Some(format!("Bearer {TOKEN}")));
        assert_eq!(
            open.body,
            format!(
                r#"{{"mod_id":"username:echo","version":"0.1.0","content_kinds":[],"list_layout":1,"list_hash":"{}","files":[]}}"#,
                ContentHash::of(b"ironlark-file-list 1\n")
            )
        );
    }
}
