//! The automatic feature code as an export writes it, for what the editor compiles: the previews ([`crate::preview`],
//! [`crate::live`]) and the checks of the code.
//!
//! An export writes the automatic entries anew for the glyphs it holds ([`crate::layout`]), so a font whose stored
//! automatic code is of an earlier state (a glyph was renamed, added or removed since) exports right. The previews and
//! the checks compile the same code; what the font stores stays as it is, and what they report is placed in it
//! ([`glyphcraft_features::stored_place`]).
//!
//! Writing the code reads every glyph's properties and, for a Languagesystems prefix beside kerning, compiles the
//! substitutions once. [`AutomaticCode`] keeps the last results. One holds while what the generators read is the same:
//! the entries, the settings, the glyphs with their names, code points, properties, components and the names of their
//! anchors, and, for that prefix, which glyphs and groups kern. Drawings, widths and the places of anchors count only
//! for a font whose generated code goes by them ([`AutoContext::measured`]).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use glyphcraft_features::auto::{AutoContext, refresh};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::param_names::canonical_params;
use glyphcraft_model::{Features, Font, Params, Target};

use crate::export_params::DISABLE_AUTOMATIC;
use crate::layout::{UPDATE_FEATURES, writes_anew};
use crate::live::{new_pairs, same, same_settings, same_structure};

/// Most results kept: the documents worked on, and the drafts of an entry checked while it is typed.
const MAX_KEPT: usize = 4;

/// The automatic prefix whose code goes by the kerning.
const LANGUAGE_SYSTEMS: &str = "Languagesystems";

/// The entries of a font with the automatic ones as an export writes them.
#[derive(Debug)]
pub struct Written {
    pub features: Arc<Features>,
    /// The code may be another one after an edit of a drawing.
    measured: bool,
}

impl Written {
    /// The code goes by drawings, widths or the places of anchors, so it may be another one at each place of a design.
    pub(crate) fn measured(&self) -> bool {
        self.measured
    }

    /// Whether the generators read the same in `now` as in `before`, the font this was written for.
    pub(crate) fn holds(&self, before: &Font, now: &Font) -> bool {
        same_input(before, now, self.measured)
    }
}

struct Kept {
    font: Font,
    data: Arc<GlyphData>,
    names: Option<Vec<String>>,
    /// `None`: the code could not be written, and an export compiles it as stored.
    written: Option<Arc<Written>>,
}

/// The last automatic code written: a handle to one store that every clone sees.
#[derive(Clone, Default)]
pub struct AutomaticCode(Arc<Mutex<VecDeque<Kept>>>);

/// What is kept changes no result.
impl PartialEq for AutomaticCode {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for AutomaticCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AutomaticCode")
    }
}

impl AutomaticCode {
    /// The entries of `font` with the automatic ones written anew for the glyphs `names` (`None`: those that export);
    /// `None` when they cannot be written, and an export compiles them as stored. Whether it writes them anew at all is
    /// the caller's to ask ([`written_anew_at`]).
    pub fn written(&self, font: &Font, data: &Arc<GlyphData>, names: Option<&[String]>) -> Option<Arc<Written>> {
        let names = names.filter(|names| !are_the_exporting(font, names));
        if let Some(known) = self.known(font, data, names) {
            return known;
        }
        let written = write(font, data, names);
        // A poisoned store is only a cache: the result is not kept.
        if let Ok(mut kept) = self.0.lock() {
            while kept.len() >= MAX_KEPT {
                kept.pop_front();
            }
            kept.push_back(Kept { font: font.clone(), data: Arc::clone(data), names: names.map(<[String]>::to_vec), written: written.clone() });
        }
        written
    }

    /// What [`AutomaticCode::written`] gives, if it is kept: it takes a comparison of the glyphs and writes nothing.
    pub fn known(&self, font: &Font, data: &Arc<GlyphData>, names: Option<&[String]>) -> Option<Option<Arc<Written>>> {
        let mut kept = self.0.lock().ok()?;
        let at = kept.iter().position(|k| k.is_for(font, data, names))?;
        let found = kept.remove(at)?;
        let written = found.written.clone();
        // The last one asked for goes last.
        kept.push_back(found);
        Some(written)
    }
}

impl Kept {
    fn is_for(&self, font: &Font, data: &Arc<GlyphData>, names: Option<&[String]>) -> bool {
        let measured = self.written.as_ref().is_none_or(|w| w.measured);
        Arc::ptr_eq(&self.data, data) && self.names.as_deref() == names && same_input(&self.font, font, measured)
    }
}

/// Whether an export of `target` writes the automatic entries of `font` anew: not from a UFO, and not where the font,
/// the target's master or the instance turns it off.
pub fn written_anew_at(font: &Font, target: &Target) -> bool {
    let (master, instance) = match target {
        Target::Master(id) => (font.master(id).ok(), None),
        Target::Instance(i) => {
            let instance = font.instances.get(*i);
            (instance.and_then(|inst| font.master_at(&inst.location.in_order(&font.axes))), instance)
        }
    };
    let mut params = Params::default();
    for own in [Some(&font.info.params), master.map(|m| &m.params), instance.map(|i| &i.params)].into_iter().flatten() {
        let own = canonical_params(own);
        for name in [UPDATE_FEATURES, DISABLE_AUTOMATIC] {
            if let Some(value) = own.get(name) {
                params.set(name, value.clone());
            }
        }
    }
    writes_anew(&font.features, font.source.format, &params)
}

fn write(font: &Font, data: &GlyphData, names: Option<&[String]>) -> Option<Arc<Written>> {
    let cx = AutoContext::from_font(font, data, names).ok()?;
    let features = refresh(&font.features, &cx).ok()?.features;
    // The scripts that kern are read from the compiled code, whose tokens may read the drawings.
    let tokens = lists_language_systems(font) && entries(&features).any(|e| !e.disabled && e.code.contains('$'));
    Some(Arc::new(Written { features: Arc::new(features), measured: cx.measured() || tokens }))
}

/// Whether `names` are the glyphs of `font` that export, in its order, whatever else is among them (a drawn `.notdef`).
fn are_the_exporting(font: &Font, names: &[String]) -> bool {
    let held = names.iter().map(String::as_str).filter(|name| font.glyphs.get(name).is_some());
    held.eq(font.glyphs.iter().filter(|g| g.export).map(|g| g.name.as_str()))
}

fn entries(features: &Features) -> impl Iterator<Item = &glyphcraft_model::Snippet> {
    features.prefixes.iter().chain(&features.classes).chain(&features.features)
}

fn lists_language_systems(font: &Font) -> bool {
    font.features.prefixes.iter().any(|p| p.automatic && p.name == LANGUAGE_SYSTEMS)
}

/// Whether the generators read the same in `a` and `b`; `measured`: they go by the drawings too.
fn same_input(a: &Font, b: &Font, measured: bool) -> bool {
    let (before, now) = (a.glyphs.as_arcs(), b.glyphs.as_arcs());
    let same_glyph = |a: &Arc<glyphcraft_model::Glyph>, b: &Arc<glyphcraft_model::Glyph>| {
        Arc::ptr_eq(a, b) || if measured { a == b } else { same_structure(a, b) }
    };
    same_settings(a, b)
        && before.len() == now.len()
        && before.iter().zip(now).all(|(a, b)| same_glyph(a, b))
        && (!lists_language_systems(a) || same(&a.kerning, &b.kerning) || new_pairs(&a.kerning, &b.kerning).is_some_and(|added| added.is_empty()))
}
