//! Several single-master files taken as the masters of one design, in the order given: the file
//! form of `audit.checkInterpolation` and of `outlines.convertCurves` with `interpolatable`.
//! Glyphs are matched by name and neighbouring files are compared. No designspace and no style
//! class places the masters, unlike `font.mergeFontsToMasters`.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use glyphcraft_fontinfo::MAX_MASTERS;
use glyphcraft_model::Font;

use super::*;
use crate::params::Params;

/// The files as one font.
pub(super) struct MasterSet {
    pub font: Font,
    /// The id and name of each file's master in `font`, in the files' order: the file stem,
    /// numbered when two files share it.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub names: Vec<String>,
}

/// Opens the file at `path`, a source or a compiled font.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn open(path: &str) -> Result<Arc<Font>> {
    Ok(Arc::new(crate::io::open(Path::new(path), None)?.0))
}

#[cfg(target_arch = "wasm32")]
pub(super) fn open(_: &str) -> Result<Arc<Font>> {
    Err(crate::EngineError::Unsupported("reading files by path in the browser".into()))
}

/// How many files a call may name, checked before any is opened.
pub(super) fn check_count(p: &Params, count: usize) -> Result<()> {
    if !(2..=MAX_MASTERS).contains(&count) {
        return Err(p.bad(format!("give 2 to {MAX_MASTERS} master files, not {count}")));
    }
    Ok(())
}

/// The masters of `fonts`, each `(path, font)`, as one font.
pub(super) fn join(p: &Params, fonts: &[(String, Arc<Font>)]) -> Result<MasterSet> {
    check_count(p, fonts.len())?;
    let mut taken: HashSet<String> = HashSet::with_capacity(fonts.len());
    let names: Vec<String> = fonts
        .iter()
        .map(|(path, _)| {
            let stem = Path::new(path).file_stem().map_or_else(|| "master".into(), |s| s.to_string_lossy().into_owned());
            let mut name = stem.clone();
            let mut n = 1usize;
            while !taken.insert(name.clone()) {
                n += 1;
                name = format!("{stem} {n}");
            }
            name
        })
        .collect();
    let font = super::variation_tools::merge_in_order(fonts, &names).map_err(|e| p.bad(e))?;
    Ok(MasterSet { font, names })
}
