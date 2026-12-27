//! What names an axis outside the coordinate lists and the axis parameters `axes.rs` rewrites:
//! the axis commands bring these along in their own undo step.
//!
//! | Data | Keyed by | Remove | Reorder | Rename / retag |
//! |---|---|---|---|---|
//! | `Local Interpolation` (font, exports) | axis order | value dropped | permuted, gaps filled | – |
//! | `Elidable STAT Axis Value Name`, `Style Name as STAT entry` | exported axis tag | parameter removed | – | retagged |
//! | cross-axis mappings (font) | axis tag | value dropped; a mapping away from the origin on the axis goes | – | retagged |
//! | interpolation curves of nodes | axis tag | curve dropped | – | retagged |
//! | component locations | axis tag | value dropped | – | retagged |
//! | location labels (`STAT` format 4) | axis tag | label away from the origin on the axis dropped, else its value dropped | – | retagged |
//! | ignored audit results | exported axis tag | entry dropped | – | retagged |
//! | the kept designspace document | axis name | axis, dimensions, conditions, subsets dropped | – | renamed |
//! | feature code | axis tag | reported | – | reported |
//!
//! Nodes and components in backgrounds are covered too. A shape the model keeps as raw text
//! ([`Shape::Raw`]) is not read.

pub use glyphcraft_engine_base::cmd::axis_refs::*;

use std::sync::Arc;

use glyphcraft_features::fea_variable::names_axis;
use glyphcraft_fontinfo::catalog::Names;
use glyphcraft_fontinfo::names::names_of;
use glyphcraft_interp::Designspace;
use glyphcraft_model::axes::{design_value, whole};
use glyphcraft_model::plist::{Num, Str, Value as Plist};
use glyphcraft_model::{Family, Font, Param, Shape, fc_keys};

use crate::Result;

const LOCAL_INTERPOLATION: &str = "Local Interpolation";

/// The parameters whose value holds feature code that can name an axis.
const PARAMS_WITH_CODE: [&str; 4] = ["Add Feature", "Add Prefix", "Replace Feature", "Replace Prefix"];

/// Most places one warning lists.
const MAX_PLACES: usize = 10;

/// Two design coordinates this close are one.
const SAME_COORDINATE: f64 = 1e-9;

/// A tag as it is exported: four characters, padded with spaces.
fn exported(tag: &str) -> String {
    glyphcraft_interp::designspace::export_tag(tag).unwrap_or_else(|_| tag.to_string())
}

// ── Parameters whose value is a tag ─────────────────────────────────────────────────────────────

/// Whether the value of the parameter `name` is an axis tag.
pub(super) fn is_tag_param(name: &str) -> bool {
    matches!(names_of(name), Names::Axis)
}

/// Edits a parameter value that is an axis tag; whether the parameter goes with its axis. The
/// STAT table reads the exported tag, so that is what is written.
pub(super) fn edit_tag_value(value: &mut Plist, edit: TagEdit) -> bool {
    let tag = edit.tag();
    let named = value.as_str().is_some_and(|t| t == tag || t == exported(tag));
    match edit {
        TagEdit::Rename { to, .. } => {
            if named && tag != to {
                *value = Plist::String(Str::new(exported(to)));
            }
            false
        }
        TagEdit::Remove { .. } => named,
    }
}

// ── Local Interpolation ─────────────────────────────────────────────────────────────────────────

/// One value of a rewritten Local Interpolation.
enum LocalValue {
    Given(String),
    /// The value had none for this axis, by its old index, and a later axis has one: the
    /// coordinate of the export stands there, which is what a missing value means.
    Own(usize),
}

/// A Local Interpolation value in the new axis order.
struct Local {
    values: Vec<LocalValue>,
    /// The `include:` parts, as written.
    include: Vec<String>,
}

impl Local {
    /// `text` with its values moved to where `from` puts their axes. `None` for a text without
    /// values, and for one the interpolation refuses: it stays as it is.
    fn read(text: &str, axis_count: usize, from: &[Option<usize>]) -> Option<Local> {
        let mut given: Vec<&str> = Vec::new();
        let mut include = Vec::new();
        for part in text.split(';').map(str::trim).filter(|p| !p.is_empty()) {
            if part.starts_with("include:") {
                include.push(part.to_string());
            } else {
                part.parse::<f64>().ok().filter(|v| v.is_finite())?;
                given.push(part);
            }
        }
        if given.is_empty() || given.len() > axis_count {
            return None;
        }
        let last = from.iter().rposition(|o| o.is_some_and(|i| i < given.len()));
        let values = from
            .iter()
            .take(last.map_or(0, |l| l.saturating_add(1)))
            .filter_map(|o| o.map(|i| given.get(i).map_or(LocalValue::Own(i), |v| LocalValue::Given((*v).to_string()))))
            .collect();
        Some(Local { values, include })
    }

    /// The value for an export at `location`, in the old axis order.
    fn text(&self, location: &[f64]) -> String {
        let value = |v: &LocalValue| match v {
            LocalValue::Given(text) => text.clone(),
            LocalValue::Own(i) => {
                let at = design_value(location, *i);
                whole(at).map_or_else(|| at.to_string(), |n| n.to_string())
            }
        };
        self.values.iter().map(value).chain(self.include.iter().cloned()).collect::<Vec<_>>().join("; ")
    }
}

/// Moves the values of every Local Interpolation parameter to the edited axis order: `from` holds
/// the old index of each axis. Call it while the font still has its old axes and locations.
///
/// A font's value that needs a coordinate of the exports, which differ on it, is handed to each
/// export that read it. A value left without numbers goes, unless it keeps the font's value from
/// its export. Returns what the caller should tell the user.
pub(super) fn move_local_interpolation(font: &mut Font, from: &[Option<usize>]) -> Vec<String> {
    let is_local = |p: &Param| p.name == LOCAL_INTERPOLATION;
    let is_read = |p: &Param| is_local(p) && !p.disabled;
    if !font.info.params.0.iter().chain(font.instances.iter().flat_map(|i| i.params.0.iter())).any(is_local) {
        return Vec::new();
    }
    let axis_count = font.axes.len();
    let read = |p: &Param| if is_local(p) { p.value.as_str().and_then(|t| Local::read(t, axis_count, from)) } else { None };
    let mut notes = Vec::new();

    // The static exports that read the font's value.
    let heirs: Vec<usize> = font
        .instances
        .iter()
        .enumerate()
        .filter(|(_, i)| i.kind.as_deref() != Some("variable") && !i.params.0.iter().any(is_read))
        .map(|(i, _)| i)
        .collect();
    let origin = glyphcraft_model::axes::origin(font).map(|m| m.location.in_order(&font.axes).into_owned()).unwrap_or_default();
    let used = font.info.params.0.iter().position(is_read);
    let mut kept: Vec<Param> = Vec::with_capacity(font.info.params.0.len());
    let mut handed: Vec<(usize, Param)> = Vec::new();
    for (k, prm) in font.info.params.0.iter().enumerate() {
        let Some(local) = read(prm) else {
            kept.push(prm.clone());
            continue;
        };
        if local.values.is_empty() {
            continue;
        }
        let with = |text: String| Param { value: Plist::String(Str::new(text)), ..prm.clone() };
        // Only the first value switched on counts; the others need no export's coordinates.
        let readers: &[usize] = if used == Some(k) { &heirs } else { &[] };
        let texts: Vec<(usize, String)> =
            readers.iter().filter_map(|&i| font.instances.get(i).map(|inst| (i, local.text(&inst.location.in_order(&font.axes))))).collect();
        let first = texts.first().map_or_else(|| local.text(&origin), |(_, t)| t.clone());
        if texts.iter().all(|(_, t)| *t == first) {
            kept.push(with(first));
        } else {
            notes.push(format!(
                "the font's `{LOCAL_INTERPOLATION}` has no value for an axis that now comes before one it has; each of the {} instances that used it has its own now, with that instance's coordinate",
                texts.len()
            ));
            handed.extend(texts.into_iter().map(|(i, t)| (i, with(t))));
        }
    }
    let font_has_one = kept.iter().any(is_read);

    let mut own: Vec<(usize, Vec<Param>)> = Vec::new();
    for (i, inst) in font.instances.iter().enumerate() {
        if !inst.params.0.iter().any(is_local) {
            continue;
        }
        let next = inst.params.0.iter().filter_map(|prm| match read(prm) {
            Some(local) if local.values.is_empty() && !font_has_one => None,
            Some(local) => Some(Param { value: Plist::String(Str::new(local.text(&inst.location.in_order(&font.axes)))), ..prm.clone() }),
            None => Some(prm.clone()),
        });
        own.push((i, next.collect()));
    }

    if kept != font.info.params.0 {
        Arc::make_mut(&mut font.info).params.0 = kept;
    }
    if !own.is_empty() || !handed.is_empty() {
        let instances = Arc::make_mut(&mut font.instances);
        for (i, params) in own {
            if let Some(inst) = instances.get_mut(i) {
                inst.params.0 = params;
            }
        }
        for (i, prm) in handed {
            if let Some(inst) = instances.get_mut(i) {
                inst.params.0.push(prm);
            }
        }
    }
    notes
}

// ── Data keyed by tag ───────────────────────────────────────────────────────────────────────────

/// The origin's design coordinate on axis `i`, where a mapping that leaves the axis out sits.
pub(super) fn origin_value(font: &Font, i: usize) -> f64 {
    let exact = Designspace::new(font).ok().and_then(|d| {
        let k = d.axes().iter().position(|a| a.font_axis == i)?;
        d.origin()?.location.0.get(k).copied()
    });
    exact.unwrap_or_else(|| glyphcraft_model::axes::origin(font).map_or(0.0, |m| m.location.design(&font.axes, i)))
}

/// Edits the cross-axis mappings, the building blocks of style names, the ignored audit results, the interpolation curves and the
/// component locations. `origin` is the origin's coordinate on the axis ([`origin_value`]).
/// Returns what the caller should tell the user.
pub(super) fn edit_tagged_data(font: &mut Font, edit: TagEdit, origin: f64) -> Vec<String> {
    if let TagEdit::Rename { tag, to } = edit
        && tag == to
    {
        return Vec::new();
    }
    let mut notes = Vec::new();
    let gone = edit_cross_mappings(font, edit, origin);
    if gone > 0 {
        notes.push(format!(
            "{gone} {cross} moved only the deleted axis, or sat away from its default, went with it",
            cross = glyphcraft_model::noun(gone, "cross-axis mapping that", "cross-axis mappings that")
        ));
    }
    if let TagEdit::Rename { tag, to } = edit {
        retag_location_labels(font, tag, to);
    }
    glyphcraft_model::particles::retag(
        font,
        edit.tag(),
        match edit {
            TagEdit::Rename { to, .. } => Some(to),
            TagEdit::Remove { .. } => None,
        },
    );
    edit_ignored_results(font, edit);
    edit_glyphs(font, edit);
    notes
}

fn retag_location_labels(font: &mut Font, tag: &str, to: &str) {
    if !font.info.location_labels.iter().any(|l| l.location.iter().any(|(t, _)| t == tag)) {
        return;
    }
    for (t, _) in Arc::make_mut(&mut font.info).location_labels.iter_mut().flat_map(|l| l.location.iter_mut()) {
        if t == tag {
            *t = to.to_string();
        }
    }
}

/// Takes the removed axis out of the location labels: a label away from `home`, the axis's user
/// default, goes with it, and the others lose the value. Returns what the caller should tell the
/// user.
pub(super) fn remove_location_labels(font: &mut Font, tag: &str, home: f64) -> Option<String> {
    if !font.info.location_labels.iter().any(|l| l.location.iter().any(|(t, _)| t == tag)) {
        return None;
    }
    let labels = &mut Arc::make_mut(&mut font.info).location_labels;
    let count = labels.len();
    labels.retain(|l| l.location.iter().all(|(t, v)| t != tag || (v - home).abs() <= SAME_COORDINATE));
    for l in labels.iter_mut() {
        l.location.retain(|(t, _)| t != tag);
    }
    let gone = count - labels.len();
    (gone > 0).then(|| {
        format!(
            "{gone} {location} that sat away from the deleted axis's default went with it",
            location = glyphcraft_model::noun(gone, "location label", "location labels")
        )
    })
}

/// Returns how many mappings went with the axis.
fn edit_cross_mappings(font: &mut Font, edit: TagEdit, origin: f64) -> usize {
    let key = fc_keys::CROSS_AXIS_MAPPINGS;
    let Some(before) = font.info.user_data.get(key).and_then(Plist::as_dict) else { return 0 };
    let mut root = before.clone();
    let Some(Plist::Array(list)) = root.get_mut("mappings") else { return 0 };
    let count = list.items.len();
    list.items.retain_mut(|item| {
        let Plist::Dict(mapping) = item else { return true };
        match edit {
            TagEdit::Rename { tag, to } => {
                for side in ["input", "output"] {
                    if let Some(Plist::Dict(d)) = mapping.get_mut(side) {
                        rename_key(d, tag, to);
                    }
                }
                true
            }
            TagEdit::Remove { tag } => {
                let at = mapping.get("input").and_then(Plist::as_dict).and_then(|d| d.get(tag)).and_then(Plist::as_num).map(Num::as_f64);
                if at.is_some_and(|v| (v - origin).abs() > SAME_COORDINATE) {
                    return false;
                }
                for side in ["input", "output"] {
                    if let Some(Plist::Dict(d)) = mapping.get_mut(side)
                        && drop_key(d, tag)
                        && d.is_empty()
                    {
                        return false;
                    }
                }
                true
            }
        }
    });
    let left = list.items.len();
    if root == *before {
        return 0;
    }
    let data = &mut Arc::make_mut(&mut font.info).user_data.0;
    if left == 0 {
        drop_key(data, key);
    } else {
        data.insert(key, Plist::Dict(root));
    }
    count.saturating_sub(left)
}

/// The ignored audit results whose location names the axis.
fn edit_ignored_results(font: &mut Font, edit: TagEdit) {
    let tag = exported(edit.tag());
    edit_ignored(font, |entry| {
        let Some(Plist::Dict(location)) = entry.get_mut("location") else { return true };
        if location.get("axis").and_then(Plist::as_str).map(exported).as_deref() != Some(tag.as_str()) {
            return true;
        }
        match edit {
            TagEdit::Rename { to, .. } => {
                location.insert("axis", Plist::String(Str::new(exported(to))));
                true
            }
            TagEdit::Remove { .. } => false,
        }
    });
}

/// The curves and component locations in every layer and background. Glyphs that name the axis
/// nowhere stay shared.
pub(super) fn edit_glyphs(font: &mut Font, edit: TagEdit) {
    let tag = edit.tag();
    let named = |shapes: &[Shape]| shapes.iter().any(|s| shape_names(s, tag));
    for gi in 0..font.glyphs.len() {
        let Some(g) = font.glyphs.as_arcs().get(gi) else { continue };
        if !g.layers.iter().any(|l| named(&l.shapes) || l.info.background.as_ref().is_some_and(|b| named(&b.shapes))) {
            continue;
        }
        let Some(mut g) = font.glyphs.get_mut_at(gi) else { continue };
        for l in &mut g.layers {
            edit_layer(l, edit);
        }
    }
}

// ── The kept designspace document ───────────────────────────────────────────────────────────────

/// Renames the axis `name` in the designspace document the font was read from, or with `to` left
/// out takes it out. Its rules and the axis subsets of its variable fonts are read from there. A
/// document that does not parse stays as it is.
pub(super) fn edit_document(font: &mut Font, name: &str, to: Option<&str>) {
    let Some(text) = font.extra.get(Family::Designspace, "document").and_then(Plist::as_str) else { return };
    let next = match to {
        Some(to) if to == name => None,
        Some(to) => glyphcraft_io_ufo::designspace::rename_axis(text, name, to),
        None => glyphcraft_io_ufo::designspace::remove_axis(text, name),
    };
    if let Some(next) = next {
        Arc::make_mut(&mut font.extra).insert(Family::Designspace, "document", Plist::String(Str::new(next)));
    }
}

/// Puts the design coordinates that the rules of the kept designspace document state for the axis
/// `name` through `moved`, minimum and maximum changing places when `reverses`. A document that does
/// not parse stays as it is; an error of `moved` changes nothing.
pub(super) fn move_document_rules(font: &mut Font, name: &str, reverses: bool, moved: impl FnMut(f64) -> Result<f64>) -> Result<()> {
    let Some(text) = font.extra.get(Family::Designspace, "document").and_then(Plist::as_str) else { return Ok(()) };
    if let Some(next) = glyphcraft_io_ufo::designspace::move_rules(text, name, reverses, moved)? {
        Arc::make_mut(&mut font.extra).insert(Family::Designspace, "document", Plist::String(Str::new(next)));
    }
    Ok(())
}

// ── Feature code ────────────────────────────────────────────────────────────────────────────────

/// A warning that names the feature code, parameters with code included, that names the axis
/// `tag`; `None` when none does.
pub(super) fn feature_code_warning(font: &Font, tag: &str) -> Option<String> {
    let mut places: Vec<String> = Vec::new();
    for (what, snippets) in [("prefix", &font.features.prefixes), ("feature", &font.features.features)] {
        places.extend(snippets.iter().filter(|s| names_axis(&s.code, tag)).map(|s| format!("{what} `{}`", s.name)));
    }
    let coded = |p: &&Param| PARAMS_WITH_CODE.contains(&p.name.as_str()) && p.value.as_str().is_some_and(|code| names_axis(code, tag));
    places.extend(font.info.params.0.iter().filter(coded).map(|p| format!("the font's parameter `{}`", p.name)));
    for m in font.masters.iter() {
        places.extend(m.params.0.iter().filter(coded).map(|p| format!("master `{}`'s parameter `{}`", font.master_label(m), p.name)));
    }
    for inst in font.instances.iter() {
        places.extend(inst.params.0.iter().filter(coded).map(|p| format!("instance `{}`'s parameter `{}`", inst.name, p.name)));
    }
    if places.is_empty() {
        return None;
    }
    let more = places.len().saturating_sub(MAX_PLACES);
    places.truncate(MAX_PLACES);
    if more > 0 {
        places.push(format!("{more} more"));
    }
    Some(format!("feature code still names the axis `{tag}`; change it by hand: {}", places.join(", ")))
}
