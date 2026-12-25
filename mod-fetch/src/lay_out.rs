use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use ironlark_mod_files::ContentHash;

use crate::blob::BlobCheck;
use crate::buffer::BUFFER_BYTES;
use crate::proven::{ProvenBlob, ProvenRecord};
use crate::used::OnUnreadable;
use crate::{Cache, ContentFolder, FetchError, LayFile, ModId, Stop};

/// A version to lay out into a fresh content folder, its list and files already in the cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionToLayOut {
    /// The mod, which names its folder under `workshop/`.
    pub mod_id: ModId,
    /// The hash of its file list; the crate cannot tell whose list it is, so the pairing is the caller's.
    pub list_hash: ContentHash,
}

impl Cache {
    /// Lays out a fresh content folder at `target`, each version under `workshop/<author>/<name>/`, from the cache
    /// alone. It lays into `<target>.laying` and renames that to `target` last, so a folder at `target` is always
    /// whole; a failure leaves neither, and a crash leaves only `<target>.laying`, which the next lay-out to `target`
    /// removes.
    ///
    /// # Errors
    /// `AskedTwice` for two versions of one mod, `NotCached` for a version whose list or a file is not cached or
    /// fails its proof, `Stopped` on a stop, `Io` when the disk refuses, a `target` that exists included.
    pub fn lay_out(
        &self,
        target: &Path,
        versions: &[VersionToLayOut],
        lay: LayFile,
        stop: &Stop,
    ) -> Result<(), FetchError> {
        let mut seen = HashSet::with_capacity(versions.len());
        if let Some(twice) = versions.iter().find(|one| !seen.insert(&one.mod_id)) {
            return Err(FetchError::AskedTwice {
                mod_id: twice.mod_id.clone(),
            });
        }
        match fs::symlink_metadata(target) {
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(cause) => {
                return Err(FetchError::Io {
                    path: target.to_path_buf(),
                    cause,
                });
            }
            Ok(_) => {
                return Err(FetchError::Io {
                    path: target.to_path_buf(),
                    cause: ErrorKind::AlreadyExists.into(),
                });
            }
        }
        let laying_path = Self::laying(target);
        Self::remove_tree(&laying_path)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(FetchError::io(parent))?;
        }
        fs::create_dir(&laying_path).map_err(FetchError::io(&laying_path))?;
        let mut laying = LayingOut {
            cache: self,
            target: &laying_path,
            lay,
            stop,
            proofs: ProvenRecord::read(self),
            proven: Vec::new(),
            deleted: Vec::new(),
            buffer: vec![0; BUFFER_BYTES],
        };
        let laid = versions
            .iter()
            .try_for_each(|version| laying.version(version));
        let merged = ProvenRecord::merge(self, &laying.proven, &laying.deleted);
        let lists: Vec<ContentHash> = versions.iter().map(|version| version.list_hash).collect();
        let outcome = laid
            .and(merged)
            .and_then(|()| self.mark_used(&lists, OnUnreadable::Leave).map(drop))
            .and_then(|()| fs::rename(&laying_path, target).map_err(FetchError::io(target)));
        if let Err(error) = outcome {
            let _ = Self::remove_tree(&laying_path);
            return Err(error);
        }
        Ok(())
    }

    /// `<target>.laying`, the folder a lay-out fills before it takes `target`'s name.
    fn laying(target: &Path) -> PathBuf {
        let mut name = OsString::from(target.as_os_str());
        name.push(".laying");
        PathBuf::from(name)
    }
}

/// One lay-out from the cache, with the proofs it makes of cached blobs on the way.
struct LayingOut<'a> {
    cache: &'a Cache,
    target: &'a Path,
    lay: LayFile,
    stop: &'a Stop,
    proofs: ProvenRecord,
    proven: Vec<ProvenBlob>,
    deleted: Vec<ContentHash>,
    buffer: Vec<u8>,
}

impl LayingOut<'_> {
    fn version(&mut self, version: &VersionToLayOut) -> Result<(), FetchError> {
        let not_cached = || FetchError::NotCached {
            mod_id: version.mod_id.clone(),
        };
        let list = self
            .cache
            .cached_list(&version.list_hash)?
            .ok_or_else(not_cached)?;
        let root = self.target.join("workshop").join(version.mod_id.folder());
        if let Some(parent) = root.parent() {
            fs::create_dir_all(parent).map_err(FetchError::io(parent))?;
        }
        for folder in ContentFolder::laid_folders(&root, &list).iter().rev() {
            fs::create_dir(folder).map_err(FetchError::io(folder))?;
        }
        for file in list.files() {
            self.stop.check()?;
            match self.cache.check_blob(
                &self.proofs,
                &file.hash,
                file.size,
                &mut self.buffer,
                self.stop,
            )? {
                BlobCheck::Proven => {}
                BlobCheck::ProvenNow(blob) => self.proven.push(blob),
                BlobCheck::Deleted => {
                    self.deleted.push(file.hash);
                    return Err(not_cached());
                }
                BlobCheck::Absent => return Err(not_cached()),
            }
            self.lay(
                &self.cache.blob_path(&file.hash),
                &ContentFolder::laid_path(&root, file),
            )?;
        }
        Ok(())
    }

    /// A copy, writable; or a hard link to the blob, and a copy where the file system can make no link.
    fn lay(&self, blob: &Path, laid: &Path) -> Result<(), FetchError> {
        match self.lay {
            LayFile::Copy => Cache::copy_blob(blob, laid),
            LayFile::Link => {
                Self::read_only(blob)?;
                match fs::hard_link(blob, laid) {
                    Ok(()) => Ok(()),
                    Err(error)
                        if matches!(
                            error.kind(),
                            ErrorKind::CrossesDevices | ErrorKind::TooManyLinks
                        ) =>
                    {
                        Cache::copy_blob(blob, laid)?;
                        Self::read_only(laid)
                    }
                    Err(cause) => Err(FetchError::Io {
                        path: laid.to_path_buf(),
                        cause,
                    }),
                }
            }
        }
    }

    /// Marks a file read-only where the file system lets this account, which guards against a slip and nothing more:
    /// the proof before every use is what tells a changed file.
    fn read_only(path: &Path) -> Result<(), FetchError> {
        let mut permissions = fs::metadata(path)
            .map_err(FetchError::io(path))?
            .permissions();
        if permissions.readonly() {
            return Ok(());
        }
        permissions.set_readonly(true);
        match fs::set_permissions(path, permissions) {
            Err(error) if error.kind() == ErrorKind::PermissionDenied => Ok(()),
            set => set.map_err(FetchError::io(path)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs::File;
    use std::time::{Duration, SystemTime};

    use super::*;
    use crate::stand_in::{Heard, Places, Published, StandIn, expected, fetch, file, laid};

    fn echo(number: &str) -> Result<Published, Box<dyn Error>> {
        Published::new(
            "mirren:echo",
            number,
            vec![
                file("mod.toml", &format!("[mod]\nversion = \"{number}\"\n")),
                file("models/door.glb", "door"),
            ],
        )
    }

    /// Fetches `echo@number` into the cache through a content folder, and names it for a lay-out.
    fn cached(places: &Places, number: &str) -> Result<VersionToLayOut, Box<dyn Error>> {
        let published = echo(number)?;
        let stand_in = StandIn::new(vec![published.clone()]);
        fetch(
            places,
            &stand_in,
            &[&format!("mirren:echo@{number}")],
            &Heard::default(),
        )?;
        Ok(VersionToLayOut {
            mod_id: published.mod_id,
            list_hash: published.list_hash,
        })
    }

    #[cfg(unix)]
    #[test]
    fn a_link_lay_out_shares_each_blob_read_only() -> Result<(), Box<dyn Error>> {
        use std::os::unix::fs::MetadataExt;

        let places = Places::new()?;
        let version = cached(&places, "0.1.4")?;
        let published = echo("0.1.4")?;
        let start = places.root.join("start");
        places
            .cache()?
            .lay_out(&start, &[version], LayFile::Link, &Stop::new())?;
        let root = start.join("workshop").join("mirren").join("echo");
        assert_eq!(laid(&root)?, expected(&published));
        let door = fs::metadata(root.join("models").join("door.glb"))?;
        assert_eq!(door.nlink(), 2);
        assert!(door.permissions().readonly());
        Ok(())
    }

    #[test]
    fn a_version_not_in_the_cache_leaves_the_folder_absent() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let version = cached(&places, "0.1.4")?;
        let missing = VersionToLayOut {
            list_hash: ContentHash::of(b"no such list"),
            ..version.clone()
        };
        let start = places.root.join("start");
        let outcome = places
            .cache()?
            .lay_out(&start, &[missing], LayFile::Link, &Stop::new());
        assert!(
            matches!(outcome, Err(FetchError::NotCached { .. })),
            "{outcome:?}"
        );
        assert!(!start.exists());
        let outcome = places.cache()?.lay_out(
            &start,
            &[version.clone(), version],
            LayFile::Copy,
            &Stop::new(),
        );
        assert!(
            matches!(outcome, Err(FetchError::AskedTwice { .. })),
            "{outcome:?}"
        );
        assert!(!start.exists());
        Ok(())
    }

    #[test]
    fn a_blob_whose_time_moved_and_bytes_changed_is_proven_deleted_and_not_cached()
    -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let version = cached(&places, "0.1.4")?;
        let blob = places.cache()?.blob_path(&ContentHash::of(b"door"));
        fs::write(&blob, "dOor")?;
        File::options()
            .write(true)
            .open(&blob)?
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1))?;
        let start = places.root.join("start");
        let outcome = places
            .cache()?
            .lay_out(&start, &[version], LayFile::Copy, &Stop::new());
        assert!(
            matches!(outcome, Err(FetchError::NotCached { .. })),
            "{outcome:?}"
        );
        assert!(!blob.exists());
        assert!(!start.exists());
        Ok(())
    }

    #[test]
    fn a_whole_lay_out_takes_the_name_last_and_records_the_use() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let version = cached(&places, "0.1.4")?;
        let start = places.root.join("start");
        let leftover = places.root.join("start.laying");
        fs::create_dir_all(leftover.join("from a crash"))?;
        let cache = places.cache()?;
        let before = cache.used_versions()?.versions;
        cache.lay_out(
            &start,
            std::slice::from_ref(&version),
            LayFile::Copy,
            &Stop::new(),
        )?;
        assert_eq!(
            laid(&start.join("workshop").join("mirren").join("echo"))?,
            expected(&echo("0.1.4")?)
        );
        assert!(!leftover.exists());
        let after = cache.used_versions()?.versions;
        let last = |versions: &[crate::used::UsedVersion]| {
            versions
                .iter()
                .find(|used| used.list_hash == version.list_hash)
                .map(|used| used.last_use)
        };
        assert!(last(&after) > last(&before));

        let outcome = cache.lay_out(&start, &[version], LayFile::Copy, &Stop::new());
        assert!(matches!(outcome, Err(FetchError::Io { .. })), "{outcome:?}");
        Ok(())
    }

    #[test]
    fn a_stop_or_a_second_version_failing_leaves_no_folder_at_either_name()
    -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let version = cached(&places, "0.1.4")?;
        let start = places.root.join("start");
        let stop = Stop::new();
        stop.request();
        let outcome =
            places
                .cache()?
                .lay_out(&start, std::slice::from_ref(&version), LayFile::Link, &stop);
        assert!(matches!(outcome, Err(FetchError::Stopped)), "{outcome:?}");
        assert!(!start.exists());
        assert!(!places.root.join("start.laying").exists());

        let other = VersionToLayOut {
            mod_id: "mirren:other".parse()?,
            list_hash: ContentHash::of(b"no such list"),
        };
        let outcome =
            places
                .cache()?
                .lay_out(&start, &[version, other], LayFile::Link, &Stop::new());
        assert!(
            matches!(outcome, Err(FetchError::NotCached { .. })),
            "{outcome:?}"
        );
        assert!(!start.exists());
        assert!(!places.root.join("start.laying").exists());
        Ok(())
    }
}
