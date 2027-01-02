//! Revert Glyph, Copy Layer to Layer, Paste After, Compare Layers. Rows: `file.revertGlyph`,
//! `edit.copyLayerToLayer`, `edit.pasteAfter`, `font.compareLayers`.
//!
//! Revert Glyph reads the document's saved font ([`crate::DocState::saved`]): the font as it was
//! last read from or written to disk, or as it was created for a document never saved.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_components::undrawn::stand_in;
use glyphcraft_interp::instance::is_drawn;
use glyphcraft_interp::places::Places;
use glyphcraft_model::strike::MAX_ALL_STRIKES_BYTES;
use glyphcraft_model::{
    Anchor, BitmapStrike, Font, Glyph, GlyphTable, Hint, Layer, MAX_COORDINATE, MAX_GLYPHS, MAX_VARIATION_SEQUENCES, Master, ModelError, Shape,
    StrikeGlyph,
};
use serde_json::{Value, json};

use super::common::locked_entry;
use super::glyph_set::GlyphClip;
use super::kerning_group_edits::{Along, Version, keep_all_own_values};
use super::merged_layers::{leave_out_crowded, left_out};
use super::paste_scale::{self, PasteScale};
use super::power_guides::node_list;
use super::*;
use crate::EngineError;
use crate::cmd::layers::{MAX_LAYERS, keep_version, kept_now, new_layer_id, version_name};
use crate::params::{Params, TargetKind, Targets};
use crate::stated_placement::Copies;

/// Most layer ids one `file.revertGlyph` call takes.
const MAX_LAYER_IDS: usize = 4096;
/// Most differences `font.compareLayers` describes in `details`; `different` lists them all.
const MAX_DETAILS: usize = 10_000;
/// Two transform coefficients (scale, rotation, slant) closer than this are equal.
const LINEAR_EPSILON: f64 = 1e-9;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "file.revertGlyph",
            "Revert Glyph",
            ["File"],
            None,
            "{glyphs?: [names] (default: every glyph that differs from the saved file), layers?: [layer ids], points?: [[shape, node]] (with one glyph and one layer)} puts the glyphs back as they are in the saved file (for a document never saved: as it was created), as one undo step; every other unsaved change stays. Without `layers` the whole glyph is restored, and a glyph deleted since the save comes back behind the glyph it follows in the saved file, or the nearest one before that which is still there. What went with a deleted glyph, its variation sequences, its bitmaps and the references to them, comes back too, also for a new glyph that has its name and none of these; a strike that cannot take the bitmaps is named in warnings. With `layers` only those layers of each glyph are restored: a layer added since the save is removed, one deleted is put back, and glyphs that have none of the layers are left alone. Layers of masters added since the save stay, and those of masters deleted since are left out. An intermediate layer that comes back where another source of the glyph stands by now, as a master added since, is left out of interpolation, as glyph.setSourceActive does it, with a warning. With `points` only the places of these points go back, and whether each is smooth; refused where the shape has other points in the saved file. A named glyph the saved file lacks is refused. Glyphs added since the save are never touched. A locked glyph whose layers or metrics keys would change is skipped, and a lock set since the save stays → {reverted: [names], unchanged: [names], skipped: [{glyph, reason}], warnings?: [string]}",
            has_doc,
            revert_glyph
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            "edit.copyLayerToLayer",
            "Copy Layer to Layer…",
            ["Edit", "Copy and Paste"],
            None,
            "{glyphs?: [names] (default: every glyph), from: layer id | fromName: layer name, to: layer id | toName: layer name, mode?: \"replace\" | \"append\" (default replace), points?: [[shape, node]], whole?: bool} copies the paths and components of layer `from` into layer `to` of each glyph, as one undo step. A name stands for each glyph's first layer of that name that is not a master layer, or for the master layer of the master called so. replace removes the paths and components `to` had (its images and other shapes stay); append adds the copies after them. With `points` and no `mode`, only the places of these points are copied, and whether each is smooth; a glyph whose layers do not have the same points in those shapes is skipped. Without `points`, the advance width comes along with a drawing that goes where nothing is drawn yet (an image does not count); where something is drawn in `to`, its width stays, and a glyph whose two widths differ is listed in `widthKept`. Where nothing is drawn in `from`, the width stays and nothing is said. Anchors, vertical metrics and the background are not copied. With `whole`, which goes neither with `points` nor with append, the layer `to` also gets the width, the anchors and the hints (serifs included) of `from`, and a glyph with nothing drawn in `from` is skipped. A glyph that has no layer in the master `to` yet gets one. A glyph without layer `from`, or without a layer `to` that is no master's, and a locked glyph the copy would change, is skipped and listed; when no glyph has both layers the command fails → {copied: [names], skipped: [{glyph, reason}], widthKept?: [names]}",
            has_doc,
            copy_layer_to_layer
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            "edit.copyToAllMasters",
            "Copy to All Masters",
            [],
            None,
            "{glyph?: name, glyphs?: [names] (one of the two), from?: master id (default: the first master)} the paths, components, width, anchors and hints of each glyph's layer of master `from` go into its layers of all other masters, as one undo step. What a master had drawn there, or its anchors, stays as a version of that master; a master with neither gets the drawing and no version. Images and the background stay. A master that has it already is left as it is. A glyph with nothing drawn and no anchors in `from` while another master has some, and a locked glyph the copy would change, is skipped and listed → {copied: [names], kept: number of versions made, skipped: [{glyph, reason}]}",
            has_doc,
            copy_to_all_masters
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            "edit.pasteAfter",
            "Paste After",
            ["Edit", "Copy and Paste"],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), json?: string, text?: string, scale?: bool (default true)} pastes copied glyphs (the text edit.copy returns with `glyphs`) into the layer after its content: each copied glyph's paths and components are moved right by the layer's advance width, then the advance grows by that glyph's width, so several copied glyphs line up as a word. Each copied glyph gives its layer of the same master (by place on the axes, else by name; in the font it was copied in, by id), else of the master shown when copying, else its first master layer. Images and shapes the model keeps unread are left out. Glyphs copied in a font of other units per em are scaled to this font's, as edit.paste scales them; `scale: false` pastes the numbers as they are. A component of the glyph itself, a component loop, or a locked glyph refuses it; a drawing fragment is refused: copy whole glyphs → {pasted: [names], width: the new advance, skipped?: shapes left out, scaled?: {from, to} (units per em), selection}",
            has_doc,
            paste_after
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            query "font.compareLayers",
            "Compare Layers…",
            ["Edit", "Compare"],
            None,
            "{glyphs?: [names] (default: every glyph), layerA: layer id | nameA: layer name, layerB: layer id | nameB: layer name, tolerance?: units (default 0)} compares two layers of each glyph (a name stands for each glyph's first layer of that name that is not a master layer, or for the master layer of the master called so): the advance widths, and the paths and components in order (each node's kind and position, each component's glyph and transform). Positions, widths and component offsets may differ by up to `tolerance` on each axis. A glyph without both layers is listed in `missing`; when no glyph has both the command fails. The shell selects `different` and scrolls to `first` → {different: [names], first?: name, same: count, missing: [names], details: [{glyph, reason}]}",
            has_doc,
            compare_layers
        )
        .targets(&[TargetKind::Glyphs]),
    ]
}

// ── Shared ──────────────────────────────────────────────────────────────────────────────────────

/// `glyphs` as names that exist in `font`, or every glyph of the font.
fn glyph_names(p: &Params, font: &Font) -> Result<Vec<String>> {
    match p.opt_glyphs("glyphs", font)? {
        Some(names) => Ok(names),
        None => Ok(font.glyphs.iter().map(|g| g.name.clone()).collect()),
    }
}

fn find_layer<'g>(glyph: &'g Glyph, id: &str) -> Option<&'g Layer> {
    glyph.layers.iter().find(|l| l.id == id)
}

/// A layer of each glyph, by id or by name.
#[derive(Clone, Debug, PartialEq, Eq)]
enum LayerRef {
    Id(String),
    Name(String),
}

impl LayerRef {
    /// From the parameter `id`, else `name`; one of the two is needed.
    fn read(p: &Params, id: &str, name: &str) -> Result<LayerRef> {
        match (p.opt_str(id)?, p.opt_str(name)?) {
            (Some(v), None) => Ok(LayerRef::Id(v.to_string())),
            (None, Some(v)) => Ok(LayerRef::Name(v.to_string())),
            (Some(_), Some(_)) => Err(p.bad(format!("give only one of `{id}` and `{name}`"))),
            (None, None) => Err(p.bad(format!("`{id}` or `{name}` is required"))),
        }
    }

    fn find<'g>(&self, font: &Font, glyph: &'g Glyph) -> Option<&'g Layer> {
        match self {
            LayerRef::Id(id) => find_layer(glyph, id),
            LayerRef::Name(name) => {
                let named = glyph.layers.iter().find(|l| !l.is_master_layer() && l.info.name.as_deref() == Some(name.as_str()));
                let master = || font.masters.iter().find(|m| m.name == *name).and_then(|m| glyph.layer(&m.id));
                named.or_else(master)
            }
        }
    }

    /// The master it names, if it is one.
    fn master<'f>(&self, font: &'f Font) -> Option<&'f str> {
        let named = |master: &&Master| match self {
            LayerRef::Id(id) => master.id == *id,
            LayerRef::Name(name) => master.name == *name,
        };
        font.masters.iter().find(named).map(|master| master.id.as_str())
    }

    fn text(&self) -> &str {
        match self {
            LayerRef::Id(text) | LayerRef::Name(text) => text,
        }
    }
}

fn same_glyph(a: &Arc<Glyph>, b: &Arc<Glyph>) -> bool {
    Arc::ptr_eq(a, b) || **a == **b
}

fn is_outline(shape: &Shape) -> bool {
    matches!(shape, Shape::Path(_) | Shape::Component(_))
}

/// The shapes of `to` with the points `points` where `from` has them, or why the two do not fit: the shapes of both
/// layers have to be as many, and those of the points paths with the same points, on the curve and off it.
fn with_points(to: &Layer, from: &Layer, points: &[(usize, usize)]) -> std::result::Result<Vec<Shape>, String> {
    if to.shapes.len() != from.shapes.len() {
        return Err(format!(
            "the layer has {} {shapes} against {}",
            to.shapes.len(),
            from.shapes.len(),
            shapes = glyphcraft_model::noun(to.shapes.len(), "shape", "shapes")
        ));
    }
    let mut shapes = to.shapes.clone();
    // By shape, the point of `from` that goes with a point of `to`.
    let mut fits = HashMap::new();
    for (shape, node) in points {
        let (Some(Shape::Path(now)), Some(Shape::Path(was))) = (shapes.get_mut(*shape), from.shapes.get(*shape)) else {
            return Err(format!("shape {shape} is not a path in both layers"));
        };
        let there = &*match fits.entry(*shape) {
            Entry::Occupied(there) => there.into_mut(),
            Entry::Vacant(_) if !now.same_structure(was) => return Err(format!("path {shape} has other points in the two layers")),
            Entry::Vacant(first) => first.insert(now.counterparts(was)),
        };
        let (Some(now), Some(was)) = (now.nodes.get_mut(*node), there(*node).and_then(|n| was.nodes.get(n))) else {
            return Err(format!("path {shape} has no point {node}"));
        };
        (now.x, now.y, now.smooth, now.tangent) = (was.x, was.y, was.smooth, was.tangent);
    }
    Ok(shapes)
}

// ── Revert Glyph ────────────────────────────────────────────────────────────────────────────────

/// What one glyph's revert does.
enum Revert {
    /// Replace the glyph, or put a deleted one back.
    Whole { glyph: Glyph, deleted: bool },
    /// Restore some layers.
    Layers { name: String, layers: Vec<Layer> },
}

/// `old`, a glyph of `saved`, as `font` can hold it: without layers of masters deleted since the save, and with a layer for
/// each master added since, the one `current` has or, for a deleted glyph, an empty one. A glyph locked in `font` stays so.
fn restored(font: &Font, saved: &Font, old: &Glyph, current: Option<&Glyph>) -> Glyph {
    let mut glyph = old.clone();
    glyph.remove_masters(|master| font.master(master).is_err(), font.masters.first().map(|m| m.id.as_str()));
    match current {
        Some(current) => {
            glyph.info.locked |= current.info.locked;
            for (i, layer) in current.layers.iter().enumerate() {
                if saved.master(&layer.master).is_err() {
                    glyph.layers.insert(i.min(glyph.layers.len()), layer.clone());
                }
            }
        }
        None => {
            let width = glyph.layers.first().map_or(0.0, |l| l.width);
            let added = font.masters.iter().filter(|m| saved.master(&m.id).is_err());
            glyph.layers.extend(added.map(|m| Layer::new(m.id.as_str(), width)));
        }
    }
    glyph
}

/// Puts the deleted glyphs `back` into `font`: each right behind the nearest glyph before it in the saved order that the
/// font has, so that no glyph deleted or added since the save shifts it. One without such a glyph goes before the first
/// saved glyph that is there.
fn put_back(font: &mut Font, saved: &Font, back: Vec<Glyph>) {
    if back.is_empty() {
        return;
    }
    let mut back: HashMap<String, Glyph> = back.into_iter().map(|g| (g.name.clone(), g)).collect();
    let mut front: Vec<Arc<Glyph>> = Vec::new();
    let mut behind: HashMap<usize, Vec<Arc<Glyph>>> = HashMap::new();
    let (mut first, mut last): (Option<usize>, Option<usize>) = (None, None);
    for g in saved.glyphs.iter() {
        if let Some(glyph) = back.remove(&g.name) {
            let place = match last {
                Some(at) => behind.entry(at).or_default(),
                None => &mut front,
            };
            place.push(Arc::new(glyph));
        } else if let Some(at) = font.glyphs.position(&g.name) {
            first = first.or(Some(at));
            last = Some(at);
        }
    }
    let mut glyphs = Vec::with_capacity(font.glyphs.len());
    for (i, g) in font.glyphs.iter().enumerate() {
        if first == Some(i) {
            glyphs.append(&mut front);
        }
        glyphs.push(Arc::clone(g));
        glyphs.extend(behind.remove(&i).unwrap_or_default());
    }
    glyphs.append(&mut front);
    font.glyphs = GlyphTable::from_glyphs(glyphs);
}

/// The names `font` has a variation sequence, a bitmap or a reference to a bitmap for.
fn named_beside_glyphs(font: &Font) -> HashSet<&str> {
    let strikes = font.bitmap_strikes.iter().flat_map(|s| &s.glyphs);
    let bitmaps = strikes.flat_map(|g| std::iter::once(g.glyph.as_str()).chain(g.references.iter().map(|r| r.glyph.as_str())));
    font.info.variation_sequences.iter().map(|s| s.glyph.as_str()).chain(bitmaps).collect()
}

/// Gives the glyphs `names`, which are as in `saved` again, what [`Font::forget_glyphs`] took when they were removed: their
/// variation sequences, but for a pair that selects another glyph by now, their bitmaps, and the references to these in
/// the bitmaps of other glyphs that are otherwise as saved. Answers the strikes that cannot take the bitmaps, by size.
fn bring_along(font: &mut Font, saved: &Font, names: &HashSet<String>) -> Vec<String> {
    for sequence in saved.info.variation_sequences.iter().filter(|s| names.contains(&s.glyph)) {
        let list = &font.info.variation_sequences;
        if list.len() < MAX_VARIATION_SEQUENCES
            && let Err(at) = list.binary_search_by_key(&(sequence.selector, sequence.base), |s| (s.selector, s.base))
        {
            Arc::make_mut(&mut font.info).variation_sequences.insert(at, sequence.clone());
        }
    }
    let mut full = Vec::new();
    for old in saved.bitmap_strikes.iter() {
        // A font has one strike of a size and depth; one deleted since the save stays deleted.
        let Some(at) = font.bitmap_strikes.iter().position(|s| (s.ppem, s.depth) == (old.ppem, old.depth)) else { continue };
        let Some(next) = font.bitmap_strikes.get(at).and_then(|now| with_bitmaps(now, old, names)) else { continue };
        let others = font.bitmap_strikes.iter().enumerate().filter(|(i, _)| *i != at);
        let bytes = others.fold(next.bytes(), |n, (_, s)| n.saturating_add(s.bytes()));
        // What was drawn since can leave no room, or make a loop of references.
        if bytes > MAX_ALL_STRIKES_BYTES || next.check().is_err() {
            full.push(old.label());
        } else if let Some(slot) = Arc::make_mut(&mut font.bitmap_strikes).get_mut(at) {
            *slot = next;
        }
    }
    full
}

/// `now` with the bitmaps `old`, the saved strike, has for `names`, each behind the one it follows there, and with the
/// references to them. `None` when `old` has neither.
fn with_bitmaps(now: &BitmapStrike, old: &BitmapStrike, names: &HashSet<String>) -> Option<BitmapStrike> {
    if !old.glyphs.iter().any(|g| names.contains(&g.glyph) || g.references.iter().any(|r| names.contains(&r.glyph))) {
        return None;
    }
    let place: HashMap<&str, usize> = now.glyphs.iter().enumerate().map(|(i, g)| (g.glyph.as_str(), i)).collect();
    let had: HashSet<&str> = old.glyphs.iter().map(|g| g.glyph.as_str()).collect();
    // A reference to another bitmap deleted since is left out.
    let there = |name: &str| place.contains_key(name) || !had.contains(name);
    let mut next = now.clone();
    let mut front = Vec::new();
    let mut behind: HashMap<usize, Vec<StrikeGlyph>> = HashMap::new();
    let mut last = None;
    for g in &old.glyphs {
        let mut whole = g.clone();
        whole.references.retain(|r| names.contains(&r.glyph) || there(&r.glyph));
        if let Some(&at) = place.get(g.glyph.as_str()) {
            last = Some(at);
            let mut cut = whole.clone();
            cut.references.retain(|r| !names.contains(&r.glyph));
            if let Some(slot) = next.glyphs.get_mut(at).filter(|slot| **slot == cut) {
                *slot = whole;
            }
        } else if names.contains(&g.glyph) {
            match last {
                Some(at) => behind.entry(at).or_default().push(whole),
                None => front.push(whole),
            }
        }
    }
    for (i, g) in std::mem::take(&mut next.glyphs).into_iter().enumerate() {
        front.push(g);
        front.extend(behind.remove(&i).unwrap_or_default());
    }
    next.glyphs = front;
    Some(next)
}

/// The layers `glyph` has as `old`, a glyph of the saved font, keep their components where they are there.
fn placed_as_saved(copies: &mut Copies, old: &Glyph, glyph: &mut Glyph) {
    for layer in &mut glyph.layers {
        if let Some(of) = old.layers.iter().find(|l| l.id == layer.id && l.shapes == layer.shapes) {
            copies.place(&old.name, [of], layer);
        }
    }
}

fn revert_glyph(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("file.revertGlyph", p)?;
    let saved = s.doc()?.saved_whole();
    let data = s.glyph_data()?;
    let font = s.font()?;
    let saved = &*saved.for_state(font);

    let names: Vec<String> = match p.opt_strings("glyphs")? {
        Some(list) => {
            if list.len() > MAX_GLYPHS {
                return Err(p.bad(format!("`glyphs` holds {} names; at most {MAX_GLYPHS} are allowed", list.len())));
            }
            let mut seen = HashSet::new();
            let mut out = Vec::with_capacity(list.len());
            for name in list {
                if saved.glyph(name).is_none() {
                    let why = if font.glyph(name).is_some() { "it was added since the save" } else { "there is no such glyph" };
                    return Err(p.bad(format!("`glyphs`: the saved file has no glyph `{name}`: {why}")));
                }
                if seen.insert(name) {
                    out.push(name.to_string());
                }
            }
            out
        }
        // Every glyph both fonts have that is not the same.
        None => font.glyphs.iter().filter(|g| saved.glyph(&g.name).is_some_and(|old| !same_glyph(old, g))).map(|g| g.name.clone()).collect(),
    };

    let layer_ids: Option<Vec<&str>> = p.opt_strings("layers")?;
    if let Some(ids) = &layer_ids {
        if ids.len() > MAX_LAYER_IDS {
            return Err(p.bad(format!("`layers` holds {} ids; at most {MAX_LAYER_IDS} are allowed", ids.len())));
        }
        if ids.is_empty() {
            return Err(p.bad("`layers` is empty"));
        }
    }

    let points = node_list(&p, "points")?;
    if points.is_some() && (names.len() != 1 || layer_ids.as_ref().is_none_or(|ids| ids.len() != 1)) {
        return Err(p.bad("`points` go with one glyph in `glyphs` and one layer in `layers`"));
    }

    let mut copies = Copies::new(saved, font, &data);
    let places = Places::of(font);
    // The glyphs with a layer that comes back to a place taken since.
    let mut crowded: Vec<String> = Vec::new();
    let mut plan = Vec::new();
    let mut reverted = Vec::new();
    let mut unchanged = Vec::new();
    let mut skipped = Vec::new();
    let mut any_layer = false;
    // A glyph that is there may be a new one with the name of a removed one: nothing that goes with a glyph names it then.
    let (named, named_when_saved) = (named_beside_glyphs(font), named_beside_glyphs(saved));
    for name in &names {
        let Some(old) = saved.glyph(name) else { continue };
        let current = font.glyph(name);
        match &layer_ids {
            None => {
                let mut glyph = restored(font, saved, old, current.map(|g| &**g));
                let left = leave_out_crowded(&places, &mut glyph.layers, |l| saved.master(&l.master).is_ok());
                let same = |glyph: &Glyph| current.is_some_and(|g| **g == *glyph);
                let mut unchanged_now = same(&glyph);
                if !unchanged_now {
                    placed_as_saved(&mut copies, old, &mut glyph);
                    unchanged_now = same(&glyph);
                }
                if unchanged_now && (named.contains(name.as_str()) || !named_when_saved.contains(name.as_str())) {
                    unchanged.push(name.clone());
                    continue;
                }
                // A lock guards the drawing; the glyph's other data goes back, all but the lock itself.
                if current.is_some_and(|g| g.info.locked && (g.layers != glyph.layers || g.info.metrics_keys != glyph.info.metrics_keys)) {
                    skipped.push(locked_entry(name));
                    continue;
                }
                plan.push(Revert::Whole { glyph, deleted: current.is_none() });
                reverted.push(name.clone());
                if left {
                    crowded.push(name.clone());
                }
            }
            Some(ids) => {
                let Some(current) = current else {
                    return Err(p.bad(format!("glyph `{name}` was deleted since the save: revert it without `layers`")));
                };
                let mut layers = current.layers.clone();
                for id in ids {
                    let before = find_layer(old, id);
                    let now = layers.iter().position(|l| l.id == *id);
                    if points.is_some() && (before.is_none() || now.is_none()) {
                        return Err(p.bad(format!("`points`: glyph `{name}` lacks the layer `{id}` in the document or in the saved file")));
                    }
                    match (before, now) {
                        (Some(b), Some(i)) => {
                            any_layer = true;
                            if let Some(slot) = layers.get_mut(i) {
                                match &points {
                                    Some(points) => slot.shapes = with_points(slot, b, points).map_err(|why| p.bad(format!("`points`: {why}")))?,
                                    None if *slot == *b => {}
                                    None => {
                                        *slot = b.clone();
                                        copies.place(name, [b], slot);
                                    }
                                }
                            }
                        }
                        (Some(b), None) => {
                            any_layer = true;
                            let at = old.layers.iter().position(|l| l.id == *id).unwrap_or(layers.len()).min(layers.len());
                            let mut layer = b.clone();
                            copies.place(name, [b], &mut layer);
                            layers.insert(at, layer);
                        }
                        (None, Some(_)) if saved.master(id).is_err() && font.master(id).is_ok() => {
                            return Err(p.bad(format!("`layers`: `{id}` is the layer of a master added since the save, which every glyph has")));
                        }
                        (None, Some(i)) => {
                            any_layer = true;
                            layers.remove(i);
                        }
                        (None, None) => {}
                    }
                }
                let left = points.is_none() && leave_out_crowded(&places, &mut layers, |l| ids.contains(&l.id.as_str()));
                if layers == current.layers {
                    unchanged.push(name.clone());
                } else if current.info.locked {
                    skipped.push(locked_entry(name));
                } else {
                    plan.push(Revert::Layers { name: name.clone(), layers });
                    reverted.push(name.clone());
                    if left {
                        crowded.push(name.clone());
                    }
                }
            }
        }
    }
    if let Some(ids) = &layer_ids
        && !any_layer
        && !names.is_empty()
    {
        return Err(p.bad(format!("none of the glyphs has the layers {ids:?}, in the document or in the saved file")));
    }

    let along: HashSet<String> = plan
        .iter()
        .filter_map(|r| match r {
            Revert::Whole { glyph, deleted } if *deleted || !named.contains(glyph.name.as_str()) => Some(glyph.name.clone()),
            _ => None,
        })
        .collect();
    let (mut no_bitmaps, mut no_images) = (Vec::new(), Vec::new());
    if !plan.is_empty() {
        // Of a layer that only gets the place of some points back, the present hints stay.
        let whole_layers = layer_ids.as_deref().filter(|_| points.is_none()).unwrap_or_default();
        s.edit_told("Revert Glyph", |font, told| {
            let before = font.clone();
            let mut back = Vec::new();
            for r in plan {
                match &r {
                    Revert::Whole { glyph, .. } => {
                        let layers = glyph.layers.iter().map(|layer| layer.id.as_str());
                        layers.chain([""]).for_each(|layer| told.done.put_back(&glyph.name, layer));
                    }
                    Revert::Layers { name, .. } => whole_layers.iter().for_each(|layer| told.done.put_back(name, layer)),
                }
                match r {
                    Revert::Whole { glyph, deleted: true } => back.push(glyph),
                    Revert::Whole { glyph, deleted: false } => {
                        let name = glyph.name.clone();
                        *font.glyph_mut(&name)? = glyph;
                    }
                    Revert::Layers { name, layers } => font.glyph_mut(&name)?.layers = layers,
                }
            }
            put_back(font, saved, back);
            no_bitmaps = bring_along(font, saved, &along);
            no_images = crate::links::bring_back(font, saved, reverted.iter());
            font.take_scans(&saved.scans);
            crate::kept_pages::bring_resting(font, saved);
            keep_all_own_values(p.command(), font, &before, &Along::Version(&Version::of_same(saved)))
        })?;
        s.note_put_back(reverted.iter().cloned())?;
    }
    let mut out = json!({"reverted": reverted, "unchanged": unchanged, "skipped": skipped});
    let mut warnings: Vec<String> = left_out(&crowded).into_iter().chain(no_images).collect();
    if !no_bitmaps.is_empty() {
        warnings.push(format!(
            "the bitmaps of the reverted glyphs do not fit into the strikes {} as they are now: they did not come back",
            no_bitmaps.join(", ")
        ));
    }
    if let (false, Some(o)) = (warnings.is_empty(), out.as_object_mut()) {
        o.insert("warnings".into(), json!(warnings));
    }
    Ok(out)
}

// ── Copy Layer to Layer ─────────────────────────────────────────────────────────────────────────

fn copy_layer_to_layer(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("edit.copyLayerToLayer", p)?;
    let from = LayerRef::read(&p, "from", "fromName")?;
    let to = LayerRef::read(&p, "to", "toName")?;
    if from == to {
        return Err(p.bad("`from` and `to` are the same layer"));
    }
    let append = match p.opt_str("mode")? {
        None | Some("replace") => false,
        Some("append") => true,
        Some(other) => return Err(p.bad(format!("`mode` must be \"replace\" or \"append\", got \"{other}\""))),
    };
    let points = node_list(&p, "points")?;
    if points.is_some() && p.get("mode").is_some() {
        return Err(p.bad("give `points` or `mode`, not both"));
    }
    let whole = p.bool_or("whole", false)?;
    if whole && (append || points.is_some()) {
        return Err(p.bad("`whole` replaces the drawing: it goes neither with `points` nor with mode \"append\""));
    }
    let font = s.font()?;
    let names = glyph_names(&p, font)?;

    let data = s.glyph_data()?;
    let mut copies = Copies::new(font, font, &data);
    // Each glyph with the id of the layer that takes the shapes, and the width, anchors and hints that layer gets.
    let mut plan: Vec<(String, String, Vec<Shape>, f64, Vec<Anchor>, Vec<Hint>)> = Vec::new();
    let mut width_kept: Vec<String> = Vec::new();
    let mut skipped = Vec::new();
    let mut any_locked = false;
    let mut unlike = false;
    let mut undrawn = false;
    for name in &names {
        let Some(g) = font.glyph(name) else { continue };
        // A master the glyph has no layer for gets one with the drawing.
        let made = if to.find(font, g).is_none() { to.master(font).and_then(|id| stand_in(font, Some(&data), g, id)) } else { None };
        let (Some(src), Some(dst)) = (from.find(font, g), to.find(font, g).or(made.as_ref())) else {
            let missing = if from.find(font, g).is_none() { &from } else { &to };
            skipped.push(json!({"glyph": name, "reason": format!("it has no layer `{}`", missing.text())}));
            continue;
        };
        if src.id == dst.id {
            skipped.push(json!({"glyph": name, "reason": "the two layers are the same"}));
            continue;
        }
        if whole && !is_drawn(src) {
            undrawn = true;
            skipped.push(json!({"glyph": name, "reason": format!("nothing is drawn in layer `{}`", from.text())}));
            continue;
        }
        let shapes = match &points {
            Some(points) => match with_points(dst, src, points) {
                Ok(shapes) => shapes,
                Err(why) => {
                    skipped.push(json!({"glyph": name, "reason": why}));
                    unlike = true;
                    continue;
                }
            },
            None => {
                let mut of = src.clone();
                copies.place(name, [src], &mut of);
                let mut shapes: Vec<Shape> =
                    if append { dst.shapes.clone() } else { dst.shapes.iter().filter(|s| !is_outline(s)).cloned().collect() };
                shapes.extend(of.shapes.into_iter().filter(is_outline));
                shapes
            }
        };
        // The width belongs to a drawing: it comes with one that goes where there is none.
        let width = if whole || (points.is_none() && is_drawn(src) && !is_drawn(dst)) { src.width } else { dst.width };
        let anchors = if whole { src.anchors.clone() } else { dst.anchors.clone() };
        // Serifs and the other hints belong to the drawing they sit on.
        let hints = if whole { src.info.hints.clone() } else { dst.info.hints.clone() };
        if g.info.locked && (shapes != dst.shapes || width != dst.width || anchors != dst.anchors || hints != dst.info.hints) {
            skipped.push(locked_entry(name));
            any_locked = true;
            continue;
        }
        if points.is_none() && is_drawn(src) && width != src.width {
            width_kept.push(name.clone());
        }
        plan.push((name.clone(), dst.id.clone(), shapes, width, anchors, hints));
    }
    if plan.is_empty() && !any_locked && unlike {
        return Err(p.bad("`points`: the two layers have other points in these shapes"));
    }
    if plan.is_empty() && !any_locked && undrawn {
        return Err(p.bad(format!("nothing is drawn in layer `{}`", from.text())));
    }
    if plan.is_empty() && !any_locked {
        return Err(p.bad(format!("no glyph has both layer `{}` and layer `{}`", from.text(), to.text())));
    }
    let copied: Vec<String> = plan.iter().map(|(n, ..)| n.clone()).collect();
    s.edit("Copy Layer to Layer", |font| {
        for (name, to, shapes, width, anchors, hints) in plan {
            let mut g = font.glyph_mut(&name)?;
            if !g.layers.iter().any(|l| l.id == to) {
                g.layers.push(Layer::new(&to, width));
            }
            let layer =
                g.layers.iter_mut().find(|l| l.id == to).ok_or_else(|| EngineError::Internal(format!("layer `{to}` of `{name}` vanished")))?;
            (layer.shapes, layer.width, layer.anchors, layer.info.hints) = (shapes, width, anchors, hints);
        }
        Ok(())
    })?;
    let mut out = json!({"copied": copied, "skipped": skipped});
    if let Some(o) = out.as_object_mut().filter(|_| !width_kept.is_empty()) {
        o.insert("widthKept".into(), json!(width_kept));
    }
    Ok(out)
}

// ── Copy to All Masters ─────────────────────────────────────────────────────────────────────────

/// What one master layer of a glyph gets, with the name of the version that keeps what it had.
struct Given {
    layer: String,
    shapes: Vec<Shape>,
    keeps: Option<(String, String)>,
}

fn copy_to_all_masters(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("edit.copyToAllMasters", p)?;
    let font = s.font()?;
    let names = match (p.get("glyph"), p.get("glyphs")) {
        (Some(_), None) => vec![p.str("glyph")?.to_string()],
        (None, Some(_)) => glyph_names(&p, font)?,
        _ => return Err(p.bad("give `glyph` or `glyphs`")),
    };
    let from = match p.opt_str("from")? {
        Some(id) => font.master(id).map_err(|_| p.bad(format!("there is no master `{id}`")))?.id.clone(),
        None => font.default_master()?.id.clone(),
    };
    if font.masters.len() < 2 {
        return Err(p.bad("the font has one master"));
    }
    let data = s.glyph_data()?;
    let mut copies = Copies::new(font, font, &data);
    let mut plan: Vec<(String, f64, Vec<Anchor>, Vec<Hint>, Vec<Given>)> = Vec::new();
    let (mut skipped, mut kept) = (Vec::new(), 0usize);
    for name in &names {
        let g = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
        let Some(src) = g.layers.iter().find(|l| l.id == from) else {
            skipped.push(json!({"glyph": name, "reason": "it has no layer of that master"}));
            continue;
        };
        let others = || g.layers.iter().filter(|l| l.is_master_layer() && l.id != from);
        let has = |l: &Layer| is_drawn(l) || !l.anchors.is_empty();
        if !has(src) && others().any(has) {
            skipped.push(json!({"glyph": name, "reason": "nothing is drawn in that master"}));
            continue;
        }
        let mut given = Vec::new();
        let mut taken: HashSet<String> = g.layers.iter().map(|l| l.id.clone()).collect();
        for dst in others() {
            let mut of = src.clone();
            copies.place(name, [src], &mut of);
            let mut shapes: Vec<Shape> = dst.shapes.iter().filter(|s| !is_outline(s)).cloned().collect();
            shapes.extend(of.shapes.into_iter().filter(is_outline));
            if shapes == dst.shapes && src.width == dst.width && src.anchors == dst.anchors && src.info.hints == dst.info.hints {
                continue;
            }
            let keeps = if has(dst) {
                let id =
                    new_layer_id(&format!("{name}|{}", dst.id), |id| taken.contains(id)).ok_or_else(|| p.bad("could not find a free layer id"))?;
                taken.insert(id.clone());
                Some((id, version_name(g, &dst.id)))
            } else {
                None
            };
            given.push(Given { layer: dst.id.clone(), shapes, keeps });
        }
        if given.is_empty() {
            continue;
        }
        if g.info.locked {
            skipped.push(locked_entry(name));
            continue;
        }
        let versions = given.iter().filter(|g| g.keeps.is_some()).count();
        if g.layers.len().saturating_add(versions) > MAX_LAYERS {
            return Err(p.bad(format!("glyph `{name}` has {} layers; at most {MAX_LAYERS} are allowed", g.layers.len())));
        }
        kept = kept.saturating_add(versions);
        plan.push((name.clone(), src.width, src.anchors.clone(), src.info.hints.clone(), given));
    }
    let copied: Vec<String> = plan.iter().map(|(name, ..)| name.clone()).collect();
    let now = kept_now(s);
    s.edit("Copy to All Masters", |font| {
        for (name, width, anchors, hints, given) in plan {
            let mut g = font.glyph_mut(&name)?;
            for Given { layer, shapes, keeps } in given {
                let at = g.layers.iter().position(|l| l.id == layer);
                let at = at.ok_or_else(|| EngineError::Internal(format!("layer `{layer}` of `{name}` vanished")))?;
                let had = keeps.is_some().then(|| g.layers.get(at).cloned()).flatten();
                if let Some(l) = g.layers.get_mut(at) {
                    (l.shapes, l.width, l.anchors, l.info.hints) = (shapes, width, anchors.clone(), hints.clone());
                }
                if let (Some(had), Some((id, version))) = (had, keeps) {
                    keep_version(&mut g, had, id, version, now.as_deref());
                }
            }
        }
        Ok(())
    })?;
    Ok(json!({"copied": copied, "kept": kept, "skipped": skipped}))
}

// ── Paste After ─────────────────────────────────────────────────────────────────────────────────

fn read_clip(p: &Params) -> Result<GlyphClip> {
    match super::glyph_set::glyphs_text(p)? {
        Some(text) => super::glyph_set::decode(p, text),
        None if p.get("json").is_some() || p.get("text").is_some() => {
            Err(p.bad("Paste After takes whole copied glyphs (edit.copy with `glyphs`), not a drawing"))
        }
        None => Err(p.bad("nothing to paste: give the copied glyphs in `json` or `text`")),
    }
}

/// The layer of a copied glyph that pastes into a layer of the master that is `same` in the copy.
fn source_layer<'g>(clip: &GlyphClip, glyph: &'g Glyph, same: Option<&str>) -> Option<&'g Layer> {
    let master_layer = |id: &str| glyph.layers.iter().find(|l| l.is_master_layer() && l.id == id);
    [same, clip.active_master.as_deref()]
        .into_iter()
        .flatten()
        .find_map(master_layer)
        .or_else(|| glyph.layers.iter().find(|l| l.is_master_layer()))
        .or_else(|| glyph.layers.first())
}

fn paste_after(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("edit.pasteAfter", p)?;
    let glyph = p.str("glyph")?;
    let clip = read_clip(&p)?;
    let mut t = Targets::new("edit.pasteAfter", glyph, p.opt_str("layer")?.map(String::from));

    let font = s.font()?;
    let r = t.resolve(font)?;
    crate::check_unlocked(r.glyph)?;
    let (layer_id, master_id) = (r.layer.id.clone(), r.layer.master.clone());
    let mut width = r.layer.width;
    let first_shape = r.layer.shapes.len();
    let common = clip.masters_in_common(s)?;
    let same = common.iter().find(|(here, _)| *here == master_id).map(|(_, copied)| copied.as_str());

    let scale = PasteScale::new(&p, clip.units_per_em, font)?;
    let mut added: Vec<Shape> = Vec::new();
    let mut pasted = Vec::with_capacity(clip.glyphs.len());
    let mut skipped = 0usize;
    for c in &clip.glyphs {
        let Some(src) = source_layer(&clip, &c.glyph, same) else {
            skipped = skipped.saturating_add(1);
            continue;
        };
        if src.shapes.iter().any(|sh| matches!(sh, Shape::Component(comp) if comp.glyph == glyph)) {
            return Err(p.bad(format!("`{}` holds a component of `{glyph}`, which cannot be pasted into `{glyph}` itself", c.glyph.name)));
        }
        let mut part = Layer::new(master_id.as_str(), src.width);
        part.shapes = src.shapes.iter().filter(|sh| is_outline(sh)).cloned().collect();
        skipped = skipped.saturating_add(src.shapes.len().saturating_sub(part.shapes.len()));
        if let Some(from) = clip.glyphs_version {
            glyphcraft_io_glyphs::keep_layer_mask_modes(&mut part, from, paste_scale::mask_version(font));
        }
        if let Some(scale) = &scale {
            let what = format!("glyph `{}`", c.glyph.name);
            scale.scaler.layer(&mut part, &what).map_err(|e| paste_scale::refused(&p, &e))?;
        }
        let advance = part.width;
        super::shared::shift_layer(&mut part, width).map_err(|e| p.bad(format!("`{}` cannot be placed: {e}", c.glyph.name)))?;
        added.extend(part.shapes);
        width += advance;
        if !width.is_finite() || width.abs() > MAX_COORDINATE {
            return Err(p.bad(format!("the advance width would leave the range ±{MAX_COORDINATE}")));
        }
        pasted.push(c.glyph.name.clone());
    }
    if pasted.is_empty() {
        return Err(p.bad("none of the copied glyphs has a layer to paste"));
    }

    let shape_count = added.len();
    t.layer = Some(layer_id.clone());
    s.edit("Paste After", |font| {
        t.edit_layer(font, |layer| {
            layer.shapes.extend(added);
            layer.width = width;
            Ok(())
        })?;
        // A pasted component may lead back to this glyph through other glyphs.
        let g = font.glyph(glyph).ok_or_else(|| EngineError::Internal(format!("glyph `{glyph}` vanished")))?;
        match font.outline_of(g, &master_id) {
            Err(e @ ModelError::ComponentCycle(_)) => Err(EngineError::BadParams { command: "edit.pasteAfter".into(), message: e.to_string() }),
            _ => Ok(()),
        }
    })?;

    t.shapes = (first_shape..first_shape + shape_count).collect();
    let mut out = json!({"pasted": pasted, "width": width, "selection": t.to_json()});
    if skipped > 0
        && let Some(o) = out.as_object_mut()
    {
        o.insert("skipped".into(), json!(skipped));
    }
    if let Some(scale) = &scale {
        scale.report(&mut out);
    }
    Ok(out)
}

// ── Compare Layers ──────────────────────────────────────────────────────────────────────────────

fn compare_layers(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("font.compareLayers", p)?;
    let a = LayerRef::read(&p, "layerA", "nameA")?;
    let b = LayerRef::read(&p, "layerB", "nameB")?;
    let tolerance = p.opt_f64("tolerance")?.unwrap_or(0.0);
    if !tolerance.is_finite() || !(0.0..=MAX_COORDINATE).contains(&tolerance) {
        return Err(p.bad(format!("`tolerance` must be between 0 and {MAX_COORDINATE}")));
    }
    let font = s.font()?;
    let names = glyph_names(&p, font)?;

    let mut different = Vec::new();
    let mut missing = Vec::new();
    let mut details = Vec::new();
    let mut same = 0usize;
    for name in &names {
        let Some(g) = font.glyph(name) else { continue };
        let (Some(la), Some(lb)) = (a.find(font, g), b.find(font, g)) else {
            missing.push(name.clone());
            continue;
        };
        match layer_difference(la, lb, tolerance) {
            None => same += 1,
            Some(reason) => {
                if details.len() < MAX_DETAILS {
                    details.push(json!({"glyph": name, "reason": reason}));
                }
                different.push(name.clone());
            }
        }
    }
    if same == 0 && different.is_empty() && !names.is_empty() {
        return Err(p.bad(format!("no glyph has both layer `{}` and layer `{}`", a.text(), b.text())));
    }
    let mut out = json!({"different": different, "same": same, "missing": missing, "details": details});
    if let (Some(first), Some(o)) = (different.first(), out.as_object_mut()) {
        o.insert("first".into(), json!(first));
    }
    Ok(out)
}

/// The first way `b` differs from `a` beyond `tol`, in words; `None` when they match.
fn layer_difference(a: &Layer, b: &Layer, tol: f64) -> Option<String> {
    let far = |x: f64, y: f64| (x - y).abs() > tol;
    if far(a.width, b.width) {
        return Some(format!("advance width {} against {}", a.width, b.width));
    }
    let sa: Vec<&Shape> = a.shapes.iter().filter(|s| is_outline(s)).collect();
    let sb: Vec<&Shape> = b.shapes.iter().filter(|s| is_outline(s)).collect();
    if sa.len() != sb.len() {
        return Some(format!("{} {shapes} against {}", sa.len(), sb.len(), shapes = glyphcraft_model::noun(sa.len(), "shape", "shapes")));
    }
    for (i, (x, y)) in sa.iter().zip(&sb).enumerate() {
        match (x, y) {
            (Shape::Path(pa), Shape::Path(pb)) => {
                if pa.closed != pb.closed {
                    return Some(format!("path {i} is open in one layer and closed in the other"));
                }
                if pa.nodes.len() != pb.nodes.len() {
                    return Some(format!(
                        "path {i} has {} {nodes} against {}",
                        pa.nodes.len(),
                        pb.nodes.len(),
                        nodes = glyphcraft_model::noun(pa.nodes.len(), "node", "nodes")
                    ));
                }
                for (j, (na, nb)) in pa.indices_from_start().zip(pa.from_start().zip(pb.from_start())) {
                    if na.kind != nb.kind {
                        return Some(format!("node {j} of path {i} is of another kind"));
                    }
                    if far(na.x, nb.x) || far(na.y, nb.y) {
                        return Some(format!("node {j} of path {i} is at ({}, {}) against ({}, {})", na.x, na.y, nb.x, nb.y));
                    }
                }
            }
            (Shape::Component(ca), Shape::Component(cb)) => {
                if ca.glyph != cb.glyph {
                    return Some(format!("component {i} is `{}` against `{}`", ca.glyph, cb.glyph));
                }
                let (ma, mb) = (ca.transform.affine().as_coeffs(), cb.transform.affine().as_coeffs());
                let linear_differs = ma.iter().zip(&mb).take(4).any(|(u, v)| (u - v).abs() > LINEAR_EPSILON);
                let offset_differs = ma.iter().zip(&mb).skip(4).any(|(u, v)| far(*u, *v));
                if linear_differs || offset_differs {
                    return Some(format!("component {i} (`{}`) is placed differently", ca.glyph));
                }
            }
            _ => return Some(format!("shape {i} is a path in one layer and a component in the other")),
        }
    }
    None
}
