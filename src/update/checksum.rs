#[derive(Debug, thiserror::Error)]
pub enum Fault {
    #[error("B3SUMS lists no {0}")]
    Unlisted(String),

    #[error("{file} hashes to {found}, not the {expected} B3SUMS lists")]
    Mismatch {
        file: String,
        found: String,
        expected: String,
    },
}

/// Whether `bytes` are the `file` that `listing`, in `b3sum` format, names.
pub fn verified(listing: &str, file: &str, bytes: &[u8]) -> Result<(), Fault> {
    let expected = listed(listing, file).ok_or_else(|| Fault::Unlisted(file.to_string()))?;
    let found = ironlark_mod_files::ContentHash::of(bytes).to_string();
    if found.eq_ignore_ascii_case(expected) {
        return Ok(());
    }
    Err(Fault::Mismatch {
        file: file.to_string(),
        found,
        expected: expected.to_string(),
    })
}

pub fn lists(listing: &str, file: &str) -> bool {
    listed(listing, file).is_some()
}

fn listed<'a>(listing: &'a str, file: &str) -> Option<&'a str> {
    listing.lines().find_map(|line| {
        let (hash, name) = line.split_once(char::is_whitespace)?;
        let name = name.trim_start().trim_start_matches('*');
        (name == file).then_some(hash)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: &str = "ea8f163db38682925e4491c5e58d4bb3506ef8c14eb78a86e908c5624a67200f";

    fn listing() -> String {
        format!(
            "{}  other\n{HELLO}  ironlark-cli-1.0.0-x86_64-unknown-linux-musl\n",
            "0".repeat(64)
        )
    }

    #[test]
    fn the_listed_file_verifies() {
        assert!(
            verified(
                &listing(),
                "ironlark-cli-1.0.0-x86_64-unknown-linux-musl",
                b"hello"
            )
            .is_ok()
        );
    }

    #[test]
    fn changed_bytes_are_refused() {
        assert!(matches!(
            verified(
                &listing(),
                "ironlark-cli-1.0.0-x86_64-unknown-linux-musl",
                b"hellO"
            ),
            Err(Fault::Mismatch { .. })
        ));
    }

    #[test]
    fn an_unlisted_file_is_refused() {
        assert!(matches!(
            verified(
                &listing(),
                "ironlark-cli-0.9.0-x86_64-unknown-linux-musl",
                b"hello"
            ),
            Err(Fault::Unlisted(_))
        ));
    }

    #[test]
    fn a_binary_marker_is_accepted() {
        let listing = format!("{HELLO} *ironlark-cli.exe\n");
        assert!(verified(&listing, "ironlark-cli.exe", b"hello").is_ok());
    }
}
