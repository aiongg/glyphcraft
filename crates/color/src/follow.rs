//! The color drawings of one glyph across masters. They are matched part by part: the `k`-th
//! color drawing of one master belongs to the `k`-th of another, and shape `i` to shape `i`.
//!
//! - While editing ([`follow_edit`]): a part's colors go on to the other masters where the part
//!   had the same colors before, and a new drawing without colors takes them.
//! - For an export ([`settled`]): a drawing without colors takes them. One that can't, because
//!   its parts differ, is named and left out, so no letter is exported gray.

use std::borrow::Cow;

use glyphcraft_model::{Font, Glyph, Layer, Shape, ShapeAttrs, nib};

use crate::layers::{ColorLayerKind, export_kind};

/// The color drawings of `master` that interpolate, bottom first: their places among the layers.
fn drawings(glyph: &Glyph, master: &str) -> Vec<usize> {
    let vector = |l: &Layer| matches!(export_kind(l), Some(ColorLayerKind::Palette(_) | ColorLayerKind::FullColor));
    (glyph.layers.iter().enumerate())
        .filter(|(_, l)| l.master == master && l.info.attrs.coordinates.is_empty() && vector(l))
        .map(|(i, _)| i)
        .take(crate::MAX_COLOR_LAYERS)
        .collect()
}

fn attrs(shape: &Shape) -> Option<&ShapeAttrs> {
    match shape {
        Shape::Path(p) => Some(&p.info.attrs),
        Shape::Component(c) => Some(&c.info.attrs),
        Shape::Image(_) | Shape::Raw(_) => None,
    }
}

fn attrs_mut(shape: &mut Shape) -> Option<&mut ShapeAttrs> {
    match shape {
        Shape::Path(p) => Some(&mut p.info.attrs),
        Shape::Component(c) => Some(&mut c.info.attrs),
        Shape::Image(_) | Shape::Raw(_) => None,
    }
}

/// The part of `attrs` that colors a shape.
fn colors(a: &ShapeAttrs) -> ShapeAttrs {
    let mut out = ShapeAttrs {
        fill: a.fill,
        fill_color: a.fill_color,
        gradient: a.gradient.clone(),
        stroke_color: a.stroke_color,
        stroke_width: a.stroke_width.clone(),
        stroke_height: a.stroke_height.clone(),
        stroke_pos: a.stroke_pos.clone(),
        line_cap_start: a.line_cap_start,
        line_cap_end: a.line_cap_end,
        line_join: a.line_join,
        ..ShapeAttrs::default()
    };
    nib::set(&mut out, nib::stored(a));
    out
}

fn put(to: &mut ShapeAttrs, from: &ShapeAttrs) {
    to.fill = from.fill;
    to.fill_color = from.fill_color;
    to.gradient = from.gradient.clone();
    to.stroke_color = from.stroke_color;
    to.stroke_width = from.stroke_width.clone();
    to.stroke_height = from.stroke_height.clone();
    to.stroke_pos = from.stroke_pos.clone();
    to.line_cap_start = from.line_cap_start;
    to.line_cap_end = from.line_cap_end;
    to.line_join = from.line_join;
    nib::set(to, nib::stored(from));
}

/// Whether nothing gives this shape a color: it is drawn gray.
fn bare(a: &ShapeAttrs) -> bool {
    a.fill_color.is_none() && a.gradient.is_none() && a.stroke_color.is_none() && a.stroke_width.is_none()
}

fn uncolored(layer: &Layer) -> bool {
    export_kind(layer) == Some(ColorLayerKind::FullColor) && layer.shapes.iter().all(|s| attrs(s).is_none_or(bare))
}

/// Whether two drawings have the same parts; with `outlines`, also the same points, as
/// interpolation needs them.
fn same_parts(a: &Layer, b: &Layer, outlines: bool) -> bool {
    a.shapes.len() == b.shapes.len()
        && a.shapes.iter().zip(&b.shapes).all(|pair| match pair {
            (Shape::Path(a), Shape::Path(b)) => {
                !outlines || (a.nodes.len() == b.nodes.len() && a.closed == b.closed && a.nodes.iter().zip(&b.nodes).all(|(a, b)| a.kind == b.kind))
            }
            (Shape::Component(a), Shape::Component(b)) => a.glyph == b.glyph,
            (a, b) => std::mem::discriminant(a) == std::mem::discriminant(b),
        })
}

/// Whether `layer` is drawn by a glyph of the font: one unmoved component of `<base>.color<i>`, as a UFO's font-wide
/// color layer list opens.
fn drawn_by_glyph(base: &str, layer: &Layer) -> bool {
    let [Shape::Component(c)] = layer.shapes.as_slice() else { return false };
    let number = c.glyph.strip_prefix(base).and_then(|rest| rest.strip_prefix(".color"));
    c.transform.is_identity() && number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether the color drawings of `glyph` can vary from `origin` to `master`: the master has
/// none of the glyph at all, or a drawing of the same kind and points for each of the origin's.
/// A drawing by a glyph of the font does not count: that glyph varies by itself.
pub fn varies_between(glyph: &Glyph, origin: &str, master: &str) -> bool {
    if glyph.layer(master).is_none() {
        return true;
    }
    let own = |master: &str| -> Vec<usize> {
        drawings(glyph, master).into_iter().filter(|&i| glyph.layers.get(i).is_some_and(|l| !drawn_by_glyph(&glyph.name, l))).collect()
    };
    let (from, to) = (own(origin), own(master));
    from.len() == to.len()
        && from.iter().zip(&to).all(|(&a, &b)| match (glyph.layers.get(a), glyph.layers.get(b)) {
            (Some(a), Some(b)) => std::mem::discriminant(&export_kind(a)) == std::mem::discriminant(&export_kind(b)) && same_parts(a, b, true),
            _ => false,
        })
}

/// A glyph as an export reads its color drawings.
pub struct Settled<'a> {
    pub glyph: Cow<'a, Glyph>,
    /// The masters whose drawing was left out, each with the master it has other parts than.
    pub lost: Vec<(String, String)>,
}

/// Gives every color drawing of `glyph` without colors those of the first master that has
/// colors there, the default master before the others. A drawing whose parts differ is removed.
pub fn settled<'a>(font: &Font, glyph: &'a Glyph) -> Settled<'a> {
    let mut out = Settled { glyph: Cow::Borrowed(glyph), lost: Vec::new() };
    if !glyph.layers.iter().any(uncolored) {
        return out;
    }
    let default = font.default_master().ok().map(|m| m.id.as_str());
    let masters: Vec<&str> = default.into_iter().chain(font.masters.iter().map(|m| m.id.as_str()).filter(|m| Some(*m) != default)).collect();
    let all: Vec<Vec<usize>> = masters.iter().map(|m| drawings(glyph, m)).collect();
    let mut drop = Vec::new();
    for k in 0..all.iter().map(Vec::len).max().unwrap_or(0) {
        let donor = (all.iter().zip(&masters)).find_map(|(own, m)| {
            let layer = own.get(k).and_then(|&i| glyph.layers.get(i))?;
            (export_kind(layer) == Some(ColorLayerKind::FullColor) && !uncolored(layer)).then_some((layer, *m))
        });
        let Some((donor, from)) = donor else { continue };
        for (own, master) in all.iter().zip(&masters) {
            let Some(&at) = own.get(k) else { continue };
            let Some(layer) = glyph.layers.get(at).filter(|l| uncolored(l)) else { continue };
            if same_parts(layer, donor, false) {
                let Some(layer) = out.glyph.to_mut().layers.get_mut(at) else { continue };
                for (to, from) in layer.shapes.iter_mut().zip(&donor.shapes) {
                    if let (Some(to), Some(from)) = (attrs_mut(to), attrs(from)) {
                        put(to, from);
                    }
                }
            } else {
                drop.push(at);
                out.lost.push(((*master).to_string(), from.to_string()));
            }
        }
    }
    drop.sort_unstable();
    for at in drop.into_iter().rev() {
        let layers = &mut out.glyph.to_mut().layers;
        if at < layers.len() {
            layers.remove(at);
        }
    }
    out
}

/// `font` with every glyph [`settled`].
pub fn settled_font(font: &Font) -> Cow<'_, Font> {
    let changed: Vec<(usize, Glyph)> = (font.glyphs.as_arcs().iter().enumerate())
        .filter_map(|(i, g)| match settled(font, g).glyph {
            Cow::Owned(glyph) => Some((i, glyph)),
            Cow::Borrowed(_) => None,
        })
        .collect();
    if changed.is_empty() {
        return Cow::Borrowed(font);
    }
    let mut out = font.clone();
    for (i, glyph) in changed {
        if let Some(mut to) = out.glyphs.get_mut_at(i) {
            *to = glyph;
        }
    }
    Cow::Owned(out)
}

/// What an edit that turned `before` into `now` gives the other masters: per layer and shape,
/// the colors it takes.
pub fn follow_edit(font: &Font, now: &Glyph, before: &Glyph) -> Vec<(usize, usize, ShapeAttrs)> {
    let full = |l: &Layer| export_kind(l) == Some(ColorLayerKind::FullColor);
    let mut out: Vec<(usize, usize, ShapeAttrs)> = Vec::new();
    if !now.layers.iter().any(full) {
        return out;
    }
    let all: Vec<Vec<usize>> = font.masters.iter().map(|m| drawings(now, &m.id)).collect();
    let was = |layer: &Layer| before.layers.iter().find(|l| l.id == layer.id && full(l));
    for own in &all {
        for (k, &at) in own.iter().enumerate() {
            let Some(layer) = now.layers.get(at).filter(|l| full(l)) else { continue };
            let others = all.iter().filter_map(|other| other.get(k)).filter(|&&o| o != at);
            match was(layer) {
                // A new drawing without colors takes those another master has.
                None if uncolored(layer) => {
                    let donor = others.filter_map(|&o| now.layers.get(o)).find(|d| full(d) && !uncolored(d) && same_parts(layer, d, false));
                    for (i, shape) in donor.iter().flat_map(|d| d.shapes.iter().enumerate()) {
                        if let Some(a) = attrs(shape) {
                            out.push((at, i, colors(a)));
                        }
                    }
                }
                None => {}
                Some(old) => {
                    if old.shapes.len() != layer.shapes.len() {
                        continue;
                    }
                    let changed: Vec<(usize, ShapeAttrs, ShapeAttrs)> = (old.shapes.iter().zip(&layer.shapes).enumerate())
                        .filter_map(|(i, (old, new))| Some((i, colors(attrs(old)?), colors(attrs(new)?))))
                        .filter(|(_, old, new)| old != new)
                        .collect();
                    if changed.is_empty() {
                        continue;
                    }
                    for &o in others {
                        let Some(other) = now.layers.get(o).filter(|d| full(d) && same_parts(layer, d, false)) else { continue };
                        let Some(other_was) = was(other) else { continue };
                        for (i, old, new) in &changed {
                            let here = other.shapes.get(*i).and_then(attrs).map(colors);
                            let then = other_was.shapes.get(*i).and_then(attrs).map(colors);
                            if here.as_ref() == Some(old) && then.as_ref() == Some(old) {
                                out.push((o, *i, new.clone()));
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

/// Writes what [`follow_edit`] gave into `glyph`.
pub fn apply(glyph: &mut Glyph, changes: &[(usize, usize, ShapeAttrs)]) {
    for (layer, shape, colors) in changes {
        if let Some(a) = glyph.layers.get_mut(*layer).and_then(|l| l.shapes.get_mut(*shape)).and_then(attrs_mut) {
            put(a, colors);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layers::with_kind;
    use glyphcraft_model::{Color, LayerAttrs, Master, Path};

    #[test]
    fn colors_follow_the_parts_across_masters_and_a_drawing_with_other_parts_is_left_out() {
        let mut font = Font::new("Test");
        font.masters = std::sync::Arc::new(vec![Master { id: "l".into(), ..Master::default() }, Master { id: "b".into(), ..Master::default() }]);
        let red = Some(Color::Rgba([1.0, 0.0, 0.0, 1.0]));
        let drawing = |id: &str, master: &str, shapes: usize| {
            let mut l = Layer::new(master, 500.0);
            l.id = id.into();
            l.info.attrs = with_kind(&LayerAttrs::default(), Some(ColorLayerKind::FullColor));
            l.shapes = (0..shapes).map(|_| Shape::Path(Path::new(true, Vec::new()))).collect();
            l
        };
        let mut glyph = Glyph::new("A");
        for m in ["l", "b"] {
            let mut l = Layer::new(m, 500.0);
            l.id = m.into();
            glyph.layers.push(l);
        }
        glyph.layers.push(drawing("cl", "l", 1));
        glyph.layers.push(drawing("cb", "b", 1));
        let fill = |g: &Glyph, at: usize| g.layers.get(at).and_then(|l| l.shapes.first()).and_then(attrs).and_then(|a| a.fill_color);

        let before = glyph.clone();
        if let Some(a) = glyph.layers.get_mut(2).and_then(|l| l.shapes.first_mut()).and_then(attrs_mut) {
            a.fill_color = red;
        }
        let changes = follow_edit(&font, &glyph, &before);
        let mut after = glyph.clone();
        apply(&mut after, &changes);
        assert_eq!(fill(&after, 3), red);
        assert_eq!(fill(&settled(&font, &glyph).glyph, 3), red);

        if let Some(l) = glyph.layers.get_mut(3) {
            l.shapes.push(Shape::Path(Path::new(true, Vec::new())));
        }
        let out = settled(&font, &glyph);
        assert_eq!(out.lost, vec![("b".to_string(), "l".to_string())]);
        assert_eq!(out.glyph.layers.len(), 3);
    }
}
