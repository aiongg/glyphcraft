//! Linked metrics that follow what their metrics keys name.
//!
//! When a command ends, a metric with a key takes the key's value again if the command changed that value (`n` got
//! another sidebearing, and `h` holds `=n`), stored another key, or redrew a layer whose metric was in line with its key
//! (`=64` stays 64). The rest stays as it is: what a file brought out of line, and a side or a width an edit moved
//! without touching the key, which `spacing.listOutOfSyncMetrics` lists. So does everything while the units per em
//! change, since that scales the sides and the numbers in their keys alike. Locked glyphs keep their metrics, and so do the
//! layers whose metrics the command read from a file ([`Stated`]): the file's values stand, as when a font is opened.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_components::ComponentsError;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, Layer, MetricsKeys};
use glyphcraft_spacing::{Finding, MAX_CHAIN, Problem, Slot, SyncCache, effective_key, evaluate_with, measure};

use crate::cmd::metrics_keys::{KeyInterp, update_slots};

/// The glyphs and layers whose metrics a command read from a file, each with the number of its document.
pub(crate) type Stated = HashSet<(u64, String, String)>;

/// `new` with the linked metrics that follow what changed since `old` set to their keys' values, and the composites that
/// follow those aligned. `cache` is document `doc`'s; `data` its glyph data. The layers in `stated` keep theirs. Glyphs that don't follow are shared with `new`.
pub(crate) fn followed(
    cache: &mut SyncCache,
    old: &Arc<Font>,
    new: Font,
    data: &GlyphData,
    (doc, stated): (u64, &Stated),
) -> Result<Font, ComponentsError> {
    if old.units_per_em != new.units_per_em || !has_keys(&new) {
        return Ok(new);
    }
    let was = KeyInterp::default();
    cache.update_with(old, data, Some(&was));
    let stale: HashMap<Slot, (f64, f64)> = cache.all(old).filter_map(|f| values(f).map(|v| (slot(f), v))).collect();
    let mut font = Arc::new(new);
    let mut done: HashMap<Slot, f64> = HashMap::new();
    // A key reads the metric as it is, so each step of a chain of keys is a round of its own.
    for _ in 0..=MAX_CHAIN {
        cache.update_with(&font, data, Some(&KeyInterp::default()));
        // A slot set to a value once and still off has another key of its layer against it.
        let found: Vec<(Slot, f64)> = cache
            .all(&font)
            .filter_map(|f| values(f).map(|v| (slot(f), v)))
            .filter(|(slot, now)| done.get(slot) != Some(&now.0) && follows(old, &font, data, &was, slot, *now, stale.get(slot).copied()))
            .filter(|(slot, _)| stated.is_empty() || !stated.contains(&(doc, slot.glyph.clone(), slot.layer.clone())))
            .map(|(slot, (value, _))| (slot, value))
            .collect();
        let slots: Vec<Slot> = found.iter().map(|(slot, _)| slot.clone()).collect();
        if slots.is_empty() {
            break;
        }
        let mut next = Font::clone(&font);
        let mut moved = false;
        // A value the glyph cannot take (a width below zero) leaves the metric as it is; the scan goes on listing it.
        update_slots(&mut next, data, &slots, false, |_, result| moved |= matches!(result, Ok(Some(_))))?;
        if !moved {
            break;
        }
        done.extend(found);
        font = Arc::new(glyphcraft_components::expressions::follow_changes(&font, next, data)?);
    }
    Ok(Arc::unwrap_or_clone(font))
}

/// `restored`, a font with glyphs of `want` (the history's) put into `current`, with the linked metrics of those glyphs
/// set again where they were in line with their keys both in `want` and in `current`: the key's value may have changed
/// since `want`. What a step brought into line or out of it stays as the history has it.
pub(crate) fn kept_in_line(
    cache: &mut SyncCache,
    current: &Arc<Font>,
    want: &Arc<Font>,
    restored: Font,
    data: &GlyphData,
) -> Result<Font, ComponentsError> {
    if current.units_per_em != restored.units_per_em || !has_keys(&restored) {
        return Ok(restored);
    }
    let interp = KeyInterp::default();
    let mut out_of_line = |font: &Arc<Font>| -> HashSet<Slot> {
        cache.update_with(font, data, Some(&interp));
        cache.all(font).filter(|f| values(f).is_some()).map(|f| slot(&f)).collect()
    };
    let (mut off, before) = (out_of_line(current), out_of_line(want));
    off.extend(before);
    let touched: HashSet<String> = restored
        .glyphs
        .as_arcs()
        .iter()
        .filter(|g| !g.info.locked && current.glyph(&g.name).is_some_and(|c| !Arc::ptr_eq(c, g) && c != *g))
        .map(|g| g.name.clone())
        .collect();
    let mut font = Arc::new(restored);
    for _ in 0..=MAX_CHAIN {
        cache.update_with(&font, data, Some(&interp));
        let slots: Vec<Slot> =
            cache.all(&font).filter(|f| values(f).is_some()).map(|f| slot(&f)).filter(|s| touched.contains(&s.glyph) && !off.contains(s)).collect();
        if slots.is_empty() {
            break;
        }
        let mut next = Font::clone(&font);
        let mut moved = false;
        update_slots(&mut next, data, &slots, false, |_, result| moved |= matches!(result, Ok(Some(_))))?;
        if !moved {
            break;
        }
        font = Arc::new(next);
    }
    Ok(Arc::unwrap_or_clone(font))
}

fn has_keys(font: &Font) -> bool {
    let none = MetricsKeys::default();
    font.glyphs.iter().any(|g| g.info.metrics_keys != none || g.layers.iter().any(|l| l.info.metrics_keys != none))
}

fn slot(finding: &Finding) -> Slot {
    Slot { glyph: finding.glyph.clone(), layer: finding.layer.clone(), field: finding.field }
}

/// The key's value and the layer's metric, of a finding that is out of sync.
fn values(finding: &Finding) -> Option<(f64, f64)> {
    match finding.problem {
        Problem::OutOfSync { value, actual } => Some((value, actual)),
        Problem::Unlinked { .. } | Problem::Error(_) => None,
    }
}

/// Whether the change from `old` to `new` is one that `slot`, now out of sync with the value and the metric `now`, follows.
/// `stale` is what it had when it was out of sync in `old` as well.
fn follows(old: &Font, new: &Font, data: &GlyphData, interp: &KeyInterp, slot: &Slot, now: (f64, f64), stale: Option<(f64, f64)>) -> bool {
    if stale == Some(now) {
        return false;
    }
    // What came with a new glyph or layer is as whoever made it left it.
    let (Some((glyph, layer)), Some((was, was_layer))) = (find(new, slot), find(old, slot)) else { return false };
    if glyph.info.locked {
        return false;
    }
    let value = evaluate_with(old, data, Some(interp), &slot.glyph, &slot.layer, slot.field).ok().flatten();
    if value != Some(now.0) || effective_key(was, was_layer, slot.field) != effective_key(glyph, layer, slot.field) {
        return true;
    }
    stale.is_none() && size(old, was, was_layer) != size(new, glyph, layer)
}

fn find<'f>(font: &'f Font, slot: &Slot) -> Option<(&'f Glyph, &'f Layer)> {
    let glyph = font.glyph(&slot.glyph)?;
    Some((glyph, glyph.layers.iter().find(|l| l.id == slot.layer)?))
}

/// Width and height of the drawing, in thousandths of a unit: moving a drawing as a whole keeps both.
fn size(font: &Font, glyph: &Glyph, layer: &Layer) -> Option<(i64, i64)> {
    let bounds = measure::glyph_bounds(font, glyph, layer).ok().flatten()?;
    let thousandths = |v: f64| (v * 1000.0).round() as i64;
    Some((thousandths(bounds.x1 - bounds.x0), thousandths(bounds.y1 - bounds.y0)))
}
