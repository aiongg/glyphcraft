//! `keepComposites` of the spacing commands: letters that hold a shape of another one keep their drawing while that one
//! gets other sides.
//!
//! A left sidebearing moves the outline of its glyph. A component placed by hand stands at a stored position, so its shape
//! moves along, away from what is drawn beside it: the arch of an `h` leaves its stem when `n` gets more room. Moving the
//! component back by as much leaves the drawing as it was. A component aligned automatically is laid out anew instead, so
//! its drawing moves with its base, and so do the shapes made of a glyph that begins with it.

use std::collections::HashSet;

use glyphcraft_components::align::{aligned_components, kept_in_place};
use glyphcraft_components::propagate::AnchorCache;
use glyphcraft_model::{Font, Layer, MAX_COORDINATE, Shape, Transform};
use glyphcraft_spacing::{derives_metrics, layer_location};

use super::common::in_range;

/// Moves the components placed by hand that show `moved` on the layer `layer` back, after the outline of `moved` went `dx`
/// units to the right there.
pub(super) fn hold_parts(font: &mut Font, moved: &str, layer: &str, dx: f64) -> std::result::Result<(), String> {
    if dx == 0.0 {
        return Ok(());
    }
    for (name, layer, shapes) in placed_by_hand(font, moved, layer) {
        let mut glyph = font.glyph_mut(&name).map_err(|e| e.to_string())?;
        let Some(layer) = glyph.layers.iter_mut().find(|l| l.id == layer) else { continue };
        for shape in shapes {
            let Some(Shape::Component(part)) = layer.shapes.get_mut(shape) else { continue };
            // A scaled, flipped or turned component moves its shape by as much of the distance, in its own direction.
            let [across, up, ..] = part.affine().as_coeffs();
            let (x, y) = match &mut part.transform {
                Transform::Matrix([.., x, y]) => (x, y),
                Transform::Decomposed { pos, .. } => (&mut pos.0, &mut pos.1),
            };
            let (nx, ny) = (*x - across * dx, *y - up * dx);
            if !in_range(nx) || !in_range(ny) {
                return Err(format!("a component of glyph `{name}` would move beyond ±{MAX_COORDINATE}"));
            }
            (*x, *y) = (nx, ny);
        }
    }
    Ok(())
}

/// The components on `layer` that alignment leaves in their place and whose shape moves with the outline of `moved`, by glyph and place
/// among its shapes: those of `moved`, and those of a glyph that alignment lays out from it.
fn placed_by_hand(font: &Font, moved: &str, layer: &str) -> Vec<(String, String, Vec<usize>)> {
    // Master layers share their ids from glyph to glyph; an intermediate layer is another's by the place it stands at.
    let of = font.glyph(moved).and_then(|g| g.layers.iter().find(|l| l.id == layer)).filter(|l| !l.is_master_layer() && l.is_source_layer());
    let there = of.and_then(|of| layer_location(font, of));
    let stands_there = |l: &Layer| {
        of.is_some_and(|of| {
            !l.is_master_layer()
                && l.is_source_layer()
                && of.info.attrs.axis_rules == l.info.attrs.axis_rules
                && match &there {
                    Some(at) => layer_location(font, l).as_ref() == Some(at),
                    None => l.master == of.master && layer_location(font, l).is_none(),
                }
        })
    };
    let composites: Vec<_> = font
        .glyphs
        .iter()
        .filter_map(|glyph| Some((glyph, glyph.layers.iter().find(|l| l.id == layer || stands_there(l))?)))
        .filter(|(_, l)| l.shapes.iter().any(|s| matches!(s, Shape::Component(_))))
        .collect();
    let mut out = Vec::new();
    let mut cache = AnchorCache::new();
    let mut seen: HashSet<&str> = HashSet::from([moved]);
    let mut queue = vec![moved];
    while let Some(base) = queue.pop() {
        for (glyph, l) in &composites {
            let shows = |shape: &Shape| match shape {
                // One pinned to another master shows a drawing that did not move.
                Shape::Component(c) => c.glyph == base && c.info.master_id.as_deref().is_none_or(|id| id == layer),
                _ => false,
            };
            let uses: Vec<usize> = l.shapes.iter().enumerate().filter(|(_, s)| shows(s)).map(|(i, _)| i).collect();
            let Some(first) = uses.first() else { continue };
            if derives_metrics(font, l) {
                // It begins with its first component, so that one moves the whole.
                let leads = l.shapes.iter().position(|s| matches!(s, Shape::Component(_))) == Some(*first);
                if leads && seen.insert(glyph.name.as_str()) {
                    queue.push(glyph.name.as_str());
                }
            }
            // A layer that cannot be laid out keeps every place; only what is not aligned is known to be placed by hand.
            let kept = kept_in_place(font, glyph, l, &mut cache).unwrap_or_else(|_| {
                let aligned: HashSet<usize> = aligned_components(font, l).into_iter().map(|(i, _)| i).collect();
                (0..l.shapes.len()).filter(|i| !aligned.contains(i)).collect()
            });
            let free: Vec<usize> = uses.into_iter().filter(|i| kept.contains(i)).collect();
            if !free.is_empty() {
                out.push((glyph.name.clone(), l.id.clone(), free));
            }
        }
    }
    out
}
