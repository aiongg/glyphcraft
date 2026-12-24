//! Composites a font file places otherwise than automatic alignment would
//! (`open.alignsCompositeMetrics`).
//!
//! Opening a file moves nothing. A composite alignment agrees with follows its bases from then on.
//! On a layer it would change, the components are aligned horizontally only where that keeps the
//! layer as drawn (an accent at a height of its own still follows the width of its letter), and
//! not at all elsewhere. A UFO has said nothing of that, so the layer notes what was worked out
//! ([`PLACED`]) and a save leaves it out ([`as_stated`]) while the components and the width are the
//! file's, or while reading the new file would work out the same. The user setting that switches
//! alignment off for imported files is left out too ([`SWITCHED_OFF`]).

use std::sync::Arc;

use glyphcraft_compile::extras::glyph_set_checksum;
use glyphcraft_components::align::align_layer_cached;
use glyphcraft_components::{AnchorCache, ComponentsError};
use glyphcraft_model::plist::{Array, Str, Value};
use glyphcraft_model::{Alignment, Family, Font, Glyph, Layer, Shape, SourceFormat, is_ufo_family};

/// In a layer's UFO records: a checksum of the layer as opened ([`placement`]), then the indices of
/// the shapes whose alignment opening worked out.
const PLACED: &str = "placedByFile";

/// In the font's UFO records: its Disable Automatic Alignment option comes from the user setting.
const SWITCHED_OFF: &str = "alignmentOffBySetting";

/// A position or width less than this far from the aligned one agrees with it: files round.
const ROUNDING: f64 = 0.5;

/// The same for a transform's scale and skew.
const SAME_SCALE: f64 = 1e-3;

/// `font`, just read from a UFO, a designspace or a compiled font, with alignment limited or
/// turned off on the layers it would change. With `off` (the user setting Disable Automatic Alignment for Imported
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
    let mut found: Vec<(usize, Vec<(usize, Alignment)>)> = Vec::new();
    for (i, g) in font.glyphs.as_arcs().iter().enumerate() {
        let layers: Vec<(usize, Alignment)> =
            g.layers.iter().enumerate().filter_map(|(k, l)| worked_out(&font, g, l, &mut cache).map(|a| (k, a))).collect();
        if !layers.is_empty() {
            found.push((i, layers));
        }
    }
    let count = found.len();
    for (i, layers) in found {
        let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
        for (k, alignment) in layers {
            if let Some(l) = g.layers.get_mut(k) {
                let shapes = limit(l, alignment);
                if ufo {
                    note(l, &shapes);
                }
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

/// The alignment that keeps `layer` as drawn, for its components that follow the usual rules;
/// `None` when those rules change nothing.
fn worked_out(font: &Font, glyph: &Glyph, layer: &Layer, cache: &mut AnchorCache) -> Option<Alignment> {
    let usual = |s: &Shape| matches!(s, Shape::Component(c) if c.info.alignment == Alignment::Default);
    if !layer.shapes.iter().any(usual) || !would_change(font, glyph, layer, cache) {
        return None;
    }
    let mut level = layer.clone();
    limit(&mut level, Alignment::Horizontal);
    Some(if would_change(font, glyph, &level, cache) { Alignment::Disabled } else { Alignment::Horizontal })
}

/// Whether alignment moves a component of `layer` or changes its width. A layer it cannot lay out
/// for what the font lacks (a base glyph, a layer of one) is left alone, as edits leave it.
fn would_change(font: &Font, glyph: &Glyph, layer: &Layer, cache: &mut AnchorCache) -> bool {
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

/// Gives the components of `layer` that follow the usual rules `alignment`; returns their indices.
fn limit(layer: &mut Layer, alignment: Alignment) -> Vec<usize> {
    let mut out = Vec::new();
    for (i, s) in layer.shapes.iter_mut().enumerate() {
        if let Shape::Component(c) = s
            && c.info.alignment == Alignment::Default
        {
            c.info.alignment = alignment;
            out.push(i);
        }
    }
    out
}

fn note(layer: &mut Layer, shapes: &[usize]) {
    let texts = std::iter::once(placement(layer)).chain(shapes.iter().map(usize::to_string));
    let items = texts.map(|t| Value::String(Str::new(t))).collect();
    layer.extra.insert(Family::Ufo, PLACED, Value::Array(Array { items, ..Array::default() }));
}

/// A checksum of the layer's width and of where its components are and how they are aligned. Their
/// glyphs are not in it: a renamed base moves nothing.
fn placement(layer: &Layer) -> String {
    let mut parts = vec![format!("{:?}", layer.width)];
    for (i, s) in layer.shapes.iter().enumerate() {
        if let Shape::Component(c) = s {
            parts.push(format!("{i} {:?} {:?}", c.affine().as_coeffs(), c.info.alignment));
        }
    }
    glyph_set_checksum(&parts)
}

/// `layer` as its UFO states it: with the usual rules for the shapes whose alignment opening
/// worked out, when that is still what the file says or what reading it again would give.
fn stated(font: &Font, glyph: &Glyph, layer: &Layer, cache: &mut AnchorCache) -> Option<Layer> {
    let note = layer.extra.get(Family::Ufo, PLACED).and_then(Value::as_array)?;
    let mut texts = note.items.iter().filter_map(Value::as_str);
    let as_opened = texts.next()? == placement(layer);
    let mut out = layer.clone();
    for i in texts.filter_map(|t| t.parse::<usize>().ok()) {
        if let Some(Shape::Component(c)) = out.shapes.get_mut(i)
            && c.info.alignment != Alignment::Default
        {
            c.info.alignment = Alignment::Default;
            c.info.tidy();
        }
    }
    if !as_opened {
        let mut again = out.clone();
        limit(&mut again, worked_out(font, glyph, &out, cache)?);
        if again.shapes != layer.shapes {
            return None;
        }
    }
    Some(out)
}

/// `font` as its UFO states it: without the alignment that opening worked out. `None` when there
/// is nothing of the kind.
pub(crate) fn as_stated(font: &Font) -> Option<Font> {
    let switched = font.info.settings.disables_automatic_alignment == Some(true) && font.extra.get(Family::Ufo, SWITCHED_OFF).is_some();
    let mut out = font.clone();
    if switched {
        Arc::make_mut(&mut out.info).settings.disables_automatic_alignment = None;
    }
    let mut cache = AnchorCache::new();
    let mut found: Vec<(usize, usize, Layer)> = Vec::new();
    for (i, g) in out.glyphs.as_arcs().iter().enumerate() {
        found.extend(g.layers.iter().enumerate().filter_map(|(k, l)| stated(&out, g, l, &mut cache).map(|l| (i, k, l))));
    }
    if !switched && found.is_empty() {
        return None;
    }
    for (i, k, layer) in found {
        if let Some(mut g) = out.glyphs.get_mut_at(i)
            && let Some(slot) = g.layers.get_mut(k)
        {
            *slot = layer;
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
