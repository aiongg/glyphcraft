//! What is built on a drawing that a finished font has otherwise than the document.
//!
//! Row: `glyph.setSourceActive`.
//!
//! A master layer can be left out of the interpolation, or be missing. A finished font then has what the other layers of the
//! glyph give at that master. Everything that follows the glyph has to follow that drawing, not the stored one: the places and
//! widths of automatic alignment ([`glyphcraft_components::followers`]), and the metrics with a key. [`followed`] is that one
//! rule, for every font that is made of a document and every view that shows one:
//! - A metric with a key follows where the stored value was that of the key ([`in_sync_with`]). One that was typed or drawn
//!   otherwise stays, and so does one whose key had no value, because the glyph it names has no layer at that master.
//! - A key and an aligned composite can read each other's glyphs, so the keys are set in the order Update Metrics uses, and
//!   the composites are placed again after each batch.
//! - A layer that is left out itself is drawn from the others of its glyph, so nothing is set in it. When those others
//!   follow, the caller draws it anew and asks again.
//! - A locked glyph or layer stays, and so does a master that takes its metrics from another one.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_components::followers::{Followers, LayerSet, holds};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::sources::is_inactive;
use glyphcraft_model::{Font, Glyph, GlyphTable, Layer, Shape};

use crate::sync::lookups;
use crate::{
    Field, LayerAt, Slot, derived_field, effective_key, evaluate_with, glyph_metric, in_sync_with, metrics_source, set, update_batches_with,
};

/// The glyphs that read another one, by its name: those with a component of it, and those with a metrics key that names it.
pub struct Readers(HashMap<String, Vec<usize>>);

impl Readers {
    pub fn of(font: &Font) -> Self {
        let mut readers: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, glyph) in font.glyphs.iter().enumerate() {
            let mut names: HashSet<String> = HashSet::new();
            for shape in glyph.layers.iter().flat_map(|l| &l.shapes) {
                if let Shape::Component(c) = shape
                    && !names.contains(&c.glyph)
                {
                    names.insert(c.glyph.clone());
                }
            }
            lookups(font, glyph, &mut names);
            names.remove(&glyph.name);
            for name in names {
                readers.entry(name).or_default().push(i);
            }
        }
        Self(readers)
    }

    /// Whether another glyph reads the glyph `name`.
    pub fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    /// The places of the glyphs that read one of `names`, directly or through others, in ascending order.
    fn reached(&self, font: &Font, names: &[String]) -> Vec<usize> {
        let mut found: HashSet<usize> = HashSet::new();
        let mut open: Vec<&str> = names.iter().map(String::as_str).collect();
        while let Some(name) = open.pop() {
            for &i in self.0.get(name).map_or(&[][..], Vec::as_slice) {
                if found.insert(i)
                    && let Some(glyph) = font.glyphs.as_arcs().get(i)
                {
                    open.push(&glyph.name);
                }
            }
        }
        let mut found: Vec<usize> = found.into_iter().collect();
        found.sort_unstable();
        found
    }
}

/// The layers of `filled` that are drawn otherwise than in `from`, where they are left out or missing.
fn drawn_layers(from: &Font, filled: &Font) -> LayerSet {
    let mut out = LayerSet::new();
    for (i, (was, now)) in from.glyphs.iter().zip(filled.glyphs.iter()).enumerate() {
        if Arc::ptr_eq(was, now) {
            continue;
        }
        let drawn = |layer: &&Layer| was.layers.iter().find(|l| l.id == layer.id).is_none_or(|old| is_inactive(old) && old != *layer);
        let ids: HashSet<String> = now.layers.iter().filter(drawn).map(|l| l.id.clone()).collect();
        if !ids.is_empty() {
            out.insert(i, ids);
        }
    }
    out
}

/// `stored` with what follows the drawings that `filled` has in place of those left out or missing; `None` when nothing
/// follows. `filled` is `from` with these drawings, its glyphs in the same order; `from` is `stored`, or what an earlier call
/// gave. The drawings themselves are not in the result: it interpolates as `stored` does. `data` is the document's glyph data.
pub fn followed(stored: &Font, from: &Font, filled: Font, readers: &Readers, data: &GlyphData, interp: Option<&dyn LayerAt>) -> Option<Font> {
    let drawn = drawn_layers(from, &filled);
    let names: Vec<String> = drawn.keys().filter_map(|i| filled.glyphs.as_arcs().get(*i)).map(|g| g.name.clone()).collect();
    if names.is_empty() {
        return None;
    }
    let mut font = filled;
    let mut followers = Followers::new(stored, data, &drawn);
    followers.place(&mut font, &names);
    let slots = keyed(stored, &font, &drawn, &readers.reached(&font, &names), data, interp);
    if !slots.is_empty() {
        for batch in update_batches_with(&font, data, &slots, interp) {
            let mut changed = Vec::new();
            for slot in batch {
                let Ok(Some(step)) = set::step(&font, data, interp, &slot) else { continue };
                if (step.value, step.actual) == before(stored, data, interp, &slot).unwrap_or((f64::NAN, f64::NAN)) {
                    continue;
                }
                if step.take(&mut font, &slot).is_ok()
                    && let Some(i) = font.glyphs.position(&slot.glyph)
                {
                    followers.note(i, &slot.layer);
                    changed.push(slot.glyph);
                }
            }
            if !changed.is_empty() {
                followers.place(&mut font, &changed);
            }
        }
    }
    let changed = followers.changed();
    let mut glyphs: Vec<Arc<Glyph>> = Vec::with_capacity(stored.glyphs.len());
    let mut any = false;
    for (i, (own, was)) in stored.glyphs.iter().zip(from.glyphs.iter()).enumerate() {
        let now = font.glyphs.as_arcs().get(i).filter(|_| changed.contains(&i) || !Arc::ptr_eq(own, was));
        let new = now.and_then(|now| with_layers(own, now, |id| holds(&drawn, i, id)));
        any |= new.is_some();
        glyphs.push(new.map_or_else(|| Arc::clone(own), Arc::new));
    }
    any.then(|| Font { glyphs: GlyphTable::from_glyphs(glyphs), ..stored.clone() })
}

/// `own` with each of its layers as `now` has it, but for those `drawn` holds for; `None` when they are the same.
fn with_layers(own: &Glyph, now: &Glyph, drawn: impl Fn(&str) -> bool) -> Option<Glyph> {
    let mut out: Option<Glyph> = None;
    for (k, layer) in own.layers.iter().enumerate() {
        let Some(new) = now.layers.iter().find(|l| l.id == layer.id).filter(|l| *l != layer && !drawn(&l.id)) else { continue };
        if let Some(slot) = out.get_or_insert_with(|| own.clone()).layers.get_mut(k) {
            *slot = new.clone();
        }
    }
    out
}

/// The value of the key of `slot` in `font` and the metric it stands for.
fn before(font: &Font, data: &GlyphData, interp: Option<&dyn LayerAt>, slot: &Slot) -> Option<(f64, f64)> {
    let glyph = font.glyph(&slot.glyph)?;
    let layer = glyph.layers.iter().find(|l| l.id == slot.layer)?;
    let value = evaluate_with(font, data, interp, &slot.glyph, &slot.layer, slot.field).ok()??;
    Some((value, glyph_metric(font, glyph, layer, slot.field).ok()??))
}

/// The metrics with a key among the glyphs `reached`, at the masters of `drawn` and between the masters, whose stored value is
/// that of the key.
fn keyed(stored: &Font, font: &Font, drawn: &LayerSet, reached: &[usize], data: &GlyphData, interp: Option<&dyn LayerAt>) -> Vec<Slot> {
    let glyphs = font.glyphs.as_arcs();
    let layers = drawn.iter().filter_map(|(i, ids)| Some((glyphs.get(*i)?, ids)));
    let masters: HashSet<&str> = layers.flat_map(|(g, ids)| g.layers.iter().filter(|l| ids.contains(&l.id))).map(|l| l.master.as_str()).collect();
    let mut own: HashMap<&str, bool> = HashMap::new();
    let mut slots = Vec::new();
    for &i in reached {
        let Some(glyph) = stored.glyphs.as_arcs().get(i).filter(|g| !g.info.locked) else { continue };
        for layer in &glyph.layers {
            let looked_at = if layer.is_master_layer() { masters.contains(layer.master.as_str()) } else { !layer.info.attrs.is_empty() };
            if !looked_at || layer.is_held() || is_inactive(layer) || holds(drawn, i, &layer.id) {
                continue;
            }
            let fields = Field::ALL.into_iter().filter(|field| effective_key(glyph, layer, *field).is_some());
            for field in fields {
                let has_own = own
                    .entry(layer.master.as_str())
                    .or_insert_with(|| metrics_source(stored, &layer.master).is_some_and(|source| source.id == layer.master));
                if *has_own
                    && !derived_field(stored, data, glyph, layer, field)
                    && in_sync_with(stored, data, interp, glyph, layer, field) == Some(true)
                {
                    slots.push(Slot { glyph: glyph.name.clone(), layer: layer.id.clone(), field });
                }
            }
        }
    }
    slots
}
