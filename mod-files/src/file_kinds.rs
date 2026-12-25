use crate::ModPath;

/// The kinds of file the platform accepts, in order; the first kind that matches a path is its kind.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(transparent)
)]
pub struct FileKinds(Vec<FileKind>);

impl FileKinds {
    #[must_use]
    pub fn kind_of(&self, path: &ModPath) -> Option<&FileKind> {
        self.kind_of_text(path.as_str())
    }

    /// The kind of a path written as text, whether or not it keeps the path rules, so a file can be refused by its kind.
    #[must_use]
    pub fn kind_of_text(&self, path: &str) -> Option<&FileKind> {
        let last_part = path.rsplit_once('/').map_or(path, |(_, last)| last);
        let depth = if last_part.len() == path.len() {
            Depth::Root
        } else {
            Depth::Nested
        };
        self.0.iter().find(|kind| kind.matches(depth, last_part))
    }

    /// The largest size a file at `path` may have by its kind, when its kind names one; none means the general limit.
    #[must_use]
    pub fn file_bytes_of(&self, path: &ModPath) -> Option<u64> {
        self.kind_of(path).and_then(|kind| kind.file_bytes)
    }

    pub fn iter(&self) -> std::slice::Iter<'_, FileKind> {
        self.0.iter()
    }
}

impl From<Vec<FileKind>> for FileKinds {
    fn from(kinds: Vec<FileKind>) -> Self {
        Self(kinds)
    }
}

impl<'a> IntoIterator for &'a FileKinds {
    type Item = &'a FileKind;
    type IntoIter = std::slice::Iter<'a, FileKind>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Deserialize),
    serde(try_from = "wire::Entry")
)]
pub struct FileKind {
    pub role: Role,
    pub place: Place,
    pub matched_by: MatchedBy,
    /// The largest size one file of this kind may have; none means the general per-file limit.
    pub file_bytes: Option<u64>,
}

/// Where a path is: one part, or more; every place takes a root path, only `Anywhere` a nested one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Depth {
    Root,
    Nested,
}

impl FileKind {
    fn matches(&self, depth: Depth, last_part: &str) -> bool {
        (self.place == Place::Anywhere || depth == Depth::Root)
            && match &self.matched_by {
                MatchedBy::Name(name) => last_part == name,
                MatchedBy::Extension(extension) => {
                    last_part.rsplit_once('.').is_some_and(|(stem, found)| {
                        !stem.is_empty() && found.eq_ignore_ascii_case(extension)
                    })
                }
            }
    }
}

/// A name matches the last part exactly; an extension matches what follows its last `.`, in any letter case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchedBy {
    Name(String),
    Extension(String),
}

/// What a kind of file is to the game; an open set, so a role this crate does not know is kept as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Role {
    ModToml,
    MapToml,
    Protocol,
    Code,
    Model,
    Sound,
    Other(String),
}

impl Role {
    /// True for the roles the platform inspects: `mod.toml`, the code files and the protocol file.
    #[must_use]
    pub const fn is_inspected(&self) -> bool {
        matches!(self, Self::ModToml | Self::Code | Self::Protocol)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::ModToml => "mod_toml",
            Self::MapToml => "map_toml",
            Self::Protocol => "protocol",
            Self::Code => "code",
            Self::Model => "model",
            Self::Sound => "sound",
            Self::Other(role) => role,
        }
    }
}

/// `Root` is a path of one part; `Anywhere` is a path of any number of parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum Place {
    Root,
    Anywhere,
}

#[cfg(feature = "serde")]
mod wire {
    use serde::ser::SerializeStruct;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::{FileKind, MatchedBy, Place, Role};

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(super) struct Entry {
        role: Role,
        place: Place,
        name: Option<String>,
        extension: Option<String>,
        file_bytes: Option<u64>,
    }

    impl TryFrom<Entry> for FileKind {
        type Error = &'static str;

        fn try_from(entry: Entry) -> Result<Self, Self::Error> {
            let matched_by = match (entry.name, entry.extension) {
                (Some(name), None) => MatchedBy::Name(name),
                (None, Some(extension)) => MatchedBy::Extension(extension),
                _ => return Err("a file kind has exactly one of `name` and `extension`"),
            };
            Ok(Self {
                role: entry.role,
                place: entry.place,
                matched_by,
                file_bytes: entry.file_bytes,
            })
        }
    }

    impl Serialize for FileKind {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let fields = if self.file_bytes.is_some() { 4 } else { 3 };
            let mut entry = serializer.serialize_struct("FileKind", fields)?;
            entry.serialize_field("role", &self.role)?;
            entry.serialize_field("place", &self.place)?;
            match &self.matched_by {
                MatchedBy::Name(name) => entry.serialize_field("name", name)?,
                MatchedBy::Extension(extension) => entry.serialize_field("extension", extension)?,
            }
            if let Some(file_bytes) = self.file_bytes {
                entry.serialize_field("file_bytes", &file_bytes)?;
            }
            entry.end()
        }
    }

    impl Serialize for Role {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.serialize_str(self.as_str())
        }
    }

    impl<'de> Deserialize<'de> for Role {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            let role = String::deserialize(deserializer)?;
            Ok(match role.as_str() {
                "mod_toml" => Self::ModToml,
                "map_toml" => Self::MapToml,
                "protocol" => Self::Protocol,
                "code" => Self::Code,
                "model" => Self::Model,
                "sound" => Self::Sound,
                _ => Self::Other(role),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(text: &str) -> ModPath {
        match ModPath::parse(text) {
            Ok(path) => path,
            Err(refusal) => panic!("{refusal}"),
        }
    }

    fn kinds() -> FileKinds {
        let kind = |role, place, matched_by| FileKind {
            role,
            place,
            matched_by,
            file_bytes: None,
        };
        FileKinds::from(vec![
            kind(
                Role::ModToml,
                Place::Root,
                MatchedBy::Name("mod.toml".to_string()),
            ),
            kind(
                Role::Code,
                Place::Root,
                MatchedBy::Extension("wasm".to_string()),
            ),
            kind(
                Role::Model,
                Place::Anywhere,
                MatchedBy::Extension("glb".to_string()),
            ),
        ])
    }

    fn role_of(text: &str) -> Option<Role> {
        kinds().kind_of(&path(text)).map(|kind| kind.role.clone())
    }

    #[test]
    fn a_name_matches_the_last_part_exactly_and_in_its_place() {
        assert_eq!(role_of("mod.toml"), Some(Role::ModToml));
        assert_eq!(role_of("sub/mod.toml"), None);
        assert_eq!(role_of("MOD.toml"), None);
    }

    #[test]
    fn an_extension_matches_in_any_letter_case() {
        assert_eq!(role_of("MODEL.GLB"), Some(Role::Model));
        assert_eq!(role_of("models/oak.Glb"), Some(Role::Model));
        assert_eq!(role_of("echo_server.wasm"), Some(Role::Code));
        assert_eq!(role_of("server/echo_server.wasm"), None);
    }

    #[test]
    fn a_last_part_without_an_extension_matches_no_extension() {
        assert_eq!(role_of("wasm"), None);
        assert_eq!(role_of(".glb"), None);
        assert_eq!(role_of("models/.glb"), None);
        assert_eq!(role_of(".hidden.glb"), Some(Role::Model));
    }

    #[test]
    fn a_path_that_breaks_a_path_rule_still_has_its_kind() {
        let role_of_text = |text: &str| kinds().kind_of_text(text).map(|kind| kind.role.clone());
        assert!(ModPath::parse("models/aux.glb").is_err());
        assert_eq!(role_of_text("models/aux.glb"), Some(Role::Model));
        assert_eq!(role_of_text("a//b/door.GLB"), Some(Role::Model));
        assert_eq!(role_of_text("nul.wasm"), Some(Role::Code));
        assert_eq!(role_of_text("sub/nul.wasm"), None);
        assert_eq!(role_of_text("aux.toml"), None);
        assert_eq!(role_of_text("notes/aux.txt"), None);
    }

    #[test]
    fn a_path_as_text_and_as_a_path_have_one_kind() {
        let kinds = kinds();
        for text in [
            "mod.toml",
            "sub/mod.toml",
            "MODEL.GLB",
            "a/b/c.glb",
            "wasm",
            ".glb",
            "x.wasm",
        ] {
            let parsed = ModPath::parse(text).map(|path| kinds.kind_of(&path).cloned());
            assert_eq!(parsed, Ok(kinds.kind_of_text(text).cloned()), "{text}");
        }
    }

    #[test]
    fn the_first_kind_that_matches_wins() {
        let shadowed = FileKinds::from(vec![
            FileKind {
                role: Role::Other("anything".to_string()),
                place: Place::Anywhere,
                matched_by: MatchedBy::Extension("toml".to_string()),
                file_bytes: None,
            },
            FileKind {
                role: Role::ModToml,
                place: Place::Root,
                matched_by: MatchedBy::Name("mod.toml".to_string()),
                file_bytes: None,
            },
        ]);
        assert_eq!(
            shadowed
                .kind_of(&path("mod.toml"))
                .map(|kind| kind.role.as_str()),
            Some("anything")
        );
    }

    #[cfg(feature = "serde")]
    mod wire {
        use super::super::*;

        fn read(json: &str) -> Result<FileKind, String> {
            serde_json::from_str(json).map_err(|error| error.to_string())
        }

        #[test]
        fn an_entry_reads_with_its_one_match_and_writes_back_the_same() {
            let json = r#"{"role":"code","place":"root","extension":"wasm"}"#;
            let kind = FileKind {
                role: Role::Code,
                place: Place::Root,
                matched_by: MatchedBy::Extension("wasm".to_string()),
                file_bytes: None,
            };
            assert_eq!(read(json), Ok(kind.clone()));
            assert_eq!(
                serde_json::to_string(&kind).map_err(|error| error.to_string()),
                Ok(json.to_string())
            );
        }

        #[test]
        fn a_kinds_byte_limit_is_read_and_written() {
            let json = r#"{"role":"code","place":"root","extension":"wasm","file_bytes":67108864}"#;
            let read = read(json);
            assert_eq!(
                read.as_ref().map(|kind| kind.file_bytes),
                Ok(Some(67_108_864))
            );
            let written = read
                .and_then(|kind| serde_json::to_string(&kind).map_err(|error| error.to_string()));
            assert_eq!(written, Ok(json.to_string()));
        }

        #[test]
        fn a_list_reads_as_the_kinds_in_order() {
            let json = r#"[{"role":"mod_toml","place":"root","name":"mod.toml"},
                           {"role":"texture","place":"anywhere","extension":"png"}]"#;
            let kinds: Result<FileKinds, String> =
                serde_json::from_str(json).map_err(|error| error.to_string());
            let roles = kinds.map(|kinds| {
                kinds
                    .iter()
                    .map(|kind| kind.role.as_str().to_string())
                    .collect::<Vec<_>>()
            });
            assert_eq!(
                roles,
                Ok(vec!["mod_toml".to_string(), "texture".to_string()])
            );
        }

        #[test]
        fn an_entry_with_both_or_neither_match_is_refused() {
            let both = r#"{"role":"mod_toml","place":"root","name":"mod.toml","extension":"toml"}"#;
            assert!(read(both).is_err());
            assert!(read(r#"{"role":"mod_toml","place":"root"}"#).is_err());
        }

        #[test]
        fn an_entry_this_crate_cannot_read_is_refused() {
            let nearby = r#"{"role":"model","place":"nearby","extension":"glb"}"#;
            assert!(read(nearby).is_err());
            let other_match = r#"{"role":"model","place":"root","prefix":"glb"}"#;
            assert!(read(other_match).is_err());
        }
    }

    #[test]
    fn a_kind_may_name_its_own_byte_limit() {
        let limited = FileKinds::from(vec![FileKind {
            role: Role::Code,
            place: Place::Root,
            matched_by: MatchedBy::Extension("wasm".to_string()),
            file_bytes: Some(1024),
        }]);
        assert_eq!(limited.file_bytes_of(&path("echo_server.wasm")), Some(1024));
        assert_eq!(kinds().file_bytes_of(&path("echo_server.wasm")), None);
        assert_eq!(limited.file_bytes_of(&path("models/door.glb")), None);
    }

    #[test]
    fn the_inspected_roles_are_mod_toml_code_and_protocol() {
        assert!(
            Role::ModToml.is_inspected()
                && Role::Code.is_inspected()
                && Role::Protocol.is_inspected()
        );
        assert!(
            !Role::Model.is_inspected()
                && !Role::Sound.is_inspected()
                && !Role::MapToml.is_inspected()
        );
        assert!(!Role::Other("texture".to_string()).is_inspected());
    }
}
