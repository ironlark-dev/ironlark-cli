use std::time::Duration;

use semver::Version;

const REPOSITORY: &str = "https://github.com/ironlark-dev/ironlark-cli";
const TARGET: &str = env!("IRONLARK_CLI_TARGET");
pub const RUNNING: &str = env!("CARGO_PKG_VERSION");

const LISTING_LIMIT: u64 = 64 * 1024;
const CHECKSUMS: &str = "B3SUMS";
const BINARY_LIMIT: u64 = 128 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum Fault {
    #[error("{0}")]
    Network(#[from] ureq::Error),

    #[error("no release is published at {0}")]
    Listing(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
}

impl Release {
    pub fn latest(timeout: Duration) -> Result<Self, Fault> {
        let response = agent(timeout)
            .get(format!("{REPOSITORY}/releases/latest"))
            .config()
            .max_redirects(0)
            .http_status_as_error(false)
            .build()
            .call()?;
        let location = response
            .headers()
            .get("location")
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| Fault::Listing("no redirect".to_string()))?;
        let version = version_in(location).ok_or_else(|| Fault::Listing(location.to_string()))?;
        Ok(Self { version })
    }

    pub fn is_newer_than_running(&self) -> bool {
        Version::parse(RUNNING).is_ok_and(|running| self.version > running)
    }

    pub fn binary(&self) -> String {
        format!(
            "ironlark-cli-{}-{TARGET}{}",
            self.version,
            std::env::consts::EXE_SUFFIX
        )
    }

    pub fn fetch_binary(&self, timeout: Duration) -> Result<Vec<u8>, Fault> {
        fetch(&self.url(&self.binary()), BINARY_LIMIT, timeout)
    }

    pub fn fetch_checksums(&self, timeout: Duration) -> Result<String, Fault> {
        let bytes = fetch(&self.url(CHECKSUMS), LISTING_LIMIT, timeout)?;
        String::from_utf8(bytes)
            .map_err(|_| Fault::Listing(format!("{CHECKSUMS} that is not text")))
    }

    fn url(&self, file: &str) -> String {
        format!("{REPOSITORY}/releases/download/v{}/{file}", self.version)
    }
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .user_agent(format!("ironlark-cli/{RUNNING}"))
        .build()
        .new_agent()
}

fn fetch(url: &str, limit: u64, timeout: Duration) -> Result<Vec<u8>, Fault> {
    Ok(agent(timeout)
        .get(url)
        .call()?
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()?)
}

fn version_in(location: &str) -> Option<Version> {
    let tag = location.rsplit('/').next()?;
    Version::parse(tag.strip_prefix('v')?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_redirect_names_the_version() {
        assert_eq!(
            version_in("https://github.com/ironlark-dev/ironlark-cli/releases/tag/v1.4.0"),
            Version::parse("1.4.0").ok()
        );
        assert_eq!(
            version_in("https://github.com/ironlark-dev/ironlark-cli/releases"),
            None
        );
    }

    #[test]
    fn a_prerelease_is_older_than_its_release() {
        let candidate = Release {
            version: Version::new(1, 0, 0),
        };
        let Ok(prerelease) = Version::parse("1.0.0-rc.1") else {
            panic!("not a version");
        };
        assert!(candidate.version > prerelease);
    }

    #[test]
    fn the_binary_names_the_version_and_the_platform() {
        let release = Release {
            version: Version::new(2, 3, 1),
        };
        assert!(release.binary().starts_with("ironlark-cli-2.3.1-"));
        assert!(release.binary().contains(TARGET));
        assert!(
            release
                .url(&release.binary())
                .contains("/releases/download/v2.3.1/")
        );
        assert!(release.url(CHECKSUMS).ends_with("/v2.3.1/B3SUMS"));
    }
}
