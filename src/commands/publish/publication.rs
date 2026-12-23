use super::hashing::Hashed;
use super::sending::Sending;
use super::waiting::Waiting;
use super::walk::Walked;
use crate::error::{Refusal, Result};
use crate::mods::{ModFolder, ModVersion};
use crate::platform::{Credential, Platform, Upload, UploadRequest, UploadState};

const REFUSED_BY_CHECKS: &str = "the platform's checks refused it";
const ABANDONED: &str = "the upload was abandoned before it was checked";

/// One publish of the mod in a folder, from its files to the upload's final state.
pub struct Publication<'a> {
    pub platform: &'a Platform<'a>,
    pub credential: Credential<'a>,
    pub folder: &'a ModFolder,
    pub mod_version: &'a ModVersion,
    pub content_kinds: &'a [String],
    pub without_content_kinds: &'a [String],
}

impl Publication<'_> {
    /// Walks, hashes, opens, sends, seals and waits; an accepted upload is the one success.
    pub fn publish(&self) -> Result<()> {
        let kinds = self.platform.file_kinds(self.credential)?;
        let walked = Walked::of(&self.folder.dir, &kinds)?;
        walked.refuse_oversized(&kinds)?;
        let hashed = Hashed::of(&walked.sent)?;
        let request = UploadRequest::new(
            self.mod_version,
            self.content_kinds,
            self.without_content_kinds,
            &hashed.list,
        )?;
        let opened = self.platform.open_upload(self.credential, &request)?;
        let upload = if opened.state == UploadState::Open {
            eprintln!("{}", hashed.sending_line(&opened.files_to_send));
            if let Some(line) = walked.left_out_line() {
                eprintln!("{line}");
            }
            Sending::new(
                self.platform,
                self.credential,
                &request,
                &hashed.sources,
                opened,
            )?
            .seal()?
        } else {
            opened
        };
        let waiting = Waiting {
            platform: self.platform,
            credential: self.credential,
        };
        Self::judged(&waiting.until_final(upload)?)
    }

    fn judged(ended: &Upload) -> Result<()> {
        match ended.state {
            UploadState::Accepted => Ok(()),
            UploadState::Refused => {
                let mut told = REFUSED_BY_CHECKS.to_string();
                for reason in &ended.reasons {
                    told.push_str("\n  ");
                    told.push_str(&reason.to_string());
                }
                Err(Refusal::new(told).into())
            }
            _ => Err(Refusal::new(ABANDONED).into()),
        }
    }
}
