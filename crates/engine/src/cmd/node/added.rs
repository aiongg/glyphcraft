//! What was added to one drawing of a letter, added to its other drawings: `matchAdded` of `command.batch`.
//!
//! The steps change one layer. Its foreground before and after them says what they did, whatever commands they were, so
//! every way to add a shape (a pen, a rectangle, a paste, a traced picture, a shape from the background) has this one rule:
//!
//! - A layer takes part when it is a master, intermediate or alternate layer whose foreground had the shapes and node types
//!   of the changed one before the steps ([`super::signature`]): two empty ones match. A master the glyph has no layer for
//!   counts as an empty one, and gets its layer.
//! - What is new goes to each of them as it is on the changed layer, at the same place and in the same order. Which way
//!   round a path runs depends on what lies around it, so it is settled on the changed layer and not on each.
//! - What hangs on a new shape goes with it: corner, cap and segment components and brushes everywhere, hints and instructions to
//!   the masters whose hints count.
//! - What was there stays as each layer has it. A path that was drawn on, or joined with another one, keeps the points of
//!   each layer and gets the new ones. What the steps took away goes everywhere.
//! - A master or intermediate layer that did not match is left alone and named, also an empty one: after the steps the
//!   letter does not blend there.

use std::sync::Arc;

use glyphcraft_geom::round_point;
use glyphcraft_hinting::{Copied, add_hints, carried, hints_on};
use glyphcraft_interp::labels::layer_title;
use glyphcraft_model::{Font, Glyph, Hint, Layer, LayerSide, Node, Path, Shape};
use serde_json::{Map, Value, json};

use super::{Sig, signature};
use crate::cmd::clipboard_hints::{Said, for_filled};
use crate::cmd::common::grid;
use crate::cmd::keep_marks::outline_place;
use crate::cmd::widths::new_layer_width;
use crate::params::Params;
use crate::{Result, Session};

/// Most glyphs `matchAdded` names.
const MAX_GLYPHS: usize = 10_000;
/// Most pairs of points compared to find the points of a changed path again.
const MAX_COMPARED: usize = 5_000_000;
/// Most pieces of old paths looked for among the changed ones.
const MAX_RUNS: usize = 32;

/// The drawings of a letter that get what is added to one of them.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Takers {
    /// The ids of the layers, also of masters the glyph has no layer for yet.
    pub layers: Vec<String>,
    /// The ones that do not match: id, name and reason.
    pub left_out: Vec<(String, String, String)>,
}

/// Which drawings of `glyph` get what is added to the foreground of its layer `edited`. Nothing for a layer that is no
/// source of the glyph, such as a kept version.
pub fn takers(font: &Font, glyph: &Glyph, edited: &str) -> Takers {
    let mut out = Takers::default();
    let own = glyph.layers.iter().find(|l| l.id == edited);
    if own.map_or_else(|| font.master(edited).is_err(), |l| !l.is_source_layer()) {
        return out;
    }
    let shapes: Vec<Sig> = own.map(|l| signature(l.parts(LayerSide::Foreground))).unwrap_or_default();
    for layer in glyph.layers.iter().filter(|l| l.id != edited && l.is_source_layer()) {
        if signature(layer.parts(LayerSide::Foreground)) == shapes {
            out.layers.push(layer.id.clone());
        } else if layer.info.attrs.axis_rules.is_empty() {
            let why = if layer.shapes.is_empty() { "it is empty" } else { "its shapes or node types differ from the edited layer's" };
            out.left_out.push((layer.id.clone(), layer_title(font, layer), why.into()));
        }
    }
    for master in font.masters.iter().filter(|m| m.id != edited && !glyph.layers.iter().any(|l| l.id == m.id)) {
        if shapes.is_empty() {
            out.layers.push(master.id.clone());
        } else {
            out.left_out.push((master.id.clone(), font.master_label(master).to_string(), "it is empty".into()));
        }
    }
    out
}

/// The letters `matchAdded` names, as they are before the steps.
pub(in crate::cmd) struct Before {
    layer: String,
    glyphs: Vec<Arc<Glyph>>,
}

/// Reads `matchAdded` of `p`; `None` without it. Call it before the steps run.
pub(in crate::cmd) fn before(s: &Session, p: &Params) -> Result<Option<Before>> {
    let Some(asked) = p.get("matchAdded").filter(|v| !v.is_null()) else { return Ok(None) };
    let bad = || p.bad("`matchAdded` is {glyphs: [names], layer: id}");
    let layer = asked.get("layer").and_then(Value::as_str).ok_or_else(bad)?;
    let names = asked.get("glyphs").and_then(Value::as_array).ok_or_else(bad)?;
    if names.len() > MAX_GLYPHS {
        return Err(p.bad(format!("`matchAdded` names {} glyphs; at most {MAX_GLYPHS}", names.len())));
    }
    let font = s.font()?;
    let mut glyphs: Vec<Arc<Glyph>> = Vec::new();
    for name in names {
        // A glyph the steps make has no other drawings yet.
        let Some(glyph) = font.glyph(name.as_str().ok_or_else(bad)?) else { continue };
        if !glyphs.iter().any(|g| g.name == glyph.name) {
            glyphs.push(Arc::clone(glyph));
        }
    }
    Ok(Some(Before { layer: layer.to_string(), glyphs }))
}

/// Adds what the steps added since `before` to the other drawings, and says in `reply` which got it (`matched`) and which
/// did not (`skipped`).
pub(in crate::cmd) fn carry(s: &mut Session, p: &Params, before: Before, reply: &mut Map<String, Value>) -> Result<()> {
    let Before { layer: edited, glyphs } = before;
    let (mut matched, mut skipped) = (Vec::new(), Vec::new());
    let mut said = Said::default();
    let data = s.glyph_data().ok();
    for was in glyphs {
        let font = s.font()?;
        // Half a step: as far as rounding to the grid moves a point.
        let near = (grid(font) / 2.0).max(1e-6);
        let Some(now) = font.glyph(&was.name).and_then(|g| g.layers.iter().find(|l| l.id == edited)) else { continue };
        let empty = Layer::new(edited.as_str(), 0.0);
        let old = was.layers.iter().find(|l| l.id == edited).unwrap_or(&empty);
        let new_anchor = |a: &glyphcraft_model::Anchor| !old.anchors.iter().any(|b| b.name == a.name);
        if now.shapes == old.shapes && !now.anchors.iter().any(new_anchor) {
            continue;
        }
        let origins = origins(&old.shapes, &now.shapes, near)
            .ok_or_else(|| p.bad("the paths have too many points to add the change to the other layers: change one layer at a time"))?;
        // Every layer has the shapes in the order of the changed one afterwards.
        let new = origins.iter().enumerate().filter(|(_, origin)| **origin == Origin::New).map(|(i, _)| Copied::whole(i, i));
        let hints = carried(hints_on(now, LayerSide::Foreground), &now.shapes, &now.shapes, &new.collect::<Vec<_>>());
        let change = Change {
            origins,
            was: old.shapes.clone(),
            now: now.shapes.clone(),
            anchors: now.anchors.iter().filter(|a| new_anchor(a)).cloned().collect(),
            step: grid(font),
        };
        let Takers { layers, left_out } = takers(font, &was, &edited);
        for (id, name, why) in left_out {
            skipped.push(json!({"glyph": was.name, "layer": id, "reason": format!("{name}: {why}")}));
        }
        if layers.is_empty() {
            continue;
        }
        let shapes = signature(old.parts(LayerSide::Foreground));
        let (done, full) = s.edit("Add to Every Master", |font| {
            let widths: Vec<f64> = layers.iter().map(|id| new_layer_width(font, data.as_deref(), &was.name, id)).collect();
            let hang: Vec<Vec<Hint>> = layers
                .iter()
                .map(|id| {
                    // A master without a layer in the glyph gets the one of its own id.
                    let there = font.glyph(&was.name).and_then(|glyph| glyph.layers.iter().find(|l| l.id == *id));
                    for_filled(font, there.map_or(id.as_str(), |l| l.master.as_str()), &hints)
                })
                .collect();
            let mut glyph = font.glyph_mut(&was.name)?;
            let (mut done, mut full) = (Vec::new(), 0usize);
            for ((id, width), hang) in layers.iter().zip(widths).zip(hang) {
                if !glyph.layers.iter().any(|l| l.id == *id) {
                    glyph.layers.push(Layer::new(id.as_str(), width));
                }
                // A step that changed this layer itself has done its part.
                let layer = glyph.layers.iter_mut().find(|l| l.id == *id).filter(|l| signature(l.parts(LayerSide::Foreground)) == shapes);
                if let Some(layer) = layer {
                    change.make(layer);
                    full = full.saturating_add(add_hints(layer, LayerSide::Foreground, hang));
                    done.push(id.clone());
                }
            }
            Ok((done, full))
        })?;
        said.full = said.full.saturating_add(full);
        matched.extend(done.into_iter().map(|id| json!({"glyph": was.name, "layer": id})));
    }
    reply.insert("matched".into(), Value::Array(matched));
    reply.insert("skipped".into(), Value::Array(skipped));
    let warnings = said.warnings();
    if !warnings.is_empty() {
        reply.insert("warnings".into(), json!(warnings));
    }
    Ok(())
}

/// Where a shape of the changed layer was before the steps.
#[derive(Clone, Debug, PartialEq)]
enum Origin {
    New,
    /// The shape at this index, as it was.
    Same(usize),
    /// A path with points of old ones: for each point the path and the point it was, `None` for a new one.
    Drawn(Vec<Option<(usize, usize)>>),
}

/// What the steps did to the foreground of the changed layer.
struct Change {
    was: Vec<Shape>,
    now: Vec<Shape>,
    origins: Vec<Origin>,
    anchors: Vec<glyphcraft_model::Anchor>,
    /// The grid's.
    step: f64,
}

impl Change {
    /// Makes the change on `layer`, whose shapes match those from before.
    fn make(&self, layer: &mut Layer) {
        let there = std::mem::take(&mut layer.shapes);
        let made = self.now.iter().zip(&self.origins).map(|(now, origin)| match (now, origin) {
            (_, Origin::Same(at)) => there.get(*at).unwrap_or(now).clone(),
            (Shape::Path(path), Origin::Drawn(nodes)) => Shape::Path(self.drawn_on(path, nodes, &there)),
            _ => now.clone(),
        });
        layer.shapes = made.collect();
        for anchor in &self.anchors {
            if !layer.anchors.iter().any(|a| a.name == anchor.name) {
                layer.anchors.push(anchor.clone());
            }
        }
    }

    /// `path` with the points the layer with the shapes `there` had, where it is made of old ones.
    fn drawn_on(&self, path: &Path, origins: &[Option<(usize, usize)>], there: &[Shape]) -> Path {
        let node = |new: &Node, origin: &Option<(usize, usize)>| {
            // One of the edited layer would have the id of another node here.
            let Some((shape, at)) = *origin else { return new.clone().anew() };
            let (Some(own), Some(old)) = (node_at(there, shape, at), node_at(&self.was, shape, at)) else { return new.clone().anew() };
            let mut own = own.clone();
            own.set_kind(new.kind);
            if (new.smooth, new.tangent) != (old.smooth, old.tangent) {
                (own.smooth, own.tangent) = (new.smooth, new.tangent);
            }
            // A node the steps made ordinary stands where the outline passed it, on each layer.
            if old.is_super_smooth() && !new.is_super_smooth() {
                if let Some(Shape::Path(path)) = there.get(shape)
                    && let Some(place) = outline_place(path, at)
                {
                    own.move_to(round_point(place, self.step));
                }
                own.set_super_smooth(false);
            } else if new.is_super_smooth() {
                own.set_super_smooth(true);
            }
            own
        };
        let mut out = Path { nodes: path.nodes.iter().zip(origins).map(|(new, origin)| node(new, origin)).collect(), ..path.clone() };
        let first = origins.iter().flatten().next().and_then(|(shape, _)| there.get(*shape));
        if let Some(Shape::Path(own)) = first {
            (out.id, out.info, out.extra) = (own.id, own.info.clone(), own.extra.clone());
        }
        out
    }
}

fn node_at(shapes: &[Shape], shape: usize, node: usize) -> Option<&Node> {
    match shapes.get(shape)? {
        Shape::Path(path) => path.nodes.get(node),
        _ => None,
    }
}

/// Whether a point is an old one. Its type and its smoothness change with the segment that is drawn on to it.
fn is_same(a: &Node, b: &Node, near: f64) -> bool {
    a.on_curve() == b.on_curve() && (a.x - b.x).abs() <= near && (a.y - b.y).abs() <= near
}

/// Whether a shape is one from before, as it was.
fn stands(now: &Shape, was: &Shape) -> bool {
    match (now, was) {
        (Shape::Path(a), Shape::Path(b)) => {
            a.closed == b.closed
                && a.nodes.len() == b.nodes.len()
                && a.nodes.iter().zip(&b.nodes).all(|(a, b)| a.kind == b.kind && is_same(a, b, 1e-6))
        }
        _ => now == was,
    }
}

/// Where each shape of `now` was in `was`; `None` when that takes too long to find out.
fn origins(was: &[Shape], now: &[Shape], near: f64) -> Option<Vec<Origin>> {
    let mut out = vec![Origin::New; now.len()];
    let mut taken = vec![false; was.len()];
    let mut left = MAX_COMPARED;
    // Most shapes stand where they stood, or one place further down or up.
    for (i, shape) in now.iter().enumerate() {
        let free = |j: &usize| taken.get(*j) == Some(&false) && was.get(*j).is_some_and(|old| stands(shape, old));
        let found = Some(i).filter(free).or_else(|| (0..was.len()).find(free));
        left = left.checked_sub(was.len())?;
        if let (Some(j), Some(slot)) = (found, out.get_mut(i)) {
            *slot = Origin::Same(j);
            if let Some(taken) = taken.get_mut(j) {
                *taken = true;
            }
        }
    }
    // The others are looked for piece by piece, the longest first.
    let mut open: Vec<Piece<'_>> = Vec::new();
    for (i, shape) in now.iter().enumerate() {
        if let (Shape::Path(path), Some(Origin::New)) = (shape, out.get(i)) {
            open.push(Piece::new(i, path));
        }
    }
    let mut old: Vec<Piece<'_>> = Vec::new();
    for (j, shape) in was.iter().enumerate() {
        if let (Shape::Path(path), Some(false)) = (shape, taken.get(j)) {
            old.push(Piece::new(j, path));
        }
    }
    for _ in 0..MAX_RUNS {
        let Some(run) = longest(&open, &old, near, &mut left)? else { break };
        let (Some(a), Some(b)) = (open.get_mut(run.new.0), old.get_mut(run.old.0)) else { break };
        for step in 0..run.len {
            let (Some(at), Some(from)) = (a.at(run.new.1, step, false), b.at(run.old.1, step, run.back)) else { break };
            a.set(at, Some((b.shape, from)));
            b.set(from, Some((a.shape, at)));
        }
    }
    for piece in open {
        if piece.of.iter().any(Option::is_some)
            && let Some(slot) = out.get_mut(piece.shape)
        {
            *slot = Origin::Drawn(piece.of);
        }
    }
    Some(out)
}

/// A path whose points are looked for, with what each was found to be.
struct Piece<'a> {
    shape: usize,
    path: &'a Path,
    of: Vec<Option<(usize, usize)>>,
}

impl<'a> Piece<'a> {
    fn new(shape: usize, path: &'a Path) -> Self {
        Piece { shape, path, of: vec![None; path.nodes.len()] }
    }

    /// The point `step` places after `from`, or before it: round a closed path, to the end of an open one.
    fn at(&self, from: usize, step: usize, back: bool) -> Option<usize> {
        let count = self.path.nodes.len();
        match (back, self.path.closed) {
            (_, _) if step >= count => None,
            (false, true) => from.checked_add(step)?.checked_rem(count),
            (false, false) => from.checked_add(step).filter(|at| *at < count),
            (true, true) => from.checked_add(count)?.checked_sub(step)?.checked_rem(count),
            (true, false) => from.checked_sub(step),
        }
    }

    fn set(&mut self, at: usize, what: Option<(usize, usize)>) {
        if let Some(slot) = self.of.get_mut(at) {
            *slot = what;
        }
    }

    /// The point at `at`, while nothing was found for it.
    fn free(&self, at: usize) -> Option<&Node> {
        self.path.nodes.get(at).filter(|_| self.of.get(at) == Some(&None))
    }
}

/// Points that follow each other in a new and in an old path: where they begin, in the list and in the path.
struct Run {
    new: (usize, usize),
    old: (usize, usize),
    back: bool,
    len: usize,
}

/// The longest run of points not found yet; the outer `None` when `left` comparisons are used up.
fn longest(new: &[Piece<'_>], old: &[Piece<'_>], near: f64, left: &mut usize) -> Option<Option<Run>> {
    let mut best: Option<Run> = None;
    for (n, a) in new.iter().enumerate() {
        for (o, b) in old.iter().enumerate() {
            for from in 0..a.path.nodes.len() {
                for to in 0..b.path.nodes.len() {
                    for back in [false, true] {
                        let mut len = 0;
                        loop {
                            *left = left.checked_sub(1)?;
                            let pair = a.at(from, len, false).and_then(|at| a.free(at)).zip(b.at(to, len, back).and_then(|at| b.free(at)));
                            if !pair.is_some_and(|(a, b)| is_same(a, b, near)) {
                                break;
                            }
                            len += 1;
                        }
                        if len > best.as_ref().map_or(0, |best| best.len) {
                            best = Some(Run { new: (n, from), old: (o, to), back, len });
                        }
                    }
                }
            }
        }
    }
    Some(best)
}
