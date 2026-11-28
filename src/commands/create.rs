use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use clap::Args;
use clap::builder::{PossibleValue, StringValueParser, TypedValueParser};

use crate::codegen;
use crate::error::{Error, Refusal, Result};
use crate::files::File;
use crate::mods::{ModError, ModId, Name, Realms};
use crate::prompt::Prompt;
use crate::run::Run;
use crate::{config, files, logger, output};

const FIRST_MOD: &str = "https://docs.ironlark.net/modding/first-mod/";

/// Create a mod: the manifest that declares its realms, the workspace, the
/// pinned target and each half's skeleton.
#[derive(Debug, Args)]
pub struct Create {
    /// The mod's id; a missing author comes from the configuration or a question.
    #[arg(value_name = "[AUTHOR:]NAME")]
    id: Option<String>,

    /// Which realms to write.
    #[arg(long, value_name = "REALMS", value_parser = RealmsParser)]
    realms: Option<Realms>,

    /// The workshop root `<author>/<name>` is created under; defaults to the current directory.
    #[arg(long, value_name = "PATH")]
    workshop: Option<PathBuf>,
}

/// Parses `--realms` in any order, and names its values to shell completion.
#[derive(Clone)]
struct RealmsParser;

impl TypedValueParser for RealmsParser {
    type Value = Realms;

    fn parse_ref(
        &self,
        cmd: &clap::Command,
        arg: Option<&clap::Arg>,
        value: &std::ffi::OsStr,
    ) -> std::result::Result<Realms, clap::Error> {
        StringValueParser::new()
            .try_map(|text| text.parse::<Realms>())
            .parse_ref(cmd, arg, value)
    }

    fn possible_values(&self) -> Option<Box<dyn Iterator<Item = PossibleValue> + '_>> {
        Some(Box::new(
            Realms::ALL
                .into_iter()
                .map(|realms| PossibleValue::new(realms.as_str())),
        ))
    }
}

impl Create {
    pub fn run(&self, run: &Run) -> Result<()> {
        let prompt = run.prompt();
        let (written_author, written_name) = self.written(run)?;

        if prompt.is_asking() && self.anything_left_to_ask(run, written_name.as_ref()) {
            prompt.heading("A new mod");
        }

        let author = author(run, written_author)?;
        let name = name(prompt, written_name)?;
        let mod_id = ModId::new(author, name);
        let realms = self.realms(prompt)?;

        let here = std::env::current_dir().context("find the directory this was run in")?;
        let root = self.workshop.clone().unwrap_or_else(|| here.clone());
        let destination = root.join(mod_id.directory());
        refuse_if_taken(&destination)?;

        let shown = destination
            .strip_prefix(&here)
            .unwrap_or(&destination)
            .display()
            .to_string();

        let written = codegen::files(&mod_id, realms)?;

        if prompt.is_asking() && !prompt.confirm(&format!("create {shown}"), true)? {
            return Err(Refusal::new("cancelled; nothing was written").into());
        }

        files::write_all(&destination, &written)?;
        report(&written, &mod_id, realms);

        if prompt.is_asking() {
            prompt.note("");
            for line in files::tree(&shown, &written).lines() {
                prompt.note(line);
            }
            prompt.note("");
            prompt.note(&format!("next, inside {shown}: ironlark-cli mod build"));
            prompt.note(&format!("a walkthrough: {FIRST_MOD}"));
            prompt.note("");
        }

        output::line(destination.display())?;
        Ok(())
    }

    fn written(&self, run: &Run) -> Result<(Option<Name>, Option<Name>)> {
        let Some(text) = self.id.as_deref() else {
            return Ok((None, None));
        };
        let (author, name) = ModId::split(text).map_err(|error| refusal(error, run))?;
        Ok((author, Some(name)))
    }

    const fn anything_left_to_ask(&self, run: &Run, name: Option<&Name>) -> bool {
        name.is_none() || self.realms.is_none() || run.config().author.is_none()
    }

    fn realms(&self, prompt: &Prompt) -> Result<Realms> {
        match self.realms {
            Some(realms) => Ok(realms),
            None if prompt.is_asking() => {
                let options: Vec<String> = Realms::ALL.iter().map(ToString::to_string).collect();
                let chosen = prompt.choose("realms", &options, 0)?;
                Ok(Realms::ALL[chosen])
            }
            None => Ok(Realms::Server),
        }
    }
}

fn author(run: &Run, written: Option<Name>) -> Result<Name> {
    if let Some(written) = written {
        return Ok(written);
    }
    if let Some(configured) = configured_author(run)? {
        return Ok(configured);
    }

    let prompt = run.prompt();
    if !prompt.is_asking() {
        return Err(refusal(ModError::MissingAuthor, run));
    }

    let typed = prompt.text("author", None, |typed| {
        Name::parse(typed)
            .map(|_| ())
            .map_err(|error| error.short())
    })?;
    let author = Name::parse(&typed).map_err(|error| refusal(error, run))?;

    if let Some(path) = run.config_destination()
        && prompt.confirm(&format!("remember this author in {}", path.display()), true)?
    {
        config::set_author(&path, author.as_str())?;
    }

    Ok(author)
}

fn name(prompt: &Prompt, written: Option<Name>) -> Result<Name> {
    if let Some(written) = written {
        return Ok(written);
    }
    if !prompt.is_asking() {
        return Err(
            Refusal::new("no name: write `<author>:<name>`, or just `<name>`")
                .at("the command line")
                .into(),
        );
    }

    let typed = prompt.text("name", None, |typed| {
        Name::parse(typed)
            .map(|_| ())
            .map_err(|error| error.short())
    })?;
    Name::parse(&typed).map_err(|error| Refusal::new(error.to_string()).into())
}

fn report(written: &[File], mod_id: &ModId, realms: Realms) {
    for file in written {
        tracing::info!(
            target: logger::target::CLI,
            path = %file.path.display(),
            "wrote"
        );
    }
    tracing::info!(
        target: logger::target::CLI,
        id = %mod_id,
        realms = %realms,
        files = written.len(),
        "mod created"
    );
}

fn configured_author(run: &Run) -> Result<Option<Name>> {
    run.config()
        .author
        .as_deref()
        .map(|text| {
            Name::parse(text).map_err(|error| {
                Refusal::new(error.to_string())
                    .at(run.config_place("author"))
                    .into()
            })
        })
        .transpose()
}

fn refuse_if_taken(destination: &Path) -> Result<()> {
    match fs::read_dir(destination) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                return Err(
                    Refusal::new("a directory is already here, and it is not empty")
                        .at(destination.display())
                        .into(),
                );
            }
            Ok(())
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotADirectory => Err(Refusal::new(
            "something that is not a directory is already here",
        )
        .at(destination.display())
        .into()),
        Err(error) => Err(anyhow::Error::new(error)
            .context(format!("look at {}", destination.display()))
            .into()),
    }
}

fn refusal(error: ModError, run: &Run) -> Error {
    match error {
        ModError::MissingAuthor => Refusal::new(error.to_string())
            .at(run.config_place("author"))
            .into(),
        other => Refusal::new(other.to_string())
            .at("the command line")
            .into(),
    }
}
