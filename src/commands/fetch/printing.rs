use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::anyhow;
use ironlark_mod_fetch::{
    CallError, ContentKind, FetchError, FetchEvent, FetchEvents, PlaceOutcome, SettledTo,
};

use crate::commands::account::ContentKindList;
use crate::error::{Error, Refusal, Result};
use crate::output::{self, Shown};
use crate::platform::Code;
use crate::sizes::{Bytes, Count, Files};

const RUN_AGAIN: &str = "run again later";
const UNAVAILABLE_ID: &str = "nothing was placed; correct or remove that id and run again";

/// Prints each fact of a fetch on standard error, and counts what it placed for a verdict after an error and the
/// ids it found unavailable.
pub struct Printer {
    /// The content folder a fetch writes into, which a line telling what else to fetch names; none for the cache.
    content: Option<PathBuf>,
    placed_before_an_error: AtomicU64,
    already: AtomicU64,
    unavailable: AtomicU64,
    not_allowed: AtomicU64,
}

impl Printer {
    pub fn fetching_into(content: &Path) -> Self {
        Self::of(Some(content.to_path_buf()))
    }

    pub const fn clearing_cache() -> Self {
        Self::of(None)
    }

    const fn of(content: Option<PathBuf>) -> Self {
        Self {
            content,
            placed_before_an_error: AtomicU64::new(0),
            already: AtomicU64::new(0),
            unavailable: AtomicU64::new(0),
            not_allowed: AtomicU64::new(0),
        }
    }

    /// The wanted mods the folder already held at their planned version before this run placed any.
    pub fn already_in_place(&self, count: u64) {
        self.already.store(count, Ordering::Relaxed);
    }

    /// The one line on standard output: how many wanted mods are in place, and how many this run placed.
    pub fn verdict(&self, outcome: &Result<PlaceOutcome>) -> Result<()> {
        outcome.as_ref().map_or_else(
            |_| match self.placed_before_an_error.load(Ordering::Relaxed) {
                0 => output::line("nothing placed"),
                placed => Self::in_place(self.already.load(Ordering::Relaxed) + placed, placed),
            },
            |outcome| Self::in_place(outcome.in_place.len() as u64, outcome.placed_now),
        )
    }

    /// The tool's error for a fetch error, naming one unavailable id or several, or the versions this account does
    /// not allow.
    pub fn error_of(&self, error: FetchError) -> Error {
        match error {
            FetchError::Unavailable => Refusal::new(self.nothing_placed()).into(),
            other => Self::told(other),
        }
    }

    fn nothing_placed(&self) -> &'static str {
        let unavailable = self.unavailable.load(Ordering::Relaxed);
        let not_allowed = self.not_allowed.load(Ordering::Relaxed);
        if unavailable > 1 {
            "nothing was placed; correct or remove those ids and run again"
        } else if unavailable == 0 && not_allowed > 1 {
            "nothing was placed; this account does not allow a content kind of those versions"
        } else if unavailable == 0 && not_allowed == 1 {
            "nothing was placed; this account does not allow a content kind of that version"
        } else {
            UNAVAILABLE_ID
        }
    }

    fn in_place(in_place: u64, placed_now: u64) -> Result<()> {
        let noun = if in_place == 1 { "mod" } else { "mods" };
        output::line(format_args!(
            "{} {noun} in place ({} placed now)",
            Count(in_place),
            Count(placed_now)
        ))
    }
}

impl FetchEvents for Printer {
    fn report(&self, event: FetchEvent) {
        let line = match event {
            FetchEvent::Taking { mod_id, version } => format!("{mod_id}: taking {version}"),
            FetchEvent::Unavailable { wanted } => {
                self.unavailable.fetch_add(1, Ordering::Relaxed);
                format!("{wanted}: unavailable (no such mod or version, or taken down)")
            }
            FetchEvent::ContentKindNotAllowed {
                mod_id,
                version,
                content_kinds,
            } => {
                self.not_allowed.fetch_add(1, Ordering::Relaxed);
                not_allowed_line(&format!("{mod_id}@{version}"), &content_kinds)
            }
            FetchEvent::NotOffered { mod_id, version } => format!(
                "{mod_id}@{version} is not offered by its author; it is fetched because its number was asked"
            ),
            FetchEvent::Fetching { files: 0, .. }
            | FetchEvent::Progress { .. }
            | FetchEvent::Proving { .. } => return,
            FetchEvent::Fetching {
                files,
                bytes,
                already_here,
            } => format!(
                "fetching {}, {} ({} already here)",
                Files(files),
                Bytes(bytes),
                Count(already_here)
            ),
            FetchEvent::Resuming { files, bytes } => {
                format!("resuming {}, {} already here", Files(files), Bytes(bytes))
            }
            FetchEvent::WaitingForFolder { path } => {
                format!(
                    "waiting for another fetch into {}",
                    Shown(&path.to_string_lossy())
                )
            }
            FetchEvent::WaitingForCache => "waiting for a fetch that uses the cache".to_string(),
            FetchEvent::Settled { mod_id, to } => {
                let now = match to {
                    SettledTo::Placed(version) => format!("placed at {version}"),
                    SettledTo::Absent => "absent".to_string(),
                };
                format!("{mod_id} was left half placed; it is now {now}")
            }
            FetchEvent::Placed { .. } => {
                self.placed_before_an_error.fetch_add(1, Ordering::Relaxed);
                return;
            }
            FetchEvent::NeedNotHere {
                mod_id,
                needs,
                version_range,
            } => format!(
                "{mod_id} needs {needs} {version_range}, which is not in this folder; fetch it too: ironlark-cli mod fetch {needs}{}",
                self.content
                    .as_deref()
                    .map_or_else(String::new, |content| format!(
                        " --content {}",
                        Pasted(content)
                    ))
            ),
            FetchEvent::UseRecordSetAside { path } => format!(
                "the cache's record of when each version was last used did not read; it was moved to {}",
                Shown(&path.to_string_lossy())
            ),
        };
        eprintln!("{line}");
    }
}

impl Printer {
    /// The tool's line for a fetch's error, and its exit code.
    pub fn told(error: FetchError) -> Error {
        let later = |line: String| Error::RetryLater(Refusal::new(line));
        match error {
            FetchError::Unavailable => Refusal::new(UNAVAILABLE_ID).into(),
            FetchError::FileUnavailable { hash } => Refusal::new(format!(
                "file {hash} of a wanted version is unavailable; nothing was placed"
            ))
            .into(),
            FetchError::SameHashTwoSizes { hash } => {
                Error::Internal(anyhow!("file {hash} is asked with two sizes"))
            }
            FetchError::FolderNotPlaced { path } => Refusal::new(format!(
                "{} was not placed by a fetch, so it is left as it is; move it away to let the fetch place this mod",
                Shown(&path.to_string_lossy())
            ))
            .into(),
            FetchError::ModIdInvalid { text } => Refusal::new(format!(
                "`{}` is not an id to fetch: write <author>:<name> or <author>:<name>@<version>",
                Shown(&text)
            ))
            .into(),
            FetchError::VersionInvalid { text } => Refusal::new(format!(
                "`{}` is not a version: write a semantic version such as 0.1.4",
                Shown(&text)
            ))
            .into(),
            FetchError::NotCached { mod_id } => {
                Error::Internal(anyhow!("{mod_id} is not in the cache"))
            }
            FetchError::AskedTwice { mod_id } => {
                Refusal::new(format!("{mod_id} is asked twice")).into()
            }
            FetchError::Call(CallError::Refused { code, message }) => {
                let code = code.map(Code::from);
                let line = code.as_ref().and_then(Code::sentence).map_or_else(
                    || Shown(&message).to_string(),
                    |sentence| format!("{sentence}\n  {}", Shown(&message)),
                );
                if code.as_ref().is_some_and(Code::retry_may_succeed) {
                    later(line)
                } else {
                    Refusal::new(line).into()
                }
            }
            FetchError::Call(CallError::Failed { cause }) => {
                later(format!("the platform failed: {}; {RUN_AGAIN}", Shown(&cause)))
            }
            FetchError::Call(CallError::Unreachable { cause }) => {
                later(format!("cannot reach {}; {RUN_AGAIN}", Shown(&cause)))
            }
            FetchError::Call(CallError::AddressEnded) => {
                later(format!("an address ended before any byte arrived; {RUN_AGAIN}"))
            }
            FetchError::AnswerMismatch => {
                later(format!("the platform's answer does not match the request; {RUN_AGAIN}"))
            }
            FetchError::RangeIgnored { from } => later(format!(
                "the platform's file storage ignored a read from byte {from}; {RUN_AGAIN}"
            )),
            FetchError::StoreStopped { hash } => later(format!(
                "the platform's file storage stopped answering while {hash} was read; the bytes that came are kept; run the command again"
            )),
            FetchError::FolderInUse { path } => later(format!(
                "{} is in use, probably by a running game; stop it and run the command again",
                Shown(&path.to_string_lossy())
            )),
            FetchError::ListDiffers { list_hash } => later(format!(
                "file list {list_hash} did not match its name twice; nothing wrong was placed; {RUN_AGAIN}"
            )),
            FetchError::FileDiffers { hash } => later(format!(
                "file {hash} did not match its name twice; nothing wrong was placed; {RUN_AGAIN}"
            )),
            FetchError::AddressEnded { hash } => later(format!(
                "an address for {hash} ended before any byte of it arrived; {RUN_AGAIN}"
            )),
            FetchError::LinkInFolder { path } => Refusal::new(format!(
                "{} is a link; ironlark-cli writes only into real folders",
                Shown(&path.to_string_lossy())
            ))
            .into(),
            FetchError::RecordUnreadable { path } => Refusal::new(format!(
                "{} cannot be read; move it aside to start this folder again",
                Shown(&path.to_string_lossy())
            ))
            .into(),
            FetchError::RecordLayoutUnknown { .. } => Refusal::new(
                "this folder's record is of a layout this tool cannot read; update ironlark-cli",
            )
            .into(),
            FetchError::PlacingUnfinished { mod_id } => later(format!(
                "a fetch stopped while placing {mod_id}; run the same command to finish it"
            )),
            FetchError::Stopped => Error::Internal(anyhow!("the fetch was stopped")),
            FetchError::Io { path, cause } => Error::Internal(anyhow!(
                "cannot write {}: {cause}",
                Shown(&path.to_string_lossy())
            )),
        }
    }
}

/// The line for a version whose content kinds this account does not allow.
fn not_allowed_line(version: &str, content_kinds: &[ContentKind]) -> String {
    match content_kinds {
        [kind] => {
            let kind = Shown(kind.as_str());
            format!(
                "{version}: has the content kind {kind}, which this account does not allow; allow it with `ironlark-cli account allow-content-kind {kind}`"
            )
        }
        kinds => format!(
            "{version}: has the content kinds {}, and this account does not allow one or more of them; allow each with `ironlark-cli account allow-content-kind <kind>`",
            ContentKindList { kinds }
        ),
    }
}

/// A path as a person pastes it into a shell: as it is when every character is plain, else in single quotes.
struct Pasted<'a>(&'a Path);

impl fmt::Display for Pasted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = self.0.to_string_lossy();
        let plain = text
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "/._-~:\\".contains(character));
        if plain {
            return write!(f, "{}", Shown(&text));
        }
        write!(f, "'{}'", Shown(&text.replace('\'', "'\\''")))
    }
}

#[cfg(test)]
mod tests {
    use ironlark_mod_fetch::Wanted;

    use super::*;

    fn not_allowed(
        printer: &Printer,
        mod_id: &str,
        kinds: &[&str],
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        printer.report(FetchEvent::ContentKindNotAllowed {
            mod_id: mod_id.parse()?,
            version: "0.1.0".parse()?,
            content_kinds: kinds.iter().map(|kind| ContentKind::new(*kind)).collect(),
        });
        Ok(())
    }

    #[test]
    fn a_fetch_of_versions_this_account_does_not_allow_ends_with_its_own_sentence()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let one = Printer::clearing_cache();
        not_allowed(&one, "mirren:grown", &["adult"])?;
        assert_eq!(
            one.error_of(FetchError::Unavailable).to_string(),
            "nothing was placed; this account does not allow a content kind of that version"
        );

        let two = Printer::clearing_cache();
        not_allowed(&two, "mirren:grown", &["adult"])?;
        not_allowed(&two, "mirren:other", &["adult", "violence"])?;
        assert_eq!(
            two.error_of(FetchError::Unavailable).to_string(),
            "nothing was placed; this account does not allow a content kind of those versions"
        );

        let mixed = Printer::clearing_cache();
        not_allowed(&mixed, "mirren:grown", &["adult"])?;
        mixed.report(FetchEvent::Unavailable {
            wanted: Wanted::parse("mirren:gone")?,
        });
        assert_eq!(
            mixed.error_of(FetchError::Unavailable).to_string(),
            UNAVAILABLE_ID
        );
        Ok(())
    }

    #[test]
    fn a_version_with_several_kinds_is_not_said_to_be_refused_for_each() {
        let kinds = [ContentKind::new("adult"), ContentKind::new("violence")];
        assert_eq!(
            not_allowed_line("mirren:grown@0.1.0", &kinds),
            "mirren:grown@0.1.0: has the content kinds adult, violence, and this account does not allow one or more of them; allow each with `ironlark-cli account allow-content-kind <kind>`"
        );
    }
}
