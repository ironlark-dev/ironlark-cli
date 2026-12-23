use std::fmt;
use std::net::IpAddr;

use serde::Deserialize;
use ureq::http::Uri;

/// Where the platform answers: https, or plain http on this machine's loopback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    text: String,
}

impl Address {
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        let trimmed = text.trim_end_matches('/');
        let uri = Self::reachable(trimmed)?;
        if uri.query().is_some() {
            return Err("an address carries no `?` query");
        }
        Ok(Self {
            text: trimmed.to_string(),
        })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn route(&self, path: &str) -> String {
        format!("{}{path}", self.text)
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// Where the store takes one file. A credential while it lives: it prints as its host and path, never its query.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct SendAddress {
    text: String,
}

impl SendAddress {
    /// Holds the address to the platform's rule: https, or plain http on this machine's loopback.
    pub fn check(&self) -> Result<(), &'static str> {
        Address::reachable(&self.text).map(drop)
    }

    /// The whole address, query and signature included, for the request alone.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The host the address names, which a message may print.
    pub fn host(&self) -> String {
        self.text
            .parse::<Uri>()
            .ok()
            .and_then(|uri| uri.host().map(str::to_string))
            .unwrap_or_else(|| "an address that names no host".to_string())
    }
}

impl fmt::Display for SendAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bare = self
            .text
            .split_once('?')
            .map_or(self.text.as_str(), |(bare, _)| bare);
        f.write_str(bare)
    }
}

impl fmt::Debug for SendAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SendAddress({self})")
    }
}

impl Address {
    /// Holds any address the tool sends to, the platform's or the store's, to the rule: https, or http on the loopback.
    pub fn reachable(text: &str) -> Result<Uri, &'static str> {
        let uri: Uri = text
            .parse()
            .map_err(|_| "it is not an address such as `https://example.invalid`")?;
        let Some(host) = uri.host() else {
            return Err("it names no host");
        };
        match uri.scheme_str() {
            Some("https") => Ok(uri),
            Some("http") if Self::is_loopback(host) => Ok(uri),
            Some("http") => Err("plain http is only for this machine's loopback; use https"),
            _ => Err("an address starts with `https://`"),
        }
    }

    fn is_loopback(host: &str) -> bool {
        let bare = host.trim_start_matches('[').trim_end_matches(']');
        bare.eq_ignore_ascii_case("localhost")
            || bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_anywhere_and_http_on_the_loopback_are_addresses() {
        for accepted in [
            "https://example.invalid",
            "https://example.invalid:8443/platform",
            "http://127.0.0.1:8080",
            "http://127.4.0.9",
            "http://localhost:3000",
            "http://[::1]:8080",
        ] {
            assert!(Address::parse(accepted).is_ok(), "{accepted} was refused");
        }
    }

    #[test]
    fn any_other_address_is_refused() {
        for malformed in [
            "",
            "example.invalid",
            "http://example.invalid",
            "http://192.168.1.10",
            "http://localhost.example.invalid",
            "ftp://example.invalid",
            "https://example.invalid/?next=1",
            "https://",
        ] {
            assert!(
                Address::parse(malformed).is_err(),
                "{malformed:?} was accepted"
            );
        }
    }

    fn send_address(text: &str) -> SendAddress {
        SendAddress {
            text: text.to_string(),
        }
    }

    #[test]
    fn a_send_address_keeps_its_query_for_the_request_and_shows_none() {
        let signed = send_address("http://127.0.0.1:9000/receiving/incoming/a?X-Amz-Signature=00");
        assert_eq!(
            signed.as_str(),
            "http://127.0.0.1:9000/receiving/incoming/a?X-Amz-Signature=00"
        );
        assert_eq!(
            signed.to_string(),
            "http://127.0.0.1:9000/receiving/incoming/a"
        );
        assert!(!format!("{signed:?}").contains("Signature"));
        assert_eq!(signed.host(), "127.0.0.1");
        assert!(signed.check().is_ok());
        assert!(
            send_address("https://store.example.invalid/a?X-Amz-Signature=00")
                .check()
                .is_ok()
        );
        assert!(
            send_address("http://store.example.invalid/a?X-Amz-Signature=00")
                .check()
                .is_err()
        );
    }

    #[test]
    fn a_trailing_slash_names_the_same_platform() {
        assert_eq!(
            Address::parse("https://example.invalid/"),
            Address::parse("https://example.invalid")
        );
    }

    #[test]
    fn a_route_follows_the_address() {
        let Ok(address) = Address::parse("http://127.0.0.1:8080/") else {
            panic!("refused");
        };
        assert_eq!(
            address.route("/v1/account"),
            "http://127.0.0.1:8080/v1/account"
        );
    }
}
