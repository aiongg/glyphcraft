//! A smooth node (card P5, [`Thing::Smooth`](super::Thing::Smooth)), and the curvature that all forms with curves show.

use std::rc::Rc;

use craft::behavior::kurbo::CubicBez;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::Ui;
use glyphcraft_engine::cmd::tension::{MAX_TENSION, MIN_TENSION, master_tension};
use glyphcraft_engine::pathops::tension::tension;
use glyphcraft_model::{Node, NodeKind};
use serde_json::json;

use super::Of;
use super::corners::Corners;
use super::hand::Hand;
use super::nodes::{self, NodeWords, Nodes, node_of};
use crate::places::PlaceCx;
use crate::places::kit::panel::{Number, Section, Slider, follow};

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

/// Most curves whose curvature is measured at each pass; of more the section is off.
const MOST: usize = 4_000;
/// The curvatures of several curves are the same when they are this close, in percent: the handles stand on the grid.
const CLOSE: f64 = 1.0;

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    nodes: Nodes,
    corners: Corners,
}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let Some(hand) = Hand::of(of.canvas.as_deref(), cx).map(Rc::new) else { return };
        let Some(at) = node_of(&hand) else { return };
        nodes::head(ui, true);
        self.nodes.kind(ui, cx, &hand, at, (false, None));
        nodes::position(ui, cx, &hand, at, false);
        self.nodes.handles(ui, cx, &hand, at, false);
        self.corners.show(ui, cx, &hand);
        curvature(ui, &hand, cx);
    }

    /// Nothing one can take back is open any more.
    pub(super) fn settle(&mut self) {
        self.corners.settle();
    }

    /// Before anything asks what is selected: see [`Properties::tend`](super::Properties::tend).
    pub(super) fn tend(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        self.nodes.tend(ui, cx);
    }
}

/// The curves that are meant: those at the one node or handle that is selected, those between the nodes selected, else those
/// at one of them, and all of a path. By their path and the node they end at, with their curvature in percent: how far the
/// handles reach to where their lines meet, `None` where they don't.
fn curves(hand: &Hand) -> Vec<([usize; 2], Option<f64>)> {
    let (points, shapes) = (&hand.selection.points, &hand.selection.shapes);
    let mut paths: Vec<usize> = points.iter().map(|(shape, _)| *shape).chain(shapes.iter().copied()).collect();
    paths.sort_unstable();
    paths.dedup();
    let mut found = Vec::new();
    for shape in paths {
        let Some(path) = hand.path(shape) else { continue };
        for seg in path.segments() {
            let held = |node: usize| shapes.contains(&shape) || points.contains(&(shape, node));
            let ([first, last], Some(NodeKind::Curve)) = (seg.handles.as_slice(), path.nodes.get(seg.end).map(|n| n.kind)) else { continue };
            let whole = (held(seg.start) && held(seg.end)) || held(*first) || held(*last);
            if !(whole || held(seg.start) || held(seg.end)) {
                continue;
            }
            let point = |node: usize| path.nodes.get(node).map(|n| n.point());
            let (Some(p0), Some(p1), Some(p2), Some(p3)) = (point(seg.start), point(*first), point(*last), point(seg.end)) else { continue };
            let reach = tension(CubicBez::new(p0, p1, p2, p3)).map(|(a, b)| f64::midpoint(a, b));
            found.push((whole, ([shape, seg.end], reach)));
        }
    }
    let any = found.iter().any(|(whole, _)| *whole);
    found.into_iter().filter(|(whole, _)| *whole || !any).map(|(_, one)| one).collect()
}

/// Whether every node of each path that is touched is selected.
fn whole_paths(hand: &Hand) -> bool {
    let (points, shapes) = (&hand.selection.points, &hand.selection.shapes);
    let whole = |shape: &usize| {
        let nodes = hand.path(*shape).map(|path| path.nodes.iter().enumerate().filter(|(_, node)| Node::on_curve(node)));
        nodes.is_some_and(|mut nodes| nodes.all(|(nth, _)| shapes.contains(shape) || points.contains(&(*shape, nth))))
    };
    !(points.is_empty() && shapes.is_empty()) && points.iter().map(|(shape, _)| shape).chain(shapes).all(whole)
}

/// The section "Curvature" of what is selected in `hand`. One node or handle shows the mean of its curves, several things
/// that differ a dash.
pub(super) fn curvature(ui: &mut Ui, hand: &Hand, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<NodeWords>();
    let curves = curves(hand);
    let known: Vec<f64> = curves.iter().filter_map(|(_, reach)| *reach).collect();
    let (low, high) = known.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), v| (low.min(*v), high.max(*v)));
    let off = known.is_empty() || curves.len() > MOST || hand.glyph().is_none_or(|glyph| glyph.info.locked);
    let one = hand.selection.points.len() == 1 && hand.selection.shapes.is_empty();
    let value = (!off && (one || high - low <= CLOSE)).then(|| (known.iter().sum::<f64>() / known.len() as f64).round());
    // A curve whose handles don't meet stays as it is.
    let ends: Vec<[usize; 2]> = curves.iter().filter(|(_, reach)| reach.is_some()).map(|(end, _)| *end).collect();
    // The form of a path has it folded.
    let section = if whole_paths(hand) {
        Section::new("path.curvature", words.curvature.as_str()).shut()
    } else {
        Section::new("curvature", words.curvature.as_str())
    };
    section.show(ui, cx, |ui, cx| {
        let usual = hand.layer().map_or(MAX_TENSION, |layer| master_tension(hand.font(), &layer.master)).round();
        let number = Number::new(words.curvature.as_str(), value).unit("%").range(MIN_TENSION..=MAX_TENSION).decimals(0).off(off);
        if let Some(turn) = Slider::new(number).usual(usual, words.reset.as_str()).show(ui) {
            follow(cx, words.change_curvature.as_str(), turn, |to| {
                CommandRef::with_params("path.setCurveTension", hand.own(&json!({ "segments": ends, "tension": to })))
            });
        }
    });
}
