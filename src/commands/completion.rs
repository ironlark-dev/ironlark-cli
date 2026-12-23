use clap_complete::env::Shells;
use clap_complete::{CompleteEnv, Shell};

use crate::error::Result;
use crate::{help, output};

const VARIABLE: &str = "COMPLETE";
const BIN: &str = env!("CARGO_PKG_NAME");

/// The one line each shell needs once; the readme and the docs repeat these exactly.
pub const SETUP: [(&str, &str); 5] = [
    (
        "bash",
        r#"echo 'eval "$(ironlark-cli self completion bash)"' >> ~/.bashrc"#,
    ),
    (
        "zsh",
        r#"echo 'eval "$(ironlark-cli self completion zsh)"' >> ~/.zshrc"#,
    ),
    (
        "fish",
        "mkdir -p ~/.config/fish/completions; echo 'ironlark-cli self completion fish | source' > ~/.config/fish/completions/ironlark-cli.fish",
    ),
    (
        "PowerShell",
        "if (!(Test-Path $PROFILE)) { New-Item -Force $PROFILE | Out-Null }; Add-Content $PROFILE 'ironlark-cli self completion powershell | Out-String | Invoke-Expression'",
    ),
    (
        "elvish",
        "mkdir -p ~/.config/elvish; echo 'eval (ironlark-cli self completion elvish | slurp)' >> ~/.config/elvish/rc.elv",
    ),
];

pub const POWERSHELL_POLICY: &str = "Set-ExecutionPolicy -Scope CurrentUser RemoteSigned";

/// The same file is sourced from `~/.zshrc` or autoloaded from `site-functions`, where it must complete at once.
const ZSH_TAIL: &str = r#"if [[ "${funcstack[1]}" == _ironlark-cli ]]; then
    _clap_dynamic_completer_ironlark_cli "$@"
else
    (( $+functions[compdef] )) || { autoload -Uz compinit && compinit }
    compdef _clap_dynamic_completer_ironlark_cli ironlark-cli
fi
"#;
const ZSH_REGISTRATION: &str = "compdef _clap_dynamic_completer_ironlark_cli ironlark-cli";

pub fn setup_help() -> String {
    let mut text = String::from(
        "The Linux packages and Nix turn completion on for bash, zsh and fish already. Otherwise, run the line for your shell once; every shell started after it completes commands, options and their values.\n",
    );
    for (shell, line) in SETUP {
        for piece in ["\n", shell, ":\n  ", line, "\n"] {
            text.push_str(piece);
        }
    }
    text.push_str("\nWindows PowerShell 5.1 runs no profile until you allow it, once:\n  ");
    text.push_str(POWERSHELL_POLICY);
    text
}

/// Answers the shell's request for candidates, when this run is one, and exits.
pub fn answer_if_asked() {
    CompleteEnv::with_factory(help::command)
        .var(VARIABLE)
        .completer(BIN)
        .complete();
}

pub fn print(shell: Shell) -> Result<()> {
    output::bytes(&registration(shell)?)
}

fn registration(shell: Shell) -> Result<Vec<u8>> {
    let name = shell.to_string();
    let shells = Shells::builtins();
    let completer = shells
        .completer(&name)
        .ok_or_else(|| anyhow::anyhow!("no completion for {name}"))?;
    let mut script = Vec::new();
    completer
        .write_registration(VARIABLE, BIN, BIN, BIN, &mut script)
        .map_err(anyhow::Error::new)?;
    if shell != Shell::Zsh {
        return Ok(script);
    }
    let text = String::from_utf8(script).map_err(anyhow::Error::new)?;
    let body = text
        .trim_end()
        .strip_suffix(ZSH_REGISTRATION)
        .ok_or_else(|| anyhow::anyhow!("the zsh registration no longer ends in its compdef"))?;
    Ok([body, ZSH_TAIL].concat().into_bytes())
}

#[cfg(test)]
mod tests {
    use clap::ValueEnum;

    use super::*;

    fn candidates(line: &str) -> Vec<String> {
        let args: Vec<std::ffi::OsString> = std::iter::once(BIN)
            .chain(line.split(' '))
            .map(Into::into)
            .collect();
        let index = args.len() - 1;
        match clap_complete::engine::complete(&mut help::command(), args, index, None) {
            Ok(found) => found
                .into_iter()
                .map(|candidate| candidate.get_value().to_string_lossy().into_owned())
                .collect(),
            Err(error) => panic!("the completion engine failed on {line:?}: {error}"),
        }
    }

    #[test]
    fn commands_complete_at_every_depth() {
        assert!(candidates("mo").contains(&"mod".to_string()));
        for noun in ["account", "author", "token", "upload"] {
            assert!(candidates("").contains(&noun.to_string()), "{noun}");
        }
        for command in [
            "signin",
            "signout",
            "show",
            "state-age",
            "allow-content-kind",
            "block-content-kind",
        ] {
            assert!(
                candidates("account ").contains(&command.to_string()),
                "{command}"
            );
        }
        assert!(candidates("author ").contains(&"create".to_string()));
        assert!(candidates("upload ").contains(&"cancel".to_string()));
        assert!(candidates("mod cache ").contains(&"clear".to_string()));
        let args: Vec<std::ffi::OsString> = [BIN, "mod", "fetch", "mirren:echo", "--content", ""]
            .map(Into::into)
            .to_vec();
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let folders =
            match clap_complete::engine::complete(&mut help::command(), args, 5, Some(here)) {
                Ok(found) => found,
                Err(error) => panic!("the completion engine failed on --content: {error}"),
            };
        assert!(
            folders.iter().any(|folder| folder.get_value() == "src/"),
            "a folder for --content"
        );
        for command in ["create", "list", "delete"] {
            assert!(
                candidates("token ").contains(&command.to_string()),
                "{command}"
            );
        }
        for command in [
            "create",
            "build",
            "check",
            "publish",
            "fetch",
            "offer",
            "stop-offering",
            "cache",
        ] {
            assert!(
                candidates("mod ").contains(&command.to_string()),
                "{command}"
            );
        }
        for command in ["update", "completion", "manual"] {
            assert!(
                candidates("self ").contains(&command.to_string()),
                "{command}"
            );
        }
    }

    #[test]
    fn values_complete() {
        assert_eq!(
            candidates("mod create --realms "),
            ["server", "client", "server,client"]
        );
        for shell in Shell::value_variants() {
            assert!(
                candidates("self completion ").contains(&shell.to_string()),
                "{shell}"
            );
        }
    }

    #[test]
    fn every_shell_has_a_registration_and_a_setup_line() {
        for shell in Shell::value_variants() {
            let script = registration(*shell).unwrap_or_default();
            assert!(String::from_utf8_lossy(&script).contains(BIN), "{shell}");
            let named = shell.to_string();
            assert!(
                SETUP
                    .iter()
                    .any(|(_, line)| line.contains(&format!("self completion {named}"))),
                "{shell}"
            );
        }
    }

    #[test]
    fn the_zsh_script_can_be_autoloaded() {
        let script = registration(Shell::Zsh).unwrap_or_default();
        let text = String::from_utf8_lossy(&script);
        assert!(text.starts_with("#compdef ironlark-cli\n"), "{text}");
        assert!(text.ends_with(ZSH_TAIL));
    }

    #[test]
    fn the_readme_carries_every_setup_line() {
        let readme = include_str!("../../README.md");
        for (shell, line) in SETUP {
            assert!(readme.contains(line), "{shell}: {line}");
        }
        assert!(readme.contains(POWERSHELL_POLICY));
    }
}
