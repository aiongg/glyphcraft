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
use glyphcraft_model::{Hint, Layer, LayerSide, Node, Path, Shape};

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

/// Where the copied nodes are.
struct Places {
    /// By shape: the shape of the copy, and whether it is turned round.
    whole: HashMap<usize, (usize, bool)>,
    /// By shape and node: the shape and the node of the copy, and whether a segment ends and begins there.
    parts: HashMap<(usize, usize), (usize, usize, bool, bool)>,
}

impl Places {
    fn of(copied: &[Copied]) -> Places {
        let mut places = Places { whole: HashMap::new(), parts: HashMap::new() };
        for Copied { from, to, part, turned } in copied {
            let Some(part) = part else {
                places.whole.entry(*from).or_insert((*to, *turned));
                continue;
            };
            for (at, node) in part.iter().enumerate() {
                places.parts.entry((*from, *node)).or_insert((*to, at, at > 0, at + 1 < part.len()));
            }
        }
        places
    }

    /// The copy of node `node` of `path`, the shape at `shape`, for a hint that needs `needs` of it.
    fn node(&self, shape: usize, path: &Path, node: usize, needs: Needs) -> Option<(usize, usize)> {
        if let Some((to, turned)) = self.whole.get(&shape) {
            return Some((*to, if *turned { turned_node(path, node, needs)? } else { node }));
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

/// Where node `node` of the closed `path` is once the path runs the other way round. For a hint on the segment that ends or begins
/// there, the node at the other end of that segment, where it ends or begins then.
fn turned_node(path: &Path, node: usize, needs: Needs) -> Option<usize> {
    let count = path.nodes.len();
    let on_curve = |at: &usize| path.nodes.get(*at).is_some_and(Node::on_curve);
    let back = |k: usize| node.checked_add(count)?.checked_sub(k)?.checked_rem(count);
    let on = |k: usize| node.checked_add(k)?.checked_rem(count);
    let node = match needs {
        Needs::Node | Needs::Both => node,
        Needs::Before => (1..=count).filter_map(back).find(on_curve)?,
        Needs::After => (1..=count).filter_map(on).find(on_curve)?,
    };
    // Its first on-curve node comes first, or the first one where it has none.
    let first = path.nodes.iter().position(Node::on_curve).unwrap_or(0);
    first.checked_add(count)?.checked_sub(node)?.checked_rem(count)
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
        let (shape, node) = self.places.node(*self.was.slots.get(r.path)?, self.was.path(r.path)?, r.node, needs)?;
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
    if hints.is_empty() || copied.is_empty() || hints.len() > MAX_LAYER_HINTS {
        return Vec::new();
    }
    let carry = Carry { was: drawn(from, hints), now: drawn(to, &[]), places: Places::of(copied) };
    let groups = triples(&carry.was);
    let mut out: Vec<Hint> = Vec::new();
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
    }
    for i in members.into_values().filter(|group| group.len() != 3).flatten() {
        let Some(hint) = out.get_mut(i) else { continue };
        let Some(Ok(mut stem)) = TtInstruction::from_hint(0, hint, &carry.now.order) else { continue };
        if let TtKind::Stem { triple, .. } = &mut stem.kind {
            *triple = None;
        }
        *hint = stem.to_hint(hint.family, &carry.now.order);
    }
    out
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
    // Writing through an empty box would allocate one.
    if new.is_empty() {
        return left;
    }
    match side {
        LayerSide::Foreground => layer.info.hints.extend(new),
        LayerSide::Background => layer.info.background.get_or_insert_with(Default::default).hints.extend(new),
    }
    left
}
