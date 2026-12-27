//! Atomic file writes: a crash or a full disk never leaves a half-written document. The work is
//! done by the suite's shared `craft-atomic` crate.

use std::io::Write;
use std::path::Path;

use crate::FormatError;

#[cfg(not(target_arch = "wasm32"))]
#[path = "unflushed.rs"]
mod unflushed;

/// Writes `bytes` to a temporary file next to `path`, flushes it to disk and renames it over
/// `path`. The old file stays intact until the new one is complete. A symlink is followed, so the
/// file it points to is replaced and the link stays; the replaced file's permissions are kept. A
/// file the user cannot write is refused rather than replaced. [`crate::output`] decides whether it
/// may replace a file, and in a dry run only records the write.
#[cfg(not(target_arch = "wasm32"))]
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), FormatError> {
    crate::output::check_clobber(path)?;
    if crate::output::diverted(path) {
        return crate::output::plan_write(path, bytes);
    }
    // craft-atomic's errors already name the file and say whether the original was kept.
    crate::rollback::changing(path, true, || craft_atomic::atomic_write(path, bytes))?.map_err(|e| {
        crate::written::touched();
        FormatError::Io(unconfirmed(path, &e).unwrap_or_else(|| e.to_string()))
    })?;
    crate::written::record(path);
    Ok(())
}

/// [`write_atomic`] for a file that `write` writes piece by piece; gives what `write` gave, the size. An error of `write`
/// leaves the old file as it was and nothing beside it. What a process that was killed left of such a write in the
/// folder is removed after [`LEFT_BEHIND`].
#[cfg(not(target_arch = "wasm32"))]
pub fn write_atomic_with(path: &Path, write: impl FnOnce(&mut dyn Write) -> Result<u64, FormatError>) -> Result<u64, FormatError> {
    crate::output::check_clobber(path)?;
    if crate::output::diverted(path) {
        return divert(path, write);
    }
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        // What cannot be read or removed stays.
        let _ = craft_atomic::sweep_temp_files(dir, LEFT_BEHIND);
    }
    let bytes = crate::rollback::changing(path, true, || stage(path, write))?.map_err(|e| {
        crate::written::touched();
        match &e {
            FormatError::Write(why) => unconfirmed(path, why).map_or(e, FormatError::Io),
            _ => e,
        }
    })?;
    crate::written::record(path);
    Ok(bytes)
}

#[cfg(target_arch = "wasm32")]
pub fn write_atomic_with(path: &Path, write: impl FnOnce(&mut dyn Write) -> Result<u64, FormatError>) -> Result<u64, FormatError> {
    // Refused before the work.
    if crate::output::diverted(path) { divert(path, write) } else { write_atomic(path, &[]).map(|()| 0) }
}

/// [`write_atomic`] that does not wait for the disk: for one of many files that a record on the disk ([`write_record`])
/// can bring back until [`flush`] has confirmed them all.
#[cfg(not(target_arch = "wasm32"))]
pub fn write_unflushed(path: &Path, bytes: &[u8]) -> Result<(), FormatError> {
    crate::output::check_clobber(path)?;
    if crate::output::diverted(path) {
        return crate::output::plan_write(path, bytes);
    }
    let write = || craft_atomic::atomic_write_custom(&unflushed::Unflushed, craft_atomic::RenameRetry::platform(), path, bytes);
    crate::rollback::changing(path, true, write)?.map_err(|e| {
        crate::written::touched();
        FormatError::Io(e.to_string())
    })?;
    crate::written::record(path);
    Ok(())
}

/// [`write_atomic_with`] for a file of the app's own that goes again before the run is done: [`crate::written`] does not
/// name it.
#[cfg(not(target_arch = "wasm32"))]
pub fn write_record(path: &Path, write: impl FnOnce(&mut dyn Write) -> Result<u64, FormatError>) -> Result<(), FormatError> {
    crate::output::check_clobber(path)?;
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        let _ = craft_atomic::sweep_temp_files(dir, LEFT_BEHIND);
    }
    crate::rollback::changing(path, true, || stage(path, write))??;
    Ok(())
}

/// Waits until `files` and the folders they are in, two up for a folder that is new, are on the disk. A file that is not
/// there was removed: only its folder is flushed.
#[cfg(not(target_arch = "wasm32"))]
pub fn flush(files: &[std::path::PathBuf]) -> Result<(), FormatError> {
    use glyphcraft_geom::parallel::{Failure, map};
    let folders: std::collections::BTreeSet<&Path> = files.iter().flat_map(|file| file.ancestors().skip(1).take(3)).collect();
    // On several threads: the disk confirms many files at once.
    let flushed = map(files, || (), |(), _, file| unflushed::file(file).map_err(|e| (file.clone(), e)));
    flushed.map_err(|failure| match failure {
        Failure::Failed((file, e)) => {
            FormatError::Io(format!("cannot save {}: the disk did not confirm that the file is written: {e}", file.display()))
        }
        Failure::Cancelled => FormatError::Io("the save was stopped".into()),
        Failure::Panicked { message, .. } => FormatError::Io(message),
    })?;
    unflushed::folders(&folders).map_err(|e| FormatError::Io(format!("the disk did not confirm that the files are written: {e}")))
}

#[cfg(target_arch = "wasm32")]
pub fn write_unflushed(path: &Path, bytes: &[u8]) -> Result<(), FormatError> {
    write_atomic(path, bytes)
}

#[cfg(target_arch = "wasm32")]
pub fn write_record(path: &Path, write: impl FnOnce(&mut dyn Write) -> Result<u64, FormatError>) -> Result<(), FormatError> {
    write_atomic_with(path, write).map(|_| ())
}

#[cfg(target_arch = "wasm32")]
pub fn flush(_files: &[std::path::PathBuf]) -> Result<(), FormatError> {
    Ok(())
}

/// What to say of a file that is in place and whose folder could not be flushed, while a journal is kept: the run fails with
/// it and puts the old file back, so it was not saved.
#[cfg(not(target_arch = "wasm32"))]
fn unconfirmed(path: &Path, e: &std::io::Error) -> Option<String> {
    let undone = crate::rollback::is_kept() && craft_atomic::written_but_not_flushed(e);
    undone.then(|| format!("cannot save {}: the disk did not confirm that the file is written", path.display()))
}

fn divert(path: &Path, write: impl FnOnce(&mut dyn Write) -> Result<u64, FormatError>) -> Result<u64, FormatError> {
    let mut bytes = Vec::new();
    let size = write(&mut bytes)?;
    crate::output::plan_write(path, &bytes)?;
    Ok(size)
}

/// How long a partial file lies untouched before it counts as left behind: longer than any write goes without a byte, also
/// where the clock of a network drive is some hours off.
#[cfg(not(target_arch = "wasm32"))]
const LEFT_BEHIND: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// Writes a file of the app's own piece by piece, whole or not at all, without asking [`crate::output`].
#[cfg(not(target_arch = "wasm32"))]
pub fn stage(path: &Path, write: impl FnOnce(&mut dyn Write) -> Result<u64, FormatError>) -> Result<u64, FormatError> {
    use std::io::ErrorKind;
    let mut result = Ok(0);
    let written = craft_atomic::atomic_write_with(path, |file| {
        let mut out = std::io::BufWriter::with_capacity(1 << 20, file);
        match write(&mut out).and_then(|size| Ok(out.flush().map(|()| size)?)) {
            Ok(size) => {
                result = Ok(size);
                Ok(())
            }
            // The error of the disk goes on with its kind; craft-atomic names the file.
            Err(FormatError::Write(e)) => Err(match e.kind() {
                full @ (ErrorKind::StorageFull | ErrorKind::QuotaExceeded) => std::io::Error::new(full, "the disk is full"),
                _ => e,
            }),
            Err(e) => {
                let text = e.to_string();
                result = Err(e);
                Err(std::io::Error::other(text))
            }
        }
    });
    let size = result?;
    written?;
    Ok(size)
}

/// The browser has no file system: a write to a held place (the session holds `/` there, so every
/// absolute path) goes to the memory store, and any other write is refused before it reaches
/// `std`, whose process id panics on this target.
#[cfg(target_arch = "wasm32")]
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), FormatError> {
    if crate::output::diverted(path) {
        return crate::output::plan_write(path, bytes);
    }
    Err(FormatError::Io(format!("cannot save {}: the browser has no file system outside the memory store", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_replaces() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-atomic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.glyphcraft");
        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temporary file is left behind");
        assert!(write_atomic(&dir.join("missing-folder").join("x"), b"x").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The disk gets full halfway, or the work stops: the old file stays and nothing lies beside it.
    #[test]
    fn a_write_that_fails_halfway_leaves_the_old_file_alone() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-atomic-half-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.glyphcraft");
        let half = |out: &mut dyn Write| out.write_all(&vec![b'x'; 3 << 20]);
        assert!(write_atomic_with(&path, |out| Ok(half(out).and(Err(std::io::Error::other("gone")))?)).is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "a new file does not begin to exist");
        write_atomic(&path, b"old").unwrap();
        let full = write_atomic_with(&path, |out| Ok(half(out).and(Err(std::io::ErrorKind::StorageFull.into()))?)).unwrap_err();
        assert!(matches!(&full, FormatError::Write(e) if e.kind() == std::io::ErrorKind::StorageFull), "{full:?}");
        assert!(full.to_string().contains("a.glyphcraft") && full.to_string().contains("the disk is full"), "{full}");
        let large = write_atomic_with(&path, |out| {
            half(out)?;
            Err(FormatError::TooLarge(1))
        });
        assert!(matches!(large, Err(FormatError::TooLarge(1))));
        let (mark, (failed, written)) = (crate::written::mark(), crate::written::collect(|| write_atomic(&dir, b"a folder is in its place")));
        assert!(failed.is_err() && written.count == 0);
        assert_ne!(crate::written::mark(), mark, "a write that failed may have changed something all the same");
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert_eq!(write_atomic_with(&path, |out| Ok(half(out).map(|()| 3 << 20)?)).unwrap(), 3 << 20);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 3 << 20);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_stays_a_link_and_permissions_are_kept() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("glyphcraft-atomic-link-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("real.glyphcraft");
        let link = dir.join("link.glyphcraft");
        std::fs::write(&target, b"old").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        write_atomic(&link, b"new").unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        assert_eq!(std::fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o640);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_read_only_file_is_refused_and_kept() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("glyphcraft-atomic-ro-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("locked.glyphcraft");
        std::fs::write(&path, b"old").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
        // Root may write any file; the refusal only applies to users the mode binds.
        if std::fs::OpenOptions::new().write(true).open(&path).is_err() {
            let err = write_atomic(&path, b"new").unwrap_err().to_string();
            assert!(err.contains("read-only"), "{err}");
            assert_eq!(std::fs::read(&path).unwrap(), b"old");
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temporary file is left behind");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
