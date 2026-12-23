use std::process::{Command, Output};

use tempfile::TempDir;

fn show(file: &str, env: &[(&str, &str)]) -> Output {
    let root = match TempDir::new() {
        Ok(root) => root,
        Err(error) => panic!("no temporary directory: {error}"),
    };
    let config = root.path().join("config.toml");
    if let Err(error) = std::fs::write(&config, file) {
        panic!("could not write the configuration: {error}");
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_ironlark-cli"));
    command
        .args(["--no-input", "--config"])
        .arg(&config)
        .args(["config", "show"])
        .env_remove("IRONLARK_AUTHOR")
        .env_remove("IRONLARK_LOGGING__FILTER");
    for (key, value) in env {
        command.env(key, value);
    }
    match command.output() {
        Ok(output) => output,
        Err(error) => panic!("the tool did not run: {error}"),
    }
}

#[test]
fn the_environment_overrides_the_file() {
    let output = show("author = \"file\"\n", &[("IRONLARK_AUTHOR", "env")]);
    let shown = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(shown.contains("author = \"env\""), "{shown}");
}

#[test]
fn another_variable_under_the_shared_prefix_is_ignored() {
    let output = show("", &[("IRONLARK_SESSION_TOKEN", "not-ours")]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn the_platform_comes_from_the_file_alone() {
    let output = show(
        "platform = \"https://example.invalid\"\n",
        &[("IRONLARK_PLATFORM", "https://elsewhere.invalid")],
    );
    let shown = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        shown.contains("platform = \"https://example.invalid\""),
        "{shown}"
    );
}

#[test]
fn an_unknown_key_in_the_file_is_refused_at_the_file() {
    let output = show("authr = \"typo\"\n", &[]);
    let complaint = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{complaint}");
    assert!(complaint.contains("config.toml"), "{complaint}");
}
