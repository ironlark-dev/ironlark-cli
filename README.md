# ironlark-cli

[![release](https://img.shields.io/github/v/release/ironlark-dev/ironlark-cli?color=b7410e)](https://github.com/ironlark-dev/ironlark-cli/releases/latest)
[![license](https://img.shields.io/github/license/ironlark-dev/ironlark-cli?color=blue)](LICENSE)
[![Discord](https://img.shields.io/badge/discord-join-5865F2?logo=discord&logoColor=white)](https://discord.gg/jAQU93uMy4)

The Ironlark command-line tool. It creates, builds and checks mods, and signs
in to the platform to claim an author and make the author's tokens.

- **[Install it and get started](https://docs.ironlark.net/start/cli/)**
- [Every command, option and file](https://docs.ironlark.net/reference/cli/)
- [Your first mod, built with it](https://docs.ironlark.net/modding/first-mod/)

> [!WARNING]
> Early-stage development. Consider everything here experimental: commands and
> their flags change over the coming versions, without deprecation cycles.

## Install

On Debian, Ubuntu, Fedora, openSUSE, Alpine and Arch Linux, install the package
from the [latest release](https://github.com/ironlark-dev/ironlark-cli/releases/latest)
(`arm64`/`aarch64` in place of `amd64`/`x86_64` on ARM). It also installs the
completion for bash, zsh and fish and a manual page for every command:

```sh
sudo apt install ./ironlark-cli_<version>_amd64.deb
sudo dnf install ./ironlark-cli-<version>-1.x86_64.rpm
sudo apk add --allow-untrusted ./ironlark-cli_<version>_x86_64.apk
sudo pacman -U ./ironlark-cli-<version>-1-x86_64.pkg.tar.zst
```

These packages come from the release page, not a repository, so a newer
version is installed the same way.

With Nix (flakes enabled), the flake in this repository builds it, with
completion and manual pages:

```sh
nix profile install github:ironlark-dev/ironlark-cli
```

Building the tool from source needs Rust 1.89 or newer.

Anywhere else, download the archive for your platform from the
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

## Publishing a mod

```sh
ironlark-cli mod publish
```

Run it in a built mod's folder, signed in, or in a pipeline with
`IRONLARK_AUTHOR_TOKEN` set to a token from `ironlark-cli token create`. The
mod is published under the author the platform names for that account or
token, by the name of its folder, at `[mod] version` of its `mod.toml`. The
tool does not read the folder above it.

For a version with adult content, write:

```sh
ironlark-cli mod publish --content-kind adult
```

Give `--content-kind` one time for each type of content in the version. The
platform keeps the list of types. It does not accept a type that is not on the
list, and its message gives the types of the list.

The newest version of the mod, or an unfinished upload of the mod, can have a
type that the new version does not give. Then the platform does not accept the
new version, and its message gives the types. Give each type again with `--content-kind`. If the new version does not have
that content, give `--without-content-kind <kind>`.

Progress goes to stderr and the verdict, one line, to stdout:

```text
4 files, 341.3 KB; sending 4 files, 341.3 KB (0 already stored)
not sent: .cargo/ (1 file), .gitignore, Cargo.lock, Cargo.toml, README.md,
  client/ (6 files), protocol.proto, server/ (6 files), target/ (2,118 files)
checking
storing
accepted mirren:echo@0.1.0
```

To see what a publish would send without sending anything:

```sh
ironlark-cli mod files
```

It asks the platform only which kinds of file it accepts, lists each file a
publish would send with its size and hash on standard error, and prints the
hash of their list alone on standard output; a pipeline compares that hash with
a published version's. It changes nothing, and exits 0 when the files are
shown, 1 for a reason to fix, 2 when the tool failed, 3 when the platform could
not be reached or failed.

What is sent are the files of the kinds the platform accepts, which the tool
asks for before it reads the folder: `mod.toml`, `map.toml`, `protocol.pb` and
the `.wasm` code files at the top of the mod, and models (`.glb`, `.vrm`) and
sounds (`.wav`, `.ogg`) anywhere in it. Everything else, links and names that
are not UTF-8 stay on this machine and are listed after `not sent:`. A file
the platform already holds is not sent again, so a version that changes one
file sends one file. A path another system would write differently is refused
before anything is sent: printable ASCII only, none of `< > : " \ | ? *`, no
part ending with a space or a `.`, no name Windows reserves such as `aux`, and
no two paths that differ only in letter case.

The platform then checks what `mod check` cannot: every byte against the hash
it was listed with, that each code file is a valid component, imports only
what the contract offers, exports its realm's interface and stays within the
memory and table limits, and that `mod.toml` carries the version being
published and well-formed needs. A refusal prints each reason on stderr, two
spaces in, and `refused <mod_id>@<version>` on stdout. A version once
published is never replaced.

A publish cut short leaves its upload open; running it again with the same
files and the same credential sends only what did not arrive (another
credential is refused while that upload is open). To end an open upload instead, for this folder's mod or for one
named from anywhere:

```sh
ironlark-cli upload cancel
ironlark-cli upload cancel mirren:echo@0.1.2
```

It prints `cancelled <mod_id>@<version>`, or `nothing to cancel for
<mod_id>@<version>`.

Once the mod's id and version are known, every run of either command ends with
exactly one line on stdout, and its word agrees with the exit code: a pipeline
tells "run it again" (`retry`) from "look first" (`unfinished`) by the word
alone.

| Exit code | Line on stdout | Meaning |
|---|---|---|
| 0 | `accepted <mod_id>@<version>`, `cancelled ...`, `nothing to cancel for ...` | done |
| 1 | `refused <mod_id>@<version>` | refused by the platform's checks or by a rule the author can fix, named on stderr |
| 2 | `unfinished <mod_id>@<version>` | the tool failed |
| 3 | `retry <mod_id>@<version>` | the platform said not now: a limit was reached, the upload is being checked, or a service it needs did not answer; nothing happened, so run it again later, when stderr says if the platform said when |
| 3 | `unfinished <mod_id>@<version>` | no answer came, or the platform or the store failed without saying what happened; stderr says how to find out whether it happened; a retry may succeed |

## Fetching mods

A content folder replaces the content that came with the install: fetch into it
everything a session needs, the gamemode and the map (`ironlark:freeroam` and
`ironlark:badgrass`), each fetched mod's needs, and your own mods:

```sh
ironlark-cli mod fetch ironlark:freeroam ironlark:badgrass ironlark:std ironlark:action-adventure mirren:echo --content /srv/content
```

Signed in, or with `IRONLARK_AUTHOR_TOKEN` set, it prints:

```text
ironlark:freeroam: taking 0.1.0
ironlark:badgrass: taking 1.0.0
ironlark:std: taking 0.1.0
ironlark:action-adventure: taking 0.1.0
mirren:echo: taking 0.1.4
fetching 31 files, 24.6 MB (0 already here)
5 mods in place (5 placed now)
```

Start the server or the game with `--content` on that folder. An id without a
version takes the version the folder already holds, else the newest version its
author offers; `@<version>` takes exactly that one. To move a placed mod to
another version, name it: `mirren:echo@0.1.6`.

A need the folder does not meet is named, with the command that fetches it:

```text
mirren:echo needs ironlark:std ^0.1, which is not in this folder; fetch it too: ironlark-cli mod fetch ironlark:std --content /srv/content
```

A run that finds every file already in the cache prints no `fetching` line.

A later version with one file changed reads that one file; a version the
platform cannot give places nothing:

```text
mirren:nothing: unavailable (no such mod or version, or taken down)
mirren:echo@9.9.9: unavailable (no such mod or version, or taken down)
error: nothing was placed; correct or remove those ids and run again
nothing placed
```

Every file and every file list is proven against its BLAKE3 hash before it is
trusted, and nothing unproven reaches the folder. Files are kept by hash in one
cache for every folder, `ironlark/mod-files/` in your cache folder, and a broken
read resumes from where it stopped:

```sh
ironlark-cli mod cache show
ironlark-cli mod cache clear
```

`mod cache show` prints `<root>: <n> files, <size>`; `mod cache clear` waits
for any fetch that uses the cache, removes every cached file, and prints
`cleared <root>`. Nothing else removes cached files.

The folder holds:

| Path | What it is |
|---|---|
| `workshop/<author>/<name>/` | each placed mod, read by the game |
| `placing/<author>/<name>/` | a version being laid out, beside `workshop/` so the game never reads half a mod |
| `placed-mods.toml` | the record: each mod a fetch placed, its version and list hash |
| `placed-mods.lock` | held by the one fetch writing into the folder |

A script reads `placed-mods.toml` for the versions taken. A folder under
`workshop/` that no fetch placed is left as it is, and the fetch refuses to
place over it. A fetch stopped while placing leaves the mod half placed; the
next run settles it from what is on disk before it asks the platform anything.

| Exit code | Meaning |
|---|---|
| 0 | every wanted mod is in place |
| 1 | refused: a mod is unavailable or rated above what the account allows, a folder no fetch placed, an id the tool refuses, a link in the folder, a record it cannot read |
| 2 | the tool failed |
| 3 | a limit was reached, the platform or the store could not be reached, failed or sent bytes that do not match their name, or a mod was left half placed or its folder is in use; run it again |

## Stopping and restarting an offering

Signed in to an account (a token may only publish and fetch), the author stops
offering a version, and offers it again:

```sh
ironlark-cli mod stop-offering mirren:echo@0.1.2
```

```text
a fetch without a number now takes 0.1.1
stopped offering mirren:echo@0.1.2
```

```sh
ironlark-cli mod offer mirren:echo@0.1.2
```

```text
a fetch without a number now takes 0.1.2
offered mirren:echo@0.1.2
```

A version its author stopped offering is still fetched by its number, so a
folder or a server that names it keeps working; only a fetch without a number
passes it by. Staff can withdraw a version, which nobody can fetch then,
whatever its offering, and withhold a file, which withdraws every version that
lists it. Every run ends with one line on standard output, and the line agrees
with the exit code. A refusal prints `error:` and its reason on standard error
and `nothing changed` on standard output. When no answer comes, or the platform
fails without saying what happened, the tool cannot know whether the act
happened: it prints `unfinished <mod_id>@<version>`, exits 3, and says on
standard error to run the same command again, where a refusal that it is
already so means it did.

| Exit code | Line on stdout | Meaning |
|---|---|---|
| 0 | `offered <mod_id>@<version>`, `stopped offering <mod_id>@<version>` | done |
| 1 | `nothing changed` | the version is already as asked, is not your author's, or your author was ended by staff; or a rule you can fix, named on stderr |
| 2 | `unfinished <mod_id>@<version>` | the tool failed |
| 3 | `retry <mod_id>@<version>` | the platform said not now: a limit, or a service it needs that did not answer; nothing happened, so run it again later |
| 3 | `unfinished <mod_id>@<version>` | no answer came, or the platform failed without saying what happened; a retry may succeed |

## Sign in, author and tokens

These commands use the platform that the tool contains, or the platform that
`platform` in the configuration names.

```sh
ironlark-cli account signin
ironlark-cli account show
ironlark-cli author create username
ironlark-cli token create --label ci
ironlark-cli token list
ironlark-cli token delete ci
ironlark-cli account signout
```

`account signin` says where the password will go, asks for the email and the
password at a terminal, and keeps the session in `ironlark/signin.toml` under
the system's configuration directory, whatever `--config` names. On Linux and
macOS the file is readable by you alone, and a file other users can open is
refused. Signing in again ends the session it replaces. `account signout` ends
the session at the identity service, then removes it; when the identity service
does not answer, the session stays and the command can be run again.

An account holds one author. A handle is a mod name's rule, 3 to 32
characters. A token's label is lowercase letters, digits and `-`, at most 40
characters.

`token create` prints the token alone on stdout, once. A pipeline does not
sign in: it sets `IRONLARK_AUTHOR_TOKEN` to that token, and `account show`
then shows the author and the token it acts as. Authors and tokens are managed
only while signed in.

## Adult content

A version can contain a type of content, for example adult content. The tool
gets such a version only when your account accepts each of its types. A new
account accepts no type. For adult content, tell one time that you are an
adult. Then add the type to your account. Sign in before each command:

```sh
ironlark-cli account state-age
ironlark-cli account allow-content-kind adult
```

To stop it again:

```sh
ironlark-cli account block-content-kind adult
```

`account state-age` writes on standard error the record that it makes: you,
who hold the account, are an adult. The platform keeps it on the account. The
tool has no command to remove it. It adds no type of content to the account.
It tells you to type yes, or you give `--yes` where you cannot type. Then it
shows `stated: adult`.

`account allow-content-kind` and `account block-content-kind` show the types
that the account accepts, for example `allows adult`, or
`allows no content kind`. The type `adult` is possible only after
`account state-age`. If you did not do that step, the tool shows "state your
age first with `ironlark-cli account state-age`, then run this command again".
The platform does not accept a type that is not on its list, and its message
gives the types of the list. The tool shows a type that it does not know as
its word.

`account show` adds two lines, `age` and `allows`:

```text
age      stated
allows   adult
```

Each of the three commands ends with one line on standard output that agrees
with the exit code. If the platform does not reply or does not tell the
result, the line starts with `unfinished`, for example
`unfinished account allow-content-kind adult`. Then standard error tells you
that `ironlark-cli account show` shows the condition of the account.

| Exit code | Line on stdout | Meaning |
|---|---|---|
| 0 | `stated: adult`, `allows <kinds>` | done |
| 1 | `nothing changed` | refused for a reason you can act on, named on stderr |
| 2 | `unfinished ...` | the tool failed |
| 3 | `retry ...` | the platform said not now; nothing happened, so run it again later |
| 3 | `unfinished ...` | no answer came, or the platform failed without saying what happened; a retry may succeed |

If a version has a type of content that your account does not accept,
`mod fetch` does not put the version in the folder. It shows the type:

```text
mirren:echo@0.1.4: has the content kind adult, which this account does not allow; allow it with `ironlark-cli account allow-content-kind adult`
```

## Shell completion

The Linux packages and Nix set up completion for bash, zsh and fish.
Otherwise, and for PowerShell, run the line for your shell once;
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

The Linux packages and Nix install a manual page for every command. For any
other copy, on Linux and macOS, write the pages where `man` looks, then read
any of them:

```sh
ironlark-cli self manual ~/.local/share/man/man1
man ironlark-cli
man ironlark-cli-mod-create
```

Every `--help` ends with a link to the same command in the
[reference](https://docs.ironlark.net/reference/cli/).

## Configuration

The configuration is `ironlark/config.toml` under the system's configuration
directory: `~/.config` on Linux, `~/Library/Application Support` on macOS,
`%APPDATA%` on Windows. `--config <path>` reads another file instead.
[`config.example.toml`](config.example.toml) lists every key, and an unknown key
is refused.

A configuration file is not necessary: the tool contains the address of the
platform. `platform` in the file can name a different platform, with an `https`
address, or an `http` address on the loopback interface of this computer.
`IRONLARK_AUTHOR` and `IRONLARK_LOGGING__FILTER` replace the values of their
keys. No environment variable replaces `platform`. `ironlark-cli config show`
shows the configuration that the tool uses and the file that it came from. When
no file sets `platform`, `# built in` follows the platform address.

## Scripts and CI

`--no-input` refuses instead of asking, which is also what happens when no
terminal is attached. Diagnostics go to stderr, results to stdout; `-v` and `-q`
turn the diagnostics up and down.

| Exit code | Meaning |
|---|---|
| 0 | done |
| 1 | refused: something the caller can fix, named in the message |
| 2 | the tool failed |
| 3 | the network, the release server, the platform, the store or the identity service could not be reached, failed or asked to wait; a retry may succeed |

## Update

A copy from a package or Nix updates the way it was installed.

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
