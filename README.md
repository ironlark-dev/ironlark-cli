# ironlark-cli

[![release](https://img.shields.io/github/v/release/ironlark-dev/ironlark-cli?color=b7410e)](https://github.com/ironlark-dev/ironlark-cli/releases/latest)
[![license](https://img.shields.io/github/license/ironlark-dev/ironlark-cli?color=blue)](LICENSE)
[![Discord](https://img.shields.io/badge/discord-join-5865F2?logo=discord&logoColor=white)](https://discord.gg/jAQU93uMy4)

The Ironlark command-line tool. Today it creates, builds and checks mods.

- **[Install it and get started](https://docs.ironlark.net/start/cli/)**
- [Every command, option and file](https://docs.ironlark.net/reference/cli/)
- [Your first mod, built with it](https://docs.ironlark.net/modding/first-mod/)

> [!WARNING]
> Early-stage development. Consider everything here experimental: commands and
> their flags change over the coming versions, without deprecation cycles.

## Install

A package manager installs the completion and the manual pages too, and keeps
the tool current.

| System | Command |
|---|---|
| macOS, Linux (Homebrew) | `brew install ironlark-dev/tap/ironlark-cli` |
| Windows (winget) | `winget install Ironlark.IronlarkCli` |
| Windows (Scoop) | `scoop bucket add ironlark https://github.com/ironlark-dev/scoop-bucket` then `scoop install ironlark/ironlark-cli` |
| Arch Linux (AUR) | `ironlark-cli-bin`, with any AUR helper: `yay -S ironlark-cli-bin` |
| Nix | `nix profile install github:ironlark-dev/ironlark-cli` |

Debian, Ubuntu, Fedora, openSUSE and Alpine install the package from the
[latest release](https://github.com/ironlark-dev/ironlark-cli/releases/latest)
(`arm64`/`aarch64` in place of `amd64`/`x86_64` on ARM):

```sh
sudo apt install ./ironlark-cli_<version>_amd64.deb
sudo dnf install ./ironlark-cli-<version>-1.x86_64.rpm
sudo apk add --allow-untrusted ./ironlark-cli_<version>_x86_64.apk
```

These packages come from the release page, not a repository, so a newer
version is installed the same way.

Without a package manager, download the archive for your platform from the
[latest release](https://github.com/ironlark-dev/ironlark-cli/releases/latest)
and put `ironlark-cli` in `~/.local/bin`, or on Windows in
`%LOCALAPPDATA%\Programs\ironlark-cli`. A copy there updates itself with
`ironlark-cli self update`.

| Platform | Archive |
|---|---|
| Linux x86_64 | `ironlark-cli-<version>-x86_64-unknown-linux-musl.tar.gz` |
| Linux arm64 | `ironlark-cli-<version>-aarch64-unknown-linux-musl.tar.gz` |
| Windows x86_64 | `ironlark-cli-<version>-x86_64-pc-windows-msvc.zip` |
| Windows arm64 | `ironlark-cli-<version>-aarch64-pc-windows-msvc.zip` |
| macOS Intel | `ironlark-cli-<version>-x86_64-apple-darwin.tar.gz` |
| macOS Apple silicon | `ironlark-cli-<version>-aarch64-apple-darwin.tar.gz` |

Linux builds are fully static and run on any distribution. Windows builds need
no Visual C++ redistributable.

The binaries are not code-signed, so the first run of a downloaded copy is held
back once: on Windows, SmartScreen asks to confirm; on macOS, clear the
download mark with `xattr -d com.apple.quarantine ironlark-cli`.

Verify a download against `B3SUMS` (or `SHA256SUMS`) from the same release:

```sh
grep <archive> B3SUMS | b3sum --check
```

and, with the GitHub CLI, check it was built by this repository's release
workflow:

```sh
gh attestation verify <archive> --repo ironlark-dev/ironlark-cli
```

Building and checking a mod also need Rust with its WebAssembly target and the
`rustfmt` and `clippy` components:

```sh
rustup target add wasm32-wasip2
rustup component add rustfmt clippy
```

## Create a mod

```sh
ironlark-cli mod create username:echo --realms server,client
```

This writes `username/echo/` with its `mod.toml`, a cargo workspace pinned to
the `wasm32-wasip2` target, and a server and a client half built on the
[`ironlark`](https://crates.io/crates/ironlark) SDK.

| Flag | What it sets |
|---|---|
| `--realms` | `server` (the default), `client`, or `server,client` |
| `--workshop` | the directory `<author>/<name>/` is created under; the current one by default |

Anything left off the line is asked for at a terminal. An author typed there can
be remembered in the configuration, so it is asked once.

An author and a mod name are lowercase ASCII letters and digits, starting with a
letter or a digit, with single `-` between words: `door-lock` is a name,
`door-`, `door--lock`, `Door` and `door_lock` are not.

## Build and check a mod

```sh
ironlark-cli mod build
ironlark-cli mod check
```

Both act on the mod the current directory is in, or on `--path DIR`.

`mod build` compiles `protocol.proto` into `protocol.pb` when the mod has one,
builds every realm, and places `<mod>_server.wasm` and `<mod>_client.wasm`
beside `mod.toml`, where the game opens them; a `-` in the mod's name becomes
`_` in those file names.

`mod check` changes nothing: it fails when `protocol.pb` no longer matches
`protocol.proto`, when the code is not formatted, or on any lint, which is also
where the SDK checks the code against `mod.toml`.

## Shell completion

Homebrew, the AUR, Nix and the Linux packages set up completion for bash, zsh
and fish. Otherwise, and for PowerShell, run the line for your shell once;
every shell started after it completes commands, options and their values.
`ironlark-cli self completion --help` prints the same lines.

bash:

```sh
echo 'eval "$(ironlark-cli self completion bash)"' >> ~/.bashrc
```

zsh:

```sh
echo 'eval "$(ironlark-cli self completion zsh)"' >> ~/.zshrc
```

fish:

```fish
mkdir -p ~/.config/fish/completions; echo 'ironlark-cli self completion fish | source' > ~/.config/fish/completions/ironlark-cli.fish
```

PowerShell:

```powershell
if (!(Test-Path $PROFILE)) { New-Item -Force $PROFILE | Out-Null }; Add-Content $PROFILE 'ironlark-cli self completion powershell | Out-String | Invoke-Expression'
```

Windows PowerShell 5.1 runs no profile until you allow it, once:

```powershell
Set-ExecutionPolicy -Scope CurrentUser RemoteSigned
```

elvish:

```sh
mkdir -p ~/.config/elvish; echo 'eval (ironlark-cli self completion elvish | slurp)' >> ~/.config/elvish/rc.elv
```

## Manual pages

Homebrew, the AUR, Nix and the Linux packages install a manual page for every
command. For any other copy, on Linux and macOS, write the pages where `man`
looks, then read any of them:

```sh
ironlark-cli self manual ~/.local/share/man/man1
man ironlark-cli
man ironlark-cli-mod-create
```

Every `--help` ends with a link to the same command in the
[reference](https://docs.ironlark.net/reference/cli/).

## Configuration

The configuration is `ironlark/config.toml` under the platform's configuration
directory: `~/.config` on Linux, `~/Library/Application Support` on macOS,
`%APPDATA%` on Windows. `--config <path>` reads another file instead.
[`config.example.toml`](config.example.toml) lists every key, and an unknown key
is refused.

`IRONLARK_AUTHOR` and `IRONLARK_LOGGING__FILTER` override their keys.
`ironlark-cli config show` prints the configuration in use and the file it came
from.

## Scripts and CI

`--no-input` refuses instead of asking, which is also what happens when no
terminal is attached. Diagnostics go to stderr, results to stdout; `-v` and `-q`
turn the diagnostics up and down.

| Exit code | Meaning |
|---|---|
| 0 | done |
| 1 | refused: something the caller can fix, named in the message |
| 2 | the tool failed |
| 3 | the platform could not be reached; a retry may succeed |

## Update

A copy from a package manager updates with that package manager.

A copy put by hand in `~/.local/bin/ironlark-cli`, or on Windows in
`%LOCALAPPDATA%\Programs\ironlark-cli\ironlark-cli.exe`, updates itself:

```sh
ironlark-cli self update
```

It replaces the file with the newest release for your platform, only when the
download matches the release's BLAKE3 checksum and the new copy starts;
otherwise the old copy stays. Any other copy is left alone, and the refusal
says how to update it, so nothing another tool installed is ever overwritten.

Once a day, a command run at a terminal in that copy mentions a newer release;
`check = false` under `[update]` in the configuration turns that off.

## Docker

```sh
docker run --rm -it --user "$(id -u):$(id -g)" -v "$PWD:/work" \
  ghcr.io/ironlark-dev/ironlark-cli mod create username:echo
```

The image holds the static binary and nothing else, for `linux/amd64` and
`linux/arm64`, and runs as a non-root user with a read-only root filesystem. It
does not carry Rust, so it creates mods but does not build them.

| Path | What it is |
|---|---|
| `/work` | the working directory; mount the directory to work in |
| `/config/ironlark/config.toml` | the configuration; mount it, or pass `IRONLARK_AUTHOR` |

Tags are the version (`0.2.1`), the minor line (`0.2`) and `latest`. Check an
image was built by this repository:

```sh
gh attestation verify oci://ghcr.io/ironlark-dev/ironlark-cli:latest --repo ironlark-dev/ironlark-cli
```

## Documentation

- This tool: [getting started](https://docs.ironlark.net/start/cli/) and
  [reference](https://docs.ironlark.net/reference/cli/)
- Ironlark modding docs: [docs.ironlark.net](https://docs.ironlark.net)
- The SDK: [docs.rs/ironlark](https://docs.rs/ironlark)

## Community

Join the Ironlark [Discord](https://discord.gg/jAQU93uMy4)

## License

Apache-2.0
