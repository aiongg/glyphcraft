//! The images a font holds itself, beside the copies: each once as `pictures/<checksum>`, and in the copy a mark that names it.
//! A copy is written every half minute, and the images in it can have hundreds of megabytes that never change.
//!
//! They stay while a copy names them, in its sidecar, or an open document holds them. [`put_back`] gives them to a recovered font.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use glyphcraft_engine_base::links::{PACKED, sum_of};
use glyphcraft_format::FormatError;
use glyphcraft_model::Font;

use super::EXTENSION;
use super::store::Store;

const FOLDER: &str = "pictures";
/// What stands in a copy for the bytes of an image, before its checksum.
const MARK: &str = "glyphcraft-picture:";
/// Most files of the folder looked at.
const MAX_FILES: usize = 100_000;

/// The images of the open documents, so that each is summed once.
#[derive(Default)]
pub struct Known(Vec<(Weak<[u8]>, String)>);

impl Known {
    fn sum(&mut self, bytes: &Arc<[u8]>) -> String {
        if let Some((_, sum)) = self.0.iter().find(|(known, _)| std::ptr::addr_eq(known.as_ptr(), Arc::as_ptr(bytes))) {
            return sum.clone();
        }
        let sum = sum_of(bytes);
        self.0.push((Arc::downgrade(bytes), sum.clone()));
        sum
    }

    /// One that only this knows would keep its memory.
    fn forget_closed(&mut self) {
        self.0.retain(|(bytes, _)| bytes.strong_count() > 0);
    }
}

/// An image that is not in the folder yet.
pub struct New {
    file: PathBuf,
    bytes: Arc<[u8]>,
}

impl New {
    pub fn size(&self) -> u64 {
        self.bytes.len() as u64
    }

    pub fn write(&self) -> Result<(), FormatError> {
        if let Some(folder) = self.file.parent() {
            super::store::create_private_dir(folder)?;
        }
        glyphcraft_format::stage(&self.file, |out| {
            out.write_all(&self.bytes)?;
            Ok(self.size())
        })?;
        Ok(())
    }
}

/// `font` with marks for its images, those the folder of `store` lacks, and the checksums of all.
pub fn set_apart(store: &Store, font: &Arc<Font>, known: &mut Known) -> (Arc<Font>, Vec<New>, Vec<String>) {
    known.forget_closed();
    if !glyphcraft_engine_base::links::has_packed(&font.files) {
        return (Arc::clone(font), Vec::new(), Vec::new());
    }
    let folder = store.dir().join(FOLDER);
    let (mut marked, mut new, mut seen) = (Font::clone(font), Vec::new(), HashSet::new());
    for (_, held) in Arc::make_mut(&mut marked.files).0.iter_mut().filter(|(path, _)| path.starts_with(PACKED)) {
        let sum = known.sum(held);
        let file = folder.join(&sum);
        let there = std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_file() && m.len() == held.len() as u64);
        if seen.insert(sum.clone()) && !there {
            new.push(New { file, bytes: Arc::clone(held) });
        }
        *held = Arc::from(format!("{MARK}{sum}").into_bytes());
    }
    (Arc::new(marked), new, seen.into_iter().collect())
}

/// The size of the folder in that of the copies.
pub fn size(dir: &Path) -> u64 {
    super::copies::folder_size(&dir.join(FOLDER))
}

/// Removes the images no copy in `store` names, unless another run may be writing one; those of open documents stay for their
/// next copy.
pub fn sweep(store: &Store, known: &mut Known) {
    known.forget_closed();
    let folder = store.dir().join(FOLDER);
    let Ok(read) = std::fs::read_dir(&folder) else { return };
    if store.other_run_alive() {
        return;
    }
    let Some(named) = store.pictures(EXTENSION) else { return };
    for file in read.flatten().take(MAX_FILES) {
        let name = file.file_name();
        let used = name.to_str().is_some_and(|name| named.contains(name) || known.0.iter().any(|(_, sum)| sum == name));
        if !used && file.file_type().is_ok_and(|kind| kind.is_file()) {
            // One that stays is tried again after the next copy.
            let _ = std::fs::remove_file(file.path());
        }
    }
}

/// Gives `font`, read from the copy at `copy`, its images again. One that is gone is no longer held: the font shows it as
/// missing.
pub fn put_back(copy: &Path, font: &mut Font, warnings: &mut Vec<String>) {
    let marked: Vec<(String, String)> = font
        .files
        .0
        .iter()
        .filter(|(path, _)| path.starts_with(PACKED))
        .filter_map(|(path, bytes)| Some((path.clone(), std::str::from_utf8(bytes).ok()?.strip_prefix(MARK)?.to_owned())))
        .collect();
    if marked.is_empty() {
        return;
    }
    let folder = copy.parent().unwrap_or(Path::new("")).join(FOLDER);
    let files = &mut Arc::make_mut(&mut font.files).0;
    for (path, sum) in marked {
        // The name comes from the copy, which anybody can have written.
        let plain = sum.len() == 32 && sum.bytes().all(|b| b.is_ascii_hexdigit());
        let bytes = plain.then(|| crate::io::read_file(&folder.join(&sum)).ok()).flatten().filter(|bytes| sum_of(bytes) == sum);
        match bytes {
            Some(bytes) => {
                files.insert(path, Arc::from(bytes));
            }
            None => {
                files.remove(&path);
                warnings.push(format!("the image {} is not among the copies of unsaved work", path.trim_start_matches(PACKED)));
            }
        }
    }
}
