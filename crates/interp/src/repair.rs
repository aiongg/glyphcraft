//! Lines made curves, so that the sources of a glyph interpolate (`compile` option
//! `--check-compatibility=fix`).
//!
//! A straight segment is often drawn as a line in one master and as a curve in another, and such
//! layers are not compatible ([`crate::compat`]). Where the paths of every source hold the same
//! on-curve nodes, a line that is a curve in other sources becomes that kind of curve: a cubic
//! one with its handles at the thirds of the line, a quadratic one with its off-curve nodes
//! spread evenly over it. The outline does not change its shape: a path that changes is written as the
//! outline has it ([`Path::resolved`]), so that no super-smooth node starts to move beside its new curve.
//!
//! A segment is repaired only when all its curves are of one kind with the same number of
//! off-curve nodes. Any other difference stays, for the compatibility check to report.

use std::collections::HashMap;

use glyphcraft_geom::Point;
use glyphcraft_model::{Font, Glyph, Layer, Node, NodeKind, Path, Shape};

use crate::designspace::Designspace;
use crate::sources::GlyphSources;

/// The lines of one path that became curves.
#[derive(Clone, Debug, PartialEq)]
pub struct Repair {
    pub glyph: String,
    /// The layer's id.
    pub layer: String,
    /// The path's place among the layer's paths and components.
    pub shape: usize,
    /// How many lines of the path became curves.
    pub lines: usize,
}

impl Repair {
    /// The repair as a person reads it, with the layer's name.
    pub fn describe(&self, font: &Font) -> String {
        let layer = font.glyph(&self.glyph).and_then(|g| g.layers.iter().find(|l| l.id == self.layer));
        let layer = layer.map_or_else(|| self.layer.clone(), |l| crate::labels::layer_title(font, l));
        let lines = if self.lines == 1 { "1 line".to_string() } else { format!("{} lines", self.lines) };
        format!("glyph `{}`, layer {layer}: {lines} of shape {} became curves, as other layers have them", self.glyph, self.shape)
    }
}

/// `font` with the lines that keep its glyphs from interpolating made curves, and what changed;
/// `None` when nothing did. A glyph whose sources cannot be told is left as it is.
pub fn lines_to_curves(font: &Font, designspace: &Designspace) -> Option<(Font, Vec<Repair>)> {
    let mut repairs = Vec::new();
    let mut changed: Vec<(usize, Glyph)> = Vec::new();
    for (i, glyph) in font.glyphs.iter().enumerate() {
        let Ok(sources) = GlyphSources::of(font, designspace, &glyph.name) else { continue };
        if let Some(repaired) = repair_glyph(glyph, &sources, &mut repairs) {
            changed.push((i, repaired));
        }
    }
    if changed.is_empty() {
        return None;
    }
    let mut out = font.clone();
    for (i, glyph) in changed {
        if let Some(mut slot) = out.glyphs.get_mut_at(i) {
            *slot = glyph;
        }
    }
    Some((out, repairs))
}

fn repair_glyph(glyph: &Glyph, sources: &GlyphSources, repairs: &mut Vec<Repair>) -> Option<Glyph> {
    // The layers of each set that must agree, by their index in the glyph.
    let index: HashMap<&str, usize> = glyph.layers.iter().enumerate().map(|(i, l)| (l.id.as_str(), i)).collect();
    let groups: Vec<Vec<usize>> = std::iter::once(&sources.main)
        .chain(sources.alternates.iter().map(|a| &a.sources))
        .map(|group| group.iter().filter_map(|s| index.get(s.layer_id.as_str()).copied()).collect())
        .collect();
    let mut out: Option<Glyph> = None;
    let mut lines: HashMap<(usize, usize), usize> = HashMap::new();
    // A master layer can stand in several sets, so a line one set turns into a curve can differ
    // from another set's then. Every pass carries a change at least one set further.
    for _ in 0..=groups.len() {
        let mut again = false;
        for group in &groups {
            let found = {
                let layers = &out.as_ref().unwrap_or(glyph).layers;
                repair_group(&group.iter().filter_map(|&i| Some((i, layers.get(i)?))).collect::<Vec<_>>())
            };
            for (layer, shape, path, n) in found {
                let target = out.get_or_insert_with(|| glyph.clone()).layers.get_mut(layer);
                let slot = target.and_then(|l| l.shapes.iter_mut().filter(|s| is_outline(s)).nth(shape));
                if let Some(slot) = slot {
                    *slot = Shape::Path(path);
                    *lines.entry((layer, shape)).or_default() += n;
                    again = true;
                }
            }
        }
        if !again {
            break;
        }
    }
    let mut lines: Vec<((usize, usize), usize)> = lines.into_iter().collect();
    lines.sort_unstable();
    for ((layer, shape), lines) in lines {
        if let Some(l) = glyph.layers.get(layer) {
            repairs.push(Repair { glyph: glyph.name.clone(), layer: l.id.clone(), shape, lines });
        }
    }
    out
}

/// The shapes the compatibility check compares.
fn is_outline(s: &Shape) -> bool {
    !matches!(s, Shape::Image(_))
}

/// How the segment that ends at an on-curve node is drawn: the node's kind, and the off-curve
/// nodes listed right before it and, for the first on-curve node of a closed path, at the end of
/// the list.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Segment {
    kind: NodeKind,
    before: usize,
    at_end: usize,
}

impl Segment {
    const LINE: Segment = Segment { kind: NodeKind::Line, before: 0, at_end: 0 };

    fn off_curves(&self) -> usize {
        self.before.saturating_add(self.at_end)
    }

    /// A curve the outline can be drawn with.
    fn is_curve(&self) -> bool {
        match self.kind {
            NodeKind::Curve => self.off_curves() == 2,
            NodeKind::QCurve => self.off_curves() > 0,
            NodeKind::Line | NodeKind::OffCurve => false,
        }
    }
}

/// The segments of `path`, one per on-curve node.
fn segments(path: &Path) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::new();
    let mut before = 0;
    for n in &path.nodes {
        if n.on_curve() {
            out.push(Segment { kind: n.kind, before, at_end: 0 });
            before = 0;
        } else {
            before += 1;
        }
    }
    if let Some(first) = out.first_mut() {
        first.at_end = before;
    }
    out
}

/// The paths of one set of layers (each with its index) whose lines have to become curves: the
/// layer, the shape's place, the new path and how many lines changed.
fn repair_group(layers: &[(usize, &Layer)]) -> Vec<(usize, usize, Path, usize)> {
    let shapes: Vec<Vec<&Shape>> = layers.iter().map(|(_, l)| l.shapes.iter().filter(|s| is_outline(s)).collect()).collect();
    let count = shapes.first().map_or(0, Vec::len);
    let mut out = Vec::new();
    if shapes.iter().any(|s| s.len() != count) {
        return out;
    }
    for shape in 0..count {
        let paths: Option<Vec<&Path>> =
            shapes.iter().map(|s| s.get(shape).and_then(|s| if let Shape::Path(p) = s { Some(p) } else { None })).collect();
        let Some(paths) = paths else { continue };
        let drawn: Vec<Vec<Segment>> = paths.iter().map(|p| segments(p)).collect();
        let (Some(first), Some(nodes)) = (paths.first(), drawn.first().map(Vec::len)) else { continue };
        if paths.iter().any(|p| p.closed != first.closed) || drawn.iter().any(|d| d.len() != nodes) {
            continue;
        }
        let wanted: Vec<Option<Segment>> = (0..nodes).map(|k| if k == 0 && !first.closed { None } else { common_curve(&drawn, k) }).collect();
        for ((path, drawn), (layer, _)) in paths.iter().zip(&drawn).zip(layers) {
            let curves: Vec<Option<Segment>> = wanted.iter().zip(drawn).map(|(w, d)| w.filter(|_| *d == Segment::LINE)).collect();
            let n = curves.iter().flatten().count();
            if n > 0 {
                out.push((*layer, shape, with_curves(&path.resolved(), &curves), n));
            }
        }
    }
    out
}

/// The curve that segment `k` is in every path where it is not a line; `None` when the paths have
/// different curves, or no curve. Where the lists begin makes no difference: the off-curve nodes of
/// a closed path's last curve may stand before its start node, at the end of the list or both.
fn common_curve(drawn: &[Vec<Segment>], k: usize) -> Option<Segment> {
    let mut curves = drawn.iter().filter_map(|d| d.get(k)).filter(|s| **s != Segment::LINE);
    let first = *curves.next()?;
    (first.is_curve() && curves.all(|s| s.kind == first.kind && s.off_curves() == first.off_curves())).then_some(first)
}

/// `path` with the line that ends at its `k`th on-curve node drawn as `curves[k]`.
fn with_curves(path: &Path, curves: &[Option<Segment>]) -> Path {
    let on: Vec<Point> = path.nodes.iter().filter(|n| n.on_curve()).map(Node::point).collect();
    // The off-curve nodes of the curve in place of line `k`, in order.
    let handles = |k: usize, curve: &Segment| -> Vec<Node> {
        let start = if k == 0 { on.last() } else { on.get(k - 1) };
        let (Some(a), Some(b)) = (start, on.get(k)) else { return Vec::new() };
        let n = curve.off_curves();
        let place = |i: usize| match curve.kind {
            NodeKind::Curve => (i + 1) as f64 / 3.0,
            // Each off-curve node in the middle of its share of the line, so the implied
            // on-curve nodes divide it evenly.
            _ => (2 * i + 1) as f64 / (2 * n) as f64,
        };
        (0..n)
            .map(|i| {
                let p = a.lerp(*b, place(i));
                Node::new(p.x, p.y, NodeKind::OffCurve)
            })
            .collect()
    };
    let mut nodes = Vec::with_capacity(path.nodes.len());
    let mut at_end = Vec::new();
    let mut k = 0;
    for n in &path.nodes {
        if !n.on_curve() {
            nodes.push(n.clone());
            continue;
        }
        let mut end = n.clone();
        if let Some(Some(curve)) = curves.get(k) {
            let mut handles = handles(k, curve);
            // Going round, the nodes at the end of the list come before those at its start.
            let head = handles.split_off(curve.at_end.min(handles.len()));
            at_end = handles;
            nodes.extend(head);
            end.kind = curve.kind;
        }
        nodes.push(end);
        k += 1;
    }
    nodes.extend(at_end);
    Path { nodes, ..path.clone() }
}

#[cfg(test)]
#[path = "repair_tests.rs"]
mod tests;
