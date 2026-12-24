//! Composites a font file places otherwise than automatic alignment would
//! (`open.alignsCompositeMetrics`).
//!
//! Opening a file moves nothing. A composite alignment agrees with follows its bases from then on;
//! on a layer it would move or make wider, the components' alignment is turned off, so the layer
//! stays as drawn when its bases change. A UFO has said nothing of that, so the layer notes what
//! was worked out ([`PLACED`]) and a save leaves it out ([`as_stated`]) for as long as the
//! components and the width are the file's: reading the file again works it out again. Once they
//! are edited, the save writes the alignment with them. The user setting that switches alignment
//! off for imported files is treated the same way ([`SWITCHED_OFF`]).

use std::sync::Arc;

use glyphcraft_compile::extras::glyph_set_checksum;
use glyphcraft_components::align::align_layer_cached;
use glyphcraft_components::{AnchorCache, ComponentsError};
use glyphcraft_model::plist::{Array, Str, Value};
use glyphcraft_model::{Alignment, Family, Font, Glyph, Layer, Shape, SourceFormat, is_ufo_family};

/// In a layer's UFO records: a checksum of the placement as read ([`placement`]), then the indices
/// of the shapes whose alignment opening turned off.
const PLACED: &str = "placedByFile";

/// In the font's UFO records: its Disable Automatic Alignment option comes from the user setting.
const SWITCHED_OFF: &str = "alignmentOffBySetting";

/// A position or width less than this far from the aligned one agrees with it: files round.
const ROUNDING: f64 = 0.5;

/// The same for a transform's scale and skew.
const SAME_SCALE: f64 = 1e-3;

/// `font`, just read from a UFO, a designspace or a compiled font, with alignment turned off on the
/// layers it would change. With `off` (the user setting Disable Automatic Alignment for Imported
/// Files) the font's own option is switched on too, unless the file states it. Other formats state
/// their alignment, and a font whose own option is on has none. Also returns how many glyphs have
/// such a layer.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn keep(off: bool, mut font: Font) -> (Font, usize) {
    let ufo = is_ufo_family(font.source.format);
    let stated = font.info.settings.disables_automatic_alignment;
    if !(ufo || font.source.format == SourceFormat::Binary) || stated == Some(true) {
        return (font, 0);
    }
    let mut cache = AnchorCache::new();
    let mut found: Vec<(usize, Vec<usize>)> = Vec::new();
    for (i, g) in font.glyphs.as_arcs().iter().enumerate() {
        let layers: Vec<usize> = g.layers.iter().enumerate().filter(|(_, l)| would_change(&font, g, l, &mut cache)).map(|(k, _)| k).collect();
        if !layers.is_empty() {
            found.push((i, layers));
        }
    }
    let count = found.len();
    for (i, layers) in found {
        let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
        for k in layers {
            if let Some(l) = g.layers.get_mut(k) {
                turn_off(l, ufo);
            }
        }
    }
    // After the layers: with the option on, nothing is aligned that they could be compared with.
    // They keep their places when the user switches it off.
    if off && stated.is_none() {
        Arc::make_mut(&mut font.info).settings.disables_automatic_alignment = Some(true);
        if ufo {
            Arc::make_mut(&mut font.extra).insert(Family::Ufo, SWITCHED_OFF, Value::Bool(true));
        }
    }
    (font, count)
}

/// Whether alignment moves a component of `layer` or changes its width. A layer it cannot lay out
/// for what the font lacks (a base glyph, a layer of one) is left alone, as edits leave it.
fn would_change(font: &Font, glyph: &Glyph, layer: &Layer, cache: &mut AnchorCache) -> bool {
    if !layer.shapes.iter().any(|s| matches!(s, Shape::Component(c) if c.info.alignment == Alignment::Default)) {
        return false;
    }
    match align_layer_cached(font, glyph, layer, cache) {
        Ok(None) => false,
        Ok(Some(aligned)) => {
            let near = |a: f64, b: f64, by: f64| (a - b).abs() < by;
            !near(aligned.width, layer.width, ROUNDING)
                || aligned.shapes.iter().zip(&layer.shapes).any(|(a, b)| match (a, b) {
                    (Shape::Component(a), Shape::Component(b)) => {
                        let ([a, b, c, d, x, y], [e, f, g, h, z, w]) = (a.affine().as_coeffs(), b.affine().as_coeffs());
                        let scales = [(a, e), (b, f), (c, g), (d, h)];
                        !(scales.iter().all(|(p, q)| near(*p, *q, SAME_SCALE)) && near(x, z, ROUNDING) && near(y, w, ROUNDING))
                    }
                    _ => false,
                })
        }
        Err(
            ComponentsError::Cycle(_)
            | ComponentsError::TooDeep { .. }
            | ComponentsError::MissingGlyph(_)
            | ComponentsError::MissingLayer { .. }
            | ComponentsError::LimitExceeded { .. },
        ) => false,
        // An edit that reaches the layer would fail on it.
        Err(_) => true,
    }
}

fn turn_off(layer: &mut Layer, note: bool) {
    let mut items = vec![Value::String(Str::new(placement(layer)))];
    for (i, s) in layer.shapes.iter_mut().enumerate() {
        if let Shape::Component(c) = s
            && c.info.alignment == Alignment::Default
        {
            c.info.alignment = Alignment::Disabled;
            items.push(Value::String(Str::new(i.to_string())));
        }
    }
    if note {
        layer.extra.insert(Family::Ufo, PLACED, Value::Array(Array { items, ..Array::default() }));
    }
}

/// A checksum of the layer's width and of where its components are. Their glyphs are not in it: a
/// renamed base moves nothing.
fn placement(layer: &Layer) -> String {
    let mut parts = vec![format!("{:?}", layer.width)];
    for (i, s) in layer.shapes.iter().enumerate() {
        if let Shape::Component(c) = s {
            parts.push(format!("{i} {:?}", c.affine().as_coeffs()));
        }
    }
    glyph_set_checksum(&parts)
}

/// The shapes of `layer` whose alignment is off only because of how the file places them.
fn unstated(layer: &Layer) -> Vec<usize> {
    let Some(note) = layer.extra.get(Family::Ufo, PLACED).and_then(Value::as_array) else { return Vec::new() };
    let mut texts = note.items.iter().filter_map(Value::as_str);
    if texts.next() != Some(placement(layer).as_str()) {
        return Vec::new();
    }
    texts.filter_map(|t| t.parse().ok()).collect()
}

/// `font` as its UFO states it: without the alignment that opening worked out. `None` when there
/// is nothing of the kind.
pub(crate) fn as_stated(font: &Font) -> Option<Font> {
    let switched = font.info.settings.disables_automatic_alignment == Some(true) && font.extra.get(Family::Ufo, SWITCHED_OFF).is_some();
    let noted: Vec<usize> =
        font.glyphs.as_arcs().iter().enumerate().filter(|(_, g)| g.layers.iter().any(|l| !unstated(l).is_empty())).map(|(i, _)| i).collect();
    if !switched && noted.is_empty() {
        return None;
    }
    let mut out = font.clone();
    if switched {
        Arc::make_mut(&mut out.info).settings.disables_automatic_alignment = None;
    }
    for i in noted {
        let Some(mut g) = out.glyphs.get_mut_at(i) else { continue };
        for l in &mut g.layers {
            for k in unstated(l) {
                if let Some(Shape::Component(c)) = l.shapes.get_mut(k)
                    && c.info.alignment == Alignment::Disabled
                {
                    c.info.alignment = Alignment::Default;
                    c.info.tidy();
                }
            }
        }
    }
    Some(out)
}

/// The font's Disable Automatic Alignment option is now the user's own choice, which a save writes.
pub(crate) fn option_chosen(font: &mut Font) {
    if font.extra.get(Family::Ufo, SWITCHED_OFF).is_some() {
        Arc::make_mut(&mut font.extra).remove(Family::Ufo, SWITCHED_OFF);
    }
}

/// The alignment of `layer`'s components is now the user's own choice, which a save writes.
pub(crate) fn alignment_chosen(layer: &mut Layer) {
    layer.extra.remove(Family::Ufo, PLACED);
}

/// `font` as it compares with another reading of its file: as its UFO states it ([`as_stated`]),
/// without the notes, which hold only for the placement they were made of.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn comparable(font: &Font) -> Font {
    let mut out = as_stated(font).unwrap_or_else(|| font.clone());
    option_chosen(&mut out);
    let noted = |g: &Glyph| g.layers.iter().any(|l| l.extra.get(Family::Ufo, PLACED).is_some());
    let glyphs: Vec<usize> = out.glyphs.as_arcs().iter().enumerate().filter(|(_, g)| noted(g)).map(|(i, _)| i).collect();
    for i in glyphs {
        if let Some(mut g) = out.glyphs.get_mut_at(i) {
            g.layers.iter_mut().for_each(alignment_chosen);
        }
    }
    out
}
