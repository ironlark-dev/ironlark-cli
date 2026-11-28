use std::fmt;
use std::path::{Path, PathBuf};

/// Who looks after a copy, judged from where its real file sits.
#[derive(Debug, PartialEq, Eq)]
pub enum Installation {
    /// At the place the install guide names; only this copy updates itself.
    Ours,
    Managed(Manager),
    /// Anywhere else; replacing it could overwrite what another tool installed.
    Elsewhere,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Manager {
    Homebrew,
    Scoop,
    Winget,
    Nix,
    Cargo,
    Mise,
    System,
}

impl fmt::Display for Manager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Homebrew => "Homebrew installed this copy; update it with: brew upgrade ironlark-cli",
            Self::Scoop => "Scoop installed this copy; update it with: scoop update ironlark-cli",
            Self::Winget => {
                "winget installed this copy; update it with: winget upgrade Ironlark.IronlarkCli"
            }
            Self::Nix => "Nix built this copy; update it through the flake or profile that holds it",
            Self::Cargo => "cargo installed this copy; update it with the same cargo install",
            Self::Mise => "mise installed this copy; update it with: mise upgrade",
            Self::System => {
                "a system package installed this copy; update it with the package manager that installed it, or install the newer package from the release page"
            }
        })
    }
}

/// The place the install guide names, where `self update` may replace the file.
pub fn home() -> Option<PathBuf> {
    if cfg!(windows) {
        dirs::data_local_dir().map(|dir| {
            dir.join("Programs")
                .join("ironlark-cli")
                .join("ironlark-cli.exe")
        })
    } else {
        dirs::home_dir().map(|dir| dir.join(".local").join("bin").join("ironlark-cli"))
    }
}

/// Only the directory of `home` is resolved: a link sitting there points at a copy that is not ours.
pub fn judge(exe: &Path) -> Installation {
    let home = home().and_then(|home| {
        let name = home.file_name()?.to_owned();
        let dir = std::fs::canonicalize(home.parent()?).ok()?;
        Some(dir.join(name))
    });
    installation(exe, home.as_deref())
}

/// `exe` and `home` are both resolved to real files first, so a link never counts.
pub fn installation(exe: &Path, home: Option<&Path>) -> Installation {
    if home.is_some_and(|home| home == exe) {
        return Installation::Ours;
    }
    manager(exe).map_or(Installation::Elsewhere, Installation::Managed)
}

fn manager(exe: &Path) -> Option<Manager> {
    let text = exe.to_string_lossy().replace('\\', "/");
    let lower = text.to_lowercase();
    let within = |part: &str| lower.contains(part);
    let under = |prefix: &str| text.starts_with(prefix);
    if within("/cellar/") || under("/opt/homebrew/") || under("/home/linuxbrew/") {
        Some(Manager::Homebrew)
    } else if within("/scoop/apps/") {
        Some(Manager::Scoop)
    } else if within("/microsoft/winget/") {
        Some(Manager::Winget)
    } else if under("/nix/store/") {
        Some(Manager::Nix)
    } else if within("/.cargo/bin/") {
        Some(Manager::Cargo)
    } else if within("/mise/installs/") {
        Some(Manager::Mise)
    } else if (under("/usr/") && !under("/usr/local/"))
        || ["/bin/", "/sbin/", "/opt/", "/snap/"]
            .iter()
            .any(|p| under(p))
        || within("/program files")
    {
        Some(Manager::System)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn judged(exe: &str) -> Installation {
        installation(
            Path::new(exe),
            Some(Path::new("/home/u/.local/bin/ironlark-cli")),
        )
    }

    #[test]
    fn only_the_guided_place_is_ours() {
        assert_eq!(
            judged("/home/u/.local/bin/ironlark-cli"),
            Installation::Ours
        );
        assert_eq!(judged("/home/u/bin/ironlark-cli"), Installation::Elsewhere);
        assert_eq!(
            judged("/usr/local/bin/ironlark-cli"),
            Installation::Elsewhere
        );
        assert_eq!(
            installation(Path::new("/home/u/.local/bin/ironlark-cli"), None),
            Installation::Elsewhere
        );
    }

    #[test]
    fn every_manager_is_recognised_by_its_place() {
        for (exe, manager) in [
            (
                "/opt/homebrew/Cellar/ironlark-cli/1.0.0/bin/ironlark-cli",
                Manager::Homebrew,
            ),
            (
                "/usr/local/Cellar/ironlark-cli/1.0.0/bin/ironlark-cli",
                Manager::Homebrew,
            ),
            (
                "/home/linuxbrew/.linuxbrew/Cellar/ironlark-cli/1.0.0/bin/ironlark-cli",
                Manager::Homebrew,
            ),
            (
                r"C:\Users\u\scoop\apps\ironlark-cli\1.0.0\ironlark-cli.exe",
                Manager::Scoop,
            ),
            (
                r"C:\Users\u\AppData\Local\Microsoft\WinGet\Packages\Ironlark.IronlarkCli_x\ironlark-cli.exe",
                Manager::Winget,
            ),
            (
                "/nix/store/abc-ironlark-cli-1.0.0/bin/ironlark-cli",
                Manager::Nix,
            ),
            ("/home/u/.cargo/bin/ironlark-cli", Manager::Cargo),
            (
                "/home/u/.local/share/mise/installs/ironlark-cli/1.0.0/ironlark-cli",
                Manager::Mise,
            ),
            ("/usr/bin/ironlark-cli", Manager::System),
            (
                r"C:\Program Files\ironlark-cli\ironlark-cli.exe",
                Manager::System,
            ),
        ] {
            assert_eq!(judged(exe), Installation::Managed(manager), "{exe}");
        }
    }
}
