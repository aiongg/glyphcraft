//! The width a new glyph or layer gets ([`glyphcraft_components::undrawn`]). New Glyph, Add Glyphs, Generate, pasted and
//! imported glyphs and the master layers that drawing commands add all take their width from here.
//!
//! Colour layers carry their master layer's width (`color.layers.widthFollowsMaster`):
//! [`color_layers_follow_master`] runs inside every edit.

use std::sync::Arc;

pub use glyphcraft_components::undrawn::{
    BUILT_IN_LAYER_WIDTH, CJK_SCRIPTS, DEFAULT_LAYER_WIDTH, is_cjk, new_glyph_layers, new_layer_width, new_width_unless_cjk,
};
use glyphcraft_model::Font;
use glyphcraft_model::guide_follow::follow_width;

/// Gives the colour layers of every glyph `next` changed the width of their master layer, where
/// that master layer's width differs from `before`'s. Called by [`crate::Session::edit`] on the
/// edited copy, so the colour layers move in the same undo step as the master layer. Glyphs the
/// edit did not touch are not looked into, and only glyphs with a colour layer to change are
/// copied.
pub fn color_layers_follow_master(next: &mut Font, before: &Font) {
    let (new, old) = (next.glyphs.as_arcs(), before.glyphs.as_arcs());
    if std::ptr::eq(new, old) {
        return;
    }
    let changed: Vec<usize> = new
        .iter()
        .enumerate()
        .filter(|(i, g)| {
            let was = match old.get(*i) {
                Some(b) if Arc::ptr_eq(b, g) => return false,
                Some(b) if b.name == g.name => Some(b),
                _ => before.glyph(&g.name),
            };
            let Some(was) = was.filter(|b| !Arc::ptr_eq(b, g)) else { return false };
            g.layers.iter().any(|l| {
                !l.is_master_layer()
                    && glyphcraft_color::layers::kind(l).is_some()
                    && g.layer(&l.master).is_some_and(|m| m.width != l.width && was.layer(&m.id).is_some_and(|b| b.width != m.width))
            })
        })
        .map(|(i, _)| i)
        .collect();
    for i in changed {
        let Some(mut g) = next.glyphs.get_mut_at(i) else { continue };
        let widths: Vec<(String, f64)> = g.layers.iter().filter(|l| l.is_master_layer()).map(|l| (l.id.clone(), l.width)).collect();
        for layer in g.layers.iter_mut().filter(|l| !l.is_master_layer() && glyphcraft_color::layers::kind(l).is_some()) {
            if let Some((_, width)) = widths.iter().find(|(id, _)| *id == layer.master) {
                let before = layer.width;
                layer.width = *width;
                follow_width(layer, before);
            }
        }
    }
}

#[cfg(test)]
mod measure {
    use std::time::Instant;

    use glyphcraft_model::Font;

    use super::color_layers_follow_master;

    #[test]
    #[ignore = "measure: the cost of the color-layer hook on a one-glyph edit of a large source"]
    fn color_layer_hook_cost_on_one_glyph_edit() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/inter/src/Inter-Roman.glyphspackage");
        let Ok((font, _)) = crate::io::open(&path, None) else { return };
        let name = font.glyphs.iter().find(|g| g.name == "A").map(|g| g.name.clone()).unwrap_or_default();
        const RUNS: u32 = 200;
        let mut total = std::time::Duration::ZERO;
        for _ in 0..RUNS {
            let mut next = Font::clone(&font);
            if let Some(mut g) = next.glyphs.get_mut(&name)
                && let Some(l) = g.layers.first_mut()
            {
                l.width += 1.0;
            }
            let t = Instant::now();
            color_layers_follow_master(&mut next, &font);
            total += t.elapsed();
        }
        eprintln!("{} glyphs: {:?} per edit", font.glyphs.len(), total / RUNS);
    }
}
