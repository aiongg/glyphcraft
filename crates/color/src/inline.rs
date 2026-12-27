//! Components of colour glyphs that are not in the exported font. `COLR` refers to a glyph of the
//! font, so the component of one that does not export has nothing to refer to: before the plan is
//! made, the shapes of that glyph's colour layers take the component's place, with their colours.

use glyphcraft_geom::{Affine, Point};
use glyphcraft_model::{Alignment, Color, Component, Dimension, Font, Layer, MAX_COORDINATE, PaletteEntry, Shape, Transform};

use crate::MAX_PAINT_DEPTH;
use crate::error::MAX_LAYER_GLYPHS;
use crate::layers::{ColorLayerKind, export_kind};
use crate::paint::colr_glyph_target;
use crate::palette::FOREGROUND_INDEX;

/// Most glyph visits for one layer, so components that branch without an outline end too.
const MAX_VISITS: usize = 4 * MAX_LAYER_GLYPHS;

/// `font` with each component of a full-colour layer that refers to a colour glyph for which
/// `kept` is false replaced by that glyph's coloured shapes; `None` when there is none. A
/// component whose shapes lead back to themselves, nest deeper than [`MAX_PAINT_DEPTH`] or are
/// more than [`MAX_LAYER_GLYPHS`] stays, and is painted as its outline.
pub fn inline_left_out(font: &Font, kept: &dyn Fn(&str) -> bool, warnings: &mut Vec<String>) -> Option<Font> {
    let mut out: Option<Font> = None;
    for (gi, glyph) in font.glyphs.as_arcs().iter().enumerate() {
        if !kept(&glyph.name) {
            continue;
        }
        for (li, layer) in glyph.layers.iter().enumerate() {
            if export_kind(layer) != Some(ColorLayerKind::FullColor) {
                continue;
            }
            let left_out = |s: &Shape| matches!(s, Shape::Component(c) if !kept(&c.glyph) && colr_glyph_target(font, c, &layer.master));
            if !layer.shapes.iter().any(left_out) {
                continue;
            }
            let mut turned = false;
            let mut shapes = Vec::with_capacity(layer.shapes.len());
            for s in &layer.shapes {
                match s {
                    Shape::Component(c) if left_out(s) => {
                        let mut work = Inline { font, kept, master: &layer.master, out: Vec::new(), visits: 0, turned: false };
                        if work.add(c, c.affine(), 0) {
                            shapes.append(&mut work.out);
                            turned |= work.turned;
                        } else {
                            shapes.push(s.clone());
                        }
                    }
                    _ => shapes.push(s.clone()),
                }
            }
            if turned {
                warnings.push(format!(
                    "glyph `{}`: a gradient in a component that is turned, slanted or mirrored keeps its old direction, because the glyph of the component is not in the font",
                    glyph.name
                ));
            }
            let font = out.get_or_insert_with(|| font.clone());
            if let Some(mut g) = font.glyphs.get_mut_at(gi)
                && let Some(l) = g.layers.get_mut(li)
            {
                l.shapes = shapes;
            }
        }
    }
    out
}

struct Inline<'a> {
    font: &'a Font,
    kept: &'a dyn Fn(&str) -> bool,
    master: &'a str,
    out: Vec<Shape>,
    visits: usize,
    /// A gradient went through a transform its box does not follow.
    turned: bool,
}

impl Inline<'_> {
    /// Adds what component `c` paints through `t`; false when it cannot be drawn out.
    fn add(&mut self, c: &Component, t: Affine, depth: usize) -> bool {
        self.visits = self.visits.saturating_add(1);
        if depth >= MAX_PAINT_DEPTH || self.visits > MAX_VISITS || !t.as_coeffs().iter().all(|v| v.is_finite()) {
            return false;
        }
        let (font, master) = (self.font, self.master);
        let Some(glyph) = font.glyph(&c.glyph) else { return false };
        let layers = glyph.layers.iter().filter(|l| l.master == master && l.info.attrs.coordinates.is_empty());
        for layer in layers {
            let color = match export_kind(layer) {
                Some(ColorLayerKind::Palette(PaletteEntry::Index(index))) => Some(index),
                Some(ColorLayerKind::Palette(PaletteEntry::Foreground)) => Some(FOREGROUND_INDEX),
                Some(ColorLayerKind::FullColor) => None,
                _ => continue,
            };
            if !self.layer(layer, color.map(|index| Color::Palette { index, alpha: 1.0 }), t, depth) {
                return false;
            }
        }
        !self.out.is_empty()
    }

    fn layer(&mut self, layer: &Layer, color: Option<Color>, t: Affine, depth: usize) -> bool {
        let [xx, yx, xy, yy, ..] = t.as_coeffs();
        let boxed = yx == 0.0 && xy == 0.0 && xx > 0.0 && yy > 0.0;
        for shape in &layer.shapes {
            if self.out.len() >= MAX_LAYER_GLYPHS {
                return false;
            }
            let mut shape = shape.clone();
            match &mut shape {
                Shape::Path(p) => {
                    for n in &mut p.nodes {
                        let q = t * Point::new(n.x, n.y);
                        n.x = if q.x.is_finite() { q.x.clamp(-MAX_COORDINATE, MAX_COORDINATE) } else { 0.0 };
                        n.y = if q.y.is_finite() { q.y.clamp(-MAX_COORDINATE, MAX_COORDINATE) } else { 0.0 };
                    }
                    if t.determinant() < 0.0 {
                        p.reverse();
                    }
                    let a = &mut p.info.attrs;
                    let scale = t.determinant().abs().sqrt();
                    for d in [&mut a.stroke_width, &mut a.stroke_height] {
                        if let Some(v) = d.as_ref().and_then(Dimension::number) {
                            *d = Some(Dimension::Number(v * scale));
                        }
                    }
                    if color.is_some() {
                        a.fill_color = color;
                        a.stroke_color = color;
                        a.gradient = None;
                    }
                    self.turned |= a.gradient.is_some() && !boxed;
                }
                Shape::Component(c) => {
                    let through = t * c.affine();
                    if color.is_none() && !(self.kept)(&c.glyph) && colr_glyph_target(self.font, c, self.master) {
                        let nested = c.clone();
                        if !self.add(&nested, through, depth + 1) {
                            return false;
                        }
                        continue;
                    }
                    c.transform = Transform::Matrix(through.as_coeffs());
                    c.info.alignment = Alignment::Disabled;
                    let a = &mut c.info.attrs;
                    if color.is_some() {
                        a.fill_color = color;
                        a.gradient = None;
                    }
                    self.turned |= a.gradient.is_some() && !boxed;
                }
                Shape::Image(_) | Shape::Raw(_) => continue,
            }
            self.out.push(shape);
        }
        true
    }
}
