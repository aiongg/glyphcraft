//! The UFO folders of a designspace saved under another name.
//!
//! The copy shares no UFO with the font it is made from, nor with any other font: a UFO that would be one of the
//! original's, or that is there already, gets a new name in the same folder, made from the copy's file name and the
//! master's. The one exception is the designspace the copy replaces: the UFOs that it names, and no other designspace
//! beside it or beside them does, are replaced with it.
//!
//! The document goes on under the new names. So do the fonts of its undo steps ([`NewUfos::rename`]), or a save after an
//! undo would write into the original again.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use glyphcraft_io_ufo::designspace;
use glyphcraft_model::{Font, Master};

use super::{Place, SaveFormat, named_ufos, occupied, places, safe_join_relative, write_allowed};
use crate::{EngineError, Result};

/// Most names tried for one UFO.
const MAX_TRIES: usize = 10_000;
/// Most designspaces of one folder that are looked into.
const MAX_BESIDE: usize = 1_024;

/// The names the UFOs of a font get when it is saved as a designspace under another name.
pub(crate) struct NewUfos {
    dir: PathBuf,
    /// The name of the copy's file, without its extension.
    title: String,
    /// The UFOs of the font it is a copy of.
    original: BTreeSet<Place>,
    /// Those of the designspace that is replaced.
    replaced: BTreeSet<Place>,
    /// The name each UFO gets, by its old one.
    names: BTreeMap<String, String>,
    /// The names that are taken, in lower case: many disks take upper and lower case for the same.
    taken: BTreeSet<String>,
}

fn places_of(ufos: &[PathBuf]) -> BTreeSet<Place> {
    ufos.iter().flat_map(|ufo| places(ufo)).collect()
}

impl NewUfos {
    /// For a save to `path` of a font whose files have the UFOs `original`.
    pub(crate) fn new(path: &Path, original: &[PathBuf]) -> Self {
        NewUfos {
            dir: path.parent().unwrap_or(Path::new(".")).to_path_buf(),
            title: path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            original: places_of(original),
            replaced: places_of(&unshared_ufos(path)),
            names: BTreeMap::new(),
            taken: BTreeSet::new(),
        }
    }

    /// Gives the UFOs of `font`, the one the save writes, their names. Masters that share a UFO and came to differ get
    /// one each here, as the save would give them.
    pub(crate) fn rename_written(&mut self, font: &mut Font) -> Result<()> {
        let files = designspace::written_files(font)?;
        self.apply(font, &files).map(|_| ())
    }

    /// Gives the UFOs of `font`, another state of the document [`NewUfos::rename_written`] renamed, the same names. A UFO
    /// that only this state has replaces none. Whether anything got another name.
    pub(crate) fn rename(&mut self, font: &mut Font) -> Result<bool> {
        self.replaced.clear();
        let files = designspace::held_files(font);
        self.apply(font, &files)
    }

    /// Whether anything got another name.
    fn apply(&mut self, font: &mut Font, files: &[String]) -> Result<bool> {
        self.taken.extend(files.iter().map(|f| designspace::place_text(f).to_lowercase()));
        let new = font.masters.iter().zip(files).map(|(m, file)| self.name(file, m)).collect::<Result<Vec<String>>>()?;
        let renamed = new != files;
        if renamed {
            // All of them: a name the writer makes depends on those the other masters have.
            designspace::give_ufos(font, &new);
        }
        Ok(renamed)
    }

    fn name(&mut self, file: &str, master: &Master) -> Result<String> {
        let old = designspace::place_text(file);
        if let Some(new) = self.names.get(&old) {
            return Ok(new.clone());
        }
        let new = if self.is_free(file) { file.to_string() } else { self.invent(file, master)? };
        self.taken.insert(designspace::place_text(&new).to_lowercase());
        // An undo step that already has the new name keeps it.
        self.names.entry(designspace::place_text(&new)).or_insert_with(|| new.clone());
        self.names.insert(old, new.clone());
        Ok(new)
    }

    /// Whether the copy may have its UFO at `file`. A place that may not be written says yes, and the save refuses it:
    /// what is there is not told.
    fn is_free(&self, file: &str) -> bool {
        let Ok(ufo) = safe_join_relative(&self.dir, file) else { return true };
        if write_allowed(&ufo).is_err() {
            return true;
        }
        let at = places(&ufo);
        !at.iter().any(|p| self.original.contains(p)) && (!occupied(&ufo) || at.iter().any(|p| self.replaced.contains(p)))
    }

    /// A name for the UFO of `master`, in the folder `file` is in, that nothing has but a UFO the copy replaces.
    fn invent(&self, file: &str, master: &Master) -> Result<String> {
        let folder = file.rsplit_once('/').map(|(folder, _)| format!("{folder}/")).unwrap_or_default();
        let stem = designspace::ufo_stem(&self.title, master);
        let free = |name: &String| {
            let ufo = self.dir.join(name);
            // An empty folder is something too: another program may be about to fill it.
            let nothing = std::fs::symlink_metadata(&ufo).is_err() && !glyphcraft_format::output::exists(&ufo);
            let at = places(&ufo);
            !self.taken.contains(&designspace::place_text(name).to_lowercase())
                && !at.iter().any(|p| self.original.contains(p))
                && (nothing || at.iter().any(|p| self.replaced.contains(p)))
        };
        let numbered = (2..MAX_TRIES).map(|n| format!("{folder}{stem}-{n}.ufo"));
        std::iter::once(format!("{folder}{stem}.ufo"))
            .chain(numbered)
            .find(free)
            .ok_or_else(|| EngineError::Io(format!("no name is free for the UFO {folder}{stem}.ufo: choose another file name or folder")))
    }
}

/// The UFOs the designspace at `path` names and no other designspace does, as far as those beside it and beside the UFOs
/// tell.
pub(crate) fn unshared_ufos(path: &Path) -> Vec<PathBuf> {
    let mut ufos = named_ufos(path);
    if ufos.is_empty() {
        return ufos;
    }
    let own: BTreeSet<Place> = places(path).into_iter().collect();
    let folders: BTreeSet<PathBuf> =
        std::iter::once(path).chain(ufos.iter().map(PathBuf::as_path)).filter_map(Path::parent).map(super::resolved).collect();
    let mut others = BTreeSet::new();
    for folder in &folders {
        let Ok(entries) = std::fs::read_dir(folder) else { continue };
        let is_designspace = |file: &PathBuf| SaveFormat::of_path(file) == Some(SaveFormat::Designspace);
        let beside = entries.flatten().map(|entry| entry.path()).filter(is_designspace).filter(|file| !places(file).iter().any(|p| own.contains(p)));
        for (n, file) in beside.enumerate() {
            if n >= MAX_BESIDE {
                return Vec::new();
            }
            others.extend(places_of(&named_ufos(&file)));
        }
    }
    ufos.retain(|ufo| !places(ufo).iter().any(|p| others.contains(p)));
    ufos
}
