//! Several nodes, or things of several kinds (card P6, [`Thing::Nodes`](super::Thing::Nodes)).

use std::collections::{BTreeMap, BTreeSet};

use craft::ui::runtime::env::Env;
use egui::Ui;
use glyphcraft_model::Path;
use serde_json::json;

use super::corners::Corners;
use super::hand::Hand;
use super::nodes::{self, Bends, NodeWords, Nodes};
use super::p05_smooth::curvature;
use super::p08_path::{PathWords, align, pathfinder, place};
use super::{Of, arrange};
use crate::places::PlaceCx;
use crate::places::kit::Icon;
use crate::places::kit::panel::{IconButton, Kind, Section, Segment, pair, segments, what};

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

/// Most nodes whose kind is looked at in every pass; of more the segments that change it are off.
const MOST: usize = 4_000;

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    corners: Corners,
    nodes: Nodes,
}

/// A node or a segment by its path and its (end) node.
type At = (usize, usize);

/// The nodes that are selected, and the stretches at them.
#[derive(Debug, Default, PartialEq)]
struct Held {
    on: Vec<At>,
    /// `None` while they differ.
    smooth: Option<bool>,
    bends: Bends,
    /// The lines and the handles of the curves that are meant.
    lines: Vec<At>,
    handles: Vec<At>,
}

impl Held {
    fn of<'p>(nodes: &BTreeMap<usize, BTreeSet<usize>>, path: impl Fn(usize) -> Option<&'p Path>) -> Held {
        let mut held = Held::default();
        let mut kinds = BTreeSet::new();
        // The stretches: whether both ends or a handle are selected, the end, the handles.
        let mut found: Vec<(bool, At, Vec<At>)> = Vec::new();
        for (shape, nodes) in nodes {
            let Some(path) = path(*shape) else { continue };
            for nth in nodes {
                if let Some(node) = path.nodes.get(*nth).filter(|node| node.on_curve()) {
                    held.on.push((*shape, *nth));
                    kinds.insert(node.smooth);
                    held.bends.add(path, (*shape, *nth));
                }
            }
            for seg in path.segments() {
                let (start, end) = (nodes.contains(&seg.start), nodes.contains(&seg.end));
                let grip = seg.handles.iter().any(|handle| nodes.contains(handle));
                if start || end || grip {
                    found.push(((start && end) || grip, (*shape, seg.end), seg.handles.iter().map(|handle| (*shape, *handle)).collect()));
                }
            }
        }
        held.smooth = if kinds.len() == 1 { kinds.first().copied() } else { None };
        // Those between the nodes; where there are none, those at them.
        let any = found.iter().any(|(whole, ..)| *whole);
        for (_, end, handles) in found.into_iter().filter(|(whole, ..)| *whole || !any) {
            if handles.is_empty() {
                held.lines.push(end);
            } else {
                held.handles.extend(handles);
            }
        }
        held
    }

    /// Whether all stretches are curves, or all lines.
    fn curved(&self) -> Option<bool> {
        (self.lines.is_empty() != self.handles.is_empty()).then_some(self.lines.is_empty())
    }
}

/// The nodes that are selected, by their paths: those of a path that is selected whole too.
fn selected(hand: &Hand) -> BTreeMap<usize, BTreeSet<usize>> {
    let mut out: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for (shape, node) in &hand.selection.points {
        out.entry(*shape).or_default().insert(*node);
    }
    for shape in &hand.selection.shapes {
        if let Some(path) = hand.path(*shape) {
            out.insert(*shape, (0..path.nodes.len()).collect());
        }
    }
    out
}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let Some(hand) = Hand::of(of.canvas.as_deref(), cx) else { return };
        let words = Env::of(ui).words::<PathWords>();
        let nodes = selected(&hand);
        let count: usize = nodes.values().map(BTreeSet::len).sum();
        let held = Held::of(&nodes, |shape| hand.path(shape));
        let mixed = !hand.selection.shapes.is_empty();
        let (icon, text, many) = if mixed {
            (Icon::Shapes, &words.objects, arrange::things(&hand, arrange::To::Selection))
        } else if held.on.is_empty() {
            (Icon::Handle, &words.handles, count)
        } else {
            (Icon::Path, &words.chosen_nodes, held.on.len())
        };
        what(ui, Kind::Icon(icon), &text.text(many as u64, &cx.app.tongue.count(many)), "", Vec::new());
        if !nodes.is_empty() {
            let locked = hand.glyph().is_none_or(|glyph| glyph.info.locked);
            kinds(ui, &hand, cx, (&held, &mut self.nodes), locked || count > MOST);
            self.corners.show(ui, cx, &hand, &held.on, None);
        }
        place(ui, &hand, cx);
        align(ui, &hand, cx);
        if mixed && nodes.len() > 1 {
            pathfinder(ui, &hand, cx);
        }
        curvature(ui, &hand, cx);
    }

    /// Before anything asks what is selected: see [`Properties::tend`](super::Properties::tend).
    pub(super) fn tend(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        self.nodes.tend(ui, cx);
    }
}

/// Corner or smooth, line or curve, and super-smooth. The start node is one node's.
fn kinds(ui: &mut Ui, hand: &Hand, cx: &mut PlaceCx<'_>, (held, kept): (&Held, &mut Nodes), off: bool) {
    let words = Env::of(ui).words::<NodeWords>();
    let (none, bare) = (off || held.on.is_empty(), off || (held.lines.is_empty() && held.handles.is_empty()));
    let tongue = &cx.app.tongue;
    let (smooth, curve, bent) = Section::bare(ui, "node.kind", |ui| {
        let ([left, right], slot) = pair(ui);
        let smooth = segments(
            ui,
            left,
            held.smooth,
            &[
                Segment::icon(false, Icon::NodeCorner, words.corner.as_str()).off(none),
                Segment::icon(true, Icon::NodeSmooth, words.smooth.as_str()).off(none),
            ],
        );
        let curve = segments(
            ui,
            right,
            held.curved(),
            &[Segment::icon(false, Icon::Straight, words.line.as_str()).off(bare), Segment::icon(true, Icon::Curved, words.curve.as_str()).off(bare)],
        );
        let _ = IconButton::new(Icon::NodeStart, words.start.as_str()).off(true).show(ui, slot);
        (smooth, curve, if held.on.is_empty() { None } else { held.bends.show(ui, tongue, off) })
    });
    if let Some(on) = bent {
        kept.keep_all(hand);
        cx.run("path.toggleSuperSmooth", hand.own(&held.bends.change(on)));
    }
    if let Some(smooth) = smooth {
        let to = if smooth { "smooth" } else { "corner" };
        cx.run("path.toggleNodeType", hand.own(&json!({ "points": held.on, "to": to })));
    }
    match curve {
        Some(true) => {
            let id = if nodes::every(hand) { "path.convertSegmentToCurveInAllMasters" } else { "path.convertSegmentToCurve" };
            cx.run(id, hand.own(&json!({ "segments": held.lines })));
        }
        Some(false) => cx.run("edit.delete", nodes::everywhere(hand, json!({ "points": held.handles }))),
        None => {}
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use glyphcraft_model::{Node, NodeKind};

    use super::*;

    #[test]
    fn the_stretches_between_the_nodes_are_meant_else_those_at_them() {
        let node = |x: f64, kind: NodeKind, smooth: bool| Node { smooth, ..Node::new(x, 0.0, kind) };
        // A line from 0 to 1, a curve to 4, and a line back.
        let path = Path::new(
            true,
            vec![
                node(0.0, NodeKind::Line, false),
                node(1.0, NodeKind::Line, true),
                node(2.0, NodeKind::OffCurve, false),
                node(3.0, NodeKind::OffCurve, false),
                node(4.0, NodeKind::Curve, true),
            ],
        );
        let held = |nodes: &[usize]| Held::of(&BTreeMap::from([(0, nodes.iter().copied().collect())]), |_| Some(&path));
        let curve = held(&[1, 4]);
        assert_eq!((curve.smooth, curve.curved()), (Some(true), Some(true)));
        assert_eq!((curve.lines, curve.handles), (vec![], vec![(0, 2), (0, 3)]));
        let line = held(&[0, 1]);
        assert_eq!((line.smooth, line.curved(), line.lines), (None, Some(false), vec![(0, 1)]));
        assert_eq!(held(&[1]).curved(), None, "a line before it and a curve after it");
    }

    #[test]
    fn the_switch_counts_the_nodes_between_two_curves() {
        // Three curves, and a line back: the nodes 3 and 6 are between two curves.
        let path = |marked: &[usize]| {
            let mut nodes: Vec<Node> =
                (0..10u8).map(|n| Node::new(f64::from(n), f64::from(n * n), if n % 3 == 0 { NodeKind::Curve } else { NodeKind::OffCurve })).collect();
            nodes[0].kind = NodeKind::Line;
            marked.iter().for_each(|&n| nodes[n].set_super_smooth(true));
            Path::new(true, nodes)
        };
        let table: [(&[usize], &[usize], Option<bool>); 7] = [
            (&[], &[0], Some(false)),
            (&[], &[3, 6], Some(false)),
            (&[3], &[3, 6], None),
            (&[3], &[0, 3], Some(true)),
            (&[3], &[0, 6], Some(false)),
            (&[3, 6], &[0, 3, 6], Some(true)),
            (&[0], &[0], Some(true)),
        ];
        for (marked, held, on) in table {
            let path = path(marked);
            let bends = Held::of(&BTreeMap::from([(0, held.iter().copied().collect())]), |_| Some(&path)).bends;
            assert_eq!(bends.on(), on, "marked {marked:?}, selected {held:?}");
        }
    }
}
