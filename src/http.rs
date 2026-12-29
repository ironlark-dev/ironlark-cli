use std::time::{Duration, Instant};

use ureq::http::header::{DATE, LOCATION, RETRY_AFTER};
use ureq::http::{HeaderMap, Request};
use ureq::{AsSendBody, Body};

use crate::logger;
use crate::update::RUNNING;

const ANSWER_LIMIT: u64 = 64 * 1024;

pub const SERVICE_TIMEOUT: Duration = Duration::from_secs(15);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const STORE_ANSWER_TIMEOUT: Duration = Duration::from_secs(60);
pub const JSON: &str = "application/json";

#[cfg(test)]
#[path = "../tests/commands/stand_in.rs"]
pub mod stand_in;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Redirects {
    None,
    Follow,
}

pub fn agent(timeout: Duration, redirects: Redirects) -> ureq::Agent {
    let config = configured().timeout_global(Some(timeout));
    match redirects {
        Redirects::None => config.max_redirects(0),
        Redirects::Follow => config,
    }
    .build()
    .new_agent()
}

/// For sending files to the store and reading them back: no overall limit, which no large file fits, and no
/// redirect; each send or read gets its own limit from `SpeedFloor`.
pub fn store_agent() -> ureq::Agent {
    configured()
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_recv_response(Some(STORE_ANSWER_TIMEOUT))
        .max_redirects(0)
        .build()
        .new_agent()
}

/// The slowest average speed a send to the store or a read from it may keep before it counts as stalled and is cut;
/// low, so a slow connection is never taken for a stalled one.
#[derive(Debug, Clone, Copy)]
pub struct SpeedFloor {
    bytes_per_second: u64,
    allowance: Duration,
}

impl SpeedFloor {
    pub const STORE: Self = Self {
        bytes_per_second: 16 * 1024,
        allowance: Duration::from_secs(60),
    };

    #[cfg(test)]
    pub const fn new(bytes_per_second: u64, allowance: Duration) -> Self {
        Self {
            bytes_per_second,
            allowance,
        }
    }

    /// The time `bytes` may take: a fixed allowance, and the bytes at this speed.
    pub const fn time_for(&self, bytes: u64) -> Duration {
        self.allowance
            .saturating_add(Duration::from_secs(bytes / self.bytes_per_second))
    }
}

fn configured() -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    #[expect(deprecated, reason = "ring compiles less C than aws-lc-rs")]
    let _already_installed = rustls::crypto::ring::default_provider().install_default();
    ureq::Agent::config_builder()
        .user_agent(format!("ironlark-cli/{RUNNING}"))
        .http_status_as_error(false)
}

pub struct Answer {
    pub status: u16,
    pub body: Vec<u8>,
    pub location: Option<String>,
    pub retry_after: Option<String>,
    pub date: Option<String>,
}

impl Answer {
    /// What `Retry-After` asks for, in words, when the service sent it.
    pub fn wait(&self) -> Option<String> {
        let value = self.retry_after.as_deref()?;
        if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) {
            Some(format!("wait {value} seconds"))
        } else {
            Some(format!("wait until {}", crate::output::Shown(value)))
        }
    }
}

/// One request and its answer, logged by method, address without its query, status and time, never by contents.
pub fn exchange(
    agent: &ureq::Agent,
    request: Request<impl AsSendBody>,
) -> Result<Answer, ureq::Error> {
    let method = request.method().clone();
    let uri = request.uri();
    let url = format!(
        "{}://{}{}",
        uri.scheme_str().unwrap_or("?"),
        uri.authority().map_or("", |authority| authority.as_str()),
        uri.path()
    );
    let started = Instant::now();
    let answered = agent.run(request).and_then(|mut response| {
        let status = response.status().as_u16();
        let location = header(response.headers(), &LOCATION);
        let retry_after = header(response.headers(), &RETRY_AFTER);
        let date = header(response.headers(), &DATE);
        let body = read(response.body_mut())?;
        Ok(Answer {
            status,
            body,
            location,
            retry_after,
            date,
        })
    });
    let elapsed_ms = started.elapsed().as_millis();
    match &answered {
        Ok(answer) => tracing::debug!(
            target: logger::target::CLI,
            %method, %url, status = answer.status, elapsed_ms, "answered"
        ),
        Err(error) => tracing::debug!(
            target: logger::target::CLI,
            %method, %url, %error, elapsed_ms, "not answered"
        ),
    }
    answered
}

fn read(body: &mut Body) -> Result<Vec<u8>, ureq::Error> {
    body.with_config().limit(ANSWER_LIMIT).read_to_vec()
}

fn header(headers: &HeaderMap, name: &ureq::http::HeaderName) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
}

pub fn to_json(value: &impl serde::Serialize) -> crate::error::Result<Vec<u8>> {
    serde_json::to_vec(value).map_err(|error| {
        crate::error::Error::Internal(anyhow::Error::new(error).context("write a request as JSON"))
    })
}
