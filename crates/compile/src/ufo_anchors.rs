//! The anchors of composites when a source becomes a UFO, or a UFO a source of the reference's format.
//!
//! A native source, a `.glyphs` file and a compiled font pass the anchors of components on to a composite by themselves
//! ([`crate::PassedAnchors`]). A UFO does so only when the filter list in its lib has a `propagateAnchors` entry, in
//! GlyphCraft as in the other compilers. [`keep_passed_anchors`] gives every master the entry it needs in a UFO, and
//! takes it out again when the font goes back to a format that needs none.
//!
//! The key and the form of the entry are ufo2ft's (`README.rst` and `loadFilters` in `filters/__init__.py`, version
//! 3.9.1, MIT License). `pre` runs it before composites become contours, which a CFF font needs: after that there are
//! no components to take anchors from.

use std::sync::Arc;

use glyphcraft_components::propagate::propagate_anchors_enabled;
use glyphcraft_model::plist::{Array, Dict, Value};
use glyphcraft_model::{Family, Font, Master, is_ufo_family};

use crate::components_opt::{FILTERS_KEY, Scope, filter_setting, listed_filter};
use crate::export_params::automatic_disabled;
use crate::marks::PROPAGATE_FILTER;

/// Makes `font` pass on the same anchors in the format it is about to be written in: a UFO or a designspace (`to_ufo`),
/// or a `.glyphs` file or package. Between two formats that are alike in this nothing changes. The caller then makes
/// `font` one of the new format. Whether anything was changed.
///
/// A filter list that is there stays as it is, with the entry at its end; a master without one gets the font's, which
/// its own would otherwise hide. A setting under the key that is no list stays, and passes nothing on.
pub fn keep_passed_anchors(font: &mut Font, to_ufo: bool) -> bool {
    if is_ufo_family(font.source.format) == to_ufo {
        return false;
    }
    let source: &Font = font;
    let changed = |m: &Master| if to_ufo { with_entry(source, m) } else { without_entry(m) };
    let changes: Vec<(usize, Vec<Value>)> = source.masters.iter().enumerate().filter_map(|(i, m)| Some((i, changed(m)?))).collect();
    if changes.is_empty() {
        return false;
    }
    let masters = Arc::make_mut(&mut font.masters);
    for (i, items) in changes {
        let Some(m) = masters.get_mut(i) else { continue };
        if items.is_empty() {
            m.user_data.0.retain(|k, _| k != FILTERS_KEY);
        } else {
            m.user_data.0.insert(FILTERS_KEY, Value::Array(Array { items, ..Array::default() }));
        }
    }
    true
}

/// The filter list the UFO of `master` needs so that every glyph keeps what `font` passes on; `None` when `font` passes
/// nothing on, when the list says so already, and for a master without a lib of its own.
fn with_entry(font: &Font, master: &Master) -> Option<Vec<Value>> {
    let passes = propagate_anchors_enabled(font) && !automatic_disabled(&font.info.params);
    let layer = master.extra.get(Family::Designspace, "layer").is_some();
    if !passes || layer || listed_filter(font, &master.id, PROPAGATE_FILTER).contains(&Scope::All) {
        return None;
    }
    let mut items = match filter_setting(font, &master.id) {
        Some(setting) => setting.as_array()?.items.clone(),
        None => Vec::new(),
    };
    items.push(entry());
    Some(items)
}

/// The filter list of `master` without the entry [`with_entry`] adds; `None` when it does not have it.
fn without_entry(master: &Master) -> Option<Vec<Value>> {
    let (last, rest) = master.user_data.get(FILTERS_KEY)?.as_array()?.items.split_last()?;
    (*last == entry()).then(|| rest.to_vec())
}

fn entry() -> Value {
    let mut entry = Dict::new();
    entry.insert("name", Value::String(PROPAGATE_FILTER.into()));
    entry.insert("pre", Value::Bool(true));
    Value::Dict(entry)
}

#[cfg(test)]
#[path = "ufo_anchors_tests.rs"]
mod tests;
