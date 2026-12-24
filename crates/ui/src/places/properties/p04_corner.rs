//! A corner node (card P4, [`Thing::Corner`](super::Thing::Corner)).

use std::rc::Rc;

use egui::Ui;

use super::Of;
use super::corners::Corners;
use super::hand::Hand;
use super::nodes::{self, Nodes, node_of};
use super::shapes::Shapes;
use crate::places::PlaceCx;
use crate::places::edit::Canvas;

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    nodes: Nodes,
    corners: Corners,
    shapes: Shapes,
}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        // While a corner is being made its node is no more: the form shows the drawing as it was, and only the corner can be
        // changed.
        let before = self.corners.before(ui, cx);
        let off = before.is_some();
        let Some(hand) = before.or_else(|| Hand::of(of.canvas.as_deref(), cx).map(Rc::new)) else { return };
        // Shapes also hang where two paths cross, and a cap hangs on two nodes.
        let at = node_of(&hand);
        if let Some(at) = at {
            nodes::head(ui, false);
            self.nodes.kind(ui, cx, &hand, at, (off, None));
            nodes::position(ui, cx, &hand, at, off);
            self.nodes.handles(ui, cx, &hand, at, off);
            self.corners.show(ui, cx, &hand);
        } else {
            nodes::shape_head(ui);
        }
        self.shapes.show(ui, cx, &hand, (at, off), &mut self.nodes);
    }

    /// Nothing one can take back is open any more.
    pub(super) fn settle(&mut self) {
        self.corners.settle();
    }

    /// Before anything asks what is selected: see [`Properties::tend`](super::Properties::tend).
    pub(super) fn tend(&mut self, ui: &Ui, canvas: &Canvas, cx: &mut PlaceCx<'_>) -> bool {
        self.nodes.tend(ui, cx);
        self.corners.tend(canvas, cx)
    }
}
