use anyhow::anyhow;
use ironlark_mod_fetch::ContentKind;
use serde::de::DeserializeOwned;
use ureq::http::header::{AUTHORIZATION, CONTENT_TYPE};
use ureq::http::{Method, Request};

use super::answers::{
    AgeStatement, AllowedContentKinds, Author, CreatedToken, ListedToken, RefusalAnswer,
    SessionAccount, SigninAddress, TokenAccount, TokenList,
};
use super::{Address, Credential, PlatformRefusal, Session, Timestamp};
use crate::authors::{Handle, Label, Token};
use crate::error::{Error, Refusal, Result};
use crate::http::{self, Answer, JSON, Redirects};
use crate::output::Shown;

/// An answer, and when the platform's clock says it was given.
pub struct Dated<T> {
    pub read: T,
    pub answered_at: Option<Timestamp>,
}

/// Every call the tool makes to the platform, one method per route.
pub struct Platform<'a> {
    address: &'a Address,
    agent: ureq::Agent,
}

impl<'a> Platform<'a> {
    pub fn new(address: &'a Address) -> Self {
        Self {
            address,
            agent: http::agent(http::SERVICE_TIMEOUT, Redirects::None),
        }
    }

    /// Where an account signs in: the identity service, held to the same rule as the platform.
    pub fn signin_address(&self) -> Result<Address> {
        let answer: SigninAddress = self.read(Method::GET, "/v1/signin", None, None)?;
        Address::parse(&answer.address).map_err(|reason| {
            Refusal::new(format!(
                "the platform at {} names {} for signing in, which is not usable: {reason}",
                self.address,
                Shown(&answer.address)
            ))
            .into()
        })
    }

    pub fn account_of_session(&self, session: &Session) -> Result<SessionAccount> {
        let caller = Credential::Session(session);
        self.read(Method::GET, "/v1/account", Some(caller), None)
    }

    /// States, once and for the account, that its holder is an adult.
    pub fn state_age(&self, session: &Session) -> Result<AgeStatement> {
        let caller = Credential::Session(session);
        self.read(
            Method::POST,
            "/v1/account/age-statement",
            Some(caller),
            None,
        )
    }

    /// Allows the content kind on the account.
    pub fn allow_content_kind(
        &self,
        session: &Session,
        kind: &ContentKind,
    ) -> Result<AllowedContentKinds> {
        self.change_content_kind(session, "/v1/account/allow-content-kind", kind)
    }

    /// Blocks the content kind on the account.
    pub fn block_content_kind(
        &self,
        session: &Session,
        kind: &ContentKind,
    ) -> Result<AllowedContentKinds> {
        self.change_content_kind(session, "/v1/account/block-content-kind", kind)
    }

    fn change_content_kind(
        &self,
        session: &Session,
        route: &str,
        kind: &ContentKind,
    ) -> Result<AllowedContentKinds> {
        let caller = Credential::Session(session);
        let body = http::to_json(&serde_json::json!({ "content_kind": kind }))?;
        self.read(Method::POST, route, Some(caller), Some(&body))
    }

    pub fn account_of_token(&self, token: &Token) -> Result<TokenAccount> {
        let caller = Credential::Token(token);
        self.read(Method::GET, "/v1/account", Some(caller), None)
    }

    pub fn create_author(&self, session: &Session, handle: &Handle) -> Result<Author> {
        let body = http::to_json(&serde_json::json!({ "handle": handle.as_str() }))?;
        let caller = Credential::Session(session);
        self.read(Method::POST, "/v1/author", Some(caller), Some(&body))
    }

    pub fn create_token(&self, session: &Session, label: &Label) -> Result<CreatedToken> {
        let body = http::to_json(&serde_json::json!({ "label": label.as_str() }))?;
        let caller = Credential::Session(session);
        self.read(Method::POST, "/v1/tokens", Some(caller), Some(&body))
    }

    pub fn tokens(&self, session: &Session) -> Result<Vec<ListedToken>> {
        let caller = Credential::Session(session);
        let list: TokenList = self.read(Method::GET, "/v1/tokens", Some(caller), None)?;
        Ok(list.tokens)
    }

    pub fn delete_token(&self, session: &Session, label: &Label) -> Result<()> {
        let route = format!("/v1/tokens/{label}");
        let caller = Credential::Session(session);
        self.call(Method::DELETE, &route, Some(caller), None)
            .map(drop)
    }

    pub(super) fn read<T: DeserializeOwned>(
        &self,
        method: Method,
        route: &str,
        caller: Option<Credential<'_>>,
        json: Option<&[u8]>,
    ) -> Result<T> {
        let body = self.call(method, route, caller, json)?;
        serde_json::from_slice(&body).map_err(|error| {
            Error::Internal(anyhow!(error).context(format!(
                "read the answer of the platform at {}",
                self.address
            )))
        })
    }

    /// As `read`, with the moment the platform's own clock gave the answer, from its `Date` header.
    pub(super) fn read_dated<T: DeserializeOwned>(
        &self,
        method: Method,
        route: &str,
        caller: Option<Credential<'_>>,
        json: Option<&[u8]>,
    ) -> Result<Dated<T>> {
        let answer = self.answer(method, route, caller, json)?;
        let answered_at = answer.date.as_deref().and_then(Timestamp::parse_http_date);
        let body = self.judge(answer, caller)?;
        let read = serde_json::from_slice(&body).map_err(|error| {
            Error::Internal(anyhow!(error).context(format!(
                "read the answer of the platform at {}",
                self.address
            )))
        })?;
        Ok(Dated { read, answered_at })
    }

    pub(super) fn call(
        &self,
        method: Method,
        route: &str,
        caller: Option<Credential<'_>>,
        json: Option<&[u8]>,
    ) -> Result<Vec<u8>> {
        let answer = self.answer(method, route, caller, json)?;
        self.judge(answer, caller)
    }

    fn answer(
        &self,
        method: Method,
        route: &str,
        caller: Option<Credential<'_>>,
        json: Option<&[u8]>,
    ) -> Result<Answer> {
        let expects_content = matches!(method, Method::POST | Method::PUT | Method::PATCH);
        let mut request = Request::builder()
            .method(method)
            .uri(self.address.route(route));
        if let Some(credential) = caller {
            request = request.header(AUTHORIZATION, credential.bearer());
        }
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
        let answer = exchanged
            .map_err(|error| {
                Error::Internal(anyhow!(error).context(format!("build a request to {route}")))
            })?
            .map_err(|error| {
                Error::Unreachable(
                    anyhow!(error).context(format!("reach the platform at {}", self.address)),
                )
            })?;
        Ok(answer)
    }

    /// A 2xx answer's body; any other answer is told in the platform's words where it gave them.
    fn judge(&self, answer: Answer, caller: Option<Credential<'_>>) -> Result<Vec<u8>> {
        match answer.status {
            200..=299 => Ok(answer.body),
            300..=399 => Err(self.redirected(&answer)),
            400..=599 => Err(Error::Platform(self.refusal(&answer, caller))),
            status => Err(Error::Internal(anyhow!(
                "the platform at {} answered with status {status}",
                self.address
            ))),
        }
    }

    fn refusal(&self, answer: &Answer, caller: Option<Credential<'_>>) -> PlatformRefusal {
        let status = answer.status;
        let said = serde_json::from_slice::<RefusalAnswer>(&answer.body)
            .unwrap_or_else(|_| RefusalAnswer::nothing());
        let told = match (status, said.message) {
            (429, said) => said.unwrap_or_else(|| {
                format!("the platform at {} is limiting requests", self.address)
            }),
            (500..=599, Some(said)) => format!("{said} (status {status})"),
            (500..=599, None) => format!(
                "the platform at {} failed with status {status}",
                self.address
            ),
            (_, Some(said)) => said,
            (_, None) => format!(
                "the platform at {} refused the request with status {status}",
                self.address
            ),
        };
        let message = match answer.wait() {
            Some(wait) => format!("{told}; {wait}"),
            None => told,
        };
        let hint = match &said.code {
            Some(code) if code.sentence().is_some() => None,
            _ if status == 401 => caller.map(Credential::when_refused),
            _ => None,
        };
        PlatformRefusal::new(status, said.code, message, hint, said.reasons)
    }

    fn redirected(&self, answer: &Answer) -> Error {
        answer.location.as_ref().map_or_else(
            || {
                Error::Internal(anyhow!(
                    "the platform at {} answered with status {}",
                    self.address,
                    answer.status
                ))
            },
            |location| {
                Refusal::new(format!(
                    "the platform at {} redirected to {}; set `platform` to that address",
                    self.address,
                    Shown(location)
                ))
                .into()
            },
        )
    }
}
