//! Component flags a UFO states (`compile.componentFlags`), as ufo2ft (MIT, see `NOTICE`) reads
//! them: `public.truetype.roundOffsetToGrid` and `public.truetype.useMyMetrics` in the glyph's
//! `public.objectLibs`, under the component's identifier, and the glyph's
//! `public.truetype.overlap` (or a component entry's), which sets `OVERLAP_COMPOUND` on the first
//! component.
//!
//! The UFO reader keeps these keys as the layer's user data (`io-ufo/src/ttkeys.rs`), so they are
//! read here from the source glyph's layer at the drawn master. A glyph whose source states no key
//! is compiled as before: offsets rounded to the grid and `USE_MY_METRICS` chosen automatically.

use std::collections::HashMap;

use glyphcraft_model::{Font, ResolvedGlyph, Shape, UserData};

const OBJECT_LIBS: &str = "public.objectLibs";
const ROUND_OFFSET_TO_GRID: &str = "public.truetype.roundOffsetToGrid";
const USE_MY_METRICS: &str = "public.truetype.useMyMetrics";
const OVERLAP: &str = "public.truetype.overlap";

/// What a source states for one component; `None` where it states nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Stated {
    pub round_to_grid: Option<bool>,
    pub use_my_metrics: Option<bool>,
}

/// What a source states for one glyph's components.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct GlyphFlags {
    /// Each component's base glyph and flags, in shape order.
    pub components: Vec<(String, Stated)>,
    /// `public.truetype.overlap`.
    pub overlap: bool,
}

impl GlyphFlags {
    /// The flags of the written components, whose base glyphs are `bases`: the stated ones when
    /// the written components are the source's (same bases, same order), else none. A
    /// component decomposed, renamed or added on the way to the compiler takes no flags, since
    /// which source component it stands for is not known.
    pub fn for_components(&self, bases: &[&str]) -> Option<Vec<Stated>> {
        let same = self.components.len() == bases.len() && self.components.iter().zip(bases).all(|((b, _), w)| b == w);
        same.then(|| self.components.iter().map(|(_, s)| *s).collect())
    }
}

/// The flags `user_data` (a layer's user data) states for the component `identifier`:
/// `(roundOffsetToGrid, useMyMetrics)`.
pub(crate) fn component_flags(user_data: &UserData, identifier: Option<&str>) -> (Option<bool>, Option<bool>) {
    let Some(entry) = identifier.and_then(|id| user_data.get(OBJECT_LIBS)?.as_dict()?.get(id)?.as_dict()) else {
        return (None, None);
    };
    (entry.get(ROUND_OFFSET_TO_GRID).and_then(|v| v.as_bool()), entry.get(USE_MY_METRICS).and_then(|v| v.as_bool()))
}

/// The stated flags of every glyph of `order` whose layer at `master` in `source` states any.
pub(crate) fn collect(source: Option<&Font>, master: &str, order: &[ResolvedGlyph]) -> HashMap<String, GlyphFlags> {
    let mut out = HashMap::new();
    let Some(source) = source else { return out };
    for g in order.iter().filter(|g| !g.components.is_empty()) {
        let Some(layer) = source.glyph(&g.name).and_then(|glyph| glyph.layer(master)) else { continue };
        let data = &layer.info.user_data;
        if data.get(OBJECT_LIBS).is_none() && data.get(OVERLAP).is_none() {
            continue;
        }
        let components: Vec<(String, Stated)> = layer
            .shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Component(c) => {
                    let (round_to_grid, use_my_metrics) = component_flags(data, c.info.identifier.as_deref());
                    Some((c.glyph.clone(), Stated { round_to_grid, use_my_metrics }))
                }
                _ => None,
            })
            .collect();
        // The flag belongs on the first component, whether the glyph or one component's entry
        // states it.
        let overlap = data.get(OVERLAP).and_then(|v| v.as_bool()).unwrap_or(false) || any_component_overlaps(data, &layer.shapes);
        let flags = GlyphFlags { components, overlap };
        if flags.overlap || flags.components.iter().any(|(_, s)| *s != Stated::default()) {
            out.insert(g.name.clone(), flags);
        }
    }
    out
}

/// Whether a component of `shapes` has `public.truetype.overlap` true in its entry of the
/// layer's `public.objectLibs`.
fn any_component_overlaps(user_data: &UserData, shapes: &[Shape]) -> bool {
    let Some(libs) = user_data.get(OBJECT_LIBS).and_then(|v| v.as_dict()) else { return false };
    shapes.iter().any(|s| {
        let Shape::Component(c) = s else { return false };
        c.info.identifier.as_deref().and_then(|id| libs.get(id)?.as_dict()?.get(OVERLAP)?.as_bool()).unwrap_or(false)
    })
}

#[cfg(test)]
#[path = "ufo_flags_tests.rs"]
mod tests;
