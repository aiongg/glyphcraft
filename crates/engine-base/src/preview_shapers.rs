//! The shapers the previews shape with: the preview font of a master, or of a static instance. `preview.render` takes
//! the `GSUB`-only font ([`shaper`]), `textPreview.layout` the full one with `GPOS` ([`full_shaper`]).
//!
//! A master's shaper comes from the document's last feature compile while that describes the font (`GSUB` only), else
//! from the preview build kept for the revision, else from a build made here and kept for the other readers. An
//! instance's comes from a build of the instance, whose parameters change its features and, in the full font, whose
//! kerning and marks are the instance's. The last [`MAX_SHAPERS`] are kept by document revision and
//! state of the included files ([`crate::kept_files`]).

use std::collections::VecDeque;
use std::sync::Arc;

pub use glyphcraft_compile::live::code_differs_by_master;
use glyphcraft_compile::preview::{PreviewFont, PreviewKind, instance_layout_font_of};
use glyphcraft_compile::{CompileError, DataRef, Options};
use glyphcraft_textlayout::{PreviewShaper, shaping::Tag};

use crate::feature_state::{SessionFeaturesExt as _, SharedBuild, Standing, build_previews};
use crate::file_access::PerReader;
use crate::{EngineError, Result, Session};

/// Shapers kept.
const MAX_SHAPERS: usize = 8;

/// Where a preview font is made: a master, or the static instance at an index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewPlace {
    Master(String),
    Instance(usize),
}

/// A document, its revision, its included files, the place and whether the font is the full one.
type Key = (u64, u64, u64, PreviewPlace, bool);

/// One list for each reader ([`PerReader`]).
#[derive(Default)]
struct Shapers(PerReader<Kept>);

type Kept = VecDeque<(Key, std::result::Result<Arc<PreviewShaper>, String>)>;

/// The shaper of a preview font.
pub fn shaper_of(preview: &PreviewFont) -> std::result::Result<Arc<PreviewShaper>, String> {
    let tags: Vec<Tag> = preview.features.iter().map(|f| f.tag).collect();
    PreviewShaper::new(Arc::from(preview.bytes.as_slice()), &preview.glyph_order, &preview.private_use, &tags)
        .map(|shaper| Arc::new(shaper.with_generated(&preview.generated)))
        .map_err(|e| e.to_string())
}

/// The compile options a preview font of the active document is built with: the session's glyph data, and the folder
/// included feature files are read from.
pub fn build_options(s: &Session) -> Result<Options> {
    let cx = crate::cmd::features_check::check_context(s)?;
    Ok(Options {
        glyph_data: DataRef(Some(cx.glyph_data)),
        feature_dir: cx.include_dir,
        include_check: crate::file_access::include_check(),
        include_texts: cx.include_texts,
        automatic: cx.automatic,
        ..Options::default()
    })
}

/// The shaper of the active document's `GSUB`-only preview font at `place`, or why its feature code gives none.
pub fn shaper(s: &mut Session, place: &PreviewPlace) -> Result<std::result::Result<Arc<PreviewShaper>, String>> {
    kept_or_built(s, place, false)
}

/// The shaper of the active document's full preview font (`GSUB` and `GPOS`) at `place`, as Text Preview shapes.
pub fn full_shaper(s: &mut Session, place: &PreviewPlace) -> Result<std::result::Result<Arc<PreviewShaper>, String>> {
    kept_or_built(s, place, true)
}

pub fn kept_or_built(s: &mut Session, place: &PreviewPlace, full: bool) -> Result<std::result::Result<Arc<PreviewShaper>, String>> {
    let doc = s.doc()?;
    let key: Key = (doc.id, doc.revision, s.includes_seen(doc).key, place.clone(), full);
    if let Some((_, kept)) = s.slot_mut::<Shapers>().0.get_mut().iter().find(|(k, _)| *k == key) {
        return Ok(kept.clone());
    }
    let made = build(s, place, full)?;
    // A stopped build says nothing of the document.
    crate::work::check()?;
    let kept = s.slot_mut::<Shapers>().0.get_mut();
    while kept.len() >= MAX_SHAPERS {
        kept.pop_front();
    }
    kept.push_back((key, made.clone()));
    Ok(made)
}

fn build(s: &Session, place: &PreviewPlace, full: bool) -> Result<std::result::Result<Arc<PreviewShaper>, String>> {
    let doc = s.doc()?;
    let options = build_options(s)?;
    let master = match place {
        PreviewPlace::Master(master) => master,
        PreviewPlace::Instance(i) => {
            let kind = if full { PreviewKind::Full } else { PreviewKind::GsubOnly };
            return match instance_layout_font_of(&doc.font, *i, kind, &options) {
                Err(CompileError::Cancelled) => Err(EngineError::Cancelled),
                made => Ok(made.map_err(|e| e.to_string()).and_then(|f| shaper_of(&f))),
            };
        }
    };
    if !full
        && let Some(state) = s.feature_state()
        && state.master == *master
        && state.standing(s, doc) == Standing::Current
        && let Some(preview) = &state.preview
    {
        return Ok(shaper_of(preview));
    }
    let (builds, includes) = (s.preview_builds(), s.includes_seen(doc).key);
    let result = match builds.get(doc.id, doc.revision, master, includes) {
        Some(kept) => kept.result.clone(),
        None => {
            let result = build_previews(&doc.font, master, &options).map(Arc::new).map_err(Arc::new);
            if crate::work::cancelled() || result.as_ref().is_err_and(|e| matches!(**e, CompileError::Cancelled)) {
                return Err(EngineError::Cancelled);
            }
            builds.put(SharedBuild { doc: doc.id, revision: doc.revision, master: master.clone(), includes, result: result.clone() });
            result
        }
    };
    Ok(result.map_err(|e| e.to_string()).and_then(|b| shaper_of(if full { &b.full } else { &b.gsub_only })))
}
