use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use clap::Args;

use crate::error::{Refusal, Result};
use crate::language::Language;
use crate::mods::{ModRoot, Realm};
use crate::protocol;
use crate::run::Run;
use crate::{files, output};

#[derive(Debug, Args)]
pub struct Build {
    /// The mod to build; defaults to the one the current directory is in.
    #[arg(long, value_name = "DIR")]
    path: Option<PathBuf>,
}

impl Build {
    pub fn run(&self, _run: &Run) -> Result<()> {
        let root = locate(self.path.as_deref())?;
        let language = Language::of(&root)?;
        language.ready(&root)?;
        emit_protocol(&root)?;
        let built = language.build(&root)?;

        for realm in [Realm::Server, Realm::Client] {
            if !root.dir.join(realm.as_str()).is_dir() {
                continue;
            }
            let component = component(&root, realm);
            let bytes = fs::read(built.join(&component)).map_err(|_| {
                Refusal::new(format!(
                    "the build left no {component} for the {realm} realm"
                ))
                .at(built.display())
            })?;
            let placed = root.dir.join(&component);
            files::write_file(&placed, &bytes)?;
            output::line(placed.display())?;
        }
        Ok(())
    }
}

pub fn locate(path: Option<&Path>) -> Result<ModRoot> {
    let start = match path {
        Some(path) => path.to_path_buf(),
        None => std::env::current_dir().context("find the directory this was run in")?,
    };
    ModRoot::find(&start)
        .map_err(|error| Refusal::new(error.to_string()).at(start.display()).into())
}

/// The file the host opens for one realm; cargo writes a `-` in the name as `_`.
pub fn component(root: &ModRoot, realm: Realm) -> String {
    format!("{}_{realm}.wasm", root.id.name().as_str().replace('-', "_"))
}

fn emit_protocol(root: &ModRoot) -> Result<()> {
    let artifact = protocol::artifact(root);
    let compiled = protocol::compile(root).map_err(|error| Refusal::new(error.to_string()))?;
    if let Some(bytes) = compiled {
        return files::write_file(&artifact, &bytes);
    }
    match fs::remove_file(&artifact) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(anyhow::Error::new(error)
                .context(format!("remove {}", artifact.display()))
                .into())
        }
        _ => Ok(()),
    }
}
