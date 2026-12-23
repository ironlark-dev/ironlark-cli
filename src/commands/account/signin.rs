use crate::error::{Ending, Error, Refusal, Result};
use crate::identity::Identity;
use crate::output;
use crate::platform::{Address, Platform, TOKEN_VARIABLE};
use crate::run::Run;
use crate::signin::SigninFile;

pub const SIGNIN_HELP: &str = "The session is kept in signin.toml in the tool's configuration directory, whatever --config names; on Linux and macOS it is readable by you alone. A pipeline does not sign in: it sets IRONLARK_AUTHOR_TOKEN to a token from `ironlark-cli token create`.";

const STILL_HERE: &str = "the session was not ended, so it stays on this machine; run `ironlark-cli account signout` again";

/// What became of the session a sign-in replaced.
#[derive(Debug)]
enum PreviousSession {
    Absent,
    Ended,
    NotEnded(Error),
}

pub fn signin(run: &Run) -> Result<()> {
    let address = run.platform_address()?;
    let prompt = run.prompt();
    if !prompt.is_asking() {
        return Err(Refusal::new(format!(
            "signing in asks for a password at a terminal; a pipeline sets {TOKEN_VARIABLE} instead"
        ))
        .into());
    }
    let file = SigninFile::open()?;
    let identity_address = Platform::new(&address).signin_address()?;
    prompt.note(&format!("signing in at {identity_address}"));

    let email = prompt.text("Email", None, |typed| {
        if typed.trim().is_empty() {
            Err("an email cannot be empty".to_string())
        } else {
            Ok(())
        }
    })?;
    let password = prompt.secret("Password")?;

    let identity = Identity::new(&identity_address);
    let previous = signin_with(file, &address, &identity, email.trim(), &password)?;
    output::line(format_args!("signed in to {address}"))?;
    if let PreviousSession::NotEnded(error) = previous {
        eprintln!(
            "the session this sign-in replaced may still be live at the identity service: {error}"
        );
    }
    Ok(())
}

/// The new session is stored before the one it replaces is ended, so a failed end loses nothing.
fn signin_with(
    mut file: SigninFile,
    address: &Address,
    identity: &Identity<'_>,
    email: &str,
    password: &str,
) -> Result<PreviousSession> {
    let session = identity.signin(email, password)?;
    let replaced = file.keep(address, session);
    file.write()?;
    let Some(previous) = replaced else {
        return Ok(PreviousSession::Absent);
    };
    Ok(match identity.end(&previous) {
        Ok(()) => PreviousSession::Ended,
        Err(error) => PreviousSession::NotEnded(error),
    })
}

/// The session is removed here only once the identity service has ended it or no longer knows it.
pub fn signout(run: &Run) -> Result<()> {
    let address = run.platform_address()?;
    let mut file = SigninFile::open()?;
    let Some(session) = file.session(&address) else {
        return Err(Refusal::new(format!("not signed in to {address}")).into());
    };
    Platform::new(&address)
        .signin_address()
        .and_then(|identity_address| Identity::new(&identity_address).end(session))
        .map_err(still_here)?;
    file.forget(&address);
    file.write()?;
    output::line(format_args!("signed out of {address}"))
}

fn still_here(error: Error) -> Error {
    match error {
        Error::Unreachable(cause) => Error::Unreachable(cause.context(STILL_HERE)),
        Error::Platform(refusal) if refusal.ending() != Ending::Refused => {
            Error::Platform(refusal.with_hint(STILL_HERE))
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::http::stand_in::{Reply, StandIn};
    use crate::signin;

    const SESSION_ANSWER: &str = r#"{"session_token":"new-session"}"#;
    const WRONG: &str = r#"{"ui":{"messages":[{"id":4000006,"text":"The provided credentials are invalid.","type":"error"}]}}"#;

    struct Place {
        directory: tempfile::TempDir,
    }

    impl Place {
        fn path(&self) -> PathBuf {
            self.directory.path().join(signin::FILE_NAME)
        }
    }

    fn place() -> Place {
        match tempfile::TempDir::new() {
            Ok(directory) => Place { directory },
            Err(error) => panic!("no temporary directory: {error}"),
        }
    }

    fn address_of(text: &str) -> Address {
        match Address::parse(text) {
            Ok(address) => address,
            Err(reason) => panic!("{text}: {reason}"),
        }
    }

    fn file_at(path: &Path) -> SigninFile {
        match SigninFile::read(path) {
            Ok(file) => file,
            Err(error) => panic!("{error}"),
        }
    }

    fn text_of(path: &Path) -> String {
        match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => panic!("{error}"),
        }
    }

    fn identity_service(submitted: Reply, ended: Reply) -> StandIn {
        StandIn::answering(move |request| match request.path.as_str() {
            "/self-service/login/api" => Reply::json(200, r#"{"id":"flow"}"#),
            "/self-service/logout/api" => ended.clone(),
            _ => submitted.clone(),
        })
    }

    fn sign_in(place: &Place, address: &Address, identity: &StandIn) -> Result<PreviousSession> {
        let identity_address = address_of(identity.address());
        signin_with(
            file_at(&place.path()),
            address,
            &Identity::new(&identity_address),
            "username@example.invalid",
            "secret words",
        )
    }

    fn signed_in_before(place: &Place, address: &Address) {
        let mut file = file_at(&place.path());
        let session = match serde_json::from_str(r#""old-session""#) {
            Ok(session) => session,
            Err(error) => panic!("{error}"),
        };
        file.keep(address, session);
        if let Err(error) = file.write() {
            panic!("{error}");
        }
    }

    #[test]
    fn a_signin_stores_the_session_for_the_platform() {
        let place = place();
        let platform = address_of("https://example.invalid");
        let identity = identity_service(Reply::json(200, SESSION_ANSWER), Reply::json(204, ""));
        assert!(matches!(
            sign_in(&place, &platform, &identity),
            Ok(PreviousSession::Absent)
        ));
        assert_eq!(
            text_of(&place.path()),
            "[[signin]]\nplatform = \"https://example.invalid\"\nsession = \"new-session\"\n"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(place.path()).map(|metadata| metadata.permissions().mode());
            assert!(
                matches!(mode, Ok(mode) if mode & 0o777 == 0o600),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn a_refused_password_leaves_the_file_as_it_was() {
        let place = place();
        let platform = address_of("https://example.invalid");
        signed_in_before(&place, &platform);
        let before = text_of(&place.path());
        let identity = identity_service(Reply::json(400, WRONG), Reply::json(204, ""));
        match sign_in(&place, &platform, &identity) {
            Err(Error::Refused(refusal)) => {
                assert_eq!(refusal.to_string(), "the email or the password is wrong");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(text_of(&place.path()), before);
    }

    #[test]
    fn signing_in_again_ends_the_session_it_replaces() {
        let place = place();
        let platform = address_of("https://example.invalid");
        signed_in_before(&place, &platform);
        let identity = identity_service(Reply::json(200, SESSION_ANSWER), Reply::json(204, ""));
        assert!(matches!(
            sign_in(&place, &platform, &identity),
            Ok(PreviousSession::Ended)
        ));
        let heard = identity.heard();
        let Some(ended) = heard
            .iter()
            .find(|request| request.path == "/self-service/logout/api")
        else {
            panic!("the replaced session was not ended");
        };
        assert_eq!(ended.body, r#"{"session_token":"old-session"}"#);
        let kept = text_of(&place.path());
        assert!(
            kept.contains("new-session") && !kept.contains("old-session"),
            "{kept}"
        );
    }

    #[test]
    fn a_replaced_session_that_cannot_be_ended_does_not_undo_the_signin() {
        let place = place();
        let platform = address_of("https://example.invalid");
        signed_in_before(&place, &platform);
        let identity = identity_service(Reply::json(200, SESSION_ANSWER), Reply::json(503, ""));
        assert!(matches!(
            sign_in(&place, &platform, &identity),
            Ok(PreviousSession::NotEnded(Error::Unreachable(_)))
        ));
        assert!(text_of(&place.path()).contains("new-session"));
    }

    #[test]
    fn an_identity_service_that_cannot_be_reached_may_be_retried_and_changes_nothing() {
        let place = place();
        let platform = address_of("https://example.invalid");
        let gone = StandIn::hanging_up();
        assert!(matches!(
            sign_in(&place, &platform, &gone),
            Err(Error::Unreachable(_))
        ));
        assert!(!place.path().exists());
    }

    #[test]
    fn the_platform_names_where_to_sign_in_and_is_held_to_the_address_rule() {
        let named =
            StandIn::answering(|_| Reply::json(200, r#"{"address":"https://id.example.invalid"}"#));
        let platform = address_of(named.address());
        match Platform::new(&platform).signin_address() {
            Ok(identity) => assert_eq!(identity.as_str(), "https://id.example.invalid"),
            Err(error) => panic!("{error}"),
        }

        let plain =
            StandIn::answering(|_| Reply::json(200, r#"{"address":"http://id.example.invalid"}"#));
        let platform = address_of(plain.address());
        match Platform::new(&platform).signin_address() {
            Err(Error::Refused(refusal)) => {
                assert!(
                    refusal.to_string().contains("which is not usable"),
                    "{refusal}"
                );
            }
            other => panic!("{other:?}"),
        }

        let gone = StandIn::hanging_up();
        let platform = address_of(gone.address());
        assert!(matches!(
            Platform::new(&platform).signin_address(),
            Err(Error::Unreachable(_))
        ));
    }
}
