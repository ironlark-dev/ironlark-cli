use std::fmt;

use serde::{Deserialize, Deserializer};

/// An upload's state as the platform names it; a state this tool does not know is kept as written and read as not final.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UploadState {
    Open,
    Sealed,
    Checking,
    Passed,
    Storing,
    Accepted,
    Refused,
    Abandoned,
    Other(String),
}

impl UploadState {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Open => "open",
            Self::Sealed => "sealed",
            Self::Checking => "checking",
            Self::Passed => "passed",
            Self::Storing => "storing",
            Self::Accepted => "accepted",
            Self::Refused => "refused",
            Self::Abandoned => "abandoned",
            Self::Other(state) => state,
        }
    }

    pub const fn is_final(&self) -> bool {
        matches!(self, Self::Accepted | Self::Refused | Self::Abandoned)
    }
}

impl From<String> for UploadState {
    fn from(state: String) -> Self {
        match state.as_str() {
            "open" => Self::Open,
            "sealed" => Self::Sealed,
            "checking" => Self::Checking,
            "passed" => Self::Passed,
            "storing" => Self::Storing,
            "accepted" => Self::Accepted,
            "refused" => Self::Refused,
            "abandoned" => Self::Abandoned,
            _ => Self::Other(state),
        }
    }
}

impl<'de> Deserialize<'de> for UploadState {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::from)
    }
}

impl fmt::Display for UploadState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", crate::output::Shown(self.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_this_tool_does_not_know_is_kept_and_is_not_final() {
        let state = UploadState::from("held_for_review".to_string());
        assert_eq!(state, UploadState::Other("held_for_review".to_string()));
        assert!(!state.is_final());
        assert!(UploadState::from("refused".to_string()).is_final());
    }
}
