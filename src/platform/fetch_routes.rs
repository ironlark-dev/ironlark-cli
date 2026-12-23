use ironlark_mod_fetch::{AddressAnswer, AddressRequest, CallError, PlanAnswer, PlanRequest};
use serde::Serialize;
use serde::de::DeserializeOwned;
use ureq::http::Method;

use super::{Credential, Platform};
use crate::error::{Ending, Error};
use crate::http;

/// The platform's two fetch routes, called for one caller, in the fetch crate's terms.
pub struct FetchRoutes<'a> {
    pub platform: &'a Platform<'a>,
    pub credential: Credential<'a>,
}

impl FetchRoutes<'_> {
    fn post<T: DeserializeOwned>(
        &self,
        route: &str,
        request: &impl Serialize,
    ) -> Result<T, CallError> {
        let body = http::to_json(request).map_err(|error| Self::call_error(&error))?;
        self.platform
            .read(Method::POST, route, Some(self.credential), Some(&body))
            .map_err(|error| Self::call_error(&error))
    }

    /// A refusal with a code stays a refusal, so its code decides; a fault on the far side and no answer pass.
    fn call_error(error: &Error) -> CallError {
        match error {
            Error::Platform(refusal) => match refusal.code() {
                Some(code) => CallError::Refused {
                    code: Some(code.as_str().to_string()),
                    message: refusal.message().to_string(),
                },
                None if refusal.ending() == Ending::Refused => CallError::Refused {
                    code: None,
                    message: refusal.message().to_string(),
                },
                None => CallError::Failed {
                    cause: refusal.to_string(),
                },
            },
            Error::Unreachable(cause) => CallError::Unreachable {
                cause: format!("{cause:#}"),
            },
            other => CallError::Failed {
                cause: other.to_string(),
            },
        }
    }
}

impl ironlark_mod_fetch::Platform for FetchRoutes<'_> {
    fn plan(&self, request: &PlanRequest<'_>) -> Result<PlanAnswer, CallError> {
        self.post("/v1/mod-fetch-plans", request)
    }

    fn addresses(&self, request: &AddressRequest) -> Result<AddressAnswer, CallError> {
        self.post("/v1/mod-file-addresses", request)
    }
}
