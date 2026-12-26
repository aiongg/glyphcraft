//! The font as its styles come out, for what shows the finished font rather than the drawings.
//!
//! Row: `glyph.setSourceActive`.
//!
//! A drawing that is left out of the interpolation is not in a style that stands at its place: that has what the other
//! drawings give there. The document keeps the drawing, and whoever draws in it sees it. A view that stands for the finished
//! font reads [`finished`] at a master instead, for the outline and for the width alike. Between the masters it asks the
//! document as ever ([`crate::interp_cache::InterpCache::location_drawings`]), which leaves these drawings out itself.

use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_interp::sources::{left_out, set_inactive};
use glyphcraft_model::alternates::normal_layer;
use glyphcraft_model::{Font, Glyph, GlyphTable, Layer};

use crate::interp_cache::{InterpCache, unblended};

/// Most glyphs drawn in one go.
const BATCH: usize = 400;

/// `font` with every master drawing that is left out as a style at that place has it. The layers keep their ids and stay left
/// out, so nothing is interpolated from them. A drawing stays as it is where the others do not blend; color layers always do.
/// `None` when that changes nothing.
pub fn finished(font: &Arc<Font>) -> Option<Arc<Font>> {
    // Without axes no style stands between the masters, and each has its own drawing.
    if font.axes.is_empty() {
        return None;
    }
    let mut out: HashMap<&str, Vec<String>> = HashMap::new();
    for glyph in font.glyphs.iter() {
        let layers = left_out(font, glyph);
        for master in font.masters.iter().filter(|_| !layers.is_empty()) {
            if normal_layer(glyph, &master.id).is_some_and(|layer| layers.contains(&layer.id.as_str())) {
                out.entry(&master.id).or_default().push(glyph.name.clone());
            }
        }
    }
    let mut drawn: HashMap<String, Glyph> = HashMap::new();
    let mut blends = InterpCache::new();
    for master in font.masters.iter() {
        let place: Vec<f64> = (0..font.axes.len()).map(|i| master.location.design(&font.axes, i)).collect();
        for names in out.get(master.id.as_str()).into_iter().flat_map(|names| names.chunks(BATCH)) {
            let Ok(view) = blends.location_drawings(font, 0, &place, names) else { continue };
            let Some(there) = view.masters.first() else { continue };
            for name in names {
                if unblended(font, Some(&*view), &name.as_str().into()).is_some() {
                    continue;
                }
                let Some(new) = view.glyph(name).and_then(|glyph| glyph.layer(&there.id)) else { continue };
                let Some(glyph) = font.glyph(name) else { continue };
                let own = drawn.entry(name.clone()).or_insert_with(|| Glyph::clone(glyph));
                let id = normal_layer(glyph, &master.id).map(|layer| layer.id.as_str());
                if let Some(layer) = own.layers.iter_mut().find(|layer| Some(layer.id.as_str()) == id) {
                    redraw(layer, new.clone());
                }
            }
        }
    }
    if drawn.is_empty() {
        return None;
    }
    let glyphs = font.glyphs.iter().map(|glyph| drawn.remove(&glyph.name).map_or_else(|| Arc::clone(glyph), Arc::new)).collect();
    Some(Arc::new(Font { glyphs: GlyphTable::from_glyphs(glyphs), ..Font::clone(font) }))
}

/// Puts the drawing `new` into `layer`, which stays the layer it is, left out like before.
fn redraw(layer: &mut Layer, new: Layer) {
    let old = std::mem::replace(layer, new);
    (layer.id, layer.master) = (old.id, old.master);
    let (now, was) = (&mut *layer.info, &*old.info);
    now.name.clone_from(&was.name);
    now.attrs.clone_from(&was.attrs);
    set_inactive(layer, true);
}
