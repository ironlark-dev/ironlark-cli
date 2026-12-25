use std::fmt;
use std::str::FromStr;

const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

/// The BLAKE3 hash of a file's bytes; written as 64 lower-case hex digits and nothing else.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContentHash([u8; 32]);

impl ContentHash {
    pub(crate) const HEX_LEN: usize = 64;

    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self(*blake3::hash(bytes).as_bytes())
    }

    /// The hash whose 32 bytes are `bytes`, as `as_bytes` gives them.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// The one spelling: 64 lower-case hex digits.
    pub(crate) fn hex(&self) -> [u8; Self::HEX_LEN] {
        let mut digits = [0; Self::HEX_LEN];
        let (pairs, _) = digits.as_chunks_mut::<2>();
        for (pair, byte) in pairs.iter_mut().zip(self.0) {
            *pair = [
                HEX_DIGITS[usize::from(byte >> 4)],
                HEX_DIGITS[usize::from(byte & 0x0f)],
            ];
        }
        digits
    }

    const fn nibble(digit: u8) -> Result<u8, HashRefusal> {
        match digit {
            b'0'..=b'9' => Ok(digit - b'0'),
            b'a'..=b'f' => Ok(digit - b'a' + 10),
            _ => Err(HashRefusal),
        }
    }
}

impl fmt::Display for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let digits = self.hex();
        f.write_str(std::str::from_utf8(&digits).map_err(|_| fmt::Error)?)
    }
}

impl fmt::Debug for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ContentHash({self})")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a hash is 64 lower-case hex digits")]
pub struct HashRefusal;

impl FromStr for ContentHash {
    type Err = HashRefusal;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let digits = text.as_bytes();
        if digits.len() != Self::HEX_LEN {
            return Err(HashRefusal);
        }
        let (pairs, _) = digits.as_chunks::<2>();
        let mut bytes = [0; 32];
        for (byte, [high, low]) in bytes.iter_mut().zip(pairs) {
            *byte = (Self::nibble(*high)? << 4) | Self::nibble(*low)?;
        }
        Ok(Self(bytes))
    }
}

/// Hashes bytes that arrive in pieces, as a file read in parts or a body as it is sent.
#[derive(Debug, Clone, Default)]
pub struct Hasher(blake3::Hasher);

impl Hasher {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    #[must_use]
    pub fn finish(&self) -> ContentHash {
        ContentHash(*self.0.finalize().as_bytes())
    }
}

#[cfg(feature = "serde")]
mod wire {
    use std::fmt;

    use serde::de::{self, Visitor};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::ContentHash;

    impl Serialize for ContentHash {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.collect_str(self)
        }
    }

    impl<'de> Deserialize<'de> for ContentHash {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            deserializer.deserialize_str(HexVisitor)
        }
    }

    struct HexVisitor;

    impl Visitor<'_> for HexVisitor {
        type Value = ContentHash;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("64 lower-case hex digits")
        }

        fn visit_str<E: de::Error>(self, text: &str) -> Result<ContentHash, E> {
            text.parse().map_err(E::custom)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMPTY: &str = "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262";

    #[test]
    fn a_hash_built_from_its_bytes_is_the_same_hash() {
        let hash = ContentHash::of(b"door");
        assert_eq!(ContentHash::from_bytes(*hash.as_bytes()), hash);
        assert_eq!(ContentHash::from_bytes([0; 32]).to_string(), "0".repeat(64));
    }

    fn parsed(text: &str) -> ContentHash {
        match text.parse() {
            Ok(hash) => hash,
            Err(refusal) => panic!("{text}: {refusal}"),
        }
    }

    #[test]
    fn the_hash_of_nothing_is_blake3s() {
        assert_eq!(ContentHash::of(b"").to_string(), EMPTY);
    }

    #[test]
    fn pieces_hash_as_the_whole() {
        let mut hasher = Hasher::new();
        hasher.update(b"mod");
        hasher.update(b".toml");
        assert_eq!(hasher.finish(), ContentHash::of(b"mod.toml"));
    }

    #[test]
    fn written_and_read_back_it_is_the_same_hash() {
        let hash = ContentHash::of(b"echo");
        assert_eq!(parsed(&hash.to_string()), hash);
        assert_eq!(hash.hex().to_vec(), hash.to_string().into_bytes());
    }

    #[test]
    fn only_the_one_spelling_is_read() {
        let upper = EMPTY.to_ascii_uppercase();
        let short = &EMPTY[1..];
        let long = format!("{EMPTY}0");
        let spaced = format!(" {short}");
        for refused in [upper.as_str(), short, long.as_str(), spaced.as_str(), ""] {
            assert_eq!(
                refused.parse::<ContentHash>(),
                Err(HashRefusal),
                "{refused}"
            );
        }
    }

    #[cfg(feature = "serde")]
    #[test]
    fn on_the_wire_it_is_the_hex_text() {
        let hash = ContentHash::of(b"echo");
        let json = format!("\"{hash}\"");
        assert_eq!(
            serde_json::to_string(&hash).map_err(|error| error.to_string()),
            Ok(json.clone())
        );
        assert_eq!(
            serde_json::from_str::<ContentHash>(&json).map_err(|error| error.to_string()),
            Ok(hash)
        );
        assert!(serde_json::from_str::<ContentHash>(&json.to_ascii_uppercase()).is_err());
    }
}
