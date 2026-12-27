//! The compiled font a preview draws from (row `color.preview.textPreview`): a master, or any static instance, built
//! as the export builds it (`crate::export_steps::compile_exported`), with its colour tables, export switches
//! (`Export COLR Table`, `Color Palette for CPAL`…), filters and Scale to UPM, so a picture shows what the exported font
//! holds and not the editor's own drawing. An instance between masters is compiled as itself, from its interpolated
//! outlines. Its units per em may differ from the document's ([`DrawnFont::units_per_em`]).
//!
//! The font has no layout tables, since the text is shaped through the preview font of `preview_shapers`, and keeps
//! overlapping contours, which fill the same. The last [`MAX_KEPT`] fonts are kept by document revision
//! ([`drawn_font`]) while the image and SVG files stay as they were ([`crate::kept_files`]); [`build`] with [`options`] and
//! [`target_of`] makes one without a session, for a host that builds on a thread of its own.

use std::collections::VecDeque;
use std::sync::Arc;

use glyphcraft_compile::{AssetsRef, Flavour, Options};
use glyphcraft_model::{Font, Target};
use skrifa::raw::{FontRef, TableProvider};

use crate::cmd::compile::Job;
use crate::extensions::{ModuleScope, ModuleStamp};
use crate::file_access::PerReader;
use crate::preview_shapers::{PreviewPlace, build_options};
use crate::{EngineError, Result, Session};

/// Fonts kept.
pub const MAX_KEPT: usize = 4;

/// A compiled font to draw glyphs from.
#[derive(Clone, Debug)]
pub struct DrawnFont {
    /// One sfnt font.
    pub bytes: Arc<[u8]>,
    /// The document's glyph names in glyph-id order.
    pub glyph_order: Vec<String>,
}

impl DrawnFont {
    /// The units per em its outlines are in; `None` for a font without a usable `head` table.
    pub fn units_per_em(&self) -> Option<f64> {
        units_per_em(&self.bytes)
    }
}

/// The units per em of the font `bytes`; `None` without a usable `head` table.
pub(crate) fn units_per_em(bytes: &[u8]) -> Option<f64> {
    let upm = FontRef::new(bytes).ok()?.head().ok()?.units_per_em();
    (upm > 0).then_some(f64::from(upm))
}

pub type Made = std::result::Result<Arc<DrawnFont>, String>;

/// A document, its revision, the state of its image and SVG files, the place and the filter modules a build could run.
type Key = (u64, u64, u64, PreviewPlace, ModuleStamp);

/// One list for each reader ([`PerReader`]).
#[derive(Default)]
struct Kept(PerReader<VecDeque<(Key, Made)>>);

/// What the compiler builds for `place`; `Err` for a variable font setting and an instance the font does not have.
pub fn target_of(font: &Font, place: &PreviewPlace) -> std::result::Result<Target, String> {
    match place {
        PreviewPlace::Master(master) => Ok(Target::Master(master.clone())),
        PreviewPlace::Instance(i) => match font.instances.get(*i) {
            None => Err(format!("the font has no instance {i}")),
            Some(instance) if instance.kind.as_deref() == Some("variable") => {
                Err(format!("instance {i} is a variable font setting, not a static instance"))
            }
            Some(_) => Ok(Target::Instance(*i)),
        },
    }
}

/// The options the active document's drawn fonts are built with: the previews' glyph data, the document's images and
/// SVG files ([`Session::files_seen`]), no layout tables and no overlap removal.
pub fn options(s: &Session) -> Result<Options> {
    let mut options = build_options(s)?;
    options.assets = AssetsRef(Some(s.files_seen()));
    options.skip_features = true;
    options.remove_overlap = false;
    options.components.leave_overlapping = true;
    Ok(options)
}

/// Builds the font of `target`.
pub fn build(font: &Font, target: &Target, options: &Options) -> Result<DrawnFont> {
    let data = match &options.glyph_data.0 {
        Some(data) => Arc::clone(data),
        None => crate::glyph_data::builtin()?,
    };
    let label = match target {
        Target::Master(id) => font.master(id).map(|m| font.master_label(m).to_string()).unwrap_or_default(),
        Target::Instance(i) => font.instances.get(*i).map(|inst| inst.name.clone()).unwrap_or_default(),
    };
    let job = Job { label, source: "preview", target: target.clone() };
    let compiled = crate::export_steps::compile_exported(font, &job, Flavour::TrueType, options, &data)?;
    Ok(DrawnFont { bytes: Arc::from(compiled.bytes), glyph_order: compiled.glyph_order })
}

/// The active document's font at `place`, or why it cannot be built. It is built once per revision and state of the
/// files it draws from, which every call looks at.
pub fn drawn_font(s: &mut Session, place: &PreviewPlace) -> Result<Made> {
    s.look_again();
    let options = options(s)?;
    let doc = s.doc()?;
    let key: Key = (doc.id, doc.revision, s.files_seen().number(), place.clone(), ModuleScope::stamp());
    let font = Arc::clone(&doc.font);
    if let Some((_, made)) = s.slot_mut::<Kept>().0.get_mut().iter().find(|(k, _)| *k == key) {
        return Ok(made.clone());
    }
    let made = match target_of(&font, place) {
        Err(why) => Err(why),
        Ok(target) => match build(&font, &target, &options) {
            Ok(built) => Ok(Arc::new(built)),
            // A cancelled build says nothing about the font.
            Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
            Err(e) => Err(e.to_string()),
        },
    };
    let kept = s.slot_mut::<Kept>().0.get_mut();
    while kept.len() >= MAX_KEPT {
        kept.pop_front();
    }
    kept.push_back((key, made.clone()));
    Ok(made)
}
