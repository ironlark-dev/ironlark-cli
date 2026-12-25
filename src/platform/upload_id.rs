use std::fmt;

use serde::{Deserialize, Deserializer};

/// An upload's id, a UUID in its hyphenated form, so it can be put into a route as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadId {
    text: String,
}

impl UploadId {
    fn parse(text: &str) -> Option<Self> {
        let groups: Vec<&str> = text.split('-').collect();
        let lengths = groups.iter().map(|group| group.len()).eq([8, 4, 4, 4, 12]);
        let hex = groups
            .iter()
            .all(|group| group.bytes().all(|byte| byte.is_ascii_hexdigit()));
        (lengths && hex).then(|| Self {
            text: text.to_ascii_lowercase(),
        })
    }
}

impl fmt::Display for UploadId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl<'de> Deserialize<'de> for UploadId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).ok_or_else(|| serde::de::Error::custom("an upload id is a UUID"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_uuid_is_an_upload_id() {
        assert!(UploadId::parse("0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b").is_some());
        for text in [
            "",
            "../seal",
            "0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b/cancel",
            "0190a1b2c3d47e5f8a9b0c1d2e3f4a5b",
            "0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5g",
        ] {
            assert!(UploadId::parse(text).is_none(), "{text}");
        }
    }
}
