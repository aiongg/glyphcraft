//! Marks on the nodes of the layers that take a step together, to find nodes that stand at other places in one of them than in
//! the layer in hand after it.
//!
//! A step that works out on each drawing how many nodes there are ([`BY_DRAWING`]) can give two masters as many nodes of the
//! same kinds and yet not the same ones: Roughen cuts one segment more in one master and another one less. Nothing in the
//! lists says so, and the weights between them would be twisted. So each node on the curve has its place written on it before
//! the step, and the marks are compared afterwards. What is only listed in another order is put in that of the layer in hand.
//!
//! The marks are in the font while a step runs, and never before or after it.

use std::collections::HashSet;

use glyphcraft_model::plist::{Number, Value};
use glyphcraft_model::{Layer, Node, Path, Shape};

use super::super::match_masters::direction;
use super::super::node::differs;
use super::{Part, layer_of};
use crate::{Result, Session};

/// The commands that work out on each drawing how many nodes there are, or which paths.
pub(super) const BY_DRAWING: &[&str] = &[
    "brush.decompose",
    "filter.extrude",
    "filter.hatchOutline",
    "filter.offsetCurve",
    "filter.roughen",
    "filter.roundCorners",
    "filter.roundedFont",
    "path.addExtremes",
    "path.addInflections",
    "path.addNodesAtLine",
    "path.closeOpenPaths",
    "path.cutWithLine",
    "path.detectComponent",
    "path.erase",
    "path.eraseOpenCorners",
    "path.expandOutline",
    "path.findIntersections",
    "path.forceExtremes",
    "path.insertNodeAt",
    "path.makeArc",
    "path.openAtLine",
    "path.removeOverlap",
    "path.simplify",
    "path.tidyUpPaths",
    "transform.booleanExclude",
    "transform.booleanIntersect",
    "transform.booleanSubtract",
    "transform.booleanUnion",
];

/// The key of a mark in a node's user data.
pub(super) const KEY: &str = "glyphcraft.sync";

/// Most nodes a path is tried to begin at, and most shapes of a layer whose order is put right.
const MAX_TRIES: usize = 256;

/// The layers with marks: per glyph the one in hand, and those that take the step as well.
#[derive(Default)]
pub(super) struct Marks(Vec<(String, String, Vec<String>)>);

/// Where the shapes of a layer go: for each place, the shape that comes there and by how many nodes its list is turned.
type Order = Vec<(usize, usize)>;

impl Marks {
    /// Marks the nodes of the layers of `parts`, for a step by the command `id`. A layer with a path that runs the other way than in
    /// the layer in hand gets none: its nodes did not pair up before the step either.
    pub fn put(s: &mut Session, id: &str, parts: &[Part]) -> Result<Marks> {
        let last = (id == super::REPEAT).then(|| crate::cmd::filter::last_filter(s)).flatten();
        if !BY_DRAWING.contains(&last.as_ref().map_or(id, |(id, _)| id.as_str())) {
            return Ok(Marks::default());
        }
        let mut seen = HashSet::new();
        let marks = {
            let font = s.font()?;
            let mut out = Vec::new();
            for part in parts {
                // A locked glyph takes no edit, and no step changes it.
                let Some(glyph) = font.glyph(&part.glyph).filter(|glyph| !glyph.info.locked) else { continue };
                let Some(own) = layer_of(glyph, &part.own) else { continue };
                let take = part.take.iter().filter(|id| layer_of(glyph, id).is_some_and(|other| run_alike(own, other)));
                let take: Vec<String> = take.cloned().collect();
                if !take.is_empty() && seen.insert((part.glyph.as_str(), part.own.as_str())) {
                    out.push((part.glyph.clone(), part.own.clone(), take));
                }
            }
            Marks(out)
        };
        marks.on_each(s, "Mark", mark)?;
        Ok(marks)
    }

    /// Takes the marks off, and puts the shapes and nodes of each layer in the order of the layer in hand where that is all in
    /// which the two differ. Gives the layers, by glyph and id, that have as many nodes of the same kinds as the one in hand but
    /// not the same ones. A layer with hints or corner components, which go by the places of nodes, keeps its order.
    pub fn take_off(self, s: &mut Session) -> Result<Vec<(String, String)>> {
        let mut twisted = Vec::new();
        let mut orders: Vec<(String, String, Order)> = Vec::new();
        {
            let font = s.font()?;
            for (name, own, take) in &self.0 {
                let Some(glyph) = font.glyph(name) else { continue };
                let Some(own) = layer_of(glyph, own) else { continue };
                for other in take.iter().filter_map(|id| layer_of(glyph, id)).filter(|other| !same_nodes(own, other)) {
                    match order_of(own, other).filter(|_| other.info.hints.is_empty()) {
                        Some(order) => orders.push((name.clone(), other.id.clone(), order)),
                        None if differs(other, own, false).is_none() => twisted.push((name.clone(), other.id.clone())),
                        None => {}
                    }
                }
            }
        }
        if !orders.is_empty() {
            s.edit("Order", |font| {
                for (name, id, order) in &orders {
                    let mut glyph = font.glyph_mut(name)?;
                    if let Some(layer) = glyph.layers.iter_mut().find(|layer| layer.id == *id) {
                        put_in_order(&mut layer.shapes, order);
                    }
                }
                Ok(())
            })?;
        }
        self.on_each(s, "Unmark", unmark)?;
        Ok(twisted)
    }

    fn on_each(&self, s: &mut Session, label: &str, change: fn(&mut Layer)) -> Result<()> {
        if self.0.is_empty() {
            return Ok(());
        }
        s.edit(label, |font| {
            for (name, own, take) in &self.0 {
                let mut glyph = font.glyph_mut(name)?;
                glyph.layers.iter_mut().filter(|layer| layer.id == *own || take.contains(&layer.id)).for_each(change);
            }
            Ok(())
        })
    }
}

/// Whether the closed paths at the same places of two layers run the same way round.
fn run_alike(own: &Layer, other: &Layer) -> bool {
    own.shapes.iter().zip(&other.shapes).all(|pair| match pair {
        (Shape::Path(own), Shape::Path(other)) => direction(own).zip(direction(other)).is_none_or(|(own, other)| own == other),
        _ => true,
    })
}

fn mark(layer: &mut Layer) {
    for (nth, shape) in layer.shapes.iter_mut().enumerate() {
        let Shape::Path(path) = shape else { continue };
        let all = !path.nodes.iter().any(Node::on_curve);
        for (at, node) in path.from_start_mut().filter(|node| all || node.on_curve()).enumerate() {
            let place = i64::try_from(nth).ok().zip(i64::try_from(at).ok()).and_then(|(nth, at)| nth.checked_shl(32)?.checked_add(at));
            node.info.user_data.0.insert(KEY, Value::Number(Number::int(place.unwrap_or(-1))));
        }
    }
}

/// Also in the background, where a step may have kept what was drawn.
fn unmark(layer: &mut Layer) {
    if layer.info.background.as_ref().is_some_and(|back| has_marks(&back.shapes))
        && let Some(back) = &mut layer.info.background
    {
        unmark_in(&mut back.shapes);
    }
    unmark_in(&mut layer.shapes);
}

fn has_marks(shapes: &[Shape]) -> bool {
    shapes.iter().any(|shape| matches!(shape, Shape::Path(path) if path.nodes.iter().any(|node| node.info.user_data.0.get(KEY).is_some())))
}

fn unmark_in(shapes: &mut [Shape]) {
    let paths = shapes.iter_mut().filter_map(|shape| if let Shape::Path(path) = shape { Some(path) } else { None });
    for node in paths.flat_map(|path| &mut path.nodes).filter(|node| node.info.user_data.0.get(KEY).is_some()) {
        node.info.user_data.0.retain(|key, _| key != KEY);
        node.info.tidy();
    }
}

/// The mark of each node on the curve from the start node on, `None` for one the step made, with its index. Of a path without such
/// nodes, those of all.
fn marks(path: &Path) -> Vec<(Option<&Value>, usize)> {
    let all = !path.nodes.iter().any(Node::on_curve);
    let nodes = path.indices_from_start().filter_map(|at| Some((path.nodes.get(at)?, at)));
    nodes.filter(|(node, _)| all || node.on_curve()).map(|(node, at)| (node.info.user_data.0.get(KEY), at)).collect()
}

/// Whether the same nodes stand at the same places of two layers.
fn same_nodes(own: &Layer, other: &Layer) -> bool {
    differs(other, own, false).is_none() && own.shapes.iter().zip(&other.shapes).all(|(own, other)| turn_to(own, other) == Some(0))
}

/// The order in which the shapes of `other` are those of `own`; `None` when there is none.
fn order_of(own: &Layer, other: &Layer) -> Option<Order> {
    let count = own.shapes.len();
    if other.shapes.len() != count || count > MAX_TRIES {
        return None;
    }
    let mut free: Vec<usize> = (0..count).collect();
    let mut out = Order::with_capacity(count);
    for (at, shape) in own.shapes.iter().enumerate() {
        // Only what has marks can be told from another shape built like it.
        let known = matches!(shape, Shape::Path(path) if marks(path).iter().any(|(mark, _)| mark.is_some()));
        let mut places = free.iter().copied().filter(|place| *place == at).chain(free.iter().copied().filter(|place| known && *place != at));
        let (place, by) = places.find_map(|place| Some((place, turn_to(shape, other.shapes.get(place)?)?)))?;
        free.retain(|other| *other != place);
        out.push((place, by));
    }
    Some(out)
}

/// By how many nodes the list of `other` has to be turned to be that of `own`: the same nodes, of the same kinds. `None` when it
/// is another shape.
fn turn_to(own: &Shape, other: &Shape) -> Option<usize> {
    let (own, other) = match (own, other) {
        (Shape::Path(own), Shape::Path(other)) => (own, other),
        (Shape::Component(own), Shape::Component(other)) => return (own.glyph == other.glyph).then_some(0),
        (Shape::Image(_) | Shape::Raw(_), Shape::Image(_) | Shape::Raw(_)) => return Some(0),
        _ => return None,
    };
    let (want, have) = (marks(own), marks(other));
    if own.closed != other.closed || own.nodes.len() != other.nodes.len() || want.len() != have.len() {
        return None;
    }
    let same = |by: usize| want.iter().zip(have.iter().cycle().skip(by)).all(|((a, _), (b, _))| a == b);
    if same(0) && own.same_structure(other) {
        return Some(0);
    }
    if !own.closed {
        return None;
    }
    let first = want.iter().position(|(mark, _)| mark.is_some())?;
    let begins = |by: &usize| have.iter().cycle().nth(by.saturating_add(first)).map(|(mark, _)| mark) == want.get(first).map(|(mark, _)| mark);
    (1..have.len()).filter(begins).take(MAX_TRIES).filter(|by| same(*by)).find_map(|by| {
        let (_, start) = have.get(by)?;
        let turn = start.saturating_add(own.nodes.len()).checked_sub(own.start())?.checked_rem(own.nodes.len())?;
        let mut turned = other.clone();
        turned.nodes.rotate_left(turn);
        turned.same_structure(own).then_some(turn)
    })
}

fn put_in_order(shapes: &mut Vec<Shape>, order: &Order) {
    let mut from: Vec<Option<Shape>> = std::mem::take(shapes).into_iter().map(Some).collect();
    for (place, by) in order {
        let Some(mut shape) = from.get_mut(*place).and_then(Option::take) else { continue };
        if let Shape::Path(path) = &mut shape {
            let by = by.checked_rem(path.nodes.len()).unwrap_or(0);
            path.nodes.rotate_left(by);
        }
        shapes.push(shape);
    }
    shapes.extend(from.into_iter().flatten());
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use glyphcraft_model::NodeKind;

    use super::*;

    /// The shapes in another order, a list that begins at another node and nodes a step added are found; a node more on one side
    /// and one less on another is not.
    #[test]
    fn the_order_of_the_layer_in_hand_is_found_again() {
        let path = |from: f64, count: usize| {
            Path::new(
                true,
                (0..count).map(|at| Node::new(from + at as f64, from, if at == 2 { NodeKind::OffCurve } else { NodeKind::Line })).collect(),
            )
        };
        let mut own = Layer::new("own", 500.0);
        own.shapes = vec![Shape::Path(path(0.0, 6)), Shape::Path(path(100.0, 6)), Shape::Path(path(200.0, 4))];
        mark(&mut own);
        let added = Node::new(7.0, 7.0, NodeKind::Line);
        let path_of = |layer: &mut Layer, at: usize| if let Shape::Path(path) = layer.shapes.remove(at) { path } else { Path::new(true, Vec::new()) };
        let mut first = path_of(&mut own, 0);
        first.nodes.insert(5, added.clone());
        own.shapes.insert(0, Shape::Path(first));
        assert!(same_nodes(&own, &own));

        for (swapped, by) in [(false, 0), (true, 0), (false, 3), (true, 4)] {
            let mut other = own.clone();
            if let Shape::Path(path) = &mut other.shapes[0] {
                path.nodes.rotate_left(by);
            }
            if swapped {
                other.shapes.swap(0, 2);
            }
            assert_eq!(same_nodes(&own, &other), !swapped && by == 0, "{swapped} {by}");
            let order = order_of(&own, &other).unwrap();
            put_in_order(&mut other.shapes, &order);
            assert!(other.shapes == own.shapes, "{swapped} {by}: {order:?}");
        }

        let mut other = own.clone();
        if let Shape::Path(path) = &mut other.shapes[0] {
            let node = path.nodes.remove(5);
            path.nodes.insert(1, node);
        }
        assert!(!same_nodes(&own, &other) && order_of(&own, &other).is_none());
        unmark(&mut own);
        assert!(own.shapes.iter().all(|shape| matches!(shape, Shape::Path(path) if path.nodes.iter().all(|node| node.info == Default::default()))));
    }
}
