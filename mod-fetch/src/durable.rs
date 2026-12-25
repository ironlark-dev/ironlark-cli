use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use crate::FetchError;

/// A path made to survive a crash or a power loss: a file's data, a folder's names, a whole replaced file.
pub struct DurablePath<'a> {
    path: &'a Path,
}

impl<'a> DurablePath<'a> {
    pub const fn new(path: &'a Path) -> Self {
        Self { path }
    }

    /// Writes `<path>.new`, syncs it, renames it over the path and syncs the folder.
    pub fn replace(&self, bytes: &[u8]) -> Result<(), FetchError> {
        let mut fresh = self.path.as_os_str().to_owned();
        fresh.push(".new");
        let fresh = Path::new(&fresh);
        let mut file = File::create(fresh).map_err(FetchError::io(fresh))?;
        file.write_all(bytes).map_err(FetchError::io(fresh))?;
        DurablePath::new(fresh).sync_file(&file)?;
        drop(file);
        fs::rename(fresh, self.path).map_err(FetchError::io(self.path))?;
        self.sync_folder()
    }

    /// Opens this path's file for `sync_file`, which must have write access on Windows.
    pub fn open_to_sync(&self) -> Result<File, FetchError> {
        File::options()
            .read(true)
            .write(cfg!(windows))
            .open(self.path)
            .map_err(FetchError::io(self.path))
    }

    /// Syncs the data of this path's open file.
    pub fn sync_file(&self, file: &File) -> Result<(), FetchError> {
        file.sync_data().map_err(FetchError::io(self.path))?;
        self.noted();
        Ok(())
    }

    /// Syncs this path as a folder, so the names in it survive; Windows has no such call.
    pub fn sync_as_folder(&self) -> Result<(), FetchError> {
        #[cfg(unix)]
        File::open(self.path)
            .and_then(|opened| opened.sync_all())
            .map_err(FetchError::io(self.path))?;
        self.noted();
        Ok(())
    }

    /// Makes a rename, a creation or a removal of this path survive by syncing the folder it is in.
    pub fn sync_folder(&self) -> Result<(), FetchError> {
        self.path
            .parent()
            .map_or(Ok(()), |folder| DurablePath::new(folder).sync_as_folder())
    }

    #[cfg(test)]
    fn noted(&self) {
        if let Ok(mut synced) = crate::stand_in::SYNCED.lock() {
            synced.push(self.path.to_path_buf());
        }
    }

    #[cfg(not(test))]
    const fn noted(&self) {
        let _ = self;
    }
}
