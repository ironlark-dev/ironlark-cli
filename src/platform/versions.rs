use serde::{Deserialize, Serialize};
use ureq::http::Method;

use ironlark_mod_fetch::{ModId, Version};

use super::{Credential, Platform, Session};
use crate::error::Result;
use crate::http;

/// An author's act on a version's offering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferingAct {
    Offer,
    StopOffering,
}

impl OfferingAct {
    const fn route(self) -> &'static str {
        match self {
            Self::Offer => "/v1/mod-versions/offer",
            Self::StopOffering => "/v1/mod-versions/stop-offering",
        }
    }
}

/// A version named for an author's act on its offering.
#[derive(Serialize)]
struct VersionNamed<'a> {
    mod_id: &'a ModId,
    version: &'a Version,
}

/// A version after its author's act: whether staff withdrew it, and the version a fetch without a number now takes,
/// none when no version is left to take.
#[derive(Deserialize)]
pub struct ChangedVersion {
    pub standing: Standing,
    pub taken_without_number: Option<Version>,
}

/// Whether staff let a version be fetched: an open set, where only `withdrawn` keeps everyone from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Clear,
    Withdrawn,
    Other,
}

impl<'de> Deserialize<'de> for Standing {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "clear" => Self::Clear,
            "withdrawn" => Self::Withdrawn,
            _ => Self::Other,
        })
    }
}

impl Platform<'_> {
    /// The act's `POST` for one version of the session's author.
    pub fn change_offering(
        &self,
        act: OfferingAct,
        session: &Session,
        mod_id: &ModId,
        version: &Version,
    ) -> Result<ChangedVersion> {
        let body = http::to_json(&VersionNamed { mod_id, version })?;
        self.read(
            Method::POST,
            act.route(),
            Some(Credential::Session(session)),
            Some(&body),
        )
    }
}
