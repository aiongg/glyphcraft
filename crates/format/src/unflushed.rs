//! The file system for writes whose flush comes later, all together.

use std::collections::BTreeSet;
use std::fs::{File, Metadata, Permissions};
use std::io;
use std::path::{Path, PathBuf};

use craft_atomic::{AtomicFs, NewFilePermissions, RealFs};

/// [`RealFs`] without its flushes.
pub(super) struct Unflushed;

impl AtomicFs for Unflushed {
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
        RealFs.rename(from, to)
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

/// Flushes the file at `path`, if there is one.
pub(super) fn file(path: &Path) -> io::Result<()> {
    // Windows flushes only what is open for writing.
    let open = if cfg!(windows) { File::options().write(true).open(path) } else { File::open(path) };
    match open {
        Ok(file) => sync(&file),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Apple's full flush empties the cache of the whole disk, which takes long: the one of [`folders`], after every file has
/// reached the disk, does for all of them.
#[cfg(target_vendor = "apple")]
fn sync(file: &File) -> io::Result<()> {
    rustix::fs::fsync(file).map_err(io::Error::from)
}

#[cfg(not(target_vendor = "apple"))]
fn sync(file: &File) -> io::Result<()> {
    craft_atomic::sync_file(file)
}

/// Flushes the entries of `folders`, those that are still there. A disk that cannot flush folders has done what it can.
pub(super) fn folders(folders: &BTreeSet<&Path>) -> io::Result<()> {
    for folder in folders {
        match RealFs.sync_dir(if folder.as_os_str().is_empty() { Path::new(".") } else { folder }) {
            Err(e) if !matches!(e.kind(), io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput | io::ErrorKind::NotFound) => return Err(e),
            _ => {}
        }
    }
    Ok(())
}
