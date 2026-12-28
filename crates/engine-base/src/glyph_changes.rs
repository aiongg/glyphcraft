//! The glyphs that differ between two fonts: those that somebody changed, and those that only follow them.
//!
//! A composite is aligned again when its base changes, and a linked metric takes its key's value again ([`crate::link_follow`]).
//! Such a glyph differs from the last save although nobody touched it. To tell, the glyphs that can follow are put back as they
//! were, and the engine has them follow the rest once more: what comes out as it is now only follows. A glyph for which that
//! does not tell counts as changed.

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_engine_core::clock::same_but_last_change;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, GlyphTable, MAX_COMPONENT_DEPTH, Shape};
use glyphcraft_spacing::keys::{Scope, parse_stored};
use glyphcraft_spacing::{Field, SyncCache};

/// Names of glyphs, in the order of their font.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlyphChanges {
    /// New glyphs, and those somebody changed.
    pub changed: Vec<String>,
    pub deleted: Vec<String>,
    /// Glyphs that differ only because one they are made of or linked to does.
    pub following: Vec<String>,
}

/// What of `new` differs from `old`, apart from the times of the last change. `data` is the glyph data of `new`.
pub fn glyph_changes(old: &Arc<Font>, new: &Arc<Font>, data: &GlyphData) -> GlyphChanges {
    let differs = |glyph: &Arc<Glyph>| old.glyph(&glyph.name).is_none_or(|was| !Arc::ptr_eq(was, glyph) && !same_but_last_change(was, glyph));
    let differing: Vec<&Arc<Glyph>> = new.glyphs.iter().filter(|glyph| differs(glyph)).collect();
    let deleted: Vec<String> = old.glyphs.iter().filter(|glyph| new.glyph(&glyph.name).is_none()).map(|glyph| glyph.name.clone()).collect();
    let moved: HashSet<&str> = differing.iter().map(|glyph| glyph.name.as_str()).chain(deleted.iter().map(String::as_str)).collect();
    let can_follow = |glyph: &Glyph| old.glyph(&glyph.name).is_some() && bases(new, glyph).iter().any(|base| moved.contains(base.as_str()));
    let mut following: HashSet<&str> = differing.iter().filter(|glyph| can_follow(glyph)).map(|glyph| glyph.name.as_str()).collect();
    // Each round finds the changed glyphs whose bases are settled: as many rounds as glyphs can be made of one another.
    for round in 0..=MAX_COMPONENT_DEPTH {
        if following.is_empty() {
            break;
        }
        let again = follow_again(old, new, &following, data);
        let as_now =
            |name: &str| again.as_ref().and_then(|font| font.glyph(name)).zip(new.glyph(name)).is_some_and(|(a, b)| same_but_last_change(a, b));
        let left: HashSet<&str> = following.iter().copied().filter(|name| !as_now(name)).collect();
        if left.is_empty() {
            break;
        }
        // One that is made of another in question may be right once that one is.
        let settled =
            |name: &str| new.glyph(name).is_some_and(|glyph| !bases(new, glyph).iter().any(|base| base != name && left.contains(base.as_str())));
        let changed: HashSet<&str> = left.iter().copied().filter(|name| round < MAX_COMPONENT_DEPTH && settled(name)).collect();
        let changed = if changed.is_empty() { left } else { changed };
        following.retain(|name| !changed.contains(name));
    }
    let (following, changed): (Vec<_>, Vec<_>) =
        differing.into_iter().map(|glyph| glyph.name.clone()).partition(|name| following.contains(name.as_str()));
    GlyphChanges { changed, deleted, following }
}

/// `new` with the glyphs `put_back` as they were in `old`, and what follows the rest following it.
fn follow_again(old: &Arc<Font>, new: &Arc<Font>, put_back: &HashSet<&str>, data: &GlyphData) -> Option<Font> {
    let mut trial = Font::clone(new);
    let was = |glyph: &Arc<Glyph>| old.glyph(&glyph.name).filter(|_| put_back.contains(glyph.name.as_str())).unwrap_or(glyph).clone();
    trial.glyphs = GlyphTable::from_glyphs(new.glyphs.iter().map(was).collect());
    let trial = crate::followed(old, &trial, data).ok()?;
    crate::link_follow::followed(&mut SyncCache::default(), old, trial, data, (0, &HashSet::new())).ok()
}

/// The glyphs `glyph` is made of or takes metrics from.
fn bases(font: &Font, glyph: &Glyph) -> HashSet<String> {
    let mut out = HashSet::new();
    for shape in glyph.layers.iter().flat_map(|layer| &layer.shapes) {
        if let Shape::Component(part) = shape {
            out.insert(part.glyph.clone());
        }
    }
    let keys = glyph.layers.iter().map(|layer| (Scope::Local, &layer.info.metrics_keys)).chain([(Scope::Glyph, &glyph.info.metrics_keys)]);
    for (scope, keys) in keys {
        for field in Field::ALL {
            let key = field.key_in(keys).and_then(|text| parse_stored(text, scope, field, |name| font.glyph(name).is_some()).ok());
            out.extend(key.as_ref().and_then(|key| key.glyph()).map(str::to_string));
        }
    }
    out
}
