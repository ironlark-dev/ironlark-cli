use serde::{Deserialize, Deserializer};

/// The platform's codes this tool meets, each with its own sentence; any other code is the generic refusal of its status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Code {
    CredentialMissing,
    SessionRefused,
    TokenMalformed,
    TokenUnknown,
    TokenEnded,
    TokenExpired,
    NotAnAccount,
    SessionRequired,
    IdentityUnanswered,
    PermissionUnanswered,
    RequestsAtLimit,
    LiveTokensAtLimit,
    OpenUploadsAtLimit,
    StorageAtLimit,
    VersionsPerDayAtLimit,
    FilesMissing,
    UploadStateWrong,
    HandleInvalid,
    HandleReserved,
    HandleTaken,
    AuthorExists,
    NoAuthor,
    NoSuchAuthor,
    LabelInvalid,
    LabelInUse,
    NoSuchToken,
    BodyInvalid,
    Internal,
    ListUnreadable,
    ListLayoutUnknown,
    ListHashDiffers,
    ModIdInvalid,
    VersionInvalid,
    ContentKindUnknown,
    ContentKindLeftOut,
    FilesRefused,
    VersionTaken,
    UploadInFlight,
    NoSuchUpload,
    ModsTooMany,
    HashesTooMany,
    StoreFailed,
    NoSuchVersion,
    OfferingUnchanged,
    AuthorEnded,
    AgeBasisMissing,
    Other(String),
}

/// One code this tool knows: the variant, the word the platform writes, and the tool's sentence for it.
struct Known {
    code: Code,
    word: &'static str,
    sentence: &'static str,
}

impl Code {
    const KNOWN: [Known; 46] = [
        Known {
            code: Self::CredentialMissing,
            word: "credential_missing",
            sentence: "the call carried no credential; sign in with `ironlark-cli account signin`, or set IRONLARK_AUTHOR_TOKEN",
        },
        Known {
            code: Self::SessionRefused,
            word: "session_refused",
            sentence: "your session ended; sign in again with `ironlark-cli account signin`",
        },
        Known {
            code: Self::TokenMalformed,
            word: "token_malformed",
            sentence: "the token in IRONLARK_AUTHOR_TOKEN is not a token; make a new one with `ironlark-cli token create`",
        },
        Known {
            code: Self::TokenUnknown,
            word: "token_unknown",
            sentence: "the platform does not know the token in IRONLARK_AUTHOR_TOKEN; make a new one with `ironlark-cli token create`",
        },
        Known {
            code: Self::TokenEnded,
            word: "token_ended",
            sentence: "the token in IRONLARK_AUTHOR_TOKEN was ended; make a new token with `ironlark-cli token create`",
        },
        Known {
            code: Self::TokenExpired,
            word: "token_expired",
            sentence: "the token in IRONLARK_AUTHOR_TOKEN is past its end; make a new token with `ironlark-cli token create`",
        },
        Known {
            code: Self::NotAnAccount,
            word: "not_an_account",
            sentence: "this session belongs to no account; sign in again with `ironlark-cli account signin`",
        },
        Known {
            code: Self::SessionRequired,
            word: "session_required",
            sentence: "this command acts for an account, not a token; sign in with `ironlark-cli account signin`",
        },
        Known {
            code: Self::IdentityUnanswered,
            word: "identity_unanswered",
            sentence: "the platform's identity service did not answer; run the command again later",
        },
        Known {
            code: Self::PermissionUnanswered,
            word: "permission_unanswered",
            sentence: "the platform's permission service did not answer; run the command again later",
        },
        Known {
            code: Self::RequestsAtLimit,
            word: "requests_at_limit",
            sentence: "this account has made as many requests this hour as the platform takes; run the command again later",
        },
        Known {
            code: Self::LiveTokensAtLimit,
            word: "live_tokens_at_limit",
            sentence: "your author holds as many live tokens as it may; delete one with `ironlark-cli token delete <label>`, then make a new one",
        },
        Known {
            code: Self::OpenUploadsAtLimit,
            word: "open_uploads_at_limit",
            sentence: "your author has as many uploads in flight as it may; wait for one to end, or end one with `ironlark-cli upload cancel`",
        },
        Known {
            code: Self::StorageAtLimit,
            word: "storage_at_limit",
            sentence: "this version would pass the storage the platform keeps for your author",
        },
        Known {
            code: Self::VersionsPerDayAtLimit,
            word: "versions_per_day_at_limit",
            sentence: "your author has published as many versions in the last day as it may; publish again later",
        },
        Known {
            code: Self::FilesMissing,
            word: "files_missing",
            sentence: "not every file reached the store; run `ironlark-cli mod publish` again",
        },
        Known {
            code: Self::UploadStateWrong,
            word: "upload_state_wrong",
            sentence: "the upload is in a state that does not take this act",
        },
        Known {
            code: Self::HandleInvalid,
            word: "handle_invalid",
            sentence: "that is not a handle: lowercase letters, digits and single `-`, 3 to 32 characters",
        },
        Known {
            code: Self::HandleReserved,
            word: "handle_reserved",
            sentence: "the platform keeps that handle; choose another with `ironlark-cli author create <handle>`",
        },
        Known {
            code: Self::HandleTaken,
            word: "handle_taken",
            sentence: "another account holds that handle; choose another with `ironlark-cli author create <handle>`",
        },
        Known {
            code: Self::AuthorExists,
            word: "author_exists",
            sentence: "this account already holds an author; see it with `ironlark-cli account show`",
        },
        Known {
            code: Self::NoAuthor,
            word: "no_author",
            sentence: "this account has no author; create one with `ironlark-cli author create <handle>`",
        },
        Known {
            code: Self::NoSuchAuthor,
            word: "no_such_author",
            sentence: "the platform finds no author this account may act for; see yours with `ironlark-cli account show`",
        },
        Known {
            code: Self::LabelInvalid,
            word: "label_invalid",
            sentence: "that is not a label: lowercase letters, digits and `-`, at most 40 characters",
        },
        Known {
            code: Self::LabelInUse,
            word: "label_in_use",
            sentence: "a live token already has that label; choose another, or delete it with `ironlark-cli token delete <label>`",
        },
        Known {
            code: Self::NoSuchToken,
            word: "no_such_token",
            sentence: "no live token has that label; list them with `ironlark-cli token list`",
        },
        Known {
            code: Self::BodyInvalid,
            word: "body_invalid",
            sentence: "the platform could not read what this tool sent; update ironlark-cli",
        },
        Known {
            code: Self::Internal,
            word: "internal",
            sentence: "the platform failed on its side; run the command again later",
        },
        Known {
            code: Self::ListUnreadable,
            word: "list_unreadable",
            sentence: "the platform could not read the file list this tool wrote; update ironlark-cli",
        },
        Known {
            code: Self::ListLayoutUnknown,
            word: "list_layout_unknown",
            sentence: "the platform does not take this tool's file list layout; update ironlark-cli",
        },
        Known {
            code: Self::ListHashDiffers,
            word: "list_hash_differs",
            sentence: "the platform wrote another file list from these files; update ironlark-cli",
        },
        Known {
            code: Self::ModIdInvalid,
            word: "mod_id_invalid",
            sentence: "the platform does not take this mod's id; the author's handle and the folder's name must each be a name",
        },
        Known {
            code: Self::VersionInvalid,
            word: "version_invalid",
            sentence: "the platform does not take this version; write `[mod] version` in `mod.toml` as a semantic version without build metadata",
        },
        Known {
            code: Self::ContentKindUnknown,
            word: "content_kind_unknown",
            sentence: "the platform does not know that content kind; use one of the kinds it names below",
        },
        Known {
            code: Self::ContentKindLeftOut,
            word: "content_kind_left_out",
            sentence: "the newest version of this mod, or an unfinished upload of it, has a content kind, named below, that this version leaves out; give it again with `--content-kind <kind>`, or publish with `--without-content-kind <kind>` when this version does not have it",
        },
        Known {
            code: Self::FilesRefused,
            word: "files_refused",
            sentence: "the platform refused files of this mod; each is named below",
        },
        Known {
            code: Self::VersionTaken,
            word: "version_taken",
            sentence: "this version is published and is never replaced; raise `version` in `mod.toml` and publish again",
        },
        Known {
            code: Self::UploadInFlight,
            word: "upload_in_flight",
            sentence: "an upload of this version is in flight; wait for it, or end it with `ironlark-cli upload cancel <mod_id>@<version>`",
        },
        Known {
            code: Self::NoSuchUpload,
            word: "no_such_upload",
            sentence: "the platform finds no such upload of your author; run the command again",
        },
        Known {
            code: Self::ModsTooMany,
            word: "mods_too_many",
            sentence: "the platform takes fewer mods in one fetch; fetch them in smaller groups",
        },
        Known {
            code: Self::HashesTooMany,
            word: "hashes_too_many",
            sentence: "the platform takes fewer files in one request than this tool asked; update ironlark-cli",
        },
        Known {
            code: Self::StoreFailed,
            word: "store_failed",
            sentence: "the platform could not read a version's file list from its store; run the command again later",
        },
        Known {
            code: Self::NoSuchVersion,
            word: "no_such_version",
            sentence: "your author has no such version; check the id and the version",
        },
        Known {
            code: Self::OfferingUnchanged,
            word: "offering_unchanged",
            sentence: "the version is already as asked; nothing to change",
        },
        Known {
            code: Self::AuthorEnded,
            word: "author_ended",
            sentence: "staff ended your author; its versions can no longer be changed",
        },
        Known {
            code: Self::AgeBasisMissing,
            word: "age_basis_missing",
            sentence: "state your age first with `ironlark-cli account state-age`, then run this command again",
        },
    ];

    fn known(&self) -> Option<&'static Known> {
        Self::KNOWN.iter().find(|known| known.code == *self)
    }

    /// The code as the platform writes it.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Other(code) => code,
            known => known.known().map_or("", |known| known.word),
        }
    }

    /// What happened and what to do, in the tool's words; none for a code this tool does not know.
    pub fn sentence(&self) -> Option<&'static str> {
        self.known().map(|known| known.sentence)
    }

    /// The platform no longer accepts the credential the call presented.
    pub const fn refuses_the_credential(&self) -> bool {
        matches!(
            self,
            Self::CredentialMissing
                | Self::SessionRefused
                | Self::TokenMalformed
                | Self::TokenUnknown
                | Self::TokenEnded
                | Self::TokenExpired
                | Self::NotAnAccount
                | Self::SessionRequired
        )
    }

    pub const fn retry_may_succeed(&self) -> bool {
        matches!(
            self,
            Self::IdentityUnanswered
                | Self::PermissionUnanswered
                | Self::RequestsAtLimit
                | Self::LiveTokensAtLimit
                | Self::OpenUploadsAtLimit
                | Self::StorageAtLimit
                | Self::VersionsPerDayAtLimit
                | Self::StoreFailed
                | Self::Internal
        )
    }
}

impl From<String> for Code {
    fn from(code: String) -> Self {
        Self::KNOWN
            .iter()
            .find(|known| known.word == code)
            .map_or(Self::Other(code), |known| known.code.clone())
    }
}

impl<'de> Deserialize<'de> for Code {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_known_code_reads_back_as_written_and_has_its_sentence() {
        for known in Code::KNOWN {
            assert_eq!(Code::from(known.code.as_str().to_string()), known.code);
            assert!(
                known
                    .code
                    .sentence()
                    .is_some_and(|sentence| !sentence.is_empty())
            );
        }
    }

    #[test]
    fn a_code_this_tool_does_not_know_is_kept_as_written_and_has_no_sentence() {
        let other = Code::from("held_for_review".to_string());
        assert_eq!(other, Code::Other("held_for_review".to_string()));
        assert_eq!(other.sentence(), None);
    }

    #[test]
    fn every_code_at_a_limit_asks_for_a_retry() {
        for code in [
            "requests_at_limit",
            "live_tokens_at_limit",
            "open_uploads_at_limit",
            "storage_at_limit",
            "versions_per_day_at_limit",
            "identity_unanswered",
            "permission_unanswered",
        ] {
            assert!(Code::from(code.to_string()).retry_may_succeed(), "{code}");
        }
        assert!(!Code::from("upload_in_flight".to_string()).retry_may_succeed());
    }
}
