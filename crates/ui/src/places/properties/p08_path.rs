//! A closed path (card P8, [`Thing::Path`](super::Thing::Path)), and what the forms of one path share.

use craft::behavior::kurbo::Shape as _;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::Ui;
use glyphcraft_model::{Node, Path};
use glyphcraft_tools::draw::{self, OPEN_PATH};
use serde_json::{Value, json};

use super::arrange::{self, ArrangeWords};
use super::hand::{Hand, batch};
use super::p05_smooth::curvature;
use super::{Of, nodes, stroke};
use crate::places::PlaceCx;
use crate::places::kit::Icon;
use crate::places::kit::panel::{Kind, Section, Segment, row, segments, switch, what};
use crate::places::kit::way::as_it_is;

craft::ui::words! {
    /// The words of the forms of nodes and paths.
    pub struct PathWords {
        path: "glyphcraftPathForm.path" = "Path";
        open_path: "glyphcraftPathForm.openPath" = "Open path";
        /// `{count}` things of one kind that are selected.
        nodes: "glyphcraftPathForm.nodes" = "{count} nodes";
        one_node: "glyphcraftPathForm.oneNode" = "1 node";
        handles: "glyphcraftPathForm.handles" = "{count} handles";
        paths: "glyphcraftPathForm.paths" = "{count} paths";
        /// Of several kinds, such as a path and a component.
        objects: "glyphcraftPathForm.objects" = "{count} objects";
        closed: "glyphcraftPathForm.closed" = "Closed";
        subtract: "glyphcraftPathForm.subtract" = "Subtract from glyph";
        direction: "glyphcraftPathForm.direction" = "Direction";
        ccw: "glyphcraftPathForm.ccw" = "Counterclockwise";
        cw: "glyphcraftPathForm.cw" = "Clockwise";
    }
}

impl PathWords {
    /// How many nodes `path` has.
    pub(super) fn count(&self, path: &Path) -> String {
        match path.nodes.iter().filter(|node| node.on_curve()).count() {
            1 => self.one_node.as_str().to_string(),
            count => numbered(self.nodes.as_str(), count),
        }
    }
}

/// `words` with the number `count` in it.
pub(super) fn numbered(words: &str, count: usize) -> String {
    words.replace("{count}", &count.to_string())
}

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let Some(hand) = Hand::of(of.canvas.as_deref(), cx) else { return };
        let Some((shape, path)) = the_path(&hand) else { return };
        let words = Env::of(ui).words::<PathWords>();
        what(ui, Kind::Icon(Icon::Path), words.path.as_str(), &words.count(path), Vec::new());
        place(ui, &hand, cx);
        Section::new("path.path", words.path.as_str()).show(ui, cx, |ui, cx| {
            closed(ui, &hand, cx, (shape, path));
            let mask = path.info.attrs.mask.is_some();
            if let Some(mask) = switch(ui, words.subtract.as_str(), Some(mask), false) {
                cx.run("path.setMask", hand.own(&json!({ "shapes": [shape], "mask": mask })));
            }
            let rect = row(ui, words.direction.as_str());
            let turns = [Segment::icon(true, Icon::DirCcw, words.ccw.as_str()), Segment::icon(false, Icon::DirCw, words.cw.as_str())];
            if as_it_is(|| segments(ui, rect, counterclockwise(path), &turns)).is_some() {
                // Masters that run the other way round no longer blend.
                cx.run("path.reverseContours", nodes::everywhere(&hand, json!({ "shapes": [shape] })));
            }
        });
        stroke::show(ui, &hand, cx, &[shape]);
        curvature(ui, &hand, cx);
    }
}

/// The one path that is selected, with its place among the shapes.
pub(super) fn the_path(hand: &Hand) -> Option<(usize, &Path)> {
    let shape = arrange::paths(hand)?.first().copied()?;
    Some((shape, hand.path(shape)?))
}

/// The section Position of what is selected.
pub(super) fn place(ui: &mut Ui, hand: &Hand, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<ArrangeWords>();
    Section::new("selected.position", words.position.as_str()).show(ui, cx, |ui, cx| arrange::position(ui, Some(hand), cx));
}

/// The section Align of what is selected.
pub(super) fn align(ui: &mut Ui, hand: &Hand, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<ArrangeWords>();
    let to = arrange::To::Selection;
    Section::new("selected.align", words.align.as_str()).show(ui, cx, |ui, cx| arrange::align(ui, Some(hand), cx, to));
}

/// The section Distribute of what is selected.
pub(super) fn distribute(ui: &mut Ui, hand: &Hand, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<ArrangeWords>();
    Section::new("selected.distribute", words.distribute.as_str()).show(ui, cx, |ui, cx| arrange::distribute(ui, Some(hand), cx, None));
}

/// The section Pathfinder of what is selected.
pub(super) fn pathfinder(ui: &mut Ui, hand: &Hand, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<ArrangeWords>();
    Section::new("selected.pathfinder", words.pathfinder.as_str()).show(ui, cx, |ui, cx| arrange::pathfinder(ui, Some(hand), cx));
}

/// Whether `path` runs counterclockwise; `None` for one that encloses nothing.
fn counterclockwise(path: &Path) -> Option<bool> {
    path.to_bez().ok().map(|bez| bez.area()).filter(|area| *area != 0.0).map(|area| area > 0.0)
}

/// The switch that joins the two ends of a path, or opens it at its start node. Both change the nodes, so they go to every
/// master that matches.
pub(super) fn closed(ui: &mut Ui, hand: &Hand, cx: &mut PlaceCx<'_>, (shape, path): (usize, &Path)) {
    let words = Env::of(ui).words::<PathWords>();
    let few = path.nodes.iter().filter(|node| node.on_curve()).count() < 2;
    match switch(ui, words.closed.as_str(), Some(path.closed), few) {
        Some(true) => {
            let id = if nodes::every(hand) { "path.closeOpenPathsInAllMasters" } else { "path.closeOpenPaths" };
            cx.run(id, hand.own(&json!({ "shapes": [shape] })));
        }
        Some(false) => {
            if let Some(command) = opened(hand, shape) {
                cx.edit(command);
            }
        }
        None => {}
    }
}

/// Opens the closed path `shape` at its start node, as one undo step.
fn opened(hand: &Hand, shape: usize) -> Option<CommandRef> {
    let steps = |layer: &glyphcraft_model::Layer| -> Option<Vec<Value>> {
        let parts = layer.parts(hand.side);
        let path = parts.path(shape)?;
        let start = path.nodes.iter().position(Node::on_curve)?;
        draw::open_steps(path, hand.on(&layer.id, &json!({})).as_object()?, (shape, start), parts.shapes.len())
    };
    let all: Vec<Value> = nodes::matched(hand).into_iter().filter_map(steps).flatten().collect();
    (!all.is_empty()).then(|| batch(OPEN_PATH, all))
}
