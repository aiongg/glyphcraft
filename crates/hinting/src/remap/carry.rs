//! What hangs on copied nodes, on the copies: PostScript hints, TrueType instructions, corner, cap and segment components and
//! brushes.
//!
//! One goes along when every node it names was copied; one that names none, such as a stem stored as two numbers, stays. Its other
//! end, when that is a number, is copied as it is: a copy that is moved or scaled moves that with
//! [`glyphcraft_model::hint_place`].
//!
//! | On a piece of a path | It goes along when the piece has |
//! |---|---|
//! | a corner | the node with a segment on both sides |
//! | a cap | its first node and the segment after that |
//! | a segment component, a brush, a corner or an instruction on a crossing | each node it names with the segment that ends there |
//! | a PostScript hint, a TrueType instruction | the nodes |
//!
//! On a copy that runs the other way round ([`Copied::turned`]) a cap, a segment component, a brush and a crossing stay on their
//! segment, and name the node that begins or ends it now.
//!
//! The three Stem instructions of a triple hint stay one when all of them go along; else the copies are plain Stem instructions.
//! The copies are new hints: they have no id yet.

use std::collections::HashMap;

use glyphcraft_model::attach::is_cap;
use glyphcraft_model::corner::{CornerTarget, is_corner};
use glyphcraft_model::{Hint, Layer, LayerSide, Path, Shape};

use super::{Attached, Drawn, Next, hints, slots, triples, with_origin};
use crate::{Edge, MAX_LAYER_HINTS, NodeOrder, NodeRef, PsHint, TtInstruction, TtKind, TtPoint};

/// A copied shape, or a copied piece of a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copied {
    /// Its index among the shapes it was copied from.
    pub from: usize,
    /// The index of the copy among the shapes that hold it.
    pub to: usize,
    /// Of a piece of a path: which node of the path each of its nodes was. `None` for a whole shape, whose nodes keep their places.
    pub part: Option<Vec<usize>>,
    /// The copy of a whole closed path runs the other way round, from the same on-curve node.
    pub turned: bool,
}

impl Copied {
    pub fn whole(from: usize, to: usize) -> Copied {
        Copied { from, to, part: None, turned: false }
    }
}

/// What a hint needs of the node it names.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Needs {
    Node,
    /// The segment that ends there as well.
    Before,
    /// The segment that begins there as well.
    After,
    Both,
}

/// The on-curve nodes of a closed path that the copy has the other way round.
struct Turned {
    count: usize,
    /// In their order.
    on_curve: Vec<usize>,
}

impl Turned {
    fn of(path: &Path) -> Turned {
        let on_curve = path.nodes.iter().enumerate().filter(|(_, node)| node.on_curve()).map(|(at, _)| at).collect();
        Turned { count: path.nodes.len(), on_curve }
    }

    /// Where node `node` is once the path runs the other way round. For a hint on the segment that ends or begins there, the node at
    /// the other end of that segment, where it ends or begins then.
    fn node(&self, node: usize, needs: Needs) -> Option<usize> {
        let on = &self.on_curve;
        let node = match needs {
            Needs::Node | Needs::Both => node,
            Needs::Before => *on.partition_point(|at| *at < node).checked_sub(1).and_then(|at| on.get(at)).or(on.last())?,
            Needs::After => *on.get(on.partition_point(|at| *at <= node)).or(on.first())?,
        };
        // Its first on-curve node comes first, or the first one where it has none.
        let first = on.first().copied().unwrap_or(0);
        first.checked_add(self.count)?.checked_sub(node)?.checked_rem(self.count)
    }
}

/// Where the copied nodes are.
struct Places {
    /// By shape: the shape of the copy, and the path that was turned round for it.
    whole: HashMap<usize, (usize, Option<Turned>)>,
    /// By shape and node: the shape and the node of the copy, and whether a segment ends and begins there.
    parts: HashMap<(usize, usize), (usize, usize, bool, bool)>,
}

impl Places {
    /// Of what was `copied` from `shapes`.
    fn of(copied: &[Copied], shapes: &[Shape]) -> Places {
        let mut places = Places { whole: HashMap::new(), parts: HashMap::new() };
        for Copied { from, to, part, turned } in copied {
            let Some(part) = part else {
                let path = shapes.get(*from).filter(|_| *turned);
                let turned = path.and_then(|shape| if let Shape::Path(path) = shape { Some(Turned::of(path)) } else { None });
                places.whole.entry(*from).or_insert((*to, turned));
                continue;
            };
            for (at, node) in part.iter().enumerate() {
                places.parts.entry((*from, *node)).or_insert((*to, at, at > 0, at + 1 < part.len()));
            }
        }
        places
    }

    /// The copy of node `node` of the path at `shape`, for a hint that needs `needs` of it.
    fn node(&self, shape: usize, node: usize, needs: Needs) -> Option<(usize, usize)> {
        if let Some((to, turned)) = self.whole.get(&shape) {
            return Some((*to, turned.as_ref().map_or(Some(node), |turned| turned.node(node, needs))?));
        }
        let (to, at, ends, begins) = *self.parts.get(&(shape, node))?;
        let has = match needs {
            Needs::Node => true,
            Needs::Before => ends,
            Needs::After => begins,
            Needs::Both => ends && begins,
        };
        has.then_some((to, at))
    }
}

/// A drawing that things were copied from, the one with the copies, and where they are there.
struct Carry<'a> {
    was: Drawn<'a>,
    now: Drawn<'a>,
    places: Places,
}

impl Carry<'_> {
    /// The copy of the node `r`, in the model's order; `None` when it was not copied or names none.
    fn at(&self, r: NodeRef, needs: Needs) -> Option<NodeRef> {
        self.was.node(r)?;
        let (shape, node) = self.places.node(*self.was.slots.get(r.path)?, r.node, needs)?;
        let r = NodeRef::new(self.now.slots.binary_search(&shape).ok()?, node);
        self.now.node(r).map(|_| r)
    }

    fn point(&self, point: TtPoint) -> Option<TtPoint> {
        Some(match point {
            TtPoint::Node(r) => TtPoint::Node(self.at(r, Needs::Node)?),
            TtPoint::Intersection { a, b } => TtPoint::Intersection { a: self.at(a, Needs::Before)?, b: self.at(b, Needs::Before)? },
            TtPoint::Lsb | TtPoint::Rsb => point,
        })
    }

    fn ps(&self, hint: &Hint) -> Option<Hint> {
        let mut copy = PsHint::from_hint(0, hint, &self.was.order)?.ok()?;
        let mut on_node = false;
        for edge in std::iter::once(&mut copy.origin).chain(copy.other.as_mut()) {
            if let Edge::Node(r) = edge {
                *r = self.at(*r, Needs::Node)?;
                on_node = true;
            }
        }
        on_node.then(|| copy.to_hint(hint.family, &self.now.order))
    }

    fn tt(&self, hint: &Hint) -> Option<TtInstruction> {
        let mut copy = TtInstruction::from_hint(0, hint, &self.was.order)?.ok()?;
        copy.points().iter().find(|point| !matches!(point, TtPoint::Lsb | TtPoint::Rsb))?;
        for point in std::iter::once(&mut copy.target).chain(copy.origin.as_mut()).chain(copy.other.as_mut()) {
            *point = self.point(*point)?;
        }
        Some(copy)
    }

    fn attached(&self, hint: &Hint) -> Option<Hint> {
        let stored = |shape: usize, node: usize, needs: Needs| self.now.stored(self.at(self.was.read(shape, node)?, needs)?);
        let origin = match Attached::of(hint)?.target {
            CornerTarget::Node { shape, node } => match self.was.shapes.get(shape)? {
                Shape::Path(_) => {
                    let needs = if is_corner(hint) {
                        Needs::Both
                    } else if is_cap(hint) {
                        Needs::After
                    } else {
                        Needs::Before
                    };
                    let (shape, node) = stored(shape, node, needs)?;
                    vec![shape, node]
                }
                // What sits on a component names a node of what that draws.
                _ => vec![self.places.whole.get(&shape)?.0, node],
            },
            CornerTarget::Intersection { shape, node, other_shape, other_node } => {
                let (a, b) = (stored(shape, node, Needs::Before)?, stored(other_shape, other_node, Needs::Before)?);
                vec![a.0, a.1, b.0, b.1]
            }
        };
        match with_origin(hint, &origin)? {
            Next::Becomes(value) => Some(Hint::new(hint.family, value)),
            _ => None,
        }
    }
}

fn drawn<'a>(shapes: &'a [Shape], hints: &'a [Hint]) -> Drawn<'a> {
    Drawn { shapes, hints, order: NodeOrder::of_shapes(shapes), slots: slots(shapes) }
}

/// The copies of those of `hints`, which are on the shapes `from`, that hang on what was `copied` from them to the shapes `to`. In
/// their order. None of a list with more than [`MAX_LAYER_HINTS`].
pub fn carried(hints: &[Hint], from: &[Shape], to: &[Shape], copied: &[Copied]) -> Vec<Hint> {
    carried_from(hints, from, to, copied).0
}

/// [`carried`], with the index among `hints` of the one that each is a copy of.
pub fn carried_from(hints: &[Hint], from: &[Shape], to: &[Shape], copied: &[Copied]) -> (Vec<Hint>, Vec<usize>) {
    if hints.is_empty() || copied.is_empty() || hints.len() > MAX_LAYER_HINTS {
        return (Vec::new(), Vec::new());
    }
    let carry = Carry { was: drawn(from, hints), now: drawn(to, &[]), places: Places::of(copied, from) };
    let groups = triples(&carry.was);
    let (mut out, mut sources): (Vec<Hint>, Vec<usize>) = (Vec::new(), Vec::new());
    // The places in `out` of the Stem instructions of each triple hint.
    let mut members: HashMap<u32, Vec<usize>> = HashMap::new();
    for (i, hint) in hints.iter().enumerate() {
        let copy = if crate::ps::is_ps(hint) {
            carry.ps(hint)
        } else if crate::tt::is_tt(hint) {
            carry.tt(hint).map(|copy| copy.to_hint(hint.family, &carry.now.order))
        } else {
            carry.attached(hint)
        };
        let Some(copy) = copy else { continue };
        if let Some(group) = groups.get(&i) {
            members.entry(*group).or_default().push(out.len());
        }
        out.push(copy);
        sources.push(i);
    }
    for i in members.into_values().filter(|group| group.len() != 3).flatten() {
        if let Some(hint) = out.get_mut(i) {
            leave_triple(hint);
        }
    }
    (out, sources)
}

/// Makes a Stem instruction that is part of a triple hint a plain one. Whether it was.
fn leave_triple(hint: &mut Hint) -> bool {
    // Which nodes it names plays no part here, so they may count in any order.
    let order = NodeOrder::default();
    let Some(Ok(mut stem)) = TtInstruction::from_hint(0, hint, &order) else { return false };
    let TtKind::Stem { triple: triple @ Some(_), .. } = &mut stem.kind else { return false };
    *triple = None;
    *hint = stem.to_hint(hint.family, &order);
    true
}

/// The hints that `side` of `layer` holds.
pub fn hints_on(layer: &Layer, side: LayerSide) -> &[Hint] {
    hints(layer, side)
}

/// Adds `new` after the hints that `side` of `layer` holds. Returns how many the layer had no room for.
pub fn add_hints(layer: &mut Layer, side: LayerSide, mut new: Vec<Hint>) -> usize {
    let room = MAX_LAYER_HINTS.saturating_sub(hints(layer, side).len());
    let left = new.len().saturating_sub(room);
    new.truncate(room);
    if left > 0 {
        // The last triple hint may have lost a part.
        let flagged = |hint: &Hint| leave_triple(&mut hint.clone());
        let over = new.iter().filter(|hint| flagged(hint)).count() % 3;
        let last = new.iter_mut().rev().filter(|hint| flagged(hint)).take(over);
        for hint in last {
            leave_triple(hint);
        }
    }
    // Writing through an empty box would allocate one.
    if new.is_empty() {
        return left;
    }
    match side {
        LayerSide::Foreground => layer.info.hints.extend(new),
        LayerSide::Background => layer.info.background.get_or_insert_with(Default::default).hints.extend(new),
        LayerSide::Mask | LayerSide::BackgroundMask => {}
    }
    left
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::attach::{Attachment, CapHint, SegmentHint, attachment};
    use glyphcraft_model::corner::{CornerHint, corner_hint};
    use glyphcraft_model::{Component, Family, Node, NodeKind};

    use super::*;
    use crate::{Direction, StemRef, ZoneRef};

    fn path(closed: bool, points: &[(f64, f64)]) -> Shape {
        Shape::Path(Path::new(closed, points.iter().map(|(x, y)| Node::new(*x, *y, NodeKind::Line)).collect()))
    }

    fn square() -> Shape {
        path(true, &[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)])
    }

    fn component() -> Shape {
        Shape::Component(Component::new("o", 0.0, 0.0))
    }

    /// Corners, caps and brushes count shapes and nodes as the file does: node `k` of a closed path is the model's `k + 1`.
    fn corner(shape: usize, node: usize) -> Hint {
        CornerHint::new("_corner.a", shape, node).to_hint()
    }

    fn cap(shape: usize, node: usize) -> Hint {
        CapHint::new("_cap.a", shape, node).to_hint()
    }

    fn brush(shape: usize, node: usize) -> Hint {
        Attachment::Brush(SegmentHint::new("_brush.a", shape, node)).to_hint()
    }

    fn on(path: usize, node: usize) -> Edge {
        Edge::Node(NodeRef::new(path, node))
    }

    fn stem(shapes: &[Shape], origin: Edge, other: Edge) -> Hint {
        PsHint::stem(true, origin, other).to_hint(Family::Glyphs, &NodeOrder::of_shapes(shapes))
    }

    fn instruction(shapes: &[Shape], kind: TtKind, origin: Option<NodeRef>, target: TtPoint) -> Hint {
        let instruction = TtInstruction { origin: origin.map(TtPoint::Node), ..TtInstruction::new(kind, Direction::Vertical, target) };
        instruction.to_hint(Family::Glyphs, &NodeOrder::of_shapes(shapes))
    }

    /// What each hint is and where: shapes and the file's nodes for what is attached, paths and the model's nodes for the others.
    fn told(hints: &[Hint], shapes: &[Shape]) -> Vec<String> {
        let order = NodeOrder::of_shapes(shapes);
        let edge = |edge: &Edge| match edge {
            Edge::Value(value) => format!("{value}"),
            Edge::Node(r) => format!("{}.{}", r.path, r.node),
        };
        let one = |hint: &Hint| {
            if let Some(corner) = corner_hint(hint).unwrap() {
                let CornerTarget::Node { shape, node } = corner.target else { panic!("{corner:?}") };
                return format!("corner {shape}.{node}");
            }
            if let Some(attachment) = attachment(hint).unwrap() {
                let kind = if is_cap(hint) { "cap" } else { "brush" };
                return format!("{kind} {}.{}", attachment.origin().0, attachment.origin().1);
            }
            if let Some(stem) = PsHint::from_hint(0, hint, &order) {
                let stem = stem.unwrap();
                return format!("stem {} {}", edge(&stem.origin), edge(stem.other.as_ref().unwrap()));
            }
            let instruction = TtInstruction::from_hint(0, hint, &order).unwrap().unwrap();
            let TtPoint::Node(target) = instruction.target else { panic!("{instruction:?}") };
            let kind = match instruction.kind {
                TtKind::Stem { triple: Some(_), .. } => "triple",
                TtKind::Stem { .. } => "single",
                _ => "snap",
            };
            format!("{kind} {}.{}", target.path, target.node)
        };
        hints.iter().map(one).collect()
    }

    #[test]
    fn a_whole_copy_has_all_that_hangs_on_its_nodes() {
        // A component before the path, so that shapes and paths count differently.
        let from = [component(), square()];
        let to = [component(), square(), square(), component()];
        let hints = [
            corner(1, 2),
            corner(0, 5),
            brush(1, 0),
            stem(&from, on(0, 0), on(0, 1)),
            stem(&from, on(0, 0), Edge::Value(120.0)),
            stem(&from, Edge::Value(0.0), Edge::Value(20.0)),
            instruction(&from, TtKind::Snap { zone: ZoneRef::Auto }, None, TtPoint::Node(NodeRef::new(0, 3))),
            instruction(&from, TtKind::Snap { zone: ZoneRef::Auto }, None, TtPoint::Rsb),
        ];
        let copies = carried(&hints, &from, &to, &[Copied::whole(1, 2), Copied::whole(0, 3)]);
        assert_eq!(told(&copies, &to), ["corner 2.2", "corner 3.5", "brush 2.0", "stem 1.0 1.1", "stem 1.0 120", "snap 1.3"]);
        // What was not copied, and a path that is not there.
        let copies = carried(&[corner(0, 5), corner(7, 0), corner(1, 9)], &from, &to, &[Copied::whole(1, 2)]);
        assert_eq!(told(&copies, &to), Vec::<String>::new());
    }

    #[test]
    fn a_piece_has_what_keeps_its_nodes_and_segments() {
        let from = [square()];
        let to = [square(), path(false, &[(0.0, 100.0), (0.0, 0.0), (100.0, 0.0)])];
        let piece = Copied { part: Some(vec![3, 0, 1]), ..Copied::whole(0, 1) };
        // Of each kind one that goes along and one at an end of the piece, or beside it.
        let hints = [
            corner(0, 3),
            corner(0, 2),
            cap(0, 2),
            cap(0, 0),
            brush(0, 0),
            brush(0, 2),
            stem(&from, on(0, 3), on(0, 0)),
            stem(&from, on(0, 0), on(0, 2)),
        ];
        let copies = carried(&hints, &from, &to, std::slice::from_ref(&piece));
        assert_eq!(told(&copies, &to), ["corner 1.1", "cap 1.0", "brush 1.2", "stem 1.0 1.1"]);

        // A triple hint of which one stem is left behind.
        let triple = |origin: usize, target: usize| {
            let kind = TtKind::Stem { stem: StemRef::Auto, triple: Some(0) };
            instruction(&from, kind, Some(NodeRef::new(0, origin)), TtPoint::Node(NodeRef::new(0, target)))
        };
        let hints = [triple(3, 0), triple(0, 1), triple(1, 2)];
        assert_eq!(told(&carried(&hints, &from, &to, &[piece]), &to), ["single 1.1", "single 1.2"]);
        let to = [square(), square()];
        let whole = carried(&hints, &from, &to, &[Copied::whole(0, 1)]);
        assert_eq!(told(&whole, &to), ["triple 1.0", "triple 1.1", "triple 1.2"]);

        // So has one that a full layer has room for in part.
        let mut layer = Layer { shapes: to.to_vec(), ..Layer::new("m01", 600.0) };
        layer.info.hints = vec![corner(0, 0); MAX_LAYER_HINTS - 5];
        assert_eq!(add_hints(&mut layer, LayerSide::Foreground, [whole.clone(), whole].concat()), 1);
        let last = &layer.info.hints[MAX_LAYER_HINTS - 5..];
        assert_eq!(told(last, &to), ["triple 1.0", "triple 1.1", "triple 1.2", "single 1.0", "single 1.1"]);
    }

    /// On a copy that runs the other way round each stays at its node or on its segment, a curve among them.
    #[test]
    fn a_turned_copy_keeps_each_where_it_was_drawn() {
        let nodes = [
            (0.0, 0.0, NodeKind::Line),
            (100.0, 0.0, NodeKind::Line),
            (150.0, 50.0, NodeKind::OffCurve),
            (150.0, 100.0, NodeKind::OffCurve),
            (100.0, 150.0, NodeKind::Curve),
            (0.0, 150.0, NodeKind::Line),
        ];
        let path = Path::new(true, nodes.iter().map(|(x, y, kind)| Node::new(*x, *y, *kind)).collect());
        let mut turned = path.clone();
        turned.reverse();
        let count = path.nodes.len();
        let point = |path: &Path, node: usize| (path.nodes[node].x as i64, path.nodes[node].y as i64);
        // The next on-curve node, one way or the other.
        let next =
            |path: &Path, node: usize, step: usize| (1..=count).map(|k| (node + k * step) % count).find(|at| path.nodes[*at].on_curve()).unwrap();
        // The nodes that what sits on `node` stands at.
        let at = |path: &Path, kind: usize, node: usize| {
            let mut at = match kind {
                0 => vec![point(path, node)],
                1 => vec![point(path, node), point(path, next(path, node, 1))],
                _ => vec![point(path, node), point(path, next(path, node, count - 1))],
            };
            at.sort_unstable();
            at
        };
        let shapes = [Shape::Path(path.clone()), Shape::Path(turned.clone())];
        for node in [0, 1, 4, 5] {
            for (kind, make) in [corner, cap, brush].into_iter().enumerate() {
                let hint = make(0, (node + count - 1) % count);
                let copies = carried(&[hint], &shapes, &shapes, &[Copied { turned: true, ..Copied::whole(0, 1) }]);
                assert_eq!(copies.len(), 1);
                let stored = told(&copies, &shapes)[0].rsplit_once("1.").unwrap().1.parse::<usize>().unwrap();
                assert_eq!(at(&turned, kind, (stored + 1) % count), at(&path, kind, node), "kind {kind} on node {node}");
            }
        }
    }
}
