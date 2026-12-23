use std::fmt;
use std::time::{Duration, Instant};

use ironlark_mod_fetch::ContentKind;
use ironlark_mod_files::{ContentHash, FileKinds};
use serde::Deserialize;

use super::{Code, SendAddress, Timestamp, UploadId, UploadState};
use crate::output::Shown;

#[derive(Deserialize)]
pub struct SigninAddress {
    pub address: String,
}

#[derive(Deserialize)]
pub struct SessionAccount {
    pub account: Account,
    pub author: Option<Author>,
    #[serde(flatten)]
    pub age_and_content_kinds: Option<AgeAndContentKinds>,
}

#[derive(Deserialize)]
pub struct TokenAccount {
    pub author: Author,
    pub token: PresentedToken,
    #[serde(flatten)]
    pub age_and_content_kinds: Option<AgeAndContentKinds>,
}

/// How the account's holder is known to be an adult, and the content kinds the account allows, as a platform that
/// knows both names them; an older platform names neither.
#[derive(Deserialize)]
pub struct AgeAndContentKinds {
    #[serde(default)]
    pub age_basis: AgeBasis,
    pub allowed_content_kinds: Vec<ContentKind>,
}

/// How an account's holder is known to be an adult: not at all yet, by their own statement, or another way the
/// platform adds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum AgeBasis {
    #[default]
    NotStated,
    Stated,
    Other(String),
}

impl<'de> Deserialize<'de> for AgeBasis {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(
            match Option::<String>::deserialize(deserializer)?.as_deref() {
                None => Self::NotStated,
                Some("stated") => Self::Stated,
                Some(word) => Self::Other(word.to_string()),
            },
        )
    }
}

impl fmt::Display for AgeBasis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotStated => f.write_str("not stated"),
            Self::Stated => f.write_str("stated"),
            Self::Other(word) => write!(f, "{}", Shown(word)),
        }
    }
}

#[derive(Deserialize)]
pub struct AgeStatement {
    pub age_basis: AgeBasis,
}

#[derive(Deserialize)]
pub struct AllowedContentKinds {
    pub allowed_content_kinds: Vec<ContentKind>,
}

#[derive(Deserialize)]
pub struct Account {
    pub name: String,
    pub email: String,
}

#[derive(Deserialize)]
pub struct Author {
    pub handle: String,
}

#[derive(Deserialize)]
pub struct PresentedToken {
    pub label: String,
    pub ends_at: String,
}

#[derive(Deserialize)]
pub struct CreatedToken {
    pub token: String,
    pub label: String,
    pub ends_at: String,
}

#[derive(Deserialize)]
pub struct TokenList {
    pub tokens: Vec<ListedToken>,
}

#[derive(Deserialize)]
pub struct ListedToken {
    pub label: String,
    pub last_four: String,
    pub created_at: String,
    pub ends_at: String,
    pub last_used_on: Option<String>,
}

#[derive(Deserialize)]
pub struct RefusalAnswer {
    pub code: Option<Code>,
    pub message: Option<String>,
    #[serde(default)]
    pub reasons: Vec<Reason>,
}

impl RefusalAnswer {
    /// What an answer that is not the refusal shape says.
    pub const fn nothing() -> Self {
        Self {
            code: None,
            message: None,
            reasons: Vec::new(),
        }
    }
}

/// One file, or the whole upload when `file` is absent, and why it was refused.
#[derive(Debug, Deserialize)]
pub struct Reason {
    pub file: Option<String>,
    pub text: String,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.file {
            Some(file) => write!(f, "{}: {}", Shown(file), Shown(&self.text)),
            None => write!(f, "{}", Shown(&self.text)),
        }
    }
}

#[derive(Deserialize)]
pub struct FileKindsAnswer {
    pub kinds: FileKinds,
}

/// An upload as the platform answers it; `deadline` is when its send addresses end, by this machine's clock.
#[derive(Debug, Deserialize)]
pub struct Upload {
    #[serde(rename = "upload_id")]
    pub id: UploadId,
    pub state: UploadState,
    pub addresses_end_at: Option<Timestamp>,
    #[serde(default)]
    pub files_to_send: Vec<FileToSend>,
    #[serde(default)]
    pub reasons: Vec<Reason>,
    #[serde(skip)]
    pub deadline: Option<Instant>,
}

impl Upload {
    /// How long its send addresses still live; nothing when the answer named no end.
    pub fn time_left(&self) -> Duration {
        self.deadline.map_or(Duration::ZERO, |deadline| {
            deadline.saturating_duration_since(Instant::now())
        })
    }

    /// Places the addresses' end on this machine's clock, from the time the platform's own clock gave the answer.
    pub fn time_from(&mut self, answered_at: Option<&Timestamp>) {
        self.deadline = self.addresses_end_at.map(|end| {
            let left = answered_at.map_or_else(|| end.remaining(), |answered| end.since(answered));
            Instant::now() + left
        });
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct FileToSend {
    pub hash: ContentHash,
    pub size: u64,
    pub address: SendAddress,
    pub content_type: String,
}

#[derive(Deserialize)]
pub struct UploadList {
    pub uploads: Vec<Upload>,
}
