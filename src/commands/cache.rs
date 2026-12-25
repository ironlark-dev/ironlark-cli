use std::path::{Path, PathBuf};

use ironlark_mod_fetch::Cache;

use super::fetch::Printer;
use crate::error::{Refusal, Result};
use crate::output;
use crate::sizes::{Bytes, Files};

/// The tool's cache of mod files, `ironlark/mod-files/` in this user's cache folder, beside `cli-update.toml`.
pub struct CacheRoot {
    path: PathBuf,
}

impl CacheRoot {
    pub fn of_this_user() -> Result<Self> {
        let Some(cache) = dirs::cache_dir() else {
            let hint = if cfg!(unix) {
                "; set XDG_CACHE_HOME"
            } else {
                ""
            };
            return Err(Refusal::new(format!(
                "this system names no cache folder for the user{hint}"
            ))
            .into());
        };
        Ok(Self {
            path: cache.join("ironlark").join("mod-files"),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `<root>: <n> files, <size>`.
    pub fn show(&self) -> Result<()> {
        let summary = Cache::open(&self.path)
            .and_then(|cache| cache.summary())
            .map_err(Printer::told)?;
        output::line(format_args!(
            "{}: {}, {}",
            self.path.display(),
            Files(summary.files),
            Bytes(summary.bytes)
        ))
    }

    /// Removes every cached file once no fetch uses the cache, saying so while it waits.
    pub fn clear(&self) -> Result<()> {
        Cache::open(&self.path)
            .and_then(|cache| cache.clear(&Printer::clearing_cache()))
            .map_err(Printer::told)?;
        output::line(format_args!("cleared {}", self.path.display()))
    }
}
