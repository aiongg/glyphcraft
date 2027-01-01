//! Colours of components that the tables cannot refer to, written out before the plan is made:
//! the shapes of the component's glyph take its place, with their colours.
//!
//! - `COLR` refers to a glyph of the font, so the component of one that does not export has
//!   nothing to refer to.
//! - A composite without a colour drawing of its own paints its components by reference, which
//!   needs `COLR` version 1. A font whose colour drawings all fit version 0 stays version 0: the
//!   composites get colour drawings of their own, for this export only.

use std::collections::HashSet;

use glyphcraft_geom::{Affine, Point};
use glyphcraft_model::{Alignment, Color, Component, Dimension, Font, Layer, MAX_COORDINATE, PaletteEntry, Shape, Transform, nib};

use crate::MAX_PAINT_DEPTH;
use crate::error::MAX_LAYER_GLYPHS;
use crate::layers::{ColorLayerKind, export_kind, with_kind};
use crate::paint::{MasterPaints, colr_glyph_target, inherits_color, is_solid_stack, shows_color, worn_layer};
use crate::palette::FOREGROUND_INDEX;

/// Most glyph visits for one layer, so components that branch without an outline end too.
const MAX_VISITS: usize = 4 * MAX_LAYER_GLYPHS;

/// Whether every colour drawing of `font` is a stack of solid layers, so that composites are
/// the only reason it could need `COLR` version 1.
fn flat(font: &Font) -> bool {
    font.masters.iter().all(|master| {
        let mut paints = MasterPaints::new(font, &master.id);
        let own = font.glyphs.as_arcs().iter().filter(|g| g.export && g.layers.iter().any(|l| export_kind(l).is_some()));
        own.into_iter().all(|g| !matches!(paints.paint(g, &mut Vec::new()), Ok(Some(p)) if !is_solid_stack(&p)))
    })
}

/// `font` with a colour layer on each composite that takes its components' colours, where the
/// export cannot leave that to the paint graph, and the names of the glyphs that are drawn out
/// whole.
fn written_out(font: &Font, kept: &dyn Fn(&str) -> bool, warnings: &mut Vec<String>) -> Option<(Font, HashSet<String>)> {
    let glyphs = font.glyphs.as_arcs();
    // Nothing to inherit, and no walk through every composite's components to find that out.
    if !glyphs.iter().any(|g| g.layers.iter().any(|l| export_kind(l).is_some())) {
        return None;
    }
    let colored_left_out = || glyphs.iter().any(|g| !kept(&g.name) && font.masters.iter().any(|m| shows_color(font, g, &m.id)));
    let whole = flat(font);
    if !whole && !colored_left_out() {
        return None;
    }
    let mut out: Option<Font> = None;
    let mut drawn = HashSet::new();
    for (gi, glyph) in glyphs.iter().enumerate() {
        let layers: Vec<Layer> = font
            .masters
            .iter()
            .filter_map(|m| {
                let mut layer = worn_layer(font, glyph, &m.id, warnings).filter(|_| inherits_color(font, glyph, &m.id))?;
                layer.id = format!("{}.inherited", m.id);
                layer.info.attrs = with_kind(&layer.info.attrs, Some(ColorLayerKind::FullColor));
                Some(layer)
            })
            .collect();
        if layers.is_empty() {
            continue;
        }
        let font = out.get_or_insert_with(|| font.clone());
        if let Some(mut g) = font.glyphs.get_mut_at(gi) {
            g.layers.extend(layers);
            if whole {
                drawn.insert(glyph.name.clone());
            }
        }
    }
    out.map(|font| (font, drawn))
}

/// `font` with each component of a full-colour layer that refers to a colour glyph for which
/// `kept` is false replaced by that glyph's coloured shapes; `None` when there is none. A
/// component whose shapes lead back to themselves, nest deeper than [`MAX_PAINT_DEPTH`] or are
/// more than [`MAX_LAYER_GLYPHS`] stays, and is painted as its outline. Composites that take
/// their components' colours get layers of their own first, where the export needs them.
pub fn inline_left_out(font: &Font, kept: &dyn Fn(&str) -> bool, warnings: &mut Vec<String>) -> Option<Font> {
    let written = written_out(font, kept, warnings);
    match &written {
        Some((own, drawn)) => inline(own, kept, drawn, warnings).or_else(|| written.as_ref().map(|(own, _)| own.clone())),
        None => inline(font, kept, &HashSet::new(), warnings),
    }
}

/// The components of `font`'s full-colour layers whose glyph is not `kept`, and every component
/// of the glyphs in `whole`, replaced by the shapes they paint.
fn inline(font: &Font, kept: &dyn Fn(&str) -> bool, whole: &HashSet<String>, warnings: &mut Vec<String>) -> Option<Font> {
    let mut out: Option<Font> = None;
    for (gi, glyph) in font.glyphs.as_arcs().iter().enumerate() {
        if !kept(&glyph.name) {
            continue;
        }
        for (li, layer) in glyph.layers.iter().enumerate() {
            if export_kind(layer) != Some(ColorLayerKind::FullColor) {
                continue;
            }
            let stays = |name: &str| kept(name) && !whole.contains(&glyph.name);
            let left_out = |s: &Shape| matches!(s, Shape::Component(c) if !stays(&c.glyph) && colr_glyph_target(font, c, &layer.master));
            if !layer.shapes.iter().any(left_out) {
                continue;
            }
            let mut turned = false;
            let mut shapes = Vec::with_capacity(layer.shapes.len());
            for s in &layer.shapes {
                match s {
                    Shape::Component(c) if left_out(s) => {
                        let mut work = Inline { font, kept: &stays, master: &layer.master, out: Vec::new(), visits: 0, turned: false };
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
                    if nib::has_one(a) {
                        nib::set_angle(a, nib::turned(nib::stored(a).angle, t));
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
