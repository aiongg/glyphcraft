//! Marks on the nodes of the layers that take a step together, to find nodes that stand at other places in one of them than in
//! the layer in hand after it.
//!
//! A step that works out on each drawing how many nodes there are ([`BY_DRAWING`]) can give two masters as many nodes of the
//! same kinds and yet not the same ones: Roughen cuts one segment more in one master and another one less. Nothing in the
//! lists says so, and the weights between them would be twisted. So each node on the curve has its place written on it before
//! the step, and the marks are compared afterwards. What is only listed in another order is put in that of the layer in hand ([`super::order`]).
//!
//! The marks are in the font while a step runs, and never before or after it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::plist::{Num, Number, Value};
use glyphcraft_model::{Font, Layer, Node, Path, Shape};
use serde_json::Map;

use super::super::node::differs;
use super::super::pathops::{PAIRING_WORK, pairs_up};
use super::between::{self, Pair, Step};
use super::order::{Guide, Order, is_as_listed, is_sure, order_of, put_in_order, spots};
use super::{Part, layer_of};
use crate::{Result, Session};

/// The commands that work out on each drawing how many nodes there are, or which paths.
pub(super) const BY_DRAWING: &[&str] = &[
    "brush.decompose",
    "cornerComponent.decompose",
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

#[cfg(test)]
thread_local! {
    /// Keeps what isn't sure, to measure it.
    pub(super) static TRUST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
#[cfg(test)]
fn trusted() -> bool {
    TRUST.get()
}
#[cfg(not(test))]
fn trusted() -> bool {
    false
}

/// The key of a mark in a node's user data.
pub(super) const KEY: &str = "glyphcraft.sync";

/// A mark is the place of the path among the shapes, above this many bits for the place of the node.
const PATH_BITS: u32 = 32;

/// The layers with marks: per glyph the one in hand, and those that take the step as well.
#[derive(Default)]
pub(super) struct Marks {
    of: Vec<(String, String, Vec<String>)>,
    /// The font without them, before the step.
    before: Option<Arc<Font>>,
    /// The step's command; the filter that is run again for [`super::REPEAT`].
    id: String,
    step: Step,
}

/// What a step left, by glyph and layer.
#[derive(Default)]
pub(super) struct Left {
    /// The layers that have as many nodes of the same kinds as the one in hand but not the same ones: the glyph, the layer in hand and
    /// the layer.
    pub twisted: Vec<(String, String, String)>,
    /// The layers that were put back as they were before the step: it isn't sure which of their nodes belong to those of the layer in
    /// hand.
    pub unsure: Vec<(String, String)>,
}

impl Marks {
    /// Marks the nodes of the layers of `parts`, for a step by the command `id`. A layer whose nodes don't pair up with those of the
    /// layer in hand before the step gets none.
    pub fn put(s: &mut Session, id: &str, params: &Map<String, serde_json::Value>, parts: &[Part]) -> Result<Marks> {
        let asked = id;
        let last = (id == super::REPEAT).then(|| crate::cmd::filter::last_filter(s)).flatten();
        let id = last.as_ref().map_or(id, |(id, _)| id.as_str());
        if !BY_DRAWING.contains(&id) {
            return Ok(Marks::default());
        }
        let step = Step { id: asked.to_string(), params: params.clone() };
        let mut seen = HashSet::new();
        let marks = {
            let font = s.font()?;
            let mut out = Vec::new();
            for part in parts {
                // A locked glyph takes no edit, and no step changes it.
                let Some(glyph) = font.glyph(&part.glyph).filter(|glyph| !glyph.info.locked) else { continue };
                let Some(own) = layer_of(glyph, &part.own) else { continue };
                let take = part.take.iter().filter(|id| layer_of(glyph, id).is_some_and(|other| paired(own, other)));
                let take: Vec<String> = take.cloned().collect();
                if !take.is_empty() && seen.insert((part.glyph.as_str(), part.own.as_str())) {
                    out.push((part.glyph.clone(), part.own.clone(), take));
                }
            }
            Marks { of: out, before: Some(Arc::clone(&s.doc()?.font)), id: id.to_string(), step }
        };
        marks.on_each(s, "Mark", mark)?;
        Ok(marks)
    }

    /// Takes the marks off, and puts the shapes and nodes of each layer in the order of the layer in hand where that is all in
    /// which the two differ. One that is drawn wrong halfway to the layer in hand ([`between::far`]) gets back what it had before the
    /// step. Where the drawing halfway can't tell, and in a preview, so does one whose nodes don't belong for sure to those of the
    /// layer in hand ([`is_sure`]).
    /// A layer with hints or corner components, which go by the places of nodes, keeps its order.
    pub fn take_off(self, s: &mut Session) -> Result<Left> {
        let mut left = Left::default();
        let mut back: Vec<(String, Layer)> = Vec::new();
        let mut orders: Vec<(String, String, Order)> = Vec::new();
        // The layers to look at halfway to the one in hand, with what they were and whether their nodes surely belong together.
        let mut pairs: Vec<(Pair, Layer, bool)> = Vec::new();
        {
            let font = s.font()?;
            for (name, own, take) in &self.of {
                let was = |id: &str| layer_of(self.before.as_ref()?.glyph(name)?, id);
                let Some(glyph) = font.glyph(name) else { continue };
                let Some((own, own_was)) = layer_of(glyph, own).zip(was(own)) else { continue };
                for other in take.iter().filter_map(|id| layer_of(glyph, id)) {
                    let Some(other_was) = was(&other.id) else { continue };
                    let guide = Guide::new(own_was, other_was);
                    // Without an order the two are built differently.
                    let Some(order) = order_of(own, other, &guide) else { continue };
                    let mut ordered = other.clone();
                    if !is_as_listed(&order) {
                        if !other.info.hints.is_empty() {
                            // It counts as twisted only when it matches.
                            if differs(other, own, false).is_none() {
                                left.twisted.push((name.clone(), own.id.clone(), other.id.clone()));
                            }
                            continue;
                        }
                        put_in_order(&mut ordered.shapes, &order);
                    }
                    if !same_nodes(own, &ordered, &guide) {
                        left.twisted.push((name.clone(), own.id.clone(), other.id.clone()));
                    } else {
                        let changed = |now: &Layer, was: &Layer| now != was && !only_marks_differ(now, was);
                        let taken = changed(other, other_was);
                        let sure = trusted() || !taken || is_sure(&self.id, (own, &ordered), (own_was, other_was));
                        if between::tells(&self.id) && !trusted() {
                            if taken || changed(own, own_was) {
                                let pair = Pair { glyph: name.clone(), own: own.id.clone(), other: other.id.clone() };
                                pairs.push((pair, other_was.clone(), sure));
                            }
                        } else if !sure {
                            back.push((name.clone(), other_was.clone()));
                            continue;
                        }
                    }
                    if !is_as_listed(&order) {
                        orders.push((name.clone(), other.id.clone(), order));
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
        if let Some(before) = self.before.as_ref().filter(|_| !pairs.is_empty()) {
            let (pairs, were): (Vec<Pair>, Vec<(Layer, bool)>) = pairs.into_iter().map(|(pair, was, sure)| (pair, (was, sure))).unzip();
            let far = if s.leaves_out_checks() { vec![None; pairs.len()] } else { between::far(s, before, &self.step, &pairs)? };
            for ((pair, (was, sure)), far) in pairs.into_iter().zip(were).zip(far) {
                if far.map_or(!sure, between::too_far) {
                    back.push((pair.glyph, was));
                }
            }
        }
        if !back.is_empty() {
            left.unsure = back.iter().map(|(name, layer)| (name.clone(), layer.id.clone())).collect();
            s.edit_told("Keep Layers", |font, told| {
                for (name, was) in back {
                    told.done.put_back(&name, &was.id);
                    let mut glyph = font.glyph_mut(&name)?;
                    if let Some(layer) = glyph.layers.iter_mut().find(|layer| layer.id == was.id) {
                        *layer = was;
                    }
                }
                Ok(())
            })?;
        }
        Ok(left)
    }

    fn on_each(&self, s: &mut Session, label: &str, change: fn(&mut Layer)) -> Result<()> {
        if self.of.is_empty() {
            return Ok(());
        }
        s.edit(label, |font| {
            for (name, own, take) in &self.of {
                let mut glyph = font.glyph_mut(name)?;
                glyph.layers.iter_mut().filter(|layer| layer.id == *own || take.contains(&layer.id)).for_each(change);
            }
            Ok(())
        })
    }
}

/// Whether the nodes of the paths at the same places of two layers belong together as they are listed.
fn paired(own: &Layer, other: &Layer) -> bool {
    let mut work = PAIRING_WORK;
    let mut pairs = own.shapes.iter().zip(&other.shapes);
    pairs.all(|pair| if let (Shape::Path(own), Shape::Path(other)) = pair { pairs_up(other, own, &mut work) } else { true })
}

/// Whether the two differ in nothing but the marks.
pub(super) fn only_marks_differ(a: &Layer, b: &Layer) -> bool {
    let marked = |layer: &Layer| has_marks(&layer.shapes) || layer.info.background.as_ref().is_some_and(|back| has_marks(&back.shapes));
    if !marked(a) && !marked(b) {
        return false;
    }
    let (mut a, mut b) = (a.clone(), b.clone());
    unmark(&mut a);
    unmark(&mut b);
    a == b
}

fn mark(layer: &mut Layer) {
    for (nth, shape) in layer.shapes.iter_mut().enumerate() {
        let Shape::Path(path) = shape else { continue };
        let all = !path.nodes.iter().any(Node::on_curve);
        for (at, node) in path.from_start_mut().filter(|node| all || node.on_curve()).enumerate() {
            let place = i64::try_from(nth).ok().zip(i64::try_from(at).ok()).and_then(|(nth, at)| nth.checked_shl(PATH_BITS)?.checked_add(at));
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
pub(super) fn marks(path: &Path) -> Vec<(Option<i64>, usize)> {
    let all = !path.nodes.iter().any(Node::on_curve);
    let mark = |node: &Node| match node.info.user_data.0.get(KEY)? {
        Value::Number(number) => {
            if let Num::Int(mark) = number.value() {
                Some(mark)
            } else {
                None
            }
        }
        _ => None,
    };
    let nodes = path.indices_from_start().filter_map(|at| Some((path.nodes.get(at)?, at)));
    nodes.filter(|(node, _)| all || node.on_curve()).map(|(node, at)| (mark(node), at)).collect()
}

/// Whether nothing says that other nodes stand at the same places of two layers. A step gives a new node the mark of a node that was
/// there before, or none, as it comes, so only a mark that stands once in a layer tells which node it is. One of them at two
/// places means other nodes. So do two at one place, when both are of one path before the step and the node is not where `guide`
/// says: where a path meets another, or itself, a corner has the mark of the one side or the other, by how far each of them reaches in
/// that master.
fn same_nodes(own: &Layer, other: &Layer, guide: &Guide) -> bool {
    if differs(other, own, false).is_some() {
        return false;
    }
    let (here, there) = (places(own), places(other));
    if here.iter().any(|(mark, at)| there.get(mark).is_some_and(|other| at.is_some() && other.is_some() && at != other)) {
        return false;
    }
    let by_place: HashMap<(usize, usize), i64> = there.iter().filter_map(|(mark, at)| Some(((*at)?, *mark))).collect();
    let mut asked = here.iter().filter_map(|(mark, at)| Some((*mark, (*at)?, *by_place.get(&(*at)?)?)));
    asked.all(|(mark, at, other_mark)| mark == other_mark || mark >> PATH_BITS != other_mark >> PATH_BITS || meets(own, other, at, guide))
}

/// Whether the node at the place `at` of `other` is where `guide` says that the one of `own` is, by less than half of the way to the
/// next node.
fn meets(own: &Layer, other: &Layer, (nth, at): (usize, usize), guide: &Guide) -> bool {
    let of = |layer: &Layer| if let Some(Shape::Path(path)) = layer.shapes.get(nth) { spots(path) } else { Vec::new() };
    let (own, other) = (of(own), of(other));
    let Some((here, there)) = own.get(at).zip(other.get(at)) else { return false };
    let last = other.len().saturating_sub(1);
    let beside = [at.checked_sub(1).unwrap_or(last), if at == last { 0 } else { at.saturating_add(1) }];
    let next = beside.iter().filter_map(|at| other.get(*at)).map(|spot| spot.distance(*there)).fold(f64::INFINITY, f64::min);
    guide.at(*here).distance(*there) < next * 0.5
}

/// Where each mark of a layer stands, see [`places`].
pub(super) type Places = HashMap<i64, Option<(usize, usize)>>;

/// Where each mark of `layer` stands: the shape and the place among its nodes; `None` for one that stands more than once.
pub(super) fn places(layer: &Layer) -> Places {
    let mut out = HashMap::new();
    for (nth, shape) in layer.shapes.iter().enumerate() {
        let Shape::Path(path) = shape else { continue };
        for (at, (mark, _)) in marks(path).into_iter().enumerate() {
            if let Some(mark) = mark {
                out.entry(mark).and_modify(|place| *place = None).or_insert(Some((nth, at)));
            }
        }
    }
    out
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
        let guide = Guide::new(&own, &own);
        assert!(same_nodes(&own, &own, &guide));

        for (swapped, by) in [(false, 0), (true, 0), (false, 3), (true, 4)] {
            let mut other = own.clone();
            if let Shape::Path(path) = &mut other.shapes[0] {
                path.nodes.rotate_left(by);
            }
            if swapped {
                other.shapes.swap(0, 2);
            }
            assert_eq!(same_nodes(&own, &other, &guide), !swapped && by == 0, "{swapped} {by}");
            let order = order_of(&own, &other, &guide).unwrap();
            put_in_order(&mut other.shapes, &order);
            assert!(other.shapes == own.shapes, "{swapped} {by}: {order:?}");
        }

        let mut other = own.clone();
        if let Shape::Path(path) = &mut other.shapes[0] {
            let node = path.nodes.remove(5);
            path.nodes.insert(1, node);
        }
        assert!(!same_nodes(&own, &other, &guide));

        // A node without a mark, or with one that stands twice, says nothing.
        let mut other = own.clone();
        if let Shape::Path(path) = &mut other.shapes[1] {
            path.nodes[0].info = Default::default();
            path.nodes[1].info = path.nodes[3].info.clone();
        }
        assert!(same_nodes(&own, &other, &guide));
        unmark(&mut own);
        assert!(own.shapes.iter().all(|shape| matches!(shape, Shape::Path(path) if path.nodes.iter().all(|node| node.info == Default::default()))));
    }
}
