use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::Context as _;

use crate::error::{Refusal, Result};
use crate::mods::ModRoot;

pub const MARKER: &str = "Cargo.toml";
const WASM_TARGET: &str = "wasm32-wasip2";

pub fn ready(root: &ModRoot) -> Result<()> {
    let installed = Command::new("rustc")
        .args(["--print", "target-libdir", "--target", WASM_TARGET])
        .current_dir(&root.dir)
        .stderr(Stdio::null())
        .output()
        .map_err(|_| Refusal::new("Rust is not installed: see https://rustup.rs").at("PATH"))?;
    let libdir = String::from_utf8_lossy(&installed.stdout)
        .trim()
        .to_string();
    if !installed.status.success() || !Path::new(&libdir).is_dir() {
        return Err(Refusal::new(format!(
            "the `{WASM_TARGET}` target is not installed: run `rustup target add {WASM_TARGET}`"
        ))
        .at(root.dir.display())
        .into());
    }
    Ok(())
}

pub fn build(root: &ModRoot) -> Result<PathBuf> {
    cargo(
        root,
        &["build", "--release", "--target", WASM_TARGET],
        "compile",
    )?;
    Ok(target_dir(root)?.join(WASM_TARGET).join("release"))
}

pub fn check(root: &ModRoot) -> Result<()> {
    cargo(
        root,
        &["fmt", "--all", "--check"],
        "pass its formatting check",
    )?;
    cargo(
        root,
        &["clippy", "--target", WASM_TARGET, "--", "-D", "warnings"],
        "pass its lints",
    )
}

fn cargo(root: &ModRoot, arguments: &[&str], purpose: &str) -> Result<()> {
    let status = Command::new("cargo")
        .args(arguments)
        .current_dir(&root.dir)
        .status()
        .context("run cargo")?;
    if status.success() {
        return Ok(());
    }
    Err(Refusal::new(format!(
        "the mod does not {purpose}; cargo said where above"
    ))
    .at(root.dir.display())
    .into())
}

fn target_dir(root: &ModRoot) -> Result<PathBuf> {
    let output = Command::new("cargo")
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .current_dir(&root.dir)
        .output()
        .context("run cargo metadata")?;
    let metadata: serde_json::Value =
        serde_json::from_slice(&output.stdout).context("read cargo metadata")?;
    metadata["target_directory"]
        .as_str()
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("cargo metadata names no target directory").into())
}
