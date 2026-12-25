use std::collections::HashMap;
use std::io::{self, ErrorKind};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use anyhow::anyhow;
use ironlark_mod_files::ContentHash;
use ureq::SendBody;
use ureq::http::header::{CONTENT_LENGTH, CONTENT_TYPE};
use ureq::http::{Method, Request};

use super::send_body::{FileBody, Reading};
use super::walk::Found;
use crate::error::{Error, Refusal, Result};
use crate::http::{self, SpeedFloor};
use crate::logger;
use crate::output::Shown;
use crate::platform::{Code, Credential, FileToSend, Platform, Upload, UploadId, UploadRequest};

const SENDS_AT_ONCE: usize = 4;
/// The pauses before each new try of a send that was cut or failed: three tries in a row, then the store has stopped.
const RETRY_PAUSES: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(2)];
const START_MARGIN: Duration = Duration::from_secs(30);

/// Sends the files an open upload awaits, opening it again for fresh send addresses when time runs short.
pub struct Sending<'a> {
    platform: &'a Platform<'a>,
    credential: Credential<'a>,
    request: &'a UploadRequest,
    sources: &'a HashMap<ContentHash, &'a Found>,
    agent: ureq::Agent,
    current: Mutex<Awaited>,
}

/// The upload as the platform last answered it, with the files it awaits indexed by hash.
struct Awaited {
    upload: Upload,
    files: HashMap<ContentHash, FileToSend>,
}

impl Awaited {
    /// Indexes the answer's files, refusing it whole when one send address breaks the rule.
    fn of(mut upload: Upload) -> Result<Self> {
        let files: HashMap<ContentHash, FileToSend> = upload
            .files_to_send
            .drain(..)
            .map(|file| (file.hash, file))
            .collect();
        for file in files.values() {
            if let Err(reason) = file.address.check() {
                return Err(Refusal::new(format!(
                    "the platform names a send address on {}, which is not usable: {reason}",
                    Shown(&file.address.host())
                ))
                .into());
            }
        }
        Ok(Self { upload, files })
    }
}

enum SendFailure {
    Changed,
    Unreadable(io::Error),
    Refused(u16),
    Failed(anyhow::Error),
}

/// Whether a file's send may still open the upload again for a fresh address.
#[derive(Clone, Copy)]
enum Refresh {
    Allowed,
    Spent,
}

impl<'a> Sending<'a> {
    pub fn new(
        platform: &'a Platform<'a>,
        credential: Credential<'a>,
        request: &'a UploadRequest,
        sources: &'a HashMap<ContentHash, &'a Found>,
        opened: Upload,
    ) -> Result<Self> {
        Ok(Self {
            platform,
            credential,
            request,
            sources,
            agent: http::store_agent(),
            current: Mutex::new(Awaited::of(opened)?),
        })
    }

    /// Sends what the upload awaits and seals it; files that did not arrive are sent once more before a second seal.
    pub fn seal(&self) -> Result<Upload> {
        self.send_all()?;
        match self
            .platform
            .seal_upload(self.credential, &self.upload_id()?)
        {
            Err(Error::Platform(refusal)) if refusal.code() == Some(&Code::FilesMissing) => {
                self.reopen()?;
                self.send_all()?;
                self.platform
                    .seal_upload(self.credential, &self.upload_id()?)
            }
            sealed => sealed,
        }
    }

    /// The upload as the platform last answered for it; opening it again may have named another.
    fn upload_id(&self) -> Result<UploadId> {
        Ok(self.current()?.upload.id.clone())
    }

    fn reopen(&self) -> Result<()> {
        let reopened = Awaited::of(self.platform.open_upload(self.credential, self.request)?)?;
        *self.current()? = reopened;
        Ok(())
    }

    /// Sends every file the upload awaits, at once up to a bound; the first failure stops the rest.
    fn send_all(&self) -> Result<()> {
        let awaited: Vec<ContentHash> = self.current()?.files.keys().copied().collect();
        let at_once = SENDS_AT_ONCE.min(awaited.len());
        let pending = Mutex::new(awaited);
        thread::scope(|scope| {
            let senders: Vec<_> = (0..at_once)
                .map(|_| scope.spawn(|| self.sender(&pending)))
                .collect();
            senders.into_iter().try_for_each(|sender| {
                sender
                    .join()
                    .map_err(|_| Error::Internal(anyhow!("a sending thread stopped")))?
            })
        })
    }

    fn sender(&self, pending: &Mutex<Vec<ContentHash>>) -> Result<()> {
        loop {
            let next = pending
                .lock()
                .map_err(|_| Error::Internal(anyhow!("the list of files to send is poisoned")))?
                .pop();
            let Some(hash) = next else {
                return Ok(());
            };
            if let Err(error) = self.send_one(hash) {
                if let Ok(mut left) = pending.lock() {
                    left.clear();
                }
                return Err(error);
            }
        }
    }

    fn send_one(&self, hash: ContentHash) -> Result<()> {
        let Some(found) = self.sources.get(&hash) else {
            return Err(Error::Internal(anyhow!(
                "the platform awaits {hash}, which no listed file has"
            )));
        };
        let Some(mut file) = self.reopen_if_short(hash)? else {
            return Ok(());
        };
        let mut refresh = Refresh::Allowed;
        let mut pauses = RETRY_PAUSES.iter();
        loop {
            let failure = match self.attempt(&file, found) {
                Ok(()) => return Ok(()),
                Err(failure) => failure,
            };
            match failure {
                SendFailure::Changed => {
                    return Err(Refusal::new(format!(
                        "{} changed while it was being sent",
                        Shown(found.path.as_str())
                    ))
                    .into());
                }
                SendFailure::Unreadable(cause) => {
                    return Err(Refusal::new(format!(
                        "{} cannot be read: {cause}",
                        Shown(found.path.as_str())
                    ))
                    .into());
                }
                SendFailure::Refused(400 | 403) if matches!(refresh, Refresh::Allowed) => {
                    refresh = Refresh::Spent;
                    self.reopen()?;
                    match self.awaited(hash)? {
                        Some(fresh) => file = fresh,
                        None => return Ok(()),
                    }
                }
                SendFailure::Refused(status) => {
                    return Err(Error::RetryLater(Refusal::new(format!(
                        "the store refused {} with status {status}",
                        Shown(found.path.as_str())
                    ))));
                }
                SendFailure::Failed(cause) => {
                    let Some(pause) = pauses.next() else {
                        tracing::debug!(target: logger::target::CLI, cause = %cause, "the last send failed");
                        return Err(Error::RetryLater(Refusal::new(format!(
                            "the platform's file storage stopped answering while {} was sent; run the command again",
                            Shown(found.path.as_str())
                        ))));
                    };
                    thread::sleep(*pause);
                }
            }
        }
    }

    /// The file's send address, opening the upload again first when the address would end before a send at 1 MB/s.
    fn reopen_if_short(&self, hash: ContentHash) -> Result<Option<FileToSend>> {
        let Some(file) = self.awaited(hash)? else {
            return Ok(None);
        };
        let needed = START_MARGIN + Duration::from_micros(file.size);
        if self.current()?.upload.time_left() >= needed {
            return Ok(Some(file));
        }
        self.reopen()?;
        self.awaited(hash)
    }

    fn awaited(&self, hash: ContentHash) -> Result<Option<FileToSend>> {
        Ok(self.current()?.files.get(&hash).cloned())
    }

    fn attempt(&self, file: &FileToSend, found: &Found) -> std::result::Result<(), SendFailure> {
        let opened = found.open().map_err(|error| match error.kind() {
            ErrorKind::NotFound => SendFailure::Changed,
            _ => SendFailure::Unreadable(error),
        })?;
        let mut body = FileBody::new(opened, file);
        let request = Request::builder()
            .method(Method::PUT)
            .uri(file.address.as_str())
            .header(CONTENT_TYPE, file.content_type.as_str())
            .header(CONTENT_LENGTH, file.size)
            .body(SendBody::from_reader(&mut body))
            .map_err(|_| {
                SendFailure::Failed(anyhow!("the send to {} could not be written", file.address))
            })?;
        let request = self
            .agent
            .configure_request(request)
            .timeout_send_body(Some(SpeedFloor::STORE.time_for(file.size)))
            .build();
        let answered = http::exchange(&self.agent, request);
        match body.reading {
            Reading::Changed => Err(SendFailure::Changed),
            Reading::Matched => match answered {
                Ok(answer) if (200..300).contains(&answer.status) => Ok(()),
                Ok(answer) if (400..500).contains(&answer.status) => {
                    Err(SendFailure::Refused(answer.status))
                }
                Ok(answer) => Err(SendFailure::Failed(anyhow!(
                    "the store answered with status {}",
                    answer.status
                ))),
                Err(error) => Err(SendFailure::Failed(anyhow!(error))),
            },
            Reading::Ongoing => match answered {
                Ok(answer) if (400..500).contains(&answer.status) => {
                    Err(SendFailure::Refused(answer.status))
                }
                Ok(answer) => Err(SendFailure::Failed(anyhow!(
                    "the store answered with status {} before the whole file was sent",
                    answer.status
                ))),
                Err(error) => Err(SendFailure::Failed(anyhow!(error))),
            },
        }
    }

    fn current(&self) -> Result<MutexGuard<'_, Awaited>> {
        self.current
            .lock()
            .map_err(|_| Error::Internal(anyhow!("the upload being sent is poisoned")))
    }
}
