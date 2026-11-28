pub const WORKSPACE: &str = r#"[workspace]
resolver = "3"
members = []

[workspace.package]
# Starts equal to `[mod] version` in mod.toml; `rust-version` is the SDK's floor.
version = "0"
rust-version = "0"
edition = "2024"

[workspace.dependencies]

# A guest panic is a trap that stops the half, so absent values are handled, not unwrapped.
[workspace.lints.clippy]
unwrap_used = "deny"
expect_used = "deny"

# Symbol names stay so a guest panic shows readable frames.
[profile.release]
opt-level = "z"
lto = true
codegen-units = 1
strip = "debuginfo"
"#;

pub const CARGO_CONFIG: &str = r#"# Mods are WASI Preview 2 components; a native build fails in the linker.
[build]
target = "wasm32-wasip2"

# Run unit tests natively: `cargo test --target <host from rustc -vV>`.
"#;

pub const HALF_MANIFEST: &str = r#"[package]
name = ""
version.workspace = true
edition.workspace = true
rust-version.workspace = true

# Only `cdylib`: nothing links a half as a library.
[lib]
crate-type = ["cdylib"]

[dependencies]

[lints]
workspace = true
"#;

pub const SERVER_PURPOSE: &str = "\
//! Authority lives here: a client asks, this half decides, every peer is told.";

pub const CLIENT_PURPOSE: &str = "\
//! No authority here: it renders what the server states and asks it for changes.";

pub const HALF_SOURCE: &str = r#"//! The %REALM% half of `%MOD_ID%`.
//!
%PURPOSE%

use %SDK_CRATE%::%REALM%::prelude::*;

struct Mod;

/// Checked both ways against `[declares.%REALM%]` in mod.toml; `init` needs no entry.
#[%SDK_CRATE%::hooks("../mod.toml")]
impl %TRAIT% for Mod {
    async fn init() {
        log::info!("%MOD_ID% %REALM%: loaded");
    }
}

%SDK_CRATE%::%EXPORT%!(Mod);
"#;
