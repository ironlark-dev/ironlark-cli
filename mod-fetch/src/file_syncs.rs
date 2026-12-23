use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread;

use crate::FetchError;
use crate::durable::DurablePath;

/// Syncs in flight at once: a disk serves a queue of syncs far faster than one sync after another.
const SYNC_THREADS: usize = 8;

/// A file or a folder handed over to be synced: still open, or by its path, opened by the syncing thread.
enum Handed {
    Open { file: File, path: PathBuf },
    File(PathBuf),
    Folder(PathBuf),
}

impl Handed {
    fn sync(self) -> Result<(), FetchError> {
        match self {
            Self::Open { file, path } => DurablePath::new(&path).sync_file(&file),
            Self::File(path) => {
                let file = File::options()
                    .write(true)
                    .open(&path)
                    .map_err(FetchError::io(&path))?;
                DurablePath::new(&path).sync_file(&file)
            }
            Self::Folder(path) => DurablePath::new(&path).sync_as_folder(),
        }
    }
}

/// Syncs files and folders from a bounded number of threads; every sync is done when `around` returns.
pub struct FileSyncs {
    sender: SyncSender<Handed>,
}

impl FileSyncs {
    /// Runs `work` with syncs it hands over, then waits for every one; the first error of either is returned.
    pub fn around<T>(
        expected: usize,
        work: impl FnOnce(&Self) -> Result<T, FetchError>,
    ) -> Result<T, FetchError> {
        let threads = expected.clamp(1, SYNC_THREADS);
        let (sender, receiver) = mpsc::sync_channel(threads * 4);
        let receiver = Mutex::new(receiver);
        let failed = Mutex::new(None);
        let outcome = thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| Self::drain(&receiver, &failed));
            }
            work(&Self { sender })
        });
        match failed.into_inner() {
            Ok(None) => outcome,
            Ok(Some(error)) => outcome.and(Err(error)),
            Err(_) => Err(FetchError::poisoned()),
        }
    }

    /// Hands over a written file, its handle still open, to have its data synced.
    pub fn open_file(&self, file: File, path: PathBuf) -> Result<(), FetchError> {
        self.hand(Handed::Open { file, path })
    }

    /// Hands over a written and closed file by its path, to have its data synced.
    pub fn file(&self, path: PathBuf) -> Result<(), FetchError> {
        self.hand(Handed::File(path))
    }

    /// Hands over a folder to have its names synced.
    pub fn folder(&self, path: &Path) -> Result<(), FetchError> {
        self.hand(Handed::Folder(path.to_path_buf()))
    }

    fn hand(&self, handed: Handed) -> Result<(), FetchError> {
        self.sender.send(handed).map_err(|_| FetchError::poisoned())
    }

    fn drain(receiver: &Mutex<Receiver<Handed>>, failed: &Mutex<Option<FetchError>>) {
        loop {
            let next = match receiver.lock() {
                Ok(receiver) => receiver.recv(),
                Err(_) => return,
            };
            let Ok(handed) = next else {
                return;
            };
            if let Err(error) = handed.sync()
                && let Ok(mut failed) = failed.lock()
            {
                failed.get_or_insert(error);
            }
        }
    }
}
