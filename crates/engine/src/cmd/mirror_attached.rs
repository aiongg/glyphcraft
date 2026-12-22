//! Corner and cap components on mirrored paths: a map that mirrors a whole path of a layer's
//! foreground (`transform.mirrorHorizontal`, `transform.mirrorVertical`, a negative scale) flips
//! the corners and caps on it, so that the drawing with them is mirrored too.
//!
//! | Attachment | Change |
//! |---|---|
//! | corner | its path is reversed, its scale negated on one axis, left and right alignment trade places |
//! | cap | its scale is negated across the stem end (on the mirrored axis when it is not aligned) |
//! | cap on a path that is reversed, for a corner on the layer | left and right alignment trade places |
//! | segment component, brush | none: they store no scale |
//!
//! A corner starts on the stroke that comes in at its node and ends on the one that goes out. A
//! mirrored corner has these the other way round (`glyphcraft_model::corner`), so its mirror image
//! needs a path that runs the other way. The layer's other mirrored paths are reversed with it: a
//! mirror turns the direction of every path, and a counter has to stay opposite to the path around
//! it. Hints, attachments and power-guide links follow the nodes and segments of a reversed path.
//!
//! What this leaves other than the mirror image is listed by [`Mirrored::inexact`].

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use glyphcraft_geom::Affine;
use glyphcraft_hinting::{RemapMode, RemapReport, remap_layer};
use glyphcraft_model::attach::{Attachment, CapHint, attachment};
use glyphcraft_model::corner::{CornerAlignment, CornerHint, CornerTarget, corner_hint};
use glyphcraft_model::guide_data::{self, Link};
use glyphcraft_model::plist::{Number, Str, Value};
use glyphcraft_model::{Font, Hint, Layer, Node, Path, Shape};

use crate::Result;
use crate::params::Params;

/// Whether the linear map `lin` mirrors.
pub(super) fn mirrors(lin: Affine) -> bool {
    lin.determinant() < 0.0
}

/// How the nodes of a path are renumbered when it is reversed ([`Path::reverse`]).
pub(super) struct Turn {
    closed: bool,
    len: usize,
    /// The node a closed path starts with once reversed.
    start: usize,
    /// For each node, the on-curve node before it.
    previous: Vec<Option<usize>>,
}

impl Turn {
    fn of(path: &Path) -> Self {
        let len = path.nodes.len();
        let start = if path.closed { path.nodes.iter().position(Node::on_curve).unwrap_or(0) } else { 0 };
        let mut previous = vec![None; len];
        let mut last = if path.closed { path.nodes.iter().rposition(Node::on_curve) } else { None };
        for (slot, (i, n)) in previous.iter_mut().zip(path.nodes.iter().enumerate()) {
            *slot = last;
            if n.on_curve() {
                last = Some(i);
            }
        }
        Self { closed: path.closed, len, start, previous }
    }

    /// Where node `i` is after the reversal.
    fn node(&self, i: usize) -> Option<usize> {
        if i >= self.len {
            return None;
        }
        Some(if self.closed { (self.start + self.len - i) % self.len } else { self.len - 1 - i })
    }

    /// The node the segment that ended at `i` ends at after the reversal: the one it started from.
    fn segment_end(&self, i: usize) -> Option<usize> {
        self.node((*self.previous.get(i)?)?)
    }

    /// The first node, after the reversal, of the stem end from node `i` to the next.
    fn stem_end(&self, i: usize) -> Option<usize> {
        self.node(if self.closed && self.len > 0 { (i + 1) % self.len } else { i + 1 })
    }

    /// Runs `f`, which takes and gives the path's nodes in the model's order, on `node` in the
    /// order attachments store: a closed path's first node is last there.
    fn stored(&self, node: usize, f: impl Fn(&Self, usize) -> Option<usize>) -> Option<usize> {
        if node >= self.len {
            return None;
        }
        if !self.closed {
            return f(self, node);
        }
        Some((f(self, (node + 1) % self.len)? + self.len - 1) % self.len)
    }
}

/// The reversed paths of a layer, by shape index.
pub(super) type Turns = BTreeMap<usize, Turn>;

/// What [`mirror`] did to a layer.
#[derive(Default)]
pub(super) struct Mirrored {
    pub turns: Turns,
    /// The attachments, by their place in the layer's hint list, that are not or may not be the
    /// mirror image: segment components, brushes, corners aligned to both sides or to none, caps
    /// on a path that was reversed, and a fitted cap that is not aligned.
    pub inexact: Vec<usize>,
}

/// The corners of `l` whose paths are all in `whole`, with their places in the hint list.
fn corners(l: &Layer, whole: &BTreeSet<usize>) -> Vec<(usize, CornerHint)> {
    let on = |c: &CornerHint| match c.target {
        CornerTarget::Node { shape, .. } => whole.contains(&shape),
        CornerTarget::Intersection { shape, other_shape, .. } => whole.contains(&shape) && whole.contains(&other_shape),
    };
    l.info.hints.iter().enumerate().filter_map(|(i, h)| Some((i, corner_hint(h).ok()??))).filter(|(_, c)| on(c)).collect()
}

/// The paths [`mirror`] reverses in `l` when the paths `whole` are mirrored: all of them when one
/// has a corner, else none.
pub(super) fn turns(l: &Layer, whole: &BTreeSet<usize>) -> Turns {
    if corners(l, whole).is_empty() {
        return Turns::new();
    }
    let path = |&i: &usize| if let Some(Shape::Path(path)) = l.shapes.get(i) { Some((i, Turn::of(path))) } else { None };
    whole.iter().filter_map(path).collect()
}

/// Flips the corners and caps on the paths `whole` (shape indices) of the foreground of `l`, a
/// layer of `glyph` whose nodes `lin` has mirrored already.
pub(super) fn mirror(p: &Params, l: &mut Layer, glyph: &str, whole: &BTreeSet<usize>, lin: Affine) -> Result<Mirrored> {
    if l.info.hints.is_empty() || whole.is_empty() {
        return Ok(Mirrored::default());
    }
    let corners = corners(l, whole);
    let mut caps: Vec<(usize, CapHint)> = Vec::new();
    let mut inexact = Vec::new();
    for (i, h) in l.info.hints.iter().enumerate() {
        match attachment(h) {
            Ok(Some(Attachment::Cap(c))) if whole.contains(&c.shape) => caps.push((i, c)),
            Ok(Some(a @ (Attachment::Segment(_) | Attachment::Brush(_)))) if whole.contains(&a.origin().0) => inexact.push(i),
            _ => {}
        }
    }
    let turns = turns(l, whole);
    if !turns.is_empty() {
        reverse(p, l, glyph, &turns)?;
    }
    let [xx, ..] = lin.as_coeffs();
    let horizontal = xx < 0.0;
    let aligned = |a: CornerAlignment| matches!(a, CornerAlignment::Left | CornerAlignment::Right);
    let free = |a: CornerAlignment| matches!(a, CornerAlignment::Unaligned | CornerAlignment::Unused);
    for (i, c) in corners {
        if let Some(Value::Dict(d)) = l.info.hints.get_mut(i).map(|h| &mut h.value) {
            super::corner::mirror(p, &c, d, horizontal)?;
        }
        if !aligned(c.alignment) {
            inexact.push(i);
        }
    }
    for (i, c) in caps {
        let turned = turns.contains_key(&c.shape);
        if let Some(Value::Dict(d)) = l.info.hints.get_mut(i).map(|h| &mut h.value) {
            if turned {
                super::attach_cap::swap_sides(&c, d);
            } else {
                super::attach_cap::mirror(p, &c, d, horizontal && free(c.alignment))?;
            }
        }
        if turned || (horizontal && c.fit && free(c.alignment)) {
            inexact.push(i);
        }
    }
    inexact.sort_unstable();
    Ok(Mirrored { turns, inexact })
}

/// Reverses the paths `turns` names in `l`; the layer's hints and the links of its own power
/// guides stay on their nodes and segments.
fn reverse(p: &Params, l: &mut Layer, glyph: &str, turns: &Turns) -> Result<()> {
    let was = l.clone();
    for shape in turns.keys() {
        if let Some(Shape::Path(path)) = l.shapes.get_mut(*shape) {
            path.reverse();
        }
    }
    if let Some(followed) = remap_layer(&was, l, glyph, RemapMode::Edit, &mut RemapReport::default()) {
        l.info.hints = followed.info.hints.clone();
    }
    if l.info.hints.len() != was.info.hints.len() {
        return Err(p.bad(format!("the hints of glyph `{glyph}` cannot follow a path that is mirrored with its corner components")));
    }
    // An attachment names a segment by one of its nodes, and that is the other one now.
    for (hint, old) in l.info.hints.iter_mut().zip(&was.info.hints) {
        if let Some(origin) = origin_after(old, turns) {
            set_origin(hint, &origin);
        }
    }
    for g in &mut l.info.guides {
        if let Some(links) = links_after(&guide_data::links(g), |l| l.glyph.is_none().then_some(turns)) {
            guide_data::set_links(g, &links).map_err(|m| p.bad(m))?;
        }
    }
    Ok(())
}

/// Where the attachment `hint` sits once the paths `turns` are reversed; `None` for another hint,
/// one on other paths and one that names no segment of its path.
fn origin_after(hint: &Hint, turns: &Turns) -> Option<Vec<usize>> {
    let touched = |shape: &usize| turns.contains_key(shape);
    let end = |shape: usize, node: usize| turns.get(&shape).map_or(Some(node), |t| t.stored(node, Turn::segment_end));
    if let Ok(Some(c)) = corner_hint(hint) {
        return match c.target {
            CornerTarget::Node { shape, node } => Some(vec![shape, turns.get(&shape)?.stored(node, Turn::node)?]),
            CornerTarget::Intersection { shape, node, other_shape, other_node } if touched(&shape) || touched(&other_shape) => {
                Some(vec![shape, end(shape, node)?, other_shape, end(other_shape, other_node)?])
            }
            CornerTarget::Intersection { .. } => None,
        };
    }
    let a = attachment(hint).ok()??;
    let (shape, node) = a.origin();
    let turn = turns.get(&shape)?;
    let node = match a {
        Attachment::Cap(_) => turn.stored(node, Turn::stem_end)?,
        Attachment::Segment(_) | Attachment::Brush(_) => turn.stored(node, Turn::segment_end)?,
    };
    Some(vec![shape, node])
}

/// Writes a hint's `origin`, as it is spelled.
fn set_origin(hint: &mut Hint, indices: &[usize]) {
    let Value::Dict(d) = &mut hint.value else { return };
    match d.get_mut("origin") {
        Some(Value::String(s)) => {
            let parts: Vec<String> = indices.iter().map(usize::to_string).collect();
            *s = Str::new(format!("{{{}}}", parts.join(", ")));
        }
        Some(Value::Array(a)) => {
            a.items = indices.iter().map(|&i| Value::Number(Number::int(i64::try_from(i).unwrap_or(i64::MAX)))).collect();
        }
        _ => {}
    }
}

/// `links` on the nodes they named before paths were reversed, where `turns` gives the reversed
/// paths of the layer a link is on; `None` when no link is on such a path.
fn links_after<'t>(links: &[Link], turns: impl Fn(&Link) -> Option<&'t Turns>) -> Option<Vec<Link>> {
    let turn = |l: &Link| -> Option<&'t Turn> { turns(l)?.get(&l.shape) };
    if !links.iter().any(|l| turn(l).is_some()) {
        return None;
    }
    let moved = |l: &Link| {
        let node = turn(l).and_then(|t| t.node(l.node));
        Link { node: node.unwrap_or(l.node), ..l.clone() }
    };
    Some(links.iter().map(moved).collect())
}

/// The reversed paths of master layers whose master's links still have to follow: by master, then
/// glyph. Collected over the glyphs of a command, so that a master's links are read once.
#[derive(Default)]
pub(super) struct Relinks(BTreeMap<String, HashMap<String, Turns>>);

impl Relinks {
    /// Adds the paths `turns` of `glyph`'s layer for `master`.
    pub fn add(&mut self, font: &mut Font, master: &str, glyph: &str, turns: Turns) -> std::result::Result<(), String> {
        if self.0.get(master).is_some_and(|glyphs| glyphs.contains_key(glyph)) {
            self.apply(font)?;
        }
        self.0.entry(master.to_string()).or_default().insert(glyph.to_string(), turns);
        Ok(())
    }

    /// Puts the links on their nodes again and forgets the paths.
    pub fn apply(&mut self, font: &mut Font) -> std::result::Result<(), String> {
        for (master, turns) in std::mem::take(&mut self.0) {
            relink_master(font, &master, &turns)?;
        }
        Ok(())
    }
}

/// Puts the links of the global guides, metric lines and zones of `master` back on their nodes,
/// after paths of its layers were reversed: `turns`, by glyph.
fn relink_master(font: &mut Font, master: &str, turns: &HashMap<String, Turns>) -> std::result::Result<(), String> {
    let turns_of = |l: &Link| turns.get(l.glyph.as_deref()?);
    let Some(at) = font.masters.iter().position(|m| m.id == master) else { return Ok(()) };
    let Some(m) = font.masters.get(at) else { return Ok(()) };
    let guides: Vec<(usize, Vec<Link>)> =
        m.guides.iter().enumerate().filter_map(|(i, g)| Some((i, links_after(&guide_data::links(g), turns_of)?))).collect();
    let (lines, held): (Vec<_>, Vec<Link>) = guide_data::line_links(m).into_iter().unzip();
    let held = links_after(&held, turns_of);
    if guides.is_empty() && held.is_none() {
        return Ok(());
    }
    let Some(m) = Arc::make_mut(&mut font.masters).get_mut(at) else { return Ok(()) };
    for (i, links) in guides {
        if let Some(g) = m.guides.get_mut(i) {
            guide_data::set_links(g, &links)?;
        }
    }
    if let Some(held) = held {
        let links: Vec<_> = lines.into_iter().zip(held).collect();
        guide_data::set_line_links(m, &links)?;
    }
    Ok(())
}
