//! Many files put in place as one step ([`Batch`]).

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs::{File, Metadata, Permissions};
use std::io;
use std::path::{Path, PathBuf};

use craft_atomic::{AtomicFs, NewFilePermissions, RealFs, RenameRetry};

use crate::FormatError;

/// Files that are first written beside their places, all of them. [`Batch::put`] waits once until the disk has them and
/// then renames each into its place, so a file in its place is always whole, also after the power went. A batch that is
/// dropped before that leaves nothing behind.
#[derive(Default)]
pub struct Batch {
    files: Vec<Staged>,
    /// How many are in place.
    placed: usize,
}

struct Staged {
    /// As the caller named it.
    path: PathBuf,
    temp: PathBuf,
    /// The file `path` leads to.
    place: PathBuf,
}

impl Batch {
    /// Writes `bytes` beside `path`, with the permissions of the file that is there. Refuses what
    /// [`write_atomic`](crate::write_atomic) refuses. Not for a path [`diverted`](crate::output::diverted) from the disk.
    pub fn add(&mut self, path: &Path, bytes: &[u8]) -> Result<(), FormatError> {
        crate::output::check_clobber(path)?;
        crate::includes::check(path, bytes).map_err(|e| FormatError::Io(format!("refusing to write {}: {e}", path.display())))?;
        let staging = Staging::default();
        craft_atomic::atomic_write_custom(&staging, RenameRetry::platform(), path, bytes).map_err(|e| FormatError::Io(e.to_string()))?;
        let staged = staging.0.into_inner().into_iter();
        self.files.extend(staged.map(|(temp, place)| Staged { path: path.to_path_buf(), temp, place }));
        Ok(())
    }

    /// Puts the files in place in the order they came; `before_each` runs before each. [`flush_folders`] makes that last.
    /// What is in place when it fails, a [`rollback::atomic`](crate::rollback::atomic) run around it takes back.
    pub fn put(mut self, mut before_each: impl FnMut()) -> Result<(), FormatError> {
        self.flush()?;
        for file in &self.files {
            before_each();
            let rename = || craft_atomic::retry_rename(RenameRetry::platform(), || std::fs::rename(&file.temp, &file.place));
            crate::rollback::changing(&file.path, true, rename)?.map_err(|e| {
                crate::written::touched();
                FormatError::Io(format!("cannot save {}: {e}", file.path.display()))
            })?;
            crate::written::record(&file.path);
            self.placed = self.placed.saturating_add(1);
        }
        Ok(())
    }

    /// Waits until the disk has every file.
    fn flush(&self) -> Result<(), FormatError> {
        use glyphcraft_geom::parallel::{Failure, map};
        let unconfirmed = |path: &Path, e: io::Error| {
            FormatError::Io(format!("cannot save {}: the disk did not confirm that the file is written: {e}", path.display()))
        };
        // On several threads: the disk confirms many files at once.
        let flushed = map(&self.files, || (), |(), _, file| open(&file.temp).and_then(|open| sync(&open)).map_err(|e| (file.path.clone(), e)));
        flushed.map_err(|failure| match failure {
            Failure::Failed((path, e)) => unconfirmed(&path, e),
            Failure::Cancelled => FormatError::Io("the save was stopped".into()),
            Failure::Panicked { message, .. } => FormatError::Io(message),
        })?;
        // Apple's disks may still hold them in a cache, which one full flush empties for all.
        #[cfg(target_vendor = "apple")]
        if let Some(last) = self.files.last() {
            open(&last.temp).and_then(|open| craft_atomic::sync_file(&open)).map_err(|e| unconfirmed(&last.path, e))?;
        }
        Ok(())
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        for file in self.files.iter().skip(self.placed) {
            // What cannot be removed is swept by a later save.
            let _ = std::fs::remove_file(&file.temp);
        }
    }
}

/// Waits until the disk has the entries of the folders that `files` are in, two up for a folder that is new. A file may
/// have been removed. A disk that cannot flush folders has done what it can.
pub fn flush_folders(files: &[PathBuf]) -> Result<(), FormatError> {
    let folders: BTreeSet<&Path> = files.iter().flat_map(|file| file.ancestors().skip(1).take(3)).collect();
    for folder in folders {
        match RealFs.sync_dir(if folder.as_os_str().is_empty() { Path::new(".") } else { folder }) {
            Err(e) if !matches!(e.kind(), io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput | io::ErrorKind::NotFound) => {
                return Err(FormatError::Io(format!("the disk did not confirm that the files are written: {e}")));
            }
            _ => {}
        }
    }
    Ok(())
}

fn open(path: &Path) -> io::Result<File> {
    // Windows flushes only what is open for writing.
    if cfg!(windows) { File::options().write(true).open(path) } else { File::open(path) }
}

#[cfg(target_vendor = "apple")]
fn sync(file: &File) -> io::Result<()> {
    rustix::fs::fsync(file).map_err(io::Error::from)
}

#[cfg(not(target_vendor = "apple"))]
fn sync(file: &File) -> io::Result<()> {
    craft_atomic::sync_file(file)
}

/// [`RealFs`] that keeps the last step to itself: it flushes nothing, and notes from where to where a file goes.
#[derive(Default)]
struct Staging(RefCell<Vec<(PathBuf, PathBuf)>>);

impl AtomicFs for Staging {
    fn create_new(&self, path: &Path, permissions: NewFilePermissions) -> io::Result<File> {
        RealFs.create_new(path, permissions)
    }

    fn create_new_keeping(&self, path: &Path, permissions: NewFilePermissions, keep: Option<&Metadata>) -> io::Result<File> {
        RealFs.create_new_keeping(path, permissions, keep)
    }

    fn sync(&self, _file: &File) -> io::Result<()> {
        Ok(())
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.0.borrow_mut().push((from.to_path_buf(), to.to_path_buf()));
        Ok(())
    }

    fn hard_link(&self, from: &Path, to: &Path) -> io::Result<()> {
        RealFs.hard_link(from, to)
    }

    fn document_portal_host_path(&self, path: &Path) -> io::Result<Option<PathBuf>> {
        RealFs.document_portal_host_path(path)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        RealFs.remove(path)
    }

    fn sync_dir(&self, _dir: &Path) -> io::Result<()> {
        Ok(())
    }

    fn set_permissions(&self, file: &File, perms: Permissions) -> io::Result<()> {
        RealFs.set_permissions(file, perms)
    }

    #[cfg(unix)]
    fn set_group(&self, file: &File, gid: u32) -> io::Result<()> {
        RealFs.set_group(file, gid)
    }
}
