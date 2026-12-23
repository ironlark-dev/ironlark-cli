use anyhow::anyhow;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use ureq::http::header::CONTENT_TYPE;
use ureq::http::{Method, Request};

use crate::error::{Error, Refusal, Result};
use crate::http::{self, Answer, JSON, Redirects};
use crate::platform::{Address, Session};

const WRONG_EMAIL_OR_PASSWORD: &str = "the email or the password is wrong";
const INVALID_CREDENTIALS: u64 = 4_000_006;

/// The identity service's own calls for signing in and out, as the launcher and the site make them.
pub struct Identity<'a> {
    address: &'a Address,
    agent: ureq::Agent,
}

#[derive(Deserialize)]
struct SigninFlow {
    id: String,
}

#[derive(Deserialize)]
struct SignedIn {
    session_token: Session,
}

/// A refused sign-in: the flow again, with the reasons on it and on its fields.
#[derive(Deserialize)]
struct RefusedSignin {
    ui: FlowView,
}

#[derive(Deserialize)]
struct FlowView {
    messages: Option<Vec<FlowMessage>>,
    nodes: Option<Vec<FlowField>>,
}

#[derive(Deserialize)]
struct FlowField {
    messages: Option<Vec<FlowMessage>>,
}

#[derive(Deserialize)]
struct FlowMessage {
    id: u64,
    text: String,
    #[serde(rename = "type")]
    kind: MessageKind,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum MessageKind {
    Error,
    #[serde(other)]
    Other,
}

#[derive(Serialize)]
struct SessionToEnd<'a> {
    session_token: &'a Session,
}

impl<'a> Identity<'a> {
    pub fn new(address: &'a Address) -> Self {
        Self {
            address,
            agent: http::agent(http::SERVICE_TIMEOUT, Redirects::None),
        }
    }

    /// Opens a sign-in flow, then hands it the email and password.
    pub fn signin(&self, email: &str, password: &str) -> Result<Session> {
        let flow = self.open_signin_flow()?;
        let body = http::to_json(&serde_json::json!({
            "method": "password",
            "identifier": email,
            "password": password,
        }))?;
        let route = format!("/self-service/login?flow={}", flow.id);
        let answer = self.call(Method::POST, &route, Some(body))?;
        match answer.status {
            200 => self
                .parse::<SignedIn>(&answer)
                .map(|signed_in| signed_in.session_token),
            400 | 401 => Err(refused_signin(&answer).into()),
            _ => Err(self.unexpected("signing in", &answer)),
        }
    }

    /// Ended now, or already unknown here; any other answer leaves the session live.
    pub fn end(&self, session: &Session) -> Result<()> {
        let body = http::to_json(&SessionToEnd {
            session_token: session,
        })?;
        let answer = self.call(Method::DELETE, "/self-service/logout/api", Some(body))?;
        match answer.status {
            204 | 403 => Ok(()),
            _ => Err(Error::Unreachable(
                self.unanswered("ending the session", &answer),
            )),
        }
    }

    fn open_signin_flow(&self) -> Result<SigninFlow> {
        let answer = self.call(Method::GET, "/self-service/login/api", None)?;
        if !(200..=299).contains(&answer.status) {
            return Err(self.unexpected("opening a sign-in", &answer));
        }
        let flow: SigninFlow = self.parse(&answer)?;
        let plain = |character: char| character.is_ascii_alphanumeric() || character == '-';
        if !flow.id.chars().all(plain) {
            return Err(Error::Internal(anyhow!(
                "the identity service at {} opened a sign-in under an id that is not plain",
                self.address
            )));
        }
        Ok(flow)
    }

    fn call(&self, method: Method, route: &str, json: Option<Vec<u8>>) -> Result<Answer> {
        let expects_content = matches!(method, Method::POST | Method::PUT | Method::PATCH);
        let request = Request::builder()
            .method(method)
            .uri(self.address.route(route));
        let exchanged = match json {
            // Sent as `content-length: 0`, never as an empty chunked body (RFC 9110, section 8.6).
            None if expects_content => request
                .body(b"".as_slice())
                .map(|built| http::exchange(&self.agent, built)),
            None => request
                .body(())
                .map(|built| http::exchange(&self.agent, built)),
            Some(body) => request
                .header(CONTENT_TYPE, JSON)
                .body(body)
                .map(|built| http::exchange(&self.agent, built)),
        };
        exchanged
            .map_err(|error| {
                Error::Internal(anyhow!(error).context(format!("build a request to {route}")))
            })?
            .map_err(|error| {
                Error::Unreachable(
                    anyhow!(error)
                        .context(format!("reach the identity service at {}", self.address)),
                )
            })
    }

    fn parse<T: DeserializeOwned>(&self, answer: &Answer) -> Result<T> {
        serde_json::from_slice(&answer.body).map_err(|error| {
            Error::Internal(anyhow!(error).context(format!(
                "read the answer of the identity service at {}",
                self.address
            )))
        })
    }

    /// A limit or a failure may pass, so a retry may succeed; any other answer is a fault.
    fn unexpected(&self, doing: &str, answer: &Answer) -> Error {
        let said = self.unanswered(doing, answer);
        match answer.status {
            429 | 500..=599 => Error::Unreachable(said),
            _ => Error::Internal(said),
        }
    }

    fn unanswered(&self, doing: &str, answer: &Answer) -> anyhow::Error {
        let status = answer.status;
        let address = self.address;
        let answered =
            || anyhow!("the identity service at {address} answered {doing} with status {status}");
        match status {
            429 => {
                let limiting = format!("the identity service at {address} is limiting requests");
                answer.wait().map_or_else(
                    || anyhow!("{limiting}"),
                    |wait| anyhow!("{limiting}; {wait}"),
                )
            }
            500..=599 => {
                anyhow!(
                    "the identity service at {address} failed while {doing} with status {status}"
                )
            }
            300..=399 => answer.location.as_ref().map_or_else(answered, |location| {
                anyhow!("the identity service at {address} redirected to {location} while {doing}")
            }),
            _ => answered(),
        }
    }
}

/// A wrong email or password is told in one fixed sentence; any other reason in the service's words.
fn refused_signin(answer: &Answer) -> Refusal {
    let without_reason = || {
        Refusal::new(format!(
            "the identity service refused the sign-in with status {}",
            answer.status
        ))
    };
    let Ok(refused) = serde_json::from_slice::<RefusedSignin>(&answer.body) else {
        return without_reason();
    };
    let on_fields = refused
        .ui
        .nodes
        .into_iter()
        .flatten()
        .filter_map(|field| field.messages)
        .flatten();
    let errors: Vec<FlowMessage> = refused
        .ui
        .messages
        .into_iter()
        .flatten()
        .chain(on_fields)
        .filter(|message| message.kind == MessageKind::Error)
        .collect();
    if errors
        .iter()
        .any(|message| message.id == INVALID_CREDENTIALS)
    {
        return Refusal::new(WRONG_EMAIL_OR_PASSWORD);
    }
    errors.first().map_or_else(without_reason, |message| {
        Refusal::new(format!(
            "the identity service refused the sign-in: {}",
            message.text
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::stand_in::{Reply, StandIn};
    use crate::platform::Credential;

    const FLOW: &str = "8d5a0c8e-1f6b-4a7e-9c3d-2b4e6f8a0c1d";
    const WRONG: &str = r#"{"id":"x","ui":{"messages":[{"id":4000006,"text":"The provided credentials are invalid, check for spelling mistakes in your password or username, email address, or phone number.","type":"error"}],"nodes":[{"messages":[]}]}}"#;

    fn address(text: &str) -> Address {
        match Address::parse(text) {
            Ok(address) => address,
            Err(reason) => panic!("{text}: {reason}"),
        }
    }

    fn identity_service(submitted: Reply) -> StandIn {
        StandIn::answering(move |request| match request.path.as_str() {
            "/self-service/login/api" => Reply::json(200, &format!(r#"{{"id":"{FLOW}"}}"#)),
            _ => submitted.clone(),
        })
    }

    fn signin(stand_in: &str) -> Result<Session> {
        Identity::new(&address(stand_in)).signin("username@example.invalid", "secret words")
    }

    fn refused(stand_in: &StandIn) -> String {
        match signin(stand_in.address()) {
            Err(Error::Refused(refusal)) => refusal.to_string(),
            Err(other) => panic!("{other}"),
            Ok(_) => panic!("signed in"),
        }
    }

    #[test]
    fn the_right_password_opens_a_flow_then_submits_to_it_and_takes_the_session_token() {
        let stand_in = identity_service(Reply::json(
            200,
            r#"{"session_token":"opaque","session":{"identity":{"id":"x"}}}"#,
        ));
        let Ok(session) = signin(stand_in.address()) else {
            panic!("the signin failed");
        };
        assert_eq!(Credential::Session(&session).bearer(), "Bearer opaque");

        let heard = stand_in.heard();
        let [opened, submitted] = heard.as_slice() else {
            panic!("heard {} requests", heard.len());
        };
        assert_eq!(opened.method, "GET");
        assert_eq!(opened.path, "/self-service/login/api");
        assert_eq!(submitted.method, "POST");
        assert_eq!(submitted.path, format!("/self-service/login?flow={FLOW}"));
        assert_eq!(submitted.authorization, None);
        assert_eq!(
            submitted.body,
            r#"{"identifier":"username@example.invalid","method":"password","password":"secret words"}"#
        );
    }

    #[test]
    fn invalid_credentials_are_one_sentence_without_the_password() {
        let said = refused(&identity_service(Reply::json(400, WRONG)));
        assert_eq!(said, WRONG_EMAIL_OR_PASSWORD);
    }

    #[test]
    fn any_other_refusal_is_told_in_the_services_words() {
        let other = identity_service(Reply::json(
            400,
            r#"{"ui":{"messages":[{"id":4000099,"text":"The sign-in was refused for another reason.","type":"error"}]}}"#,
        ));
        assert_eq!(
            refused(&other),
            "the identity service refused the sign-in: The sign-in was refused for another reason."
        );
        let unreadable = identity_service(Reply::json(400, ""));
        assert_eq!(
            refused(&unreadable),
            "the identity service refused the sign-in with status 400"
        );
    }

    #[test]
    fn an_identity_service_that_fails_limits_or_is_not_there_may_be_retried() {
        let failing = identity_service(Reply::json(503, ""));
        assert!(matches!(
            signin(failing.address()),
            Err(Error::Unreachable(_))
        ));
        let limiting = identity_service(Reply::json(429, "").with_header("retry-after", "30"));
        match signin(limiting.address()) {
            Err(Error::Unreachable(cause)) => {
                assert!(cause.to_string().ends_with("wait 30 seconds"), "{cause}");
            }
            Err(other) => panic!("{other}"),
            Ok(_) => panic!("signed in"),
        }
        let gone = StandIn::hanging_up();
        assert!(matches!(signin(gone.address()), Err(Error::Unreachable(_))));
    }

    #[test]
    fn a_session_counts_as_ended_only_when_ended_or_unknown() {
        let session: Session = match serde_json::from_str(r#""opaque""#) {
            Ok(session) => session,
            Err(error) => panic!("{error}"),
        };
        for status in [204, 403] {
            let stand_in = StandIn::answering(move |_| Reply::json(status, ""));
            let ended = Identity::new(&address(stand_in.address())).end(&session);
            assert!(ended.is_ok(), "{status}");
        }
        for status in [200, 400, 401, 404, 405, 500, 503] {
            let stand_in = StandIn::answering(move |_| Reply::json(status, ""));
            let ended = Identity::new(&address(stand_in.address())).end(&session);
            assert!(matches!(ended, Err(Error::Unreachable(_))), "{status}");
        }
    }
}
