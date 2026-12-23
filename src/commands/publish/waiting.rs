use std::thread;
use std::time::{Duration, Instant};

use crate::error::{Error, Refusal, Result};
use crate::platform::{Code, Credential, Platform, Upload, UploadState};

const QUICK_POLLS_FOR: Duration = Duration::from_secs(10);
const QUICK_POLL: Duration = Duration::from_secs(1);
const SLOW_POLL: Duration = Duration::from_secs(3);
const FAILED_POLLS_MAX: u32 = 3;
const UNKNOWN_POLLS_MAX: u32 = 20;
const TOKEN_ENDED: &str = "the token ended; the upload may still complete";
const SESSION_ENDED: &str = "the session ended, and the upload goes on without it; sign in again with `ironlark-cli account signin`, then run `ironlark-cli mod publish` again for its verdict";

/// Reads an upload until it ends, for one caller of the platform.
pub struct Waiting<'a> {
    pub platform: &'a Platform<'a>,
    pub credential: Credential<'a>,
}

impl Waiting<'_> {
    /// Reads the upload quickly at first and then slowly, until it is accepted, refused or abandoned.
    pub fn until_final(&self, mut upload: Upload) -> Result<Upload> {
        eprintln!("checking");
        let started = Instant::now();
        let mut last = UploadState::Checking;
        let mut unknown_polls = 0;
        while !upload.state.is_final() {
            if upload.state != last {
                if matches!(
                    upload.state,
                    UploadState::Passed | UploadState::Storing | UploadState::Other(_)
                ) {
                    eprintln!("{}", upload.state);
                }
                last = upload.state.clone();
            }
            if let UploadState::Other(state) = &upload.state {
                unknown_polls += 1;
                if unknown_polls > UNKNOWN_POLLS_MAX {
                    return Err(Error::RetryLater(Refusal::new(format!(
                        "the platform answers a state this tool does not know, {}; update ironlark-cli",
                        crate::output::Shown(state)
                    ))));
                }
            } else {
                unknown_polls = 0;
            }
            thread::sleep(if started.elapsed() < QUICK_POLLS_FOR {
                QUICK_POLL
            } else {
                SLOW_POLL
            });
            upload = self.read_again(&upload)?;
        }
        Ok(upload)
    }

    /// One read of the upload, tried again on a failure that passes; a credential the platform refuses ends the wait.
    fn read_again(&self, upload: &Upload) -> Result<Upload> {
        let mut failed = 0;
        loop {
            match self.platform.upload(self.credential, &upload.id) {
                Err(Error::Platform(refusal))
                    if refusal.code().is_some_and(Code::refuses_the_credential) =>
                {
                    let ended = match self.credential {
                        Credential::Session(_) => SESSION_ENDED,
                        Credential::Token(_) => TOKEN_ENDED,
                    };
                    return Err(Refusal::new(ended).into());
                }
                Err(error) if error.exit_code() == 3 && failed < FAILED_POLLS_MAX => {
                    failed += 1;
                    thread::sleep(SLOW_POLL);
                }
                read => return read,
            }
        }
    }
}
