//! Node-reference upkeep: after a command changes the node structure of a layer with hints, the
//! references of that layer are remapped in the same undo step.
//!
//! Contract (`docs/plans/M10.md` § 3 › Node references). Each layer is remapped against the same
//! layer before the edit, so every master keeps its own links (`hinting.ps.masters.transferByNodeLink`
//! resolves them per master at export). A referenced node is found again by these steps, first
//! match wins:
//!
//! | Step | Finds the node when |
//! |---|---|
//! | 0 | the edit only added paths: every path of the layer is still there with the same nodes, in the same order, and the node keeps its index in it |
//! | 1 | the node at the same (path, node) index has the same place and class (on or off curve) |
//! | 2 | its path was permuted: every path of the layer reappears with the same node places and classes (paths reordered, reversed or given a new start node), or its own path at the same index does: the node of its class at its place |
//! | 3 | its path at the same index has the same number of nodes, of the same classes, in the same order: the node moved, and keeps its index |
//! | 4 | its path reappears permuted at another index (a path before it was removed or added): the node of its class at its place |
//! | 5 | otherwise (nodes inserted, deleted or merged): a node of the same class lies at its place, or within [`NEAR`] of it (grid rounding); among several, the one in the same path, then with the same neighbours, then the closest index |
//!
//! Places decide before the index only for whole-path permutations, so a path moved by exactly
//! the gap between two of its nodes, or onto the places of an identical path that moved too,
//! keeps its links on the nodes that moved rather than on the nodes that landed on their old
//! places.
//!
//! A super-smooth node has two places: where it was drawn, and where the outline passed it. An edit that
//! splits a curve beside it, or replaces the outline, writes it at the second one. It is looked for where it
//! was drawn when its whole path is still there as drawn, in whatever order and at whatever index. Otherwise the
//! on-curve nodes at the two places are compared, without those of paths that are still there whole. When one
//! node is near both, the closer place counts. Of two nodes, the one in the path at the same index decides while
//! the paths kept their order, then the one with more of its handles, then a super-smooth one, then the place
//! in the outline. A node at the drawn place that has none of these is not the node that was drawn.
//!
//! A node not found is gone. A PostScript end on a gone node becomes a number, the node's last y
//! (horizontal hints) or x (vertical hints). A TrueType instruction on a gone node is removed and
//! reported; with [`RemapMode::OverlapRemoval`] it moves to the nearest on-curve node the removal
//! created, and so does an instruction on an intersection extra node (the handbook's rule for
//! Remove Overlaps at export, `hinting.tt.export.overlapRemovalMovesHints`). A command that combines
//! the paths of a layer side with each other says so ([`Renumbered::insert_merged`]); every other
//! side is an [`RemapMode::Edit`].
//!
//! Corner components (`Corner` hints) follow their nodes by the same steps. Their `origin` counts
//! the layer's shapes, components included, and a closed path's nodes in file order, so it is
//! stored anew when a shape before the path is added or removed. A corner on a gone node is
//! removed and reported, as a TrueType instruction is, and moves with them under
//! [`RemapMode::OverlapRemoval`] (a corner on an extra node lands on the node the removal made
//! there). Cap components, segment components and brushes (`Cap`, `Segment` and `Brush` hints)
//! follow their stored node the same way: a cap its first node, the others the node that ends
//! their segment, so a node inserted before or inside the segment leaves them on it. One whose
//! stored node is gone is removed and reported, as a corner is.
//!
//! A layer's background is remapped against the background before the edit, apart from the
//! layer's own hints.
//!
//! Power-guide links follow their nodes by the same steps (`remap_guides`).
//!
//! Left alone: layers and backgrounds without hints, those whose stored hints the command changed
//! (a command that edits hints keeps its own references right), those the command lists in
//! [`Renumbered`] (it renumbered them itself, with [`renumber_side`], or put them in with their
//! drawing, [`Renumbered::insert_replaced`]), references that dangled
//! before the edit, and hints that do not parse. A layer that needs no change keeps its value; a font
//! that needs none comes back as given.
//!
//! [`renumber_side`] is for a command that knows which paths it replaced (Expand Outline,
//! Decompose): the old paths' new indices are given, so no node is matched by place. The other
//! paths keep their nodes; references into a replaced path are gone, with the outcomes above.
//!
//! The engine runs [`remap_after_edit`] in `Session::keep_hints`: after each step of a batch or a
//! macro, against the font before that step, and at the end of a command, after the component
//! re-alignment, so all of it lands in the command's undo step. A simple step moves the outline
//! with the hints stored as positions, which leaves the references right, or changes the nodes and
//! leaves the hints as they are. What a step removed is gone for the steps after it, also when one
//! of them draws the same outline again. Rows: `hinting.ps.manual.linkOnDrop`
//! (links survive edits), `hinting.ps.masters.transferByNodeLink`,
//! `hinting.tt.export.overlapRemovalMovesHints` (the editor half).

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_geom::Point;
use glyphcraft_model::attach;
use glyphcraft_model::corner::{CornerTarget, corner_hint, is_corner};
use glyphcraft_model::plist::Value;
use glyphcraft_model::{Background, Font, Glyph, Hint, Layer, LayerSide, Node, NodeKind, Path, Renamed, Shape};

use crate::noderef::{Syntax, put};
use crate::{Edge, HintingError, MAX_LAYER_HINTS, NodeOrder, NodeRef, PsHint, TtInstruction, TtKind, TtPoint};

/// How far (font units, each axis) steps 2, 4 and 5 look for a node that an edit rounded to the grid.
pub const NEAR: f64 = 0.5;
/// Places closer than this are the same place.
const SAME: f64 = 1e-6;

/// What remapping did to one font.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RemapReport {
    /// Messages for removed TrueType instructions and corner components, one each: glyph, layer,
    /// what.
    pub removed: Vec<String>,
    /// PostScript edges turned into numbers.
    pub unlinked: usize,
    /// TrueType points and corner components moved to a node the overlap removal created.
    pub moved: usize,
}

impl RemapReport {
    pub fn is_empty(&self) -> bool {
        self.removed.is_empty() && self.unlinked == 0 && self.moved == 0
    }

    /// Adds what `other` did to this.
    pub fn extend(&mut self, other: RemapReport) {
        self.removed.extend(other.removed);
        self.unlinked += other.unlinked;
        self.moved += other.moved;
    }
}

/// A layer side: glyph, layer id, background.
type Side = (String, String, bool);

fn side_key(glyph: &str, layer: &str, side: LayerSide) -> Side {
    (glyph.to_string(), layer.to_string(), side == LayerSide::Background)
}

/// What a command says of its own edit: the layer sides whose hint references it renumbered itself
/// or put in with their drawing, which [`remap_after_edit`] leaves alone, with what that did, those
/// whose paths it combined with each other, and the glyphs it renamed.
#[derive(Clone, Debug, Default)]
pub struct Renumbered {
    sides: HashSet<Side>,
    /// The sides whose guides were put in with their drawing.
    guided: HashSet<Side>,
    merged: HashSet<Side>,
    /// By name after the edit, the name a renamed glyph had before it; `None` for a glyph made under a
    /// name that a renamed one gave up.
    before: HashMap<String, Option<String>>,
    /// What renumbering removed or unlinked, reported with the upkeep's own.
    pub report: RemapReport,
}

impl Renumbered {
    pub fn insert(&mut self, glyph: &str, layer: &str, side: LayerSide) {
        self.sides.insert(side_key(glyph, layer, side));
    }

    /// Lists both sides of a layer that was put in the place of another with its own hints and guides: neither those nor the
    /// links of its guides are followed from the drawing that went.
    pub fn insert_replaced(&mut self, glyph: &str, layer: &str) {
        for side in [LayerSide::Foreground, LayerSide::Background] {
            self.insert(glyph, layer, side);
            self.insert_guided(glyph, layer, side);
        }
    }

    /// Lists a side that got its shapes and guides from another drawing and kept its hints: these are followed, the links of the
    /// guides are not.
    pub fn insert_guided(&mut self, glyph: &str, layer: &str, side: LayerSide) {
        self.guided.insert(side_key(glyph, layer, side));
    }

    /// Lists a side whose paths were combined with each other, so that a covered node went and crossings came: what was on
    /// such a node moves to a crossing ([`RemapMode::OverlapRemoval`]).
    pub fn insert_merged(&mut self, glyph: &str, layer: &str, side: LayerSide) {
        self.merged.insert(side_key(glyph, layer, side));
    }

    /// Takes both sides of a layer off the lists, for one that is as it was before the edit again. The report goes with the
    /// last one that was renumbered.
    pub fn forget(&mut self, glyph: &str, layer: &str) {
        for side in [LayerSide::Foreground, LayerSide::Background] {
            let key = side_key(glyph, layer, side);
            self.sides.remove(&key);
            self.guided.remove(&key);
            self.merged.remove(&key);
        }
        if self.sides.is_empty() {
            self.report = RemapReport::default();
        }
    }

    pub fn contains(&self, glyph: &str, layer: &str, side: LayerSide) -> bool {
        // Most commands list nothing: skip building the key.
        !self.sides.is_empty() && self.sides.contains(&side_key(glyph, layer, side))
    }

    /// Whether the guides of a side were put in with its drawing.
    pub(crate) fn has_own_guides(&self, glyph: &str, layer: &str, side: LayerSide) -> bool {
        !self.guided.is_empty() && self.guided.contains(&side_key(glyph, layer, side))
    }

    /// How the hints of a side follow its nodes.
    fn mode(&self, glyph: &str, layer: &str, side: LayerSide) -> RemapMode {
        if !self.merged.is_empty() && self.merged.contains(&side_key(glyph, layer, side)) { RemapMode::OverlapRemoval } else { RemapMode::Edit }
    }

    pub fn is_empty(&self) -> bool {
        self.sides.is_empty() && self.guided.is_empty() && self.merged.is_empty() && self.report.is_empty()
    }

    /// Lists the sides of the glyphs in `renames`, all renamed at once, under their new names.
    pub fn rename_sides(&mut self, renames: &[Renamed]) {
        if (self.sides.is_empty() && self.guided.is_empty() && self.merged.is_empty()) || renames.is_empty() {
            return;
        }
        let to: HashMap<&str, &str> = renames.iter().map(|r| (r.from.as_str(), r.to.as_str())).collect();
        for sides in [&mut self.sides, &mut self.guided, &mut self.merged] {
            *sides = std::mem::take(sides)
                .into_iter()
                .map(|(glyph, layer, back)| match to.get(glyph.as_str()) {
                    Some(new) => ((*new).to_string(), layer, back),
                    None => (glyph, layer, back),
                })
                .collect();
        }
    }

    /// Sets the glyphs the whole edit renamed, from their names before it to their names after it.
    pub fn set_renames(&mut self, renames: &[Renamed]) {
        self.before = renames.iter().map(|r| (r.to.clone(), Some(r.from.clone()))).collect();
        for r in renames {
            self.before.entry(r.from.clone()).or_insert(None);
        }
    }

    /// The renamed glyphs' names after the edit, by their names before it.
    pub(crate) fn names_after(&self) -> HashMap<&str, &str> {
        self.before.iter().filter_map(|(now, was)| Some((was.as_deref()?, now.as_str()))).collect()
    }

    /// The glyph of `old`, the font before the edit, that the glyph named `name` after it was.
    pub(crate) fn glyph_before<'a>(&self, old: &'a Font, name: &str) -> Option<&'a Arc<Glyph>> {
        match self.before.get(name) {
            Some(was) => old.glyph(was.as_deref()?),
            None => old.glyph(name),
        }
    }

    /// Adds `other`'s sides and report to these.
    pub fn extend(&mut self, other: Renumbered) {
        self.sides.extend(other.sides);
        self.guided.extend(other.guided);
        self.merged.extend(other.merged);
        self.report.extend(other.report);
    }
}

/// How references to nodes the edit removed are treated.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RemapMode {
    /// A removed node is gone (see the module doc).
    #[default]
    Edit,
    /// Paths were combined with each other (Remove Overlap, Union): TrueType points that are gone,
    /// and intersection points, move to the nearest on-curve node that created.
    OverlapRemoval,
}

/// `new` with the hint references of every changed layer remapped against `old`, apart from the
/// sides `skip` lists as renumbered or put in with their drawing; those it lists as merged follow by [`RemapMode::OverlapRemoval`],
/// and a glyph it calls renamed is compared with the one it was. Returns `new` unchanged (the same
/// `Arc`s) when no layer with hints changed its node structure.
pub fn remap_after_edit(old: &Font, mut new: Font, skip: &Renumbered) -> Result<(Font, RemapReport), HintingError> {
    let mut report = RemapReport::default();
    // Before the glyphs are compared: removing or reordering metrics changes no glyph.
    crate::remap_guides::renumber_line_links(old, &mut new, skip);
    let (now, before) = (new.glyphs.as_arcs(), old.glyphs.as_arcs());
    if std::ptr::eq(now, before) {
        return Ok((new, report));
    }
    // Before the hints: guide links are followed on the sides whose hints were renumbered too, but not on those whose guides
    // came with their drawing.
    crate::remap_guides::remap_guide_links(old, &mut new, skip, &mut report);
    let now = new.glyphs.as_arcs();
    let mut edits: Vec<(usize, Vec<(usize, Layer)>)> = Vec::new();
    for (i, g) in now.iter().enumerate() {
        let Some(prev) = changed_from(old, i, g, skip) else { continue };
        let mut layers = Vec::new();
        for (li, layer) in g.layers.iter().enumerate() {
            let own = !layer.info.hints.is_empty() && !skip.contains(&g.name, &layer.id, LayerSide::Foreground);
            let back =
                layer.info.background.as_ref().is_some_and(|b| !b.hints.is_empty()) && !skip.contains(&g.name, &layer.id, LayerSide::Background);
            if !own && !back {
                continue;
            }
            let Some(was) = prev.layers.iter().find(|l| l.id == layer.id) else { continue };
            let mode = |side: LayerSide| skip.mode(&g.name, &layer.id, side);
            let front = if own { remap_layer(was, layer, &g.name, mode(LayerSide::Foreground), &mut report) } else { None };
            let back =
                if back { remap_background(was, front.as_ref().unwrap_or(layer), &g.name, mode(LayerSide::Background), &mut report) } else { None };
            if let Some(out) = back.or(front) {
                layers.push((li, out));
            }
        }
        if !layers.is_empty() {
            edits.push((i, layers));
        }
    }
    for (i, layers) in edits {
        if let Some(mut g) = new.glyphs.get_mut_at(i) {
            for (li, layer) in layers {
                if let Some(slot) = g.layers.get_mut(li) {
                    *slot = layer;
                }
            }
        }
    }
    Ok((new, report))
}

/// The glyph of `old` that `new`, at index `i` of the edited font, was before the edit that renamed
/// what `done` says; `None` for a glyph the edit added or left as it was.
pub(crate) fn changed_from<'a>(old: &'a Font, i: usize, new: &Arc<Glyph>, done: &Renumbered) -> Option<&'a Arc<Glyph>> {
    // Most edits rename nothing and leave the glyph where it was: skip the lookup by name, and do not
    // even look into the glyphs both fonts share.
    let prev = match old.glyphs.as_arcs().get(i) {
        Some(b) if done.before.is_empty() && Arc::ptr_eq(b, new) => return None,
        Some(b) if b.name == new.name && done.before.is_empty() => b,
        _ => done.glyph_before(old, &new.name)?,
    };
    (!Arc::ptr_eq(prev, new)).then_some(prev)
}

/// A node as a guide link names it: the index of its shape and of the node in it.
pub type ShapeNode = (usize, usize);

/// Where the nodes `wanted` of the shapes `old` are in `new`, found by the steps of the module
/// doc: only the nodes that are elsewhere now (`Some`) or gone (`None`). A node that did not
/// resolve before the edit is left out.
pub(crate) fn node_moves(old: &[Shape], new: &[Shape], wanted: &BTreeSet<ShapeNode>) -> BTreeMap<ShapeNode, Option<ShapeNode>> {
    let (old_slots, new_slots) = (slots(old), slots(new));
    let (old_paths, new_paths) = (shape_paths(old), shape_paths(new));
    if old_slots == new_slots && old_paths.len() == new_paths.len() && old_paths.iter().zip(&new_paths).all(|(a, b)| same_nodes(a, b)) {
        return BTreeMap::new();
    }
    let old_paths = at_found_places(&old_paths, &new_paths);
    let mut m = Matcher::of(old_paths.iter().map(|p| &**p).collect(), new_paths, None);
    wanted
        .iter()
        .filter_map(|&(shape, node)| {
            let path = old_slots.binary_search(&shape).ok()?;
            let after = m.locate(NodeRef::new(path, node))?.and_then(|r| new_slots.get(r.path).map(|s| (*s, r.node)));
            (after != Some((shape, node))).then_some(((shape, node), after))
        })
        .collect()
}

/// Where the nodes `wanted` of the shapes `old` are in `new`, for a selection: only those there is no doubt about, by the
/// exact ones of the steps of the module doc. A node keeps its index in a path that kept its place in the list and has
/// the same classes of nodes in the same order, unless another path of `old` has moved there. In a path that was
/// reordered, reversed or given a new start node, and in one that lost or gained nodes, it is the one node of its class at
/// its very place. The nodes left out are gone, or could be more than one: the one left of two paths alike is neither.
pub fn certain_nodes(old: &[Shape], new: &[Shape], wanted: &BTreeSet<ShapeNode>) -> BTreeMap<ShapeNode, ShapeNode> {
    if wanted.is_empty() {
        return BTreeMap::new();
    }
    let (old_slots, new_slots) = (slots(old), slots(new));
    let new_paths = shape_paths(new);
    let old_paths = at_found_places(&shape_paths(old), &new_paths);
    let mut m = Matcher::of(old_paths.iter().map(|p| &**p).collect(), new_paths, None);
    wanted
        .iter()
        .filter_map(|&(shape, node)| {
            let path = old_slots.binary_search(&shape).ok()?;
            let now = m.certain(NodeRef::new(path, node))?;
            Some(((shape, node), (*new_slots.get(now.path)?, now.node)))
        })
        .collect()
}

/// The hints of `new` remapped against `old` (the same layer of glyph `glyph` before the edit);
/// `None` when nothing needs to change or the layer is left alone (module doc).
pub fn remap_layer(old: &Layer, new: &Layer, glyph: &str, mode: RemapMode, report: &mut RemapReport) -> Option<Layer> {
    remap_hints(old, new, glyph, &format!("layer `{}`", new.id), mode, None, report)
}

/// `layer` with each closed path's nodes listed from where the same path of `like`, another layer of
/// the glyph, has them ([`Path::list_like`]) and its hint references renumbered to match, so that a
/// node reference of its hints names the corresponding node of `like`. The paths go together by their
/// place among the paths, as node references count them, whatever other shapes stand between them.
/// Paths with another number of nodes stay as they are, and so does a layer with more hints than are
/// read.
pub fn listed_like<'a>(layer: &'a Layer, like: &Layer) -> Cow<'a, Layer> {
    let theirs = paths(like);
    let turned = |(p, q): (&&Path, &&Path)| p.closed && q.closed && p.nodes.len() == q.nodes.len() && p.start() != q.start();
    if std::ptr::eq(layer, like) || layer.info.hints.len() > MAX_LAYER_HINTS || !paths(layer).iter().zip(&theirs).any(turned) {
        return Cow::Borrowed(layer);
    }
    let mut out = layer.clone();
    let mut turns = Vec::with_capacity(theirs.len());
    let own = out.shapes.iter_mut().filter_map(|s| match s {
        Shape::Path(p) => Some(p),
        _ => None,
    });
    for (p, q) in own.zip(theirs) {
        let first = p.counterpart(0, q).unwrap_or(0);
        turns.push(if p.list_like(q) { first } else { 0 });
    }
    let renumbered = remap_hints(layer, &out, "", "", RemapMode::Edit, Some(Known::Turns(&turns)), &mut RemapReport::default());
    Cow::Owned(renumbered.unwrap_or(out))
}

/// The hints of `side` of `new` renumbered for an edit that replaced or renumbered whole paths of
/// that side and left the other paths' nodes as they were: `paths` holds the new index of each old
/// path (paths only, in shape order), `None` for a replaced one. `old` is the layer before the edit
/// and `new` must still hold the side's hints as they were. `None` when nothing needs to change.
pub fn renumber_side(old: &Layer, new: &Layer, side: LayerSide, glyph: &str, paths: &[Option<usize>], report: &mut RemapReport) -> Option<Layer> {
    match side {
        LayerSide::Foreground => remap_hints(old, new, glyph, &format!("layer `{}`", new.id), RemapMode::Edit, Some(Known::Paths(paths)), report),
        LayerSide::Background => background(old, new, glyph, RemapMode::Edit, Some(Known::Paths(paths)), report),
    }
}

/// Whether the node references of `hint` are kept by this module when the hint sits on a layer
/// side whose shapes are `shapes`: PostScript hints, TrueType instructions, and corner and cap
/// components, segment components and brushes on a path. Other hints (attachments on anything
/// else) are left to the command.
pub fn follows_nodes(hint: &Hint, shapes: &[Shape]) -> bool {
    if crate::ps::is_ps(hint) || crate::tt::is_tt(hint) {
        return true;
    }
    let shape = match corner_hint(hint) {
        Ok(Some(c)) => match c.target {
            CornerTarget::Node { shape, .. } | CornerTarget::Intersection { shape, .. } => shape,
        },
        _ => match attach::attachment(hint) {
            Ok(Some(a)) => a.origin().0,
            _ => return false,
        },
    };
    matches!(shapes.get(shape), Some(Shape::Path(_)))
}

/// `new` with the hints of its background remapped against the background of `old` (the same
/// layer before the edit), as [`remap_layer`] remaps the layer's own; `None` when nothing needs
/// to change or the background is left alone (module doc).
pub fn remap_background(old: &Layer, new: &Layer, glyph: &str, mode: RemapMode, report: &mut RemapReport) -> Option<Layer> {
    background(old, new, glyph, mode, None, report)
}

/// What a command knows of its edit, which then replaces the steps of the module doc.
#[derive(Clone, Copy)]
enum Known<'a> {
    /// The new index of each old path, `None` for a replaced one. The nodes of the others stay as they
    /// were.
    Paths(&'a [Option<usize>]),
    /// How many places on the nodes of each path went, round its list. The paths stay in their order.
    Turns(&'a [usize]),
}

impl Known<'_> {
    /// Where node `r` of a path of `len` nodes is after the edit; `None` when it is gone.
    fn locate(self, r: NodeRef, len: usize) -> Option<NodeRef> {
        match self {
            Known::Paths(paths) => paths.get(r.path).copied().flatten().map(|path| NodeRef::new(path, r.node)),
            Known::Turns(turns) => (r.node + turns.get(r.path).copied().unwrap_or(0)).checked_rem(len).map(|node| NodeRef::new(r.path, node)),
        }
    }
}

/// [`remap_background`], with what the command knows of its edit.
fn background(old: &Layer, new: &Layer, glyph: &str, mode: RemapMode, known: Option<Known<'_>>, report: &mut RemapReport) -> Option<Layer> {
    let (was, now) = (old.info.background.as_ref()?, new.info.background.as_ref()?);
    if now.hints.is_empty() || was.hints != now.hints || was.shapes == now.shapes {
        return None;
    }
    // The hint readers work on a layer: a stand-in holding the background's shapes and hints.
    let stand_in = |b: &Background| {
        let mut l = Layer::new(new.master.clone(), new.width);
        l.id.clone_from(&new.id);
        l.shapes = b.shapes.clone();
        l.info.hints = b.hints.clone();
        l
    };
    let mut fixed = remap_hints(&stand_in(was), &stand_in(now), glyph, &format!("background of layer `{}`", new.id), mode, known, report)?;
    let mut out = new.clone();
    out.info.background.as_mut()?.hints = std::mem::take(&mut fixed.info.hints);
    Some(out)
}

/// [`remap_layer`] for a layer or a background's stand-in; `place` names it in messages. `known`:
/// what the command says of its edit ([`renumber_side`], [`listed_like`]).
fn remap_hints(
    old: &Layer,
    new: &Layer,
    glyph: &str,
    place: &str,
    mode: RemapMode,
    known: Option<Known<'_>>,
    report: &mut RemapReport,
) -> Option<Layer> {
    if old.info.hints != new.info.hints {
        return None;
    }
    let (old_paths, new_paths) = (paths(old), paths(new));
    let (old_slots, new_slots) = (path_slots(old), path_slots(new));
    // An attachment's origin counts shapes, so it changes when only the shapes around a path do.
    let slots_moved = old_slots != new_slots && old.info.hints.iter().any(|h| is_corner(h) || attach::is_attachment(h));
    // Nodes that lie on each other can change places and leave the paths looking the same.
    let turned = matches!(known, Some(Known::Turns(_)));
    if !turned && !slots_moved && old_paths.len() == new_paths.len() && old_paths.iter().zip(&new_paths).all(|(a, b)| same_nodes(a, b)) {
        return None;
    }
    if old.info.hints.len() > MAX_LAYER_HINTS {
        return None;
    }
    // The stored values count in file order: a reference to the start node of a closed path whose
    // node count changed is stored differently although its model index stayed.
    let (old_order, new_order) = (NodeOrder::of(old), NodeOrder::of(new));
    let corners = corners(old, &old_slots, &old_order);
    let ps = ps_hints(&old.info.hints, &old_order);
    let tt = tt_instructions(&old.info.hints, &old_order);
    let mut refs = BTreeSet::new();
    for c in &corners {
        refs.extend(c.point.node());
        if let TtPoint::Intersection { a, b } = c.point {
            refs.extend([a, b]);
        }
    }
    for (_, h) in &ps {
        refs.extend([Some(h.origin), h.other].into_iter().flatten().filter_map(|e| match e {
            Edge::Node(r) => Some(r),
            Edge::Value(_) => None,
        }));
    }
    for (_, t) in &tt {
        for p in t.points() {
            match p {
                TtPoint::Node(r) => {
                    refs.insert(r);
                }
                TtPoint::Intersection { a, b } => {
                    refs.extend([a, b]);
                }
                TtPoint::Lsb | TtPoint::Rsb => {}
            }
        }
    }
    if refs.is_empty() {
        return None;
    }
    let old_paths = at_found_places(&old_paths, &new_paths);
    let mut m = Matcher::of(old_paths.iter().map(|p| &**p).collect(), new_paths, known);
    // `None`: the node is gone. References that dangled before the edit are not in the map.
    let map: BTreeMap<NodeRef, Option<NodeRef>> = refs.iter().filter_map(|r| m.locate(*r).map(|found| (*r, found))).collect();
    let overlap = mode == RemapMode::OverlapRemoval;
    let has_intersections = tt.iter().any(|(_, t)| t.points().iter().any(|p| matches!(p, TtPoint::Intersection { .. })))
        || corners.iter().any(|c| matches!(c.point, TtPoint::Intersection { .. }));
    let reordered = refs.iter().any(|r| old_order.closed_len(r.path) != new_order.closed_len(r.path));
    if map.iter().all(|(k, v)| *v == Some(*k)) && !(overlap && has_intersections) && !reordered && !slots_moved {
        return None;
    }

    let mut local = RemapReport::default();
    // Per hint (by its index in the stored hints): its new value, `None` to remove it.
    let mut edits: BTreeMap<usize, Option<Value>> = BTreeMap::new();
    for c in &corners {
        let Some((after, reattached)) = m.point_after(c.point, &map, overlap) else {
            edits.insert(c.index, None);
            local.removed.push(format!(
                "glyph `{glyph}`, {place}: the {} `{}` on {} was removed: its node is gone",
                c.noun,
                c.name,
                point_text(&c.point)
            ));
            continue;
        };
        let stored = |r: NodeRef| {
            let f = new_order.to_file(r);
            new_slots.get(f.path).map(|shape| (*shape, f.node))
        };
        let target =
            match after {
                TtPoint::Node(r) => stored(r).map(|(shape, node)| CornerTarget::Node { shape, node }),
                TtPoint::Intersection { a, b } => stored(a)
                    .zip(stored(b))
                    .map(|((shape, node), (other_shape, other_node))| CornerTarget::Intersection { shape, node, other_shape, other_node }),
                TtPoint::Lsb | TtPoint::Rsb => None,
            };
        let Some(target) = target.filter(|t| *t != c.target) else { continue };
        let Some(mut value) = old.info.hints.get(c.index).map(|h| h.value.clone()) else { continue };
        let Value::Dict(d) = &mut value else { continue };
        let items = match target {
            CornerTarget::Node { shape, node } => vec![shape, node],
            CornerTarget::Intersection { shape, node, other_shape, other_node } => vec![shape, node, other_shape, other_node],
        };
        let origin = Syntax::of(d.get("origin")).indexes(&items);
        put(d, "origin", origin);
        local.moved += usize::from(reattached);
        edits.insert(c.index, Some(value));
    }
    let outline = old.resolved();
    for (index, mut h) in ps {
        let horizontal = h.horizontal;
        let mut changed = reordered;
        for edge in std::iter::once(&mut h.origin).chain(h.other.as_mut()) {
            let Edge::Node(r) = *edge else { continue };
            match map.get(&r) {
                Some(Some(n)) if *n != r => {
                    *edge = Edge::Node(*n);
                    changed = true;
                }
                Some(None) => {
                    if let Some(node) = r.resolve(&outline) {
                        *edge = Edge::Value(if horizontal { node.y } else { node.x });
                        local.unlinked += 1;
                        changed = true;
                    }
                }
                _ => {}
            }
        }
        if changed && let Some(stored) = old.info.hints.get(index) {
            edits.insert(index, Some(h.to_hint(stored.family, &new_order).value));
        }
    }

    let mut broken_triples = BTreeSet::new();
    let mut kept: Vec<(usize, bool, TtInstruction)> = Vec::with_capacity(tt.len());
    for (index, mut t) in tt {
        let mut changed = reordered;
        let mut gone = Vec::new();
        for p in std::iter::once(&mut t.target).chain(t.origin.as_mut()).chain(t.other.as_mut()) {
            let before = *p;
            match m.point_after(before, &map, overlap) {
                Some((after, reattached)) => {
                    if after != before {
                        local.moved += usize::from(reattached);
                        *p = after;
                        changed = true;
                    }
                }
                None => gone.push(before),
            }
        }
        if gone.is_empty() {
            kept.push((index, changed, t));
            continue;
        }
        edits.insert(index, None);
        if let TtKind::Stem { triple: Some(group), .. } = t.kind {
            broken_triples.insert(group);
        }
        let points = gone.iter().map(point_text).collect::<Vec<_>>().join(", ");
        local.removed.push(format!("glyph `{glyph}`, {place}: the {} instruction on {points} was removed: its node is gone", kind_name(&t.kind)));
    }
    // A triple hint that lost a member is no longer one: the others stay as plain Stem instructions.
    for (index, mut changed, mut t) in kept {
        if let TtKind::Stem { triple, .. } = &mut t.kind
            && triple.is_some_and(|g| broken_triples.contains(&g))
        {
            *triple = None;
            changed = true;
        }
        if changed && let Some(stored) = old.info.hints.get(index) {
            edits.insert(index, Some(t.to_hint(stored.family, &new_order).value));
        }
    }

    if edits.is_empty() {
        return None;
    }
    let mut out = new.clone();
    // The hints of `new` are `old`'s (checked above), so the indexes line up.
    let hints = std::mem::take(&mut out.info.hints);
    out.info.hints = hints
        .into_iter()
        .enumerate()
        .filter_map(|(i, mut h)| match edits.remove(&i) {
            Some(None) => None,
            Some(Some(value)) => {
                h.value = value;
                Some(h)
            }
            None => Some(h),
        })
        .collect();
    if out.info.hints == new.info.hints {
        return None;
    }
    report.removed.extend(local.removed);
    report.unlinked += local.unlinked;
    report.moved += local.moved;
    Some(out)
}

/// The PostScript hints among `hints` that parse, with their indexes.
fn ps_hints(hints: &[Hint], order: &NodeOrder) -> Vec<(usize, PsHint)> {
    hints.iter().enumerate().filter_map(|(i, h)| Some((i, PsHint::from_hint(i, h, order)?.ok()?))).collect()
}

/// The TrueType instructions among `hints` that parse, with their indexes, triple hints numbered as
/// [`crate::tt_instructions`] numbers them.
fn tt_instructions(hints: &[Hint], order: &NodeOrder) -> Vec<(usize, TtInstruction)> {
    let mut out: Vec<(usize, TtInstruction)> =
        hints.iter().enumerate().filter_map(|(i, h)| Some((i, TtInstruction::from_hint(i, h, order)?.ok()?))).collect();
    crate::tt::number_triples(out.iter_mut().map(|(_, t)| t));
    out
}

/// Whether every node of `p` keeps its reference.
fn map_keeps(p: TtPoint, map: &BTreeMap<NodeRef, Option<NodeRef>>) -> bool {
    let keeps = |r: NodeRef| map.get(&r).is_none_or(|v| *v == Some(r));
    match p {
        TtPoint::Node(r) => keeps(r),
        TtPoint::Intersection { a, b } => keeps(a) && keeps(b),
        TtPoint::Lsb | TtPoint::Rsb => true,
    }
}

fn kind_name(kind: &TtKind) -> &'static str {
    match kind {
        TtKind::Snap { .. } => "Snap",
        TtKind::Stem { .. } => "Stem",
        TtKind::Shift => "Shift",
        TtKind::Interpolate => "Interpolate",
        TtKind::Delta { .. } => "Delta",
    }
}

fn point_text(p: &TtPoint) -> String {
    match p {
        TtPoint::Node(r) => format!("node ({}, {})", r.path, r.node),
        TtPoint::Intersection { a, b } => format!("the intersection ({}, {}, {}, {})", a.path, a.node, b.path, b.node),
        TtPoint::Lsb => "lsb".to_string(),
        TtPoint::Rsb => "rsb".to_string(),
    }
}

/// The shape index of each path of the layer, in shape order.
fn path_slots(layer: &Layer) -> Vec<usize> {
    slots(&layer.shapes)
}

fn slots(shapes: &[Shape]) -> Vec<usize> {
    shapes.iter().enumerate().filter_map(|(i, s)| matches!(s, Shape::Path(_)).then_some(i)).collect()
}

/// A corner, cap or segment component or a brush the remap can follow: its index in the stored
/// hints, its glyph and kind for messages, the target its origin stores, and the node or extra
/// node it sits on in the model's order. A cap, segment component or brush stores one node.
struct Corner {
    index: usize,
    name: String,
    noun: &'static str,
    target: CornerTarget,
    point: TtPoint,
}

/// The layer's attachments (corner, cap and segment components and brushes) whose origin names a
/// path; `slots` and `order` are the layer's. Others are left alone.
fn corners(layer: &Layer, slots: &[usize], order: &NodeOrder) -> Vec<Corner> {
    let at = |shape: usize, node: usize| slots.binary_search(&shape).ok().map(|path| order.to_model(NodeRef::new(path, node)));
    layer
        .info
        .hints
        .iter()
        .enumerate()
        .filter_map(|(index, h)| {
            let (name, noun, target) = match corner_hint(h) {
                Ok(Some(c)) => (c.name, "corner component", c.target),
                _ => {
                    let a = attach::attachment(h).ok()??;
                    let (shape, node) = a.origin();
                    let noun = match a {
                        attach::Attachment::Cap(_) => "cap component",
                        attach::Attachment::Segment(_) => "segment component",
                        attach::Attachment::Brush(_) => "brush",
                    };
                    (a.name().to_string(), noun, CornerTarget::Node { shape, node })
                }
            };
            let point = match target {
                CornerTarget::Node { shape, node } => TtPoint::Node(at(shape, node)?),
                CornerTarget::Intersection { shape, node, other_shape, other_node } => {
                    TtPoint::Intersection { a: at(shape, node)?, b: at(other_shape, other_node)? }
                }
            };
            Some(Corner { index, name, noun, target, point })
        })
        .collect()
}

/// The layer's paths in shape order, as node references count them.
fn paths(layer: &Layer) -> Vec<&Path> {
    shape_paths(&layer.shapes)
}

fn shape_paths(shapes: &[Shape]) -> Vec<&Path> {
    shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Path(p) => Some(p),
            _ => None,
        })
        .collect()
}

fn on_curve(n: &Node) -> bool {
    n.kind != NodeKind::OffCurve
}

fn same_place(a: &Node, b: &Node) -> bool {
    (a.x - b.x).abs() <= SAME && (a.y - b.y).abs() <= SAME
}

fn same_nodes(a: &Path, b: &Path) -> bool {
    std::ptr::eq(a, b) || (a.nodes.len() == b.nodes.len() && a.nodes.iter().zip(&b.nodes).all(|(m, n)| m.kind == n.kind && same_place(m, n)))
}

/// The path of `new` that each path of `old` is, where all its nodes are at the places they were drawn at, in whatever order:
/// the one at the same index first. Each path of `new` is used once.
fn drawn_again(old: &[&Path], new: &[&Path]) -> Vec<Option<usize>> {
    let (was, now): (Vec<PathKey>, Vec<PathKey>) = (old.iter().map(|p| path_key(p)).collect(), new.iter().map(|p| path_key(p)).collect());
    let mut out: Vec<Option<usize>> = was.iter().enumerate().map(|(i, key)| (now.get(i) == Some(key)).then_some(i)).collect();
    let mut free: HashMap<&PathKey, Vec<usize>> = HashMap::new();
    for (i, key) in now.iter().enumerate().rev().filter(|(i, _)| out.get(*i).copied().flatten().is_none()) {
        free.entry(key).or_default().push(i);
    }
    for (slot, key) in out.iter_mut().zip(&was).filter(|(slot, _)| slot.is_none()) {
        *slot = free.get_mut(key).and_then(Vec::pop);
    }
    out
}

/// A node of `new` that a super-smooth node may be: how well it answers for it (in the path at the same index, with how many of
/// its handles, super-smooth), and how far it is from the place it was looked for at.
struct Candidate {
    rank: (bool, usize, bool),
    off: f64,
    at: NodeRef,
}

/// `old` with each super-smooth node at the one of its two places where it is to be looked for in `new` (module doc).
fn at_found_places<'a>(old: &[&'a Path], new: &[&Path]) -> Vec<Cow<'a, Path>> {
    if !old.iter().any(|p| p.has_super_smooth()) {
        return old.iter().map(|p| Cow::Borrowed(*p)).collect();
    }
    let grid = grid_of(new);
    let again = drawn_again(old, new);
    let others: HashSet<usize> = again.iter().flatten().copied().collect();
    let in_order = old.len() == new.len() && again.iter().enumerate().all(|(i, now)| now.is_none_or(|now| now == i));
    let best = |pi: usize, at: usize, place: Point| -> Option<Candidate> {
        let handles = old.get(pi).map(|p| neighbours(p, at)).unwrap_or_default();
        let (cx, cy) = cell(place.x, place.y);
        let cells = (-1..=1i64).flat_map(move |dx| (-1..=1i64).map(move |dy| (cx.saturating_add(dx), cy.saturating_add(dy))));
        let nodes = cells.filter_map(|at| grid.get(&at)).flatten().filter(|r| !others.contains(&r.path));
        nodes
            .filter_map(|r| {
                let path = new.get(r.path)?;
                let node = path.nodes.get(r.node)?;
                let off = (node.x - place.x).abs().max((node.y - place.y).abs());
                let beside = neighbours(path, r.node);
                let kept = handles.iter().flatten().filter(|h| beside.iter().flatten().any(|n| same_place(n, h))).count();
                let rank = (in_order && r.path == pi, kept, node.is_super_smooth());
                (on_curve(node) && off <= NEAR).then_some(Candidate { rank, off, at: *r })
            })
            .max_by(|a, b| a.rank.cmp(&b.rank).then(b.off.total_cmp(&a.off)))
    };
    let placed = |(pi, path): (usize, &&'a Path)| {
        let mut out = Cow::Borrowed(*path);
        if again.get(pi).copied().flatten().is_some() {
            return out;
        }
        for (at, node) in path.nodes.iter().enumerate().filter(|(_, n)| n.is_super_smooth()) {
            let Ok(to) = path.effective_place(at) else { continue };
            let stays = match (best(pi, at, node.point()), best(pi, at, to)) {
                (Some(drawn), Some(passed)) if drawn.at == passed.at => drawn.off <= passed.off,
                (Some(drawn), Some(passed)) => drawn.rank > passed.rank,
                (Some(drawn), None) => drawn.rank != (false, 0, false),
                (None, _) => false,
            };
            if !stays && let Some(node) = out.to_mut().nodes.get_mut(at) {
                node.move_to(to);
            }
        }
        out
    };
    old.iter().enumerate().map(placed).collect()
}

/// The new index of each path of `old` where `new` has more paths, those of `old` with the same nodes
/// and in the same order among them.
fn kept_paths(old: &[&Path], new: &[&Path]) -> Option<Vec<usize>> {
    if new.len() <= old.len() {
        return None;
    }
    let mut rest = new.iter().enumerate();
    old.iter().map(|path| rest.find(|(_, now)| same_nodes(path, now)).map(|(i, _)| i)).collect()
}

/// The grid cell of a place; coordinates are finite and bounded by the model's check, and the
/// casts saturate in any case.
fn cell(x: f64, y: f64) -> (i64, i64) {
    (x.floor() as i64, y.floor() as i64)
}

/// The nodes before and after `i` in `path` (wrapping on a closed path).
fn neighbours(path: &Path, i: usize) -> [Option<&Node>; 2] {
    let len = path.nodes.len();
    let prev = match i.checked_sub(1) {
        Some(p) => path.nodes.get(p),
        None if path.closed && len > 1 => path.nodes.last(),
        None => None,
    };
    let next = match path.nodes.get(i + 1) {
        Some(n) => Some(n),
        None if path.closed && len > 1 => path.nodes.first(),
        None => None,
    };
    [prev, next]
}

/// Where a node was, and its class.
#[derive(Clone, Copy)]
struct Place {
    x: f64,
    y: f64,
    on: bool,
}

impl Place {
    fn of(n: &Node) -> Self {
        Self { x: n.x, y: n.y, on: on_curve(n) }
    }

    /// Whether `n` is of this class and at this place.
    fn holds(self, n: &Node) -> bool {
        on_curve(n) == self.on && (n.x - self.x).abs() <= SAME && (n.y - self.y).abs() <= SAME
    }
}

struct Matcher<'a> {
    old: Vec<&'a Path>,
    new: Vec<&'a Path>,
    /// What the command says of its edit: it replaces the steps.
    known: Option<Known<'a>>,
    /// The new index of each old path, when paths were only added (step 0).
    kept: Option<Vec<usize>>,
    /// The new layer's nodes by grid cell, built on first use.
    grid: Option<Grid>,
    /// On-curve nodes of the new layer at places no old node had, built on first use.
    created: Option<Vec<NodeRef>>,
    /// The paths' node places, built on first use.
    keys: Option<Keys>,
    /// How references into each old path are found (module doc, steps 2 to 5).
    path_match: HashMap<usize, PathMatch>,
    /// What [`Matcher::certain`] works out, built on first use: the old layer's nodes by grid cell, and by index of a path,
    /// whether another old path is there now, and where its nodes are in another order.
    old_grid: Option<Grid>,
    taken: HashMap<usize, bool>,
    permuted: HashMap<usize, Option<usize>>,
}

/// Nodes by the grid cell of their place.
type Grid = HashMap<(i64, i64), Vec<NodeRef>>;

fn grid_of(paths: &[&Path]) -> Grid {
    let mut grid = Grid::new();
    for (pi, p) in paths.iter().enumerate() {
        for (ni, n) in p.nodes.iter().enumerate() {
            grid.entry(cell(n.x, n.y)).or_default().push(NodeRef::new(pi, ni));
        }
    }
    grid
}

/// The nodes of `paths` of the class and at the very place of `o`.
fn there<'g>(grid: &'g Grid, paths: &'g [&Path], o: Place) -> impl Iterator<Item = NodeRef> + 'g {
    let (cx, cy) = cell(o.x, o.y);
    let cells = (-1..=1i64).flat_map(move |dx| (-1..=1i64).map(move |dy| (cx.saturating_add(dx), cy.saturating_add(dy))));
    let nodes = cells.filter_map(move |at| grid.get(&at)).flatten().copied();
    nodes.filter(move |r| paths.get(r.path).and_then(|p| p.nodes.get(r.node)).is_some_and(|n| o.holds(n)))
}

/// The one thing of `found`, if there is no second.
fn only<T>(mut found: impl Iterator<Item = T>) -> Option<T> {
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// A path's node places and classes, sorted, so that two permutations of the same nodes have the
/// same key. Places are counted in steps of [`SAME`].
type PathKey = Vec<(bool, i64, i64)>;

struct Keys {
    old: Vec<PathKey>,
    new: Vec<PathKey>,
    /// How many old and how many new paths have each key.
    old_count: HashMap<PathKey, usize>,
    new_count: HashMap<PathKey, usize>,
    /// Every old path reappears permuted, one to one.
    rearranged: bool,
}

impl Keys {
    fn of(old: &[&Path], new: &[&Path]) -> Self {
        let (old, new): (Vec<PathKey>, Vec<PathKey>) = (old.iter().map(|p| path_key(p)).collect(), new.iter().map(|p| path_key(p)).collect());
        let count = |keys: &[PathKey]| {
            let mut c: HashMap<PathKey, usize> = HashMap::new();
            for k in keys {
                *c.entry(k.clone()).or_default() += 1;
            }
            c
        };
        let (old_count, new_count) = (count(&old), count(&new));
        let rearranged = old.len() == new.len() && old_count == new_count;
        Self { old, new, old_count, new_count, rearranged }
    }
}

/// How references into one old path are found after step 1.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PathMatch {
    /// Steps 2 and 4: the path's nodes were permuted; find each by its place.
    Permuted,
    /// Step 3: same classes in the same order; the node keeps its index.
    KeepIndex,
    /// Step 5: the structure changed; find the node by its place or treat it as gone.
    Changed,
}

fn path_key(p: &Path) -> PathKey {
    // Coordinates are finite and bounded by the model's check; the casts saturate in any case.
    let step = |v: f64| (v / SAME).round() as i64;
    let mut k: PathKey = p.nodes.iter().map(|n| (on_curve(n), step(n.x), step(n.y))).collect();
    k.sort_unstable();
    k
}

impl<'a> Matcher<'a> {
    fn of(old: Vec<&'a Path>, new: Vec<&'a Path>, known: Option<Known<'a>>) -> Self {
        let kept = kept_paths(&old, &new);
        Self {
            old,
            new,
            known,
            kept,
            grid: None,
            created: None,
            keys: None,
            path_match: HashMap::new(),
            old_grid: None,
            taken: HashMap::new(),
            permuted: HashMap::new(),
        }
    }
}

impl Matcher<'_> {
    fn old_node(&self, r: NodeRef) -> Option<&Node> {
        self.old.get(r.path)?.nodes.get(r.node)
    }

    fn new_node(&self, r: NodeRef) -> Option<&Node> {
        self.new.get(r.path)?.nodes.get(r.node)
    }

    /// Where `r` is after the edit: `Some(Some(new))`, `Some(None)` when its node is gone, `None`
    /// when it dangled before.
    fn locate(&mut self, r: NodeRef) -> Option<Option<NodeRef>> {
        let o = self.old_node(r).map(Place::of)?;
        if let Some(known) = self.known {
            let len = self.old.get(r.path)?.nodes.len();
            return Some(known.locate(r, len).filter(|n| self.new_node(*n).is_some()));
        }
        if let Some(path) = self.kept.as_ref().and_then(|paths| paths.get(r.path)) {
            return Some(Some(NodeRef::new(*path, r.node)));
        }
        if self.new_node(r).is_some_and(|n| o.holds(n)) {
            return Some(Some(r));
        }
        match self.path_match(r.path) {
            PathMatch::KeepIndex => Some(Some(r)),
            PathMatch::Permuted | PathMatch::Changed => Some(self.by_place(r, o)),
        }
    }

    fn path_match(&mut self, path: usize) -> PathMatch {
        if let Some(m) = self.path_match.get(&path) {
            return *m;
        }
        let m = self.decide(path);
        self.path_match.insert(path, m);
        m
    }

    fn decide(&mut self, path: usize) -> PathMatch {
        let Some(old) = self.old.get(path).copied() else { return PathMatch::Changed };
        let (old_paths, new_paths) = (&self.old, &self.new);
        let keys = self.keys.get_or_insert_with(|| Keys::of(old_paths, new_paths));
        let Some(mine) = keys.old.get(path) else { return PathMatch::Changed };
        if keys.rearranged || keys.new.get(path) == Some(mine) {
            return PathMatch::Permuted;
        }
        let other_index = keys.new_count.contains_key(mine);
        match self.new.get(path) {
            Some(b) if old.nodes.len() == b.nodes.len() && old.nodes.iter().zip(&b.nodes).all(|(m, n)| on_curve(m) == on_curve(n)) => {
                PathMatch::KeepIndex
            }
            _ if other_index => PathMatch::Permuted,
            _ => PathMatch::Changed,
        }
    }

    fn grid(&mut self) -> &Grid {
        let new = &self.new;
        self.grid.get_or_insert_with(|| grid_of(new))
    }

    fn keys(&mut self) -> &Keys {
        let (old, new) = (&self.old, &self.new);
        self.keys.get_or_insert_with(|| Keys::of(old, new))
    }

    /// Where `r` is after the edit, when only one node can be meant ([`certain_nodes`]).
    fn certain(&mut self, r: NodeRef) -> Option<NodeRef> {
        let o = self.old_node(r).map(Place::of)?;
        if let Some(path) = self.kept.as_ref().and_then(|paths| paths.get(r.path)) {
            return Some(NodeRef::new(*path, r.node));
        }
        let taken = self.is_taken(r.path);
        // Of two nodes at one place in a path that lost one, it can't be told which is left.
        let as_long = self.old.get(r.path).map(|p| p.nodes.len()) == self.new.get(r.path).map(|p| p.nodes.len());
        if !taken && as_long && self.new_node(r).is_some_and(|n| o.holds(n)) {
            return Some(r);
        }
        if let Some(path) = self.permuted(r.path) {
            self.grid();
            return only(there(self.grid.as_ref()?, &self.new, o).filter(|n| n.path == path));
        }
        let in_place = !taken && self.old.len() == self.new.len();
        if in_place && matches!(self.path_match(r.path), PathMatch::KeepIndex) {
            return Some(r);
        }
        self.grid();
        let old = &self.old;
        let was = self.old_grid.get_or_insert_with(|| grid_of(old));
        // A path in its place lost or gained nodes: those of another path at the same place are not meant.
        let meant = |n: &NodeRef| !in_place || n.path == r.path;
        only(there(was, old, o).filter(meant))?;
        only(there(self.grid.as_ref()?, &self.new, o).filter(meant))
    }

    /// Whether the path at index `path` is another one of the old paths now, or could be one: of two paths alike, one went.
    fn is_taken(&mut self, path: usize) -> bool {
        if let Some(taken) = self.taken.get(&path) {
            return *taken;
        }
        let keys = self.keys();
        let taken = keys.new.get(path).is_some_and(|now| {
            let alike = keys.old_count.get(now).copied().unwrap_or(0);
            if keys.old.get(path) == Some(now) { alike > 1 && keys.old.len() != keys.new.len() } else { alike > 0 }
        });
        self.taken.insert(path, taken);
        taken
    }

    /// The index of the path that has the nodes of the old path `path`, each at its place, in whatever order.
    fn permuted(&mut self, path: usize) -> Option<usize> {
        if let Some(found) = self.permuted.get(&path) {
            return *found;
        }
        let taken = self.is_taken(path);
        let keys = self.keys();
        let found = keys.old.get(path).and_then(|mine| {
            if !taken && keys.new.get(path) == Some(mine) {
                return Some(path);
            }
            let one = |count: &HashMap<PathKey, usize>| count.get(mine) == Some(&1);
            if one(&keys.old_count) && one(&keys.new_count) { keys.new.iter().position(|now| now == mine) } else { None }
        });
        self.permuted.insert(path, found);
        found
    }

    /// Steps 2, 4 and 5 of the module doc.
    fn by_place(&mut self, r: NodeRef, o: Place) -> Option<NodeRef> {
        let (cx, cy) = cell(o.x, o.y);
        let mut near: Vec<NodeRef> = Vec::new();
        let grid = self.grid();
        for dx in -1..=1i64 {
            for dy in -1..=1i64 {
                if let Some(list) = grid.get(&(cx.saturating_add(dx), cy.saturating_add(dy))) {
                    near.extend(list);
                }
            }
        }
        let mut best: Vec<(f64, NodeRef)> = near
            .into_iter()
            .filter_map(|c| {
                let n = self.new_node(c)?;
                let (dx, dy) = ((n.x - o.x).abs(), (n.y - o.y).abs());
                (on_curve(n) == o.on && dx <= NEAR && dy <= NEAR).then_some((dx.max(dy), c))
            })
            .collect();
        let closest = best.iter().map(|(d, _)| *d).fold(f64::INFINITY, f64::min);
        best.retain(|(d, _)| *d <= closest + SAME);
        if best.len() <= 1 {
            return best.first().map(|(_, c)| *c);
        }
        let old_side: Vec<&Node> = self.old.get(r.path).map(|p| neighbours(p, r.node).into_iter().flatten().collect()).unwrap_or_default();
        best.into_iter()
            .map(|(_, c)| {
                let matched = self
                    .new
                    .get(c.path)
                    .map(|p| {
                        let side: Vec<&Node> = neighbours(p, c.node).into_iter().flatten().collect();
                        old_side.iter().filter(|o| side.iter().any(|n| same_place(n, o))).count()
                    })
                    .unwrap_or(0);
                ((c.path != r.path, usize::MAX - matched, c.node.abs_diff(r.node)), c)
            })
            .min_by_key(|(k, _)| *k)
            .map(|(_, c)| c)
    }

    /// `p` after the edit, and whether it moved to a node the overlap removal created; `None`
    /// when it is removed.
    fn point_after(&mut self, p: TtPoint, map: &BTreeMap<NodeRef, Option<NodeRef>>, overlap: bool) -> Option<(TtPoint, bool)> {
        // A reference not in the map dangled before the edit and is kept as it was.
        let after = |r: NodeRef| map.get(&r).copied().unwrap_or(Some(r));
        match p {
            TtPoint::Lsb | TtPoint::Rsb => Some((p, false)),
            TtPoint::Node(r) => match after(r) {
                Some(n) => Some((TtPoint::Node(n), false)),
                None if overlap => {
                    let o = self.old_node(r).map(Place::of)?;
                    self.nearest_created(o.x, o.y).map(|n| (TtPoint::Node(n), true))
                }
                None => None,
            },
            TtPoint::Intersection { a, b } => {
                if overlap && !map_keeps(p, map) {
                    let (x, y) = self.intersection(a, b)?;
                    return self.nearest_created(x, y).map(|n| (TtPoint::Node(n), true));
                }
                Some((TtPoint::Intersection { a: after(a)?, b: after(b)? }, false))
            }
        }
    }

    /// Where the segments ending at `a` and `b` cross, by their chords; the middle of the two
    /// end nodes when the chords are parallel.
    fn intersection(&self, a: NodeRef, b: NodeRef) -> Option<(f64, f64)> {
        let chord = |r: NodeRef| -> Option<((f64, f64), (f64, f64))> {
            let path = self.old.get(r.path)?;
            let end = path.nodes.get(r.node)?;
            let len = path.nodes.len();
            let start = (1..len).map(|k| (r.node + len - k) % len).filter_map(|i| path.nodes.get(i)).find(|n| on_curve(n))?;
            Some(((start.x, start.y), (end.x, end.y)))
        };
        let ((x1, y1), (x2, y2)) = chord(a)?;
        let ((x3, y3), (x4, y4)) = chord(b)?;
        let d = (x1 - x2) * (y3 - y4) - (y1 - y2) * (x3 - x4);
        if d.abs() < SAME {
            return Some(((x2 + x4) / 2.0, (y2 + y4) / 2.0));
        }
        let t = ((x1 - x3) * (y3 - y4) - (y1 - y3) * (x3 - x4)) / d;
        let p = (x1 + t * (x2 - x1), y1 + t * (y2 - y1));
        (p.0.is_finite() && p.1.is_finite()).then_some(p)
    }

    fn nearest_created(&mut self, x: f64, y: f64) -> Option<NodeRef> {
        if self.created.is_none() {
            let mut old_places: HashMap<(i64, i64), Vec<&Node>> = HashMap::new();
            for n in self.old.iter().flat_map(|p| &p.nodes) {
                old_places.entry(cell(n.x, n.y)).or_default().push(n);
            }
            let mut created = Vec::new();
            for (pi, p) in self.new.iter().enumerate() {
                for (ni, n) in p.nodes.iter().enumerate() {
                    let (cx, cy) = cell(n.x, n.y);
                    let known = (-1..=1i64)
                        .flat_map(|dx| (-1..=1i64).map(move |dy| (cx.saturating_add(dx), cy.saturating_add(dy))))
                        .filter_map(|k| old_places.get(&k))
                        .flatten()
                        .any(|o| same_place(o, n));
                    if on_curve(n) && !known {
                        created.push(NodeRef::new(pi, ni));
                    }
                }
            }
            self.created = Some(created);
        }
        let created = self.created.as_deref().unwrap_or_default();
        created.iter().filter_map(|c| self.new_node(*c).map(|n| ((n.x - x).hypot(n.y - y), *c))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, c)| c)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod tests;
