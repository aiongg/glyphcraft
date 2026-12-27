//! Part of `cmd::bitmap_region`: what more than one area uses of it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::strike::{self, BitmapReference, StrikeGlyph};
use glyphcraft_model::{Font, Shape};

use super::bitmap_edit::{put_bitmaps, scaled_advance};

// ── Composite bitmaps ─────────────────────────────────────────────────────────────────────────

/// The components of `name` on the first master as bitmap references at `ppem`, and whether one is
/// scaled, turned or slanted, which pixels cannot follow; `None` when the glyph has none.
fn references_of(font: &Font, master: &str, name: &str, ppem: u16) -> Option<(Vec<BitmapReference>, bool)> {
    let layer = font.glyph(name)?.layer(master)?;
    let scale = f64::from(ppem) / f64::from(font.units_per_em.max(1));
    let limit = f64::from(strike::MAX_STRIKE_COORDINATE);
    let pixels = |v: f64| {
        let v = (v * scale).round();
        if v.is_finite() { v.clamp(-limit, limit) as i32 } else { 0 }
    };
    let mut out = Vec::new();
    let mut shaped = false;
    for shape in &layer.shapes {
        let Shape::Component(part) = shape else { continue };
        let [a, b, c, d, dx, dy] = part.transform.affine().as_coeffs();
        let near = |v: f64, to: f64| (v - to).abs() < 1e-9;
        shaped |= !(near(a, 1.0) && near(b, 0.0) && near(c, 0.0) && near(d, 1.0));
        out.push(BitmapReference { glyph: part.glyph.clone(), x: pixels(dx), y: pixels(dy) });
    }
    (!out.is_empty()).then_some((out, shaped))
}

/// Gives each of `names`, composites just built on the first master, a bitmap that refers to its
/// parts' bitmaps, in every strike that has all of them. A glyph with lit pixels of its own keeps
/// its bitmap. Returns what was left alone and why.
pub fn reference_composites(font: &mut Font, names: &[String]) -> Vec<String> {
    let mut warnings = Vec::new();
    if names.is_empty() || font.bitmap_strikes.is_empty() {
        return warnings;
    }
    let Ok(master) = font.default_master().map(|m| m.id.clone()) else { return warnings };
    let mut changes = Vec::new();
    for (index, strike) in font.bitmap_strikes.iter().enumerate() {
        let label = strike.label();
        let mut have: HashSet<&str> = strike.glyphs.iter().map(|g| g.glyph.as_str()).collect();
        let own: HashMap<&str, &StrikeGlyph> = strike.glyphs.iter().map(|g| (g.glyph.as_str(), g)).collect();
        let mut list = Vec::new();
        let mut pending: Vec<&String> = names.iter().collect();
        // A part may itself be a composite later in `names`: go round until nothing more is built.
        for _ in 0..=strike::MAX_BITMAP_REFERENCE_DEPTH {
            let before = pending.len();
            pending.retain(|name| {
                let Some((references, shaped)) = references_of(font, &master, name, strike.ppem) else { return false };
                if !references.iter().all(|r| have.contains(r.glyph.as_str())) {
                    return true;
                }
                if shaped {
                    warnings.push(format!("strike {label}: `{name}` has a scaled or turned component, so it gets no bitmap references"));
                    return false;
                }
                let old = own.get(name.as_str()).copied();
                if old.is_some_and(|g| g.data.iter().any(|&b| b != 0)) {
                    warnings.push(format!("strike {label}: `{name}` keeps its own pixels"));
                    return false;
                }
                let Ok(advance) = scaled_advance(font, name, strike.ppem) else { return false };
                let mut new = StrikeGlyph::empty(name.as_str(), advance);
                new.code = old.and_then(|g| g.code);
                new.references = references;
                have.insert(name.as_str());
                list.push(new);
                false
            });
            if pending.len() == before {
                break;
            }
        }
        if !list.is_empty() {
            changes.push((index, list));
        }
    }
    // A strike the references would break (a loop, too deep, too large) stays as it was.
    let mut next = font.clone();
    let strikes: Vec<usize> = changes.iter().map(|(i, _)| *i).collect();
    put_bitmaps(&mut next, changes);
    for i in strikes {
        let Some(new) = next.bitmap_strikes.get(i) else { continue };
        match new.check() {
            Ok(()) => {
                if let Some(slot) = Arc::make_mut(&mut font.bitmap_strikes).get_mut(i) {
                    *slot = new.clone();
                }
            }
            Err(e) => warnings.push(format!("strike {}: no bitmap references added: {e}", new.label())),
        }
    }
    warnings
}
