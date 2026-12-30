//! The names of the UFO folders a designspace is saved into.
//!
//! Under another name, the copy shares no UFO with the font it is made from, nor with any other font: a UFO that would be
//! one of the original's, or that is there already, gets a new name in the same folder, made from the copy's file name and
//! the master's. The one exception is the designspace the copy replaces: the UFOs that it names, and no other designspace
//! beside it or beside them does, are replaced with it.
//!
//! The document goes on under the new names. So do the fonts of its undo steps ([`NewUfos::rename`]).
//!
//! A save under the document's own name writes into its own UFOs and no others either. It can need a name for a master
//! that has none yet: a new one, or one that shared a UFO and came to differ. The name the writer makes from the family and
//! the master may well be that of an original's UFO, and then it gets one like a copy's.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_io_ufo::designspace;
use glyphcraft_model::plist::Value;
use glyphcraft_model::{Family, Font, Master};

use super::{Place, SaveFormat, named_ufos, occupied, places, safe_join_relative, write_allowed};
use crate::{EngineError, Result};

/// Most names tried for one UFO.
const MAX_TRIES: usize = 10_000;
/// Most designspaces of one folder that are looked into.
const MAX_BESIDE: usize = 1_024;
/// Most rounds of naming: masters that name one UFO in two ways and came to differ take a second.
const MAX_ROUNDS: usize = 4;

/// The names the UFOs of a font get when it is saved as a designspace.
pub(crate) struct NewUfos {
    dir: PathBuf,
    /// The name of the file, without its extension.
    title: String,
    /// Whether the save is under another name than the document's.
    copy: bool,
    /// The UFOs of the fonts it is a copy of: never written, whatever the caller forces.
    original: BTreeSet<Place>,
    /// Those a new name may be of: of the designspace a copy replaces, or that the document left there itself.
    replaced: BTreeSet<Place>,
    /// Those of the document's own file, for a save under the same name.
    own: BTreeSet<Place>,
    /// The name each UFO gets, by its old one.
    names: BTreeMap<String, String>,
    /// The names that are taken, in lower case: many disks take upper and lower case for the same.
    taken: BTreeSet<String>,
}

/// States the name of its UFO, of `files`, for each master that has none yet. The others keep theirs as they are spelled.
fn name_nameless(font: &mut Font, files: &[String]) {
    let nameless = |m: &Master| m.extra.get(Family::Designspace, "filename").is_none();
    if font.masters.iter().any(nameless) {
        for (m, file) in Arc::make_mut(&mut font.masters).iter_mut().zip(files).filter(|(m, _)| nameless(m)) {
            m.extra.insert(Family::Designspace, "filename", Value::String(file.as_str().into()));
        }
    }
}

fn places_of(ufos: &[PathBuf]) -> BTreeSet<Place> {
    ufos.iter().flat_map(|ufo| places(ufo)).collect()
}

impl NewUfos {
    fn new(path: &Path, copy: bool, original: &[PathBuf], replaced: &[PathBuf], own: &[PathBuf]) -> Self {
        NewUfos {
            dir: path.parent().unwrap_or(Path::new(".")).to_path_buf(),
            title: path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            copy,
            original: places_of(original),
            replaced: places_of(replaced),
            own: places_of(own),
            names: BTreeMap::new(),
            taken: BTreeSet::new(),
        }
    }

    /// For a save to `path`, another name than the document's, of a font copied from those with the UFOs `original`.
    pub(crate) fn of_copy(path: &Path, original: &[PathBuf]) -> Self {
        Self::new(path, true, original, &unshared_ufos(path), &[])
    }

    /// For a save to `path`, the document's file, which consists of the UFOs `own`. Those in `known` are as the document
    /// left them; `original` as for [`NewUfos::of_copy`].
    pub(crate) fn of_save(path: &Path, original: &[PathBuf], known: &[PathBuf], own: &[PathBuf]) -> Self {
        Self::new(path, false, original, known, own)
    }

    /// Gives the UFOs of `font`, the one the save writes, their names, which its masters keep: with another family name later
    /// the font still is in the same files. Masters that share a UFO and came to differ get
    /// one each here, as the save would give them.
    pub(crate) fn rename_written(&mut self, font: &mut Font) -> Result<()> {
        let mut first = BTreeMap::new();
        for _ in 0..MAX_ROUNDS {
            let files = designspace::written_files(font)?;
            if !self.apply(font, &files)? {
                break;
            }
            // In a later round an old name is that of a master which came to differ, and not of the UFO it shared.
            if first.is_empty() {
                first = std::mem::take(&mut self.names);
            }
        }
        self.names.extend(first);
        Ok(())
    }

    /// Gives the UFOs of `font`, another state of the document [`NewUfos::rename_written`] renamed, the same names. Under
    /// another name than the document's, a UFO that only this state has replaces none. Whether anything got another name.
    pub(crate) fn rename(&mut self, font: &mut Font) -> Result<bool> {
        if self.copy {
            self.replaced.clear();
        }
        let files = designspace::held_files(font);
        self.apply(font, &files)
    }

    /// Refuses the save when one of `ufos`, those it is about to write, is another font's after all.
    pub(crate) fn check(&self, ufos: &[String]) -> Result<()> {
        match ufos.iter().find(|ufo| !self.is_free(ufo)) {
            None => Ok(()),
            Some(ufo) => Err(EngineError::Io(format!("{ufo} belongs to another font, so nothing was written: save under another name"))),
        }
    }

    /// Whether anything got another name.
    fn apply(&mut self, font: &mut Font, files: &[String]) -> Result<bool> {
        // A save under the same name leaves the names as they are spelled.
        if !self.copy && files.iter().all(|file| self.is_free(file)) {
            name_nameless(font, files);
            return Ok(false);
        }
        self.taken.extend(files.iter().map(|f| designspace::place_text(f).to_lowercase()));
        let new = font.masters.iter().zip(files).map(|(m, file)| self.name(file, m)).collect::<Result<Vec<String>>>()?;
        let renamed = new != files;
        if renamed {
            // All of them: a name the writer makes depends on those the other masters have.
            designspace::give_ufos(font, &new);
        } else {
            name_nameless(font, files);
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

    /// Whether the font may have its UFO at `file`. A place that may not be written says yes, and the save refuses it:
    /// what is there is not told. So does one of the document's own that another program changed: the save refuses or
    /// replaces it, as the caller says.
    fn is_free(&self, file: &str) -> bool {
        let Ok(ufo) = safe_join_relative(&self.dir, file) else { return true };
        if write_allowed(&ufo).is_err() {
            return true;
        }
        let at = places(&ufo);
        let ours = |p: &Place| self.replaced.contains(p) || self.own.contains(p);
        !at.iter().any(|p| self.original.contains(p)) && (!occupied(&ufo) || at.iter().any(ours))
    }

    /// A name for the UFO of `master`, in the folder `file` is in, that nothing has but a UFO the save may replace.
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
                && (nothing || at.iter().any(|p| self.replaced.contains(p) || self.own.contains(p)))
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
fn unshared_ufos(path: &Path) -> Vec<PathBuf> {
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
