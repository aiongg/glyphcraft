//! Which shape, node, guide, note and hint of a layer is which after an edit.
//!
//! A layer is compared with itself before the edit, its outline and its background together, so that swapping the two changes no id:
//!
//! 1. An id that was in the layer before stays with what has it. Of several (a copy brings the id of its original along) it is the
//!    one on the same side, then the one that is as it was, then the one at the same index, then the first. A path with the id of
//!    one that was there, copies included, is a path of this layer, and the ids of its nodes count. Those in any other path say
//!    nothing: a path of another layer brings nodes with numbers that belong to others here.
//! 2. A shape or node without such an id is looked for among those that are gone from its side of the layer: a path or a node at
//!    the very same place where only one can be meant, or a shape at the same index that is made up alike. So the nodes keep their
//!    ids when a command draws the outline anew, or puts that of another layer in its place. By their index in a path they are found
//!    only when none of its nodes is known and their places don't say otherwise ([`in_step`]). Whatever is not found is new.
//!    A super-smooth node has two places: where it was drawn, and where the outline passed it ([`Path::effective_place`]). An edit
//!    that splits a curve beside it or draws the outline anew writes it at the second one, on the grid as the case may be. Of the
//!    nodes at the two places it is the one with more of its handles, then a super-smooth one, then the one in the outline
//!    ([`answer`]). One where it was drawn that has none of this, in a path that is not known to be its own, is not that node.
//! 3. Guides, notes and hints are never looked for. One without an id of the layer is new, and what it says of nodes stands as it is.
//!
//! What this can't tell is a single node of another layer in a path of this one: whoever puts it there takes its id away first
//! ([`Node::anew`]).

use std::cell::OnceCell;
use std::cmp::{Ordering as Order, Reverse};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use glyphcraft_geom::Point;

use super::{Ids, NodeId, ShapeId};
use crate::{Annotation, Font, Glyph, Guide, Hint, Layer, LayerSide, Node, NodeKind, Path, Renamed, Shape};

/// Places closer than this are the same place.
const SAME: f64 = 1e-6;

/// How far from its place, along x and along y, the node can lie that one became one with ([`Kept::node`]), and a super-smooth node
/// that was put on the grid.
const NEAR: f64 = 0.5;

/// The most nodes of one unit square that are asked for that. More lie there only in a file made to be slow.
const MAX_NEAR: usize = 64;

/// The documents that were opened so far.
static DOCUMENTS: AtomicU32 = AtomicU32::new(0);

/// Of a layer's outline, then of its background.
type Both<T> = [T; 2];

/// A side of a layer and an index in one of its lists.
type Place = (usize, usize);

impl Node {
    /// The node without its id: a node of another layer, glyph or font has the number of another one in the path it is put into.
    pub fn anew(mut self) -> Node {
        self.id = NodeId::default();
        self
    }

    /// Makes the node one of `kind`. One that goes on the curve or off it is another node than it was.
    pub fn set_kind(&mut self, kind: NodeKind) {
        let class = self.on_curve();
        self.kind = kind;
        if self.on_curve() != class {
            self.id = NodeId::default();
        }
    }
}

impl Layer {
    /// Takes all ids away, for a layer that becomes another one than it was.
    pub fn forget_ids(&mut self) {
        let numbers = Numbers::none(&sides(self));
        numbers.write(self);
    }
}

impl Shape {
    /// The shape as one that is none of those before it ([`ShapeId::ANEW`]).
    pub fn anew(mut self) -> Shape {
        self.set_id(ShapeId::ANEW);
        self
    }
}

/// What has a [`ShapeId`].
trait Marked: PartialEq {
    fn mark(&self) -> ShapeId;
    fn set_mark(&mut self, id: ShapeId);
}

impl Marked for Shape {
    fn mark(&self) -> ShapeId {
        self.id()
    }
    fn set_mark(&mut self, id: ShapeId) {
        self.set_id(id);
    }
}

impl Marked for Guide {
    fn mark(&self) -> ShapeId {
        self.id
    }
    fn set_mark(&mut self, id: ShapeId) {
        self.id = id;
    }
}

impl Marked for Annotation {
    fn mark(&self) -> ShapeId {
        self.id
    }
    fn set_mark(&mut self, id: ShapeId) {
        self.id = id;
    }
}

impl Marked for Hint {
    fn mark(&self) -> ShapeId {
        self.id
    }
    fn set_mark(&mut self, id: ShapeId) {
        self.id = id;
    }
}

/// What has ids on one side of a layer.
#[derive(Clone, Copy, Default)]
struct Side<'a> {
    shapes: &'a [Shape],
    guides: &'a [Guide],
    notes: &'a [Annotation],
    hints: &'a [Hint],
}

fn sides(layer: &Layer) -> Both<Side<'_>> {
    let info = &*layer.info;
    let front = Side { shapes: &layer.shapes, guides: &info.guides, notes: &info.annotations, hints: &info.hints };
    let back = info.background.as_ref().map(|b| Side { shapes: &b.shapes, guides: &b.guides, notes: &b.annotations, hints: &b.hints });
    [front, back.unwrap_or_default()]
}

fn paths<'a>(sides: &Both<Side<'a>>) -> impl Iterator<Item = &'a Path> + use<'a> {
    let [front, back] = *sides;
    front.shapes.iter().chain(back.shapes).filter_map(|shape| match shape {
        Shape::Path(path) => Some(path),
        _ => None,
    })
}

fn at<T>(lists: Both<&[T]>, (side, nth): Place) -> Option<&T> {
    lists.get(side).and_then(|list| list.get(nth))
}

/// The ids a layer gets, each list in the order of what it is for. The nodes are those of all paths, one after another.
struct Numbers {
    shapes: Both<Vec<ShapeId>>,
    nodes: Vec<NodeId>,
    guides: Both<Vec<ShapeId>>,
    notes: Both<Vec<ShapeId>>,
    hints: Both<Vec<ShapeId>>,
}

impl Numbers {
    fn none(of: &Both<Side<'_>>) -> Numbers {
        let empty = |len: usize| vec![ShapeId::default(); len];
        Numbers {
            shapes: of.map(|side| empty(side.shapes.len())),
            nodes: vec![NodeId::default(); paths(of).map(|path| path.nodes.len()).sum()],
            guides: of.map(|side| empty(side.guides.len())),
            notes: of.map(|side| empty(side.notes.len())),
            hints: of.map(|side| empty(side.hints.len())),
        }
    }

    fn write(self, layer: &mut Layer) {
        fn put<T: Marked>(list: &mut [T], ids: &[ShapeId]) {
            list.iter_mut().zip(ids).for_each(|(one, id)| one.set_mark(*id));
        }
        fn put_shapes(shapes: &mut [Shape], ids: &[ShapeId], nodes: &mut impl Iterator<Item = NodeId>) {
            put(shapes, ids);
            for shape in shapes {
                let Shape::Path(path) = shape else { continue };
                for (node, id) in path.nodes.iter_mut().zip(nodes.by_ref()) {
                    node.id = id;
                }
            }
        }
        let Numbers { shapes: [front, back], nodes, guides: [guides, back_guides], notes: [notes, back_notes], hints: [hints, back_hints] } = self;
        let mut nodes = nodes.into_iter();
        put_shapes(&mut layer.shapes, &front, &mut nodes);
        let info = &*layer.info;
        // Writing through the box of a layer that has none of this would make one.
        if info.background.is_none() && guides.is_empty() && notes.is_empty() && hints.is_empty() {
            return;
        }
        let info = &mut *layer.info;
        put(&mut info.guides, &guides);
        put(&mut info.annotations, &notes);
        put(&mut info.hints, &hints);
        if let Some(b) = &mut info.background {
            put_shapes(&mut b.shapes, &back, &mut nodes);
            put(&mut b.guides, &back_guides);
            put(&mut b.annotations, &back_notes);
            put(&mut b.hints, &back_hints);
        }
    }
}

/// Whether everything in `now` has an id and all are those of `was`, in the same order: nothing came, went or changed places, and no
/// node went on the curve or off it.
fn as_before(now: &Layer, was: &Layer) -> bool {
    fn same<T: Marked>(now: &[T], was: &[T]) -> bool {
        now.len() == was.len() && now.iter().zip(was).all(|(a, b)| a.mark() == b.mark() && !a.mark().is_none())
    }
    let (now, was) = (sides(now), sides(was));
    now.iter().zip(&was).all(|(a, b)| same(a.shapes, b.shapes) && same(a.guides, b.guides) && same(a.notes, b.notes) && same(a.hints, b.hints))
        && paths(&now).zip(paths(&was)).all(|(a, b)| {
            a.nodes.len() == b.nodes.len()
                && a.nodes.iter().zip(&b.nodes).all(|(m, n)| m.id == n.id && !m.id.is_none() && m.on_curve() == n.on_curve())
        })
}

/// Whether everything in `layer` has an id, each its own, the shapes one of `document` if that is given.
fn is_numbered(layer: &Layer, document: Option<u32>) -> bool {
    let both = sides(layer);
    let mut shapes: Vec<ShapeId> = Vec::new();
    for side in &both {
        shapes.extend(side.shapes.iter().map(Marked::mark));
        shapes.extend(side.guides.iter().map(Marked::mark));
        shapes.extend(side.notes.iter().map(Marked::mark));
        shapes.extend(side.hints.iter().map(Marked::mark));
    }
    if shapes.iter().any(|id| id.is_none() || document.is_some_and(|document| id.document != document)) {
        return false;
    }
    let mut nodes: Vec<NodeId> = paths(&both).flat_map(|path| &path.nodes).map(|node| node.id).collect();
    shapes.sort_unstable();
    nodes.sort_unstable();
    let twice = shapes.windows(2).any(|two| two.first() == two.last()) || nodes.windows(2).any(|two| two.first() == two.last());
    !twice && nodes.first().is_none_or(|lowest| !lowest.is_none())
}

fn highest_node(layer: &Layer) -> u32 {
    paths(&sides(layer)).flat_map(|path| &path.nodes).map(|node| node.id.number()).max().unwrap_or(0)
}

/// Gives the new shapes of a document and the new nodes of one layer their numbers.
struct Count<'a> {
    ids: &'a mut Ids,
    /// The highest number a node of this layer has got.
    node: u32,
    /// The numbers of this layer's nodes before and after the edit, sorted, once there is no higher one, and the last that was
    /// looked at.
    used: Option<(Vec<u32>, u32)>,
}

impl Count<'_> {
    fn shape(&mut self) -> ShapeId {
        self.ids.next_shape()
    }

    /// `known` are all numbers that are in use in the layer.
    fn node(&mut self, known: impl FnOnce() -> Vec<u32>) -> NodeId {
        if self.node < NodeId::LAST {
            self.node += 1;
            return NodeId::of(self.node);
        }
        let (used, last) = self.used.get_or_insert_with(|| {
            let mut used = known();
            used.sort_unstable();
            (used, 0)
        });
        // A layer can't have as many nodes as there are numbers, so one is free.
        while *last < NodeId::LAST {
            *last += 1;
            if used.binary_search(last).is_err() {
                return NodeId::of(*last);
            }
        }
        NodeId::default()
    }
}

impl Ids {
    fn next_shape(&mut self) -> ShapeId {
        if self.document == 0 || self.shape == u32::MAX {
            self.begin_document();
        }
        self.shape += 1;
        ShapeId { document: self.document, number: self.shape }
    }

    fn begin_document(&mut self) {
        self.document = DOCUMENTS.fetch_add(1, Ordering::Relaxed).wrapping_add(1).max(1);
        self.shape = 0;
    }

    /// Numbers what is in the layers and among the guides of `font`, which is being opened, by its order, whatever ids it brings.
    /// Where the document is `alone` in its session, a glyph it shares with a state of another document keeps the ids it has there,
    /// and with them stays shared: no glyph can come from that other document into this one.
    pub(super) fn open_shapes(&mut self, font: &mut Font, alone: bool) {
        // Also a document without a shape has its number: the first one that comes has the same id in every preview of a change.
        self.begin_document();
        let shared = font.glyphs.is_shared();
        for i in 0..font.glyphs.len() {
            let Some(glyph) = font.glyphs.as_arcs().get(i) else { continue };
            if alone && (shared || Arc::strong_count(glyph) > 1) && glyph.layers.iter().all(|layer| is_numbered(layer, None)) {
                self.node = glyph.layers.iter().map(highest_node).fold(self.node, u32::max);
                continue;
            }
            let Some(mut glyph) = font.glyphs.get_mut_at(i) else { continue };
            for layer in &mut glyph.layers {
                let mut numbers = Numbers::none(&sides(layer));
                let Numbers { shapes, nodes, guides, notes, hints } = &mut numbers;
                for id in shapes.iter_mut().chain(guides).chain(notes).chain(hints).flatten() {
                    *id = self.next_shape();
                }
                for (id, number) in nodes.iter_mut().zip(1..) {
                    *id = NodeId::of(number);
                }
                self.node = self.node.max(u32::try_from(nodes.len()).unwrap_or(NodeId::LAST).min(NodeId::LAST));
                numbers.write(layer);
            }
        }
        let mut guides: Vec<ShapeId> = font.masters.iter().flat_map(|master| &master.guides).map(|guide| guide.id).collect();
        guides.sort_unstable();
        let numbered = guides.first().is_none_or(|lowest| !lowest.is_none()) && !guides.windows(2).any(|two| two.first() == two.last());
        if !(guides.is_empty() || alone && numbered && Arc::strong_count(&font.masters) > 1) {
            for guide in Arc::make_mut(&mut font.masters).iter_mut().flat_map(|master| &mut master.guides) {
                guide.id = self.next_shape();
            }
        }
    }

    /// Numbers what an edit that began with `before` and renamed `renames` made, moved or replaced in the layers and among the guides
    /// of `font`. A glyph both fonts share costs one comparison, a layer where nothing came, went or changed places one look at each
    /// of its ids.
    /// `states` are the layers it put back ([`Ids::number_with`]).
    pub(super) fn number_shapes(&mut self, font: &mut Font, before: &Font, renames: &[Renamed], states: &HashSet<(String, String)>) {
        self.number_guides(font, before);
        if std::ptr::eq(font.glyphs.as_arcs(), before.glyphs.as_arcs()) {
            return;
        }
        let mut names: HashMap<&str, Option<&str>> = renames.iter().map(|r| (r.to.as_str(), Some(r.from.as_str()))).collect();
        for r in renames {
            names.entry(&r.from).or_insert(None);
        }
        let mut highest = self.node;
        for i in 0..font.glyphs.len() {
            let Some(glyph) = font.glyphs.as_arcs().get(i) else { continue };
            // Most edits rename nothing and leave the glyphs where they were: the lookup by name is for the others.
            let there = before.glyphs.as_arcs().get(i).filter(|there| names.is_empty() && (Arc::ptr_eq(there, glyph) || there.name == glyph.name));
            let was = there.or_else(|| match names.get(glyph.name.as_str()) {
                Some(from) => before.glyphs.get((*from)?),
                None => before.glyphs.get(&glyph.name),
            });
            if was.is_some_and(|was| Arc::ptr_eq(was, glyph)) {
                continue;
            }
            let document = Some(self.document);
            let is_state =
                |layer: &Layer| !states.is_empty() && states.contains(&(glyph.name.clone(), layer.id.clone())) && is_numbered(layer, document);
            let found = self.number_glyph(glyph, was.map(|was| &**was), &mut highest, is_state);
            write_to(font, i, found);
        }
        self.node = highest;
    }

    /// The ids for the layers of `glyph` that need other ones than they have, compared with those of `was`; `right` tells the ones
    /// that are not to be asked about. Each layer counts on from the same number, and `highest` is the furthest one came.
    fn number_glyph(&mut self, glyph: &Glyph, was: Option<&Glyph>, highest: &mut u32, right: impl Fn(&Layer) -> bool) -> Vec<(usize, Numbers)> {
        let mut found = Vec::new();
        for (nth, layer) in glyph.layers.iter().enumerate() {
            let at_nth = was.and_then(|was| was.layers.get(nth)).filter(|there| there.id == layer.id);
            let there = at_nth.or_else(|| was.and_then(|was| was.layers.iter().find(|there| there.id == layer.id)));
            if there.is_some_and(|there| as_before(layer, there)) || right(layer) {
                continue;
            }
            let node = self.node;
            let mut count = Count { ids: &mut *self, node, used: None };
            found.push((nth, number_layer(layer, there, &mut count)));
            *highest = count.node.max(*highest);
        }
        found
    }

    fn number_guides(&mut self, font: &mut Font, before: &Font) {
        if Arc::ptr_eq(&font.masters, &before.masters) {
            return;
        }
        let mut found = Vec::new();
        for (nth, master) in font.masters.iter().enumerate().filter(|(_, master)| !master.guides.is_empty()) {
            let was = before.masters.iter().find(|was| was.id == master.id).map(|was| was.guides.as_slice()).unwrap_or_default();
            let [ids, _] = self.number_list([master.guides.as_slice(), &[]], [was, &[]]);
            if master.guides.iter().zip(&ids).any(|(guide, id)| guide.id != *id) {
                found.push((nth, ids));
            }
        }
        if found.is_empty() {
            return;
        }
        let masters = Arc::make_mut(&mut font.masters);
        for (nth, ids) in found {
            let guides = masters.get_mut(nth).into_iter().flat_map(|master| &mut master.guides);
            guides.zip(ids).for_each(|(guide, id)| guide.id = id);
        }
    }

    /// The ids of guides, notes or hints: what has none that was there before is new.
    fn number_list<T: Marked>(&mut self, now: Both<&[T]>, was: Both<&[T]>) -> Both<Vec<ShapeId>> {
        let known = known(was);
        let stay = stay(now, was, &known);
        let mut lists = now
            .iter()
            .zip(&stay)
            .map(|(list, stay)| list.iter().zip(stay).map(|(one, stays)| if stays.is_some() { one.mark() } else { self.next_shape() }).collect());
        [lists.next().unwrap_or_default(), lists.next().unwrap_or_default()]
    }

    /// Makes the glyphs of `font`, which was read from a file or put together from states of the document, glyphs of the document
    /// that is `known` as it is now. One that says the same as there is the one there, which saves its memory as well.
    pub(super) fn number_state_shapes(&mut self, font: &mut Font, known: &Font) {
        self.number_guides(font, known);
        let mut highest = self.node;
        for i in 0..font.glyphs.len() {
            let Some(glyph) = font.glyphs.as_arcs().get(i) else { continue };
            let there = known.glyphs.get(&glyph.name);
            match there {
                Some(there) if Arc::ptr_eq(there, glyph) => {}
                Some(there) if there == glyph => {
                    let there = Arc::clone(there);
                    font.glyphs.share_at(i, there);
                }
                _ => {
                    // A layer of an earlier state has the numbers of the document, some of which `known` may have lost.
                    let document = Some(self.document);
                    let found = self.number_glyph(glyph, there.map(|there| &**there), &mut highest, |layer| is_numbered(layer, document));
                    write_to(font, i, found);
                }
            }
        }
        self.node = highest;
    }

    /// Counts on from the numbers in those glyphs and guides of `font` that `known` does not share with it.
    pub(super) fn go_on_past_shapes(&mut self, font: &Font, known: &Font) {
        let mut shapes = self.shape;
        let mut see = |id: ShapeId| {
            if id.document == self.document {
                shapes = shapes.max(id.number);
            }
        };
        if !Arc::ptr_eq(&font.masters, &known.masters) {
            font.masters.iter().flat_map(|master| &master.guides).for_each(|guide| see(guide.id));
        }
        for (i, glyph) in font.glyphs.iter().enumerate() {
            let there = known.glyphs.as_arcs().get(i).filter(|there| there.name == glyph.name).or_else(|| known.glyphs.get(&glyph.name));
            if there.is_some_and(|there| Arc::ptr_eq(there, glyph)) {
                continue;
            }
            for layer in &glyph.layers {
                self.node = self.node.max(highest_node(layer));
                for side in &sides(layer) {
                    side.shapes.iter().for_each(|one| see(one.mark()));
                    side.guides.iter().for_each(|one| see(one.mark()));
                    side.notes.iter().for_each(|one| see(one.mark()));
                    side.hints.iter().for_each(|one| see(one.mark()));
                }
            }
        }
        self.shape = shapes;
    }

    pub(super) fn go_on_from_shapes(&mut self, other: Ids) {
        self.node = self.node.max(other.node);
        // A document that got another number began to count anew with it.
        if self.document == other.document {
            self.shape = self.shape.max(other.shape);
        } else if self.document < other.document {
            (self.document, self.shape) = (other.document, other.shape);
        }
    }
}

fn write_to(font: &mut Font, glyph: usize, found: Vec<(usize, Numbers)>) {
    if found.is_empty() {
        return;
    }
    let Some(mut glyph) = font.glyphs.get_mut_at(glyph) else { return };
    for (layer, numbers) in found {
        if let Some(layer) = glyph.layers.get_mut(layer) {
            numbers.write(layer);
        }
    }
}

/// The ids in `lists` with the place of each, sorted.
fn known<T: Marked>(lists: Both<&[T]>) -> Vec<(ShapeId, Place)> {
    let places = lists.into_iter().enumerate().flat_map(|(side, list)| list.iter().enumerate().map(move |(nth, one)| (one.mark(), (side, nth))));
    let mut known: Vec<(ShapeId, Place)> = places.filter(|(id, _)| !id.is_none()).collect();
    known.sort_unstable();
    known
}

fn find<I: Ord, T: Copy>(known: &[(I, T)], id: &I) -> Option<(usize, T)> {
    let at = known.binary_search_by(|(one, _)| one.cmp(id)).ok()?;
    known.get(at).map(|(_, there)| (at, *there))
}

/// Which place in `was` each of `now` keeps the id of: rule 1.
fn stay<T: Marked>(now: Both<&[T]>, was: Both<&[T]>, known: &[(ShapeId, Place)]) -> Both<Vec<Option<Place>>> {
    let mut owners: Vec<Option<Place>> = vec![None; known.len()];
    for (side, list) in now.iter().enumerate() {
        for (nth, one) in list.iter().enumerate() {
            let Some((id, there)) = find(known, &one.mark()) else { continue };
            let rank = |place: Place| (place.0 == there.0, at(now, place) == at(was, there), place.1 == there.1);
            if let Some(owner) = owners.get_mut(id)
                && owner.is_none_or(|first| rank((side, nth)) > rank(first))
            {
                *owner = Some((side, nth));
            }
        }
    }
    let mut stay = now.map(|list| vec![None; list.len()]);
    for (owner, (_, there)) in owners.into_iter().zip(known) {
        if let Some((side, nth)) = owner
            && let Some(slot) = stay.get_mut(side).and_then(|list| list.get_mut(nth))
        {
            *slot = Some(*there);
        }
    }
    stay
}

/// A node of a layer and where it is.
struct Spot<'a> {
    node: &'a Node,
    path: &'a Path,
    side: usize,
    shape: usize,
    nth: usize,
}

impl Spot<'_> {
    /// Whether its path is none of those before ([`ShapeId::ANEW`]).
    fn is_anew(&self) -> bool {
        self.path.id == ShapeId::ANEW
    }

    /// Where the outline passes the node, if it is super-smooth and that is another place than the one it is drawn at.
    fn passed(&self) -> Option<Point> {
        if !self.node.is_super_smooth() {
            return None;
        }
        let place = self.path.effective_place(self.nth).ok()?;
        (place.x.is_finite() && place.y.is_finite() && apart(self.node, place) > SAME).then_some(place)
    }

    /// Whether `now` lies where this node was drawn, or where the outline passed it.
    fn lies_at(&self, now: &Node) -> bool {
        key(self.node) == key(now) || (now.on_curve() && self.passed().is_some_and(|place| apart(now, place) <= NEAR))
    }

    /// The nodes before and after it in its path.
    fn beside(&self) -> [Option<Key>; 2] {
        [-1, 1].map(|by| self.path.beside(self.nth, by).map(key))
    }
}

/// All nodes of a layer, path after path, as [`Numbers::nodes`] lists them.
struct Nodes<'a> {
    list: Vec<Spot<'a>>,
    /// Where the nodes of each shape begin in the list, and where those of the last one end.
    starts: Both<Vec<usize>>,
}

impl<'a> Nodes<'a> {
    fn of(both: &Both<Side<'a>>) -> Nodes<'a> {
        let mut list = Vec::with_capacity(paths(both).map(|path| path.nodes.len()).sum());
        let mut starts = [Vec::new(), Vec::new()];
        for (side, (one, starts)) in both.iter().zip(&mut starts).enumerate() {
            for (shape, of) in one.shapes.iter().enumerate() {
                starts.push(list.len());
                if let Shape::Path(path) = of {
                    list.extend(path.nodes.iter().enumerate().map(|(nth, node)| Spot { node, path, side, shape, nth }));
                }
            }
            starts.push(list.len());
        }
        Nodes { list, starts }
    }

    fn of_shape(&self, (side, shape): Place) -> Range<usize> {
        let Some(starts) = self.starts.get(side) else { return 0..0 };
        let from = starts.get(shape).copied().unwrap_or(0);
        from..starts.get(shape + 1).copied().unwrap_or(from)
    }

    fn of_side(&self, side: usize) -> Range<usize> {
        let starts = self.starts.get(side);
        let end = |starts: Option<&usize>| starts.copied().unwrap_or(0);
        end(starts.and_then(|s| s.first()))..end(starts.and_then(|s| s.last()))
    }

    fn slice(&self, range: Range<usize>) -> &[Spot<'a>] {
        self.list.get(range).unwrap_or_default()
    }
}

/// Where a node lies, and whether it is on the curve.
type Key = (bool, i64, i64);

fn key(node: &Node) -> Key {
    // Coordinates are finite and bounded by the model's check; the casts saturate in any case.
    let step = |v: f64| (v / SAME).round() as i64;
    (node.on_curve(), step(node.x), step(node.y))
}

fn number_layer(now: &Layer, was: Option<&Layer>, count: &mut Count<'_>) -> Numbers {
    let name = &now.id;
    let (now, was) = (sides(now), was.map(sides).unwrap_or_default());
    let (shapes, old_shapes) = (now.map(|side| side.shapes), was.map(|side| side.shapes));
    let (nodes, old_nodes) = (Nodes::of(&now), Nodes::of(&was));
    let (found, stay, doubt) = Found::by_rules(&nodes, &old_nodes, shapes, old_shapes);
    debug_assert!(doubt.is_none(), "layer {name}: {}", doubt.unwrap_or_default());

    let mut numbers = Numbers::none(&now);
    for ((list, stay), out) in shapes.iter().zip(&stay).zip(&mut numbers.shapes) {
        for ((_, stays), id) in list.iter().zip(stay).zip(out) {
            *id = stays.and_then(|there| at(old_shapes, there)).map(Shape::id).filter(|id| !id.is_none()).unwrap_or_else(|| count.shape());
        }
    }
    for (id, stays) in numbers.nodes.iter_mut().zip(&found.stay) {
        *id = stays.and_then(|there| old_nodes.list.get(there)).map(|there| there.node.id).unwrap_or_default();
    }
    for i in 0..numbers.nodes.len() {
        if numbers.nodes.get(i).is_some_and(|id| id.is_none()) {
            let id = count.node(|| {
                let old = old_nodes.list.iter().map(|there| there.node.id.number());
                old.chain(numbers.nodes.iter().map(|id| id.number())).collect()
            });
            if let Some(slot) = numbers.nodes.get_mut(i) {
                *slot = id;
            }
        }
    }
    numbers.guides = count.ids.number_list(now.map(|side| side.guides), was.map(|side| side.guides));
    numbers.notes = count.ids.number_list(now.map(|side| side.notes), was.map(|side| side.notes));
    numbers.hints = count.ids.number_list(now.map(|side| side.hints), was.map(|side| side.hints));
    numbers
}

/// The nodes of a layer now and before, and which of them are the same.
struct Found<'n, 'a> {
    now: &'n Nodes<'a>,
    was: &'n Nodes<'a>,
    /// The ids before, sorted, each with its index in `was`.
    ids: Vec<(NodeId, usize)>,
    /// For each node now, the index in `was` of the one it is.
    stay: Vec<Option<usize>>,
    /// For each node of `was`, whether none is known to be it.
    gone: Vec<bool>,
}

impl<'n, 'a> Found<'n, 'a> {
    fn of(now: &'n Nodes<'a>, was: &'n Nodes<'a>) -> Self {
        let mut ids: Vec<(NodeId, usize)> =
            was.list.iter().enumerate().map(|(i, there)| (there.node.id, i)).filter(|(id, _)| !id.is_none()).collect();
        ids.sort_unstable();
        Found { now, was, ids, stay: vec![None; now.list.len()], gone: vec![true; was.list.len()] }
    }

    /// The nodes and the shapes by rules 1 and 2, and what [`Found::own_nodes`] doubts.
    fn by_rules(
        now: &'n Nodes<'a>,
        was: &'n Nodes<'a>,
        shapes: Both<&[Shape]>,
        old_shapes: Both<&[Shape]>,
    ) -> (Self, Both<Vec<Option<Place>>>, Option<String>) {
        let ids = known(old_shapes);
        let mut found = Found::of(now, was);
        let mut stay = stay(shapes, old_shapes, &ids);
        let doubt = found.own_nodes(shapes, old_shapes, &ids, &stay);
        found.look_for(shapes, old_shapes, &mut stay);
        (found, stay, doubt)
    }

    fn is_gone(&self, old: usize) -> bool {
        self.gone.get(old).copied().unwrap_or(false)
    }

    /// Whether node `new` can still be one of those before.
    fn is_open(&self, new: usize) -> bool {
        self.stay.get(new).is_some_and(Option::is_none) && self.now.list.get(new).is_some_and(|spot| !spot.is_anew())
    }

    fn take(&mut self, old: usize, new: usize) {
        if self.is_gone(old)
            && let Some(slot) = self.stay.get_mut(new).filter(|slot| slot.is_none())
        {
            *slot = Some(old);
            if let Some(gone) = self.gone.get_mut(old) {
                *gone = false;
            }
        }
    }

    /// Rule 1 for the nodes in paths of this layer. Says what looks like a node of another layer, whose id was not taken away.
    fn own_nodes(
        &mut self,
        shapes: Both<&[Shape]>,
        old_shapes: Both<&[Shape]>,
        ids: &[(ShapeId, Place)],
        stay: &Both<Vec<Option<Place>>>,
    ) -> Option<String> {
        let mut doubt = None;
        let mut owners: Vec<Option<usize>> = vec![None; self.ids.len()];
        for (side, list) in shapes.iter().enumerate() {
            for (shape, one) in list.iter().enumerate() {
                if find(ids, &one.id()).is_none() {
                    continue;
                }
                for new in self.now.of_shape((side, shape)) {
                    let Some(spot) = self.now.list.get(new) else { continue };
                    let Some((id, old)) = find(&self.ids, &spot.node.id) else { continue };
                    let (Some(owner), Some(there)) = (owners.get_mut(id), self.was.list.get(old)) else { continue };
                    let Some(first) = *owner else {
                        *owner = Some(new);
                        continue;
                    };
                    let home = |spot: &Spot<'_>| {
                        at(shapes, (spot.side, spot.shape)).map(Shape::id) == at(old_shapes, (there.side, there.shape)).map(Shape::id)
                    };
                    let rank = |spot: &Spot<'_>| {
                        let stays = stay.get(spot.side).and_then(|list| list.get(spot.shape)).is_some_and(Option::is_some);
                        (spot.side == there.side, stays && home(spot), there.lies_at(spot.node), spot.nth == there.nth)
                    };
                    let Some(first) = self.now.list.get(first) else { continue };
                    let better = rank(spot) > rank(first);
                    let other = if better { first } else { spot };
                    if better {
                        *owner = Some(new);
                    }
                    if !home(other) {
                        doubt = Some(format!("node {} of shape {} has the id of a node that is still in another path", other.nth, other.shape));
                    }
                }
            }
        }
        for (owner, id) in owners.into_iter().zip(0..) {
            let (Some(new), Some(old)) = (owner, self.ids.get(id).map(|(_, old)| *old)) else { continue };
            if let (Some(spot), Some(there)) = (self.now.list.get(new), self.was.list.get(old))
                && spot.node.on_curve() != there.node.on_curve()
            {
                doubt = Some(format!("node {} of shape {} has the id of a node of the other class", spot.nth, spot.shape));
                continue;
            }
            self.take(old, new);
        }
        doubt
    }

    /// Rule 2. `stay` says which shape of `old_shapes` each of `shapes` is, and gets those that are found.
    fn look_for(&mut self, shapes: Both<&[Shape]>, old_shapes: Both<&[Shape]>, stay: &mut Both<Vec<Option<Place>>>) {
        let mut gone = old_shapes.map(|list| vec![true; list.len()]);
        for (side, shape) in stay.iter().flatten().flatten() {
            if let Some(gone) = gone.get_mut(*side).and_then(|list| list.get_mut(*shape)) {
                *gone = false;
            }
        }
        // Paths of the layer that lost some of their nodes to new ones.
        for (side, list) in stay.iter().enumerate() {
            for (shape, there) in list.iter().enumerate() {
                if let Some(there) = there {
                    self.match_paths(*there, (side, shape));
                }
            }
        }
        for (side, stay) in stay.iter_mut().enumerate() {
            let (Some(now), Some(was), Some(gone)) = (shapes.get(side), old_shapes.get(side), gone.get_mut(side)) else { continue };
            if gone.contains(&true) && stay.iter().any(Option::is_none) {
                for (old, new) in unchanged(was, gone, now, stay) {
                    self.match_paths((side, old), (side, new));
                    settle(gone, stay, (side, old), new);
                }
            }
            if gone.contains(&true) && now.len() == was.len() {
                for (i, (new, old)) in now.iter().zip(*was).enumerate() {
                    let open = gone.get(i) == Some(&true) && stay.get(i).is_some_and(Option::is_none) && new.id() != ShapeId::ANEW;
                    if !open {
                        continue;
                    }
                    self.match_paths((side, i), (side, i));
                    if alike(old, new) || self.share_a_node((side, i), (side, i)) {
                        settle(gone, stay, (side, i), i);
                    }
                }
            }
            self.match_places(self.was.of_side(side), self.now.of_side(side), false);
        }
    }

    fn share_a_node(&self, old: Place, new: Place) -> bool {
        let old = self.was.of_shape(old);
        self.now.of_shape(new).filter_map(|new| self.stay.get(new).copied().flatten()).any(|there| old.contains(&there))
    }

    /// The nodes of a path that is drawn anew: by their index where the path is made up as it was and none of its nodes is known,
    /// else by their places.
    fn match_paths(&mut self, old: Place, new: Place) {
        let (old, new) = (self.was.of_shape(old), self.now.of_shape(new));
        if !new.clone().any(|new| self.is_open(new)) || !old.clone().any(|old| self.is_gone(old)) {
            return;
        }
        let (were, are) = (self.was.slice(old.clone()), self.now.slice(new.clone()));
        let mut pairs = were.iter().zip(are);
        let alike = were.len() == are.len() && pairs.all(|(a, b)| a.node.on_curve() == b.node.on_curve());
        // Whoever kept the ids of some nodes would have kept those of the others.
        let unknown = new.clone().all(|new| self.is_open(new)) && old.clone().all(|old| self.is_gone(old));
        if alike && unknown && in_step(were, are) {
            for (old, new) in old.zip(new) {
                self.take(old, new);
            }
        } else {
            self.match_places(old, new, true);
        }
    }

    /// The nodes of `new` that are not known yet and those of `old` that are gone, where one of each lies at a place. Of several at
    /// one place it is the one with the same id, which a node keeps in a path that is made anew. `own`: the two are one path.
    fn match_places(&mut self, old: Range<usize>, new: Range<usize>, own: bool) {
        let open: Vec<usize> = new.filter(|new| self.is_open(*new)).collect();
        if open.is_empty() || !old.clone().any(|old| self.is_gone(old)) {
            return;
        }
        for new in &open {
            let Some(spot) = self.now.list.get(*new) else { continue };
            if let Some((_, there)) = find(&self.ids, &spot.node.id)
                && old.contains(&there)
                && self.was.list.get(there).is_some_and(|there| there.lies_at(spot.node))
            {
                self.take(there, *new);
            }
        }
        let (mut gone, mut super_smooth) = (Vec::new(), Vec::new());
        for old in old.filter(|old| self.is_gone(*old)) {
            let Some(there) = self.was.list.get(old) else { continue };
            match there.passed() {
                Some(place) => super_smooth.push((old, place)),
                None => gone.push((key(there.node), old)),
            }
        }
        if !super_smooth.is_empty() {
            gone.extend(self.match_super_smooth(super_smooth, &open, own));
        }
        let gone = only(gone.into_iter());
        let open = only(open.into_iter().filter(|new| self.is_open(*new)).filter_map(|new| self.now.list.get(new).map(|spot| (key(spot.node), new))));
        for (place, new) in open {
            if let (Some(new), Some(Some(old))) = (new, gone.get(&place)) {
                self.take(*old, new);
            }
        }
    }

    /// Finds nodes that are gone, each with the place where the outline passed it, among `open`, which are all on one side. Those that
    /// only a place speaks for come back with it, to be compared with what else was there.
    fn match_super_smooth(&mut self, gone: Vec<(usize, Point)>, open: &[usize], own: bool) -> Vec<(Key, usize)> {
        let (now, was) = (self.now, self.was);
        let Some(side) = open.first().and_then(|new| now.list.get(*new)).map(|spot| spot.side) else { return Vec::new() };
        let squares = squares(now, open.iter().copied().filter(|new| self.is_open(*new)));
        // By the index of a node now, the one that has the best claim to it, `None` when two have the same.
        let mut claims: HashMap<usize, (Rank, Option<usize>)> = HashMap::new();
        let mut by_place = Vec::new();
        for (old, passed) in gone {
            let Some(there) = was.list.get(old) else { continue };
            let Some(found) = answer(now, &squares, side, (there, passed), |_| own).filter(|found| found.alone) else { continue };
            if found.is_sure() {
                match claims.entry(found.new) {
                    Entry::Vacant(free) => {
                        free.insert((found.rank, Some(old)));
                    }
                    Entry::Occupied(mut taken) => match found.rank.cmp(&taken.get().0) {
                        Order::Greater => {
                            taken.insert((found.rank, Some(old)));
                        }
                        Order::Equal => taken.get_mut().1 = None,
                        Order::Less => {}
                    },
                }
            } else if (found.far <= SAME || (own && !found.drawn))
                && let Some(spot) = now.list.get(found.new)
            {
                by_place.push((key(spot.node), old));
            }
        }
        for (new, (_, old)) in claims {
            if let Some(old) = old {
                self.take(old, new);
            }
        }
        by_place
    }
}

/// The nodes of a layer by side, by whether they are on the curve and by the unit square they lie in.
type Squares = HashMap<(usize, bool, i64, i64), Vec<usize>>;

fn square(place: Point) -> (i64, i64) {
    // Coordinates are finite and bounded by the model's check; the casts saturate in any case.
    (place.x.floor() as i64, place.y.floor() as i64)
}

/// The nodes `which` of `nodes`, sorted into squares.
fn squares(nodes: &Nodes<'_>, which: impl Iterator<Item = usize>) -> Squares {
    let mut squares = Squares::new();
    for at in which {
        let Some(spot) = nodes.list.get(at) else { continue };
        let (x, y) = square(spot.node.point());
        let there = squares.entry((spot.side, spot.node.on_curve(), x, y)).or_default();
        if there.len() < MAX_NEAR {
            there.push(at);
        }
    }
    squares
}

/// How far a node is from a place, along x or along y, whichever is more.
fn apart(node: &Node, place: Point) -> f64 {
    (node.x - place.x).abs().max((node.y - place.y).abs())
}

/// The nodes in `squares` on this side, on the curve or off it, that lie within [`NEAR`] of `place`, each after how far off it is.
fn near(nodes: &Nodes<'_>, squares: &Squares, (side, on_curve): (usize, bool), place: Point) -> impl Iterator<Item = (f64, usize)> {
    let (x, y) = square(place);
    let around = (-1..=1_i64).flat_map(move |dx| (-1..=1_i64).map(move |dy| (x.saturating_add(dx), y.saturating_add(dy))));
    around.filter_map(move |(x, y)| squares.get(&(side, on_curve, x, y))).flatten().filter_map(move |at| {
        let far = apart(nodes.list.get(*at)?.node, place);
        (far <= NEAR).then_some((far, *at))
    })
}

/// How well a node answers for a super-smooth one: whether it is in the same path, how many of the handles it has, and whether it is
/// super-smooth.
type Rank = (bool, usize, bool);

/// The node that answers best for a super-smooth one.
struct Answer {
    new: usize,
    rank: Rank,
    /// Whether it was looked for where the node was drawn, and not where the outline passed it.
    drawn: bool,
    /// How far from that place it is.
    far: f64,
    /// Whether no other one answers as well.
    alone: bool,
}

impl Answer {
    /// Whether more than its place and its path speak for it.
    fn is_sure(&self) -> bool {
        self.rank.1 > 0 || self.rank.2
    }
}

/// Which node on `side` of `now`, of those in `squares`, the super-smooth node `old` is, which the outline passed at `passed`: rule 2.
/// `home` tells whether a node is in the path that `old` was in.
fn answer(now: &Nodes<'_>, squares: &Squares, side: usize, (old, passed): (&Spot<'_>, Point), home: impl Fn(&Spot<'_>) -> bool) -> Option<Answer> {
    let handles = old.beside();
    let best = |place: Point, drawn: bool| {
        let mut best: Option<Answer> = None;
        for (far, new) in near(now, squares, (side, true), place) {
            let Some(spot) = now.list.get(new) else { continue };
            let beside = spot.beside();
            let kept = handles.iter().flatten().filter(|handle| beside.contains(&Some(**handle))).count();
            let rank = (home(spot), kept, spot.node.is_super_smooth());
            let order = |rank: Rank, far: f64| (rank, Reverse((far / SAME).round() as i64));
            let than = best.as_ref().map_or(Order::Greater, |best| order(rank, far).cmp(&order(best.rank, best.far)));
            match than {
                Order::Greater => best = Some(Answer { new, rank, drawn, far, alone: true }),
                Order::Equal => {
                    if let Some(best) = &mut best {
                        (best.new, best.alone) = (best.new.min(new), false);
                    }
                }
                Order::Less => {}
            }
        }
        best
    };
    match (best(old.node.point(), true), best(passed, false)) {
        // One node is near both places: the closer one counts.
        (Some(drawn), Some(passed)) if drawn.new == passed.new => Some(if drawn.far <= passed.far { drawn } else { passed }),
        (Some(drawn), Some(passed)) => Some(if drawn.rank > passed.rank { drawn } else { passed }),
        (Some(drawn), None) => (drawn.rank != (false, 0, false)).then_some(drawn),
        (None, passed) => passed,
    }
}

/// Where the shapes and nodes of a layer are after an edit, on either side of it.
pub struct Kept<'a> {
    now: Nodes<'a>,
    was: Nodes<'a>,
    /// For each node of `was`, its index in `now`.
    nodes: Vec<Option<usize>>,
    /// For each node of `now`, whether it is one of `was`.
    old: Vec<bool>,
    /// For each shape of a side before, where it is.
    shapes: Both<Vec<Option<Place>>>,
    /// For each shape of a side now, where it was.
    stay: Both<Vec<Option<Place>>>,
    /// The shapes now and those before.
    lists: [Both<&'a [Shape]>; 2],
    /// The nodes of `now` that were there before, sorted out when the first one that is gone is asked for.
    squares: OnceCell<Squares>,
}

impl<'a> Kept<'a> {
    /// From `was` to `now`, two states of a layer in one document, both of which [`Ids`] has numbered.
    pub fn numbered(was: &'a Layer, now: &'a Layer) -> Kept<'a> {
        let (now, was) = (sides(now), sides(was));
        let (shapes, old_shapes) = (now.map(|side| side.shapes), was.map(|side| side.shapes));
        let stay = stay(shapes, old_shapes, &known(old_shapes));
        let (now, was) = (Nodes::of(&now), Nodes::of(&was));
        let ids = Found::of(&now, &was).ids;
        let found: Vec<Option<usize>> = now.list.iter().map(|spot| find(&ids, &spot.node.id).map(|(_, there)| there)).collect();
        Kept::of(now, was, &found, stay, [shapes, old_shapes])
    }

    /// From `was` to `now`, a layer on its way through an edit: by the rules that number it at the end of that.
    pub fn worked_out(was: &'a Layer, now: &'a Layer) -> Kept<'a> {
        let (now, was) = (sides(now), sides(was));
        let (shapes, old_shapes) = (now.map(|side| side.shapes), was.map(|side| side.shapes));
        let (now, was) = (Nodes::of(&now), Nodes::of(&was));
        let (found, stay) = {
            let (found, stay, _) = Found::by_rules(&now, &was, shapes, old_shapes);
            (found.stay, stay)
        };
        Kept::of(now, was, &found, stay, [shapes, old_shapes])
    }

    fn of(now: Nodes<'a>, was: Nodes<'a>, found: &[Option<usize>], stay: Both<Vec<Option<Place>>>, lists: [Both<&'a [Shape]>; 2]) -> Kept<'a> {
        let [_, old_shapes] = lists;
        let mut nodes = vec![None; was.list.len()];
        for (new, old) in found.iter().enumerate() {
            if let Some(slot) = old.and_then(|old| nodes.get_mut(old)) {
                *slot = Some(new);
            }
        }
        let mut shapes = old_shapes.map(|list| vec![None; list.len()]);
        for (side, list) in stay.iter().enumerate() {
            for (new, old) in list.iter().enumerate() {
                if let Some(slot) = old.and_then(|(side, old)| shapes.get_mut(side)?.get_mut(old)) {
                    *slot = Some((side, new));
                }
            }
        }
        Kept { now, was, nodes, old: found.iter().map(Option::is_some).collect(), shapes, stay, lists, squares: OnceCell::new() }
    }

    /// Where the node `node` of the shape `shape` of `side` is, `None` when it is gone or never was. Two nodes that became one, as
    /// where overlapping paths are united or open ends are joined, are both where that one is: a node that is gone is the one that
    /// was there before as well and lies at its place now, within half a unit ([`NEAR`]). Of a super-smooth node that is the place
    /// where the outline passed it, or the one it was drawn at, by the order of rule 2 ([`answer`]).
    pub fn node(&self, side: LayerSide, shape: usize, node: usize) -> Option<(LayerSide, usize, usize)> {
        let old = self.was.of_shape((nth(side), shape)).nth(node)?;
        let spot = self.now.list.get(self.nodes.get(old).copied().flatten().or_else(|| self.merged(old))?)?;
        Some((side_of(spot.side), spot.shape, spot.nth))
    }

    /// The node of `now` that `old`, which is gone, became one with: the nearest, of several one in the same path, then the first.
    fn merged(&self, old: usize) -> Option<usize> {
        let gone = self.was.list.get(old)?;
        let squares = self.squares.get_or_init(|| squares(&self.now, self.old.iter().enumerate().filter(|(_, old)| **old).map(|(new, _)| new)));
        let path = self.shapes.get(gone.side).and_then(|list| list.get(gone.shape)).copied().flatten();
        let home = |spot: &Spot<'_>| path == Some((spot.side, spot.shape));
        if let Some(passed) = gone.passed() {
            return answer(&self.now, squares, gone.side, (gone, passed), home).map(|found| found.new);
        }
        let found = near(&self.now, squares, (gone.side, gone.node.on_curve()), gone.node.point());
        found.filter_map(|(far, new)| Some(((far / SAME).round() as i64, !home(self.now.list.get(new)?), new))).min().map(|(_, _, new)| new)
    }

    /// Whether `side` had a node `node` in its shape `shape`.
    pub fn was_there(&self, side: LayerSide, shape: usize, node: usize) -> bool {
        self.was.of_shape((nth(side), shape)).nth(node).is_some()
    }

    /// Where the shape `shape` of `side` is, `None` when it is gone or never was.
    pub fn shape(&self, side: LayerSide, shape: usize) -> Option<(LayerSide, usize)> {
        let (side, shape) = self.shapes.get(nth(side))?.get(shape).copied().flatten()?;
        Some((side_of(side), shape))
    }

    /// Whether the node `node` of the shape `shape`, which `side` has now, is none of those before.
    pub fn is_new(&self, side: LayerSide, shape: usize, node: usize) -> bool {
        self.now.of_shape((nth(side), shape)).nth(node).and_then(|new| self.old.get(new)).is_some_and(|old| !old)
    }

    /// Whether the node that had these numbers is gone and a new one of the same class has them: one that was moved in a path that
    /// also got or lost nodes looks like that, since neither its place nor its index tells which it is.
    pub fn is_node_replaced(&self, side: LayerSide, shape: usize, node: usize) -> bool {
        let class =
            |nodes: &Nodes<'a>| nodes.of_shape((nth(side), shape)).nth(node).and_then(|at| nodes.list.get(at)).map(|spot| spot.node.on_curve());
        self.is_new(side, shape, node) && class(&self.now) == class(&self.was) && self.node(side, shape, node).is_none()
    }

    /// [`Kept::is_node_replaced`] for a shape: a path for a path, a component for one of the same glyph.
    pub fn is_shape_replaced(&self, side: LayerSide, shape: usize) -> bool {
        let place = (nth(side), shape);
        let [now, was] = self.lists;
        let (Some(new), Some(old)) = (at(now, place), at(was, place)) else { return false };
        let is_new = self.stay.get(place.0).and_then(|list| list.get(shape)).is_some_and(Option::is_none);
        is_new && self.shape(side, shape).is_none() && (matches!((old, new), (Shape::Path(_), Shape::Path(_))) || alike(old, new))
    }

    /// Whether every number that names a shape or node of `was` names the same one in `now`: nothing came, went or changed places,
    /// and no path was opened or closed, which counts its nodes in a file from another one on.
    pub fn is_all(was: &Layer, now: &Layer) -> bool {
        let (was, now) = (sides(was), sides(now));
        let shapes = was
            .iter()
            .zip(&now)
            .all(|(a, b)| a.shapes.len() == b.shapes.len() && a.shapes.iter().zip(b.shapes).all(|(a, b)| a.id() == b.id() && !a.id().is_none()));
        let same = |a: &Node, b: &Node| a.id == b.id && !a.id.is_none() && a.on_curve() == b.on_curve();
        let nodes = |a: &Path, b: &Path| a.nodes.len() == b.nodes.len() && a.nodes.iter().zip(&b.nodes).all(|(a, b)| same(a, b));
        shapes && paths(&was).zip(paths(&now)).all(|(a, b)| a.closed == b.closed && nodes(a, b))
    }
}

/// Where each hint of a layer's outline and of its background, and the same for guides, was before an edit; `None` for a new one.
pub type Before = [Vec<Option<(LayerSide, usize)>>; 2];

/// Which hint of `was` each hint of `now` is, by their ids. One without an id is the one at its index where nothing about the list
/// has changed.
pub fn hints_before(was: &Layer, now: &Layer) -> Before {
    before(sides(was).map(|side| side.hints), sides(now).map(|side| side.hints))
}

/// [`hints_before`] for the guides of a layer.
pub fn guides_before(was: &Layer, now: &Layer) -> Before {
    before(sides(was).map(|side| side.guides), sides(now).map(|side| side.guides))
}

/// [`hints_before`] for the guides of a master.
pub fn master_guides_before(was: &[Guide], now: &[Guide]) -> Vec<Option<usize>> {
    let [found, _] = before([was, &[]], [now, &[]]);
    found.into_iter().map(|there| there.map(|(_, at)| at)).collect()
}

fn before<T: Marked>(was: Both<&[T]>, now: Both<&[T]>) -> Before {
    let mut found: Before =
        stay(now, was, &known(was)).map(|list| list.into_iter().map(|there| there.map(|(side, at)| (side_of(side), at))).collect());
    for (side, found) in found.iter_mut().enumerate() {
        let (Some(now), Some(was)) = (now.get(side), was.get(side)) else { continue };
        if now.iter().any(|one| one.mark().is_none()) && now == was {
            for (at, (there, one)) in found.iter_mut().zip(*now).enumerate() {
                if one.mark().is_none() {
                    *there = Some((side_of(side), at));
                }
            }
        }
    }
    found
}

fn nth(side: LayerSide) -> usize {
    match side {
        LayerSide::Foreground => 0,
        LayerSide::Background => 1,
    }
}

fn side_of(nth: usize) -> LayerSide {
    if nth == 0 { LayerSide::Foreground } else { LayerSide::Background }
}

impl Layer {
    /// Gives the shapes and nodes that have no id one that nothing in `was` has, the layer as the edit found it, with both its sides.
    /// So it does with a shape that came from another layer or glyph, whose nodes have the numbers of others here. For a layer that is
    /// changed again before the edit is over: [`Kept::worked_out`] then knows them from one change to the next. The end of the edit
    /// takes them for new ones, as it does those without an id.
    pub fn fill_ids(&mut self, was: &Layer) {
        let mut node = highest_node(self).max(highest_node(was));
        let own: HashSet<ShapeId> = sides(was).into_iter().flat_map(|side| side.shapes).map(Shape::id).collect();
        let shapes = [&*self, was].into_iter().flat_map(sides).flat_map(|side| side.shapes).map(Shape::id);
        let mut number = shapes.filter(|id| id.document == ShapeId::ANEW.document).map(|id| id.number).max().unwrap_or(0);
        let mut fill = |shapes: &mut [Shape]| {
            for shape in shapes.iter_mut() {
                let id = shape.id();
                // One filled in before counts under the number no document has.
                let foreign = !id.is_none() && id.document != ShapeId::ANEW.document && !own.contains(&id);
                if foreign || id.is_none() || id == ShapeId::ANEW {
                    number = number.saturating_add(1);
                    shape.set_id(ShapeId { document: ShapeId::ANEW.document, number });
                }
                let Shape::Path(path) = shape else { continue };
                for one in path.nodes.iter_mut().filter(|one| foreign || one.id.is_none()) {
                    node = node.saturating_add(1);
                    one.id = NodeId::of(node);
                }
            }
        };
        fill(&mut self.shapes);
        if self.info.background.is_some()
            && let Some(background) = &mut self.info.background
        {
            fill(&mut background.shapes);
        }
    }
}

/// Whether the nodes of `are`, a path made up as `were`, can be taken for those at the same indices. They can't when half of those
/// that moved lie where another node of the path was: then the path begins elsewhere, was reversed, or lost a node and got another
/// one. A path that was moved as a whole is in step wherever its nodes come to lie.
fn in_step(were: &[Spot<'_>], are: &[Spot<'_>]) -> bool {
    let steps = || were.iter().zip(are).map(|(a, b)| (b.node.x - a.node.x, b.node.y - a.node.y));
    let Some((dx, dy)) = steps().next() else { return true };
    if steps().all(|(x, y)| (x - dx).abs() <= SAME && (y - dy).abs() <= SAME) {
        return true;
    }
    let places: HashSet<Key> = were.iter().map(|spot| key(spot.node)).collect();
    let moved: Vec<Key> = were.iter().zip(are).map(|(a, b)| (key(a.node), key(b.node))).filter(|(a, b)| a != b).map(|(_, b)| b).collect();
    let on_others = moved.iter().filter(|place| places.contains(place)).count();
    on_others.saturating_mul(2) < moved.len().max(1)
}

fn settle(gone: &mut [bool], stay: &mut [Option<Place>], old: Place, new: usize) {
    if let (Some(gone), Some(slot)) = (gone.get_mut(old.1), stay.get_mut(new)) {
        *gone = false;
        *slot = Some(old);
    }
}

/// What there is once, by its key; `None` for what there is more than once.
fn only<K: std::hash::Hash + Eq>(all: impl Iterator<Item = (K, usize)>) -> HashMap<K, Option<usize>> {
    let mut found = HashMap::new();
    for (key, one) in all {
        match found.entry(key) {
            Entry::Vacant(free) => {
                free.insert(Some(one));
            }
            Entry::Occupied(mut taken) => {
                taken.insert(None);
            }
        }
    }
    found
}

/// What tells a shape that was only moved in the list from others.
#[derive(PartialEq, Eq, Hash)]
enum Look<'a> {
    /// Whatever node it begins with and whichever way it goes.
    Path(bool, Vec<Key>),
    Component(&'a str, Vec<u64>),
    Image(Option<&'a str>, Vec<u64>),
}

impl<'a> Look<'a> {
    fn of(shape: &'a Shape) -> Option<Look<'a>> {
        let bits = |transform: &crate::Transform| transform.numbers().into_iter().map(f64::to_bits).collect();
        match shape {
            Shape::Path(path) if path.nodes.is_empty() => None,
            Shape::Path(path) => Some(Look::of_path(path)),
            Shape::Component(component) => Some(Look::Component(&component.glyph, bits(&component.transform))),
            Shape::Image(image) => Some(Look::Image(image.path.as_deref(), bits(&image.transform))),
            Shape::Raw(_) => None,
        }
    }

    fn of_path(path: &Path) -> Look<'a> {
        let mut keys: Vec<Key> = path.nodes.iter().map(key).collect();
        keys.sort_unstable();
        Look::Path(path.closed, keys)
    }

    /// A path as it looks with its super-smooth nodes where the outline passes them, if that is not how it is drawn.
    fn passed(shape: &'a Shape) -> Option<Look<'a>> {
        let Shape::Path(path) = shape else { return None };
        if !path.has_super_smooth() {
            return None;
        }
        Some(Look::of_path(&path.settled())).filter(|passed| *passed != Look::of_path(path))
    }
}

/// The shapes of `now` without an id of the layer that look like one of `was` that is gone, where there is one of each: as it was
/// drawn, else as its outline was.
fn unchanged(was: &[Shape], gone: &[bool], now: &[Shape], stay: &[Option<Place>]) -> Vec<(usize, usize)> {
    fn pairs<'a>(left: impl Iterator<Item = (Look<'a>, usize)>, open: impl Iterator<Item = (Look<'a>, usize)>) -> Vec<(usize, usize)> {
        let left = only(left);
        only(open).into_iter().filter_map(|(look, new)| Some(((*left.get(&look)?)?, new?))).collect()
    }
    let left = || was.iter().zip(gone).enumerate().filter(|(_, (_, gone))| **gone).map(|(i, (shape, _))| (i, shape));
    let open = || {
        let open = now.iter().zip(stay).enumerate().filter(|(_, (shape, stays))| stays.is_none() && shape.id() != ShapeId::ANEW);
        open.filter_map(|(i, (shape, _))| Some((Look::of(shape)?, i)))
    };
    let mut found = pairs(left().filter_map(|(i, shape)| Some((Look::of(shape)?, i))), open());
    let passed: Vec<(Look<'_>, usize)> = left().filter_map(|(i, shape)| Some((Look::passed(shape)?, i))).collect();
    if !passed.is_empty() {
        let (old, new): (HashSet<usize>, HashSet<usize>) = found.iter().copied().unzip();
        found.extend(pairs(passed.into_iter().filter(|(_, i)| !old.contains(i)), open().filter(|(_, i)| !new.contains(i))));
    }
    found.sort_unstable();
    found
}

/// Whether `new`, at the index `old` had, is made up as that was.
fn alike(old: &Shape, new: &Shape) -> bool {
    match (old, new) {
        (Shape::Path(old), Shape::Path(new)) => {
            old.nodes.len() == new.nodes.len() && old.nodes.iter().zip(&new.nodes).all(|(a, b)| a.on_curve() == b.on_curve())
        }
        (Shape::Component(old), Shape::Component(new)) => old.glyph == new.glyph,
        (Shape::Image(_), Shape::Image(_)) | (Shape::Raw(_), Shape::Raw(_)) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests;
