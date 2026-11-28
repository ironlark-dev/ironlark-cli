use std::path::PathBuf;

use protox::Compiler;
use protox::file::{
    ChainFileResolver, File, FileResolver, GoogleFileResolver, IncludeFileResolver,
};

use crate::mods::ModRoot;

pub const SOURCE: &str = "protocol.proto";
pub const ARTIFACT: &str = "protocol.pb";

const OPTIONS: &str = "ironlark/options.proto";
const OPTIONS_SOURCE: &str = include_str!("../proto/ironlark/options.proto");

#[derive(Debug, thiserror::Error)]
#[error("{} does not compile: {cause}", path.display())]
pub struct Uncompilable {
    pub path: PathBuf,
    pub cause: Box<protox::Error>,
}

pub fn compile(root: &ModRoot) -> Result<Option<Vec<u8>>, Uncompilable> {
    let source = root.dir.join(SOURCE);
    if !source.is_file() {
        return Ok(None);
    }
    let mut resolver = ChainFileResolver::new();
    resolver.add(Platform);
    resolver.add(GoogleFileResolver::new());
    if let Some(workshop) = root.workshop() {
        resolver.add(IncludeFileResolver::new(workshop.to_path_buf()));
    }
    resolver.add(IncludeFileResolver::new(root.dir.clone()));

    let mut compiler = Compiler::with_file_resolver(resolver);
    compiler.include_imports(true).include_source_info(false);
    compiler.open_file(&source).map_err(|cause| Uncompilable {
        path: source,
        cause: Box::new(cause),
    })?;
    Ok(Some(compiler.encode_file_descriptor_set()))
}

pub fn artifact(root: &ModRoot) -> PathBuf {
    root.dir.join(ARTIFACT)
}

struct Platform;

impl FileResolver for Platform {
    fn open_file(&self, name: &str) -> Result<File, protox::Error> {
        if name == OPTIONS {
            File::from_source(name, OPTIONS_SOURCE)
        } else {
            Err(protox::Error::file_not_found(name))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;

    fn mod_at(workshop: &Path, relative: &str, schema: Option<&str>) -> ModRoot {
        let dir = workshop.join(relative);
        let written = fs::create_dir_all(&dir)
            .and_then(|()| fs::write(dir.join("mod.toml"), "[mod]\n"))
            .and_then(|()| schema.map_or(Ok(()), |text| fs::write(dir.join(SOURCE), text)));
        if let Err(error) = written {
            panic!("{error}");
        }
        match ModRoot::find(&dir) {
            Ok(root) => root,
            Err(error) => panic!("{error}"),
        }
    }

    fn workshop() -> tempfile::TempDir {
        match tempfile::TempDir::new() {
            Ok(dir) => dir,
            Err(error) => panic!("{error}"),
        }
    }

    const SIGNAL: &str = r#"syntax = "proto3";
package mods.username_echo;
import "ironlark/options.proto";
message Value {
  option (ironlark.signal) = CLIENTS;
  uint32 value = 1;
}
"#;

    #[test]
    fn a_mod_without_a_schema_has_no_artifact() {
        let dir = workshop();
        assert!(matches!(
            compile(&mod_at(dir.path(), "username/echo", None)),
            Ok(None)
        ));
    }

    #[test]
    fn a_schema_using_the_platform_options_compiles() {
        let dir = workshop();
        let compiled = compile(&mod_at(dir.path(), "username/echo", Some(SIGNAL)));
        assert!(
            matches!(compiled, Ok(Some(ref bytes)) if !bytes.is_empty()),
            "{compiled:?}"
        );
    }

    #[test]
    fn a_schema_borrows_another_mod_through_the_workshop() {
        let dir = workshop();
        mod_at(dir.path(), "username/echo", Some(SIGNAL));
        let borrower = r#"syntax = "proto3";
package mods.username_relay;
import "username/echo/protocol.proto";
message Wrapped { mods.username_echo.Value value = 1; }
"#;
        let compiled = compile(&mod_at(dir.path(), "username/relay", Some(borrower)));
        assert!(matches!(compiled, Ok(Some(_))), "{compiled:?}");
    }

    #[test]
    fn a_broken_schema_names_its_file() {
        let dir = workshop();
        let compiled = compile(&mod_at(
            dir.path(),
            "username/echo",
            Some("syntax = \"proto3\"; message {"),
        ));
        let Err(error) = compiled else {
            panic!("a broken schema compiled");
        };
        assert!(error.to_string().contains(SOURCE), "{error}");
    }
}
