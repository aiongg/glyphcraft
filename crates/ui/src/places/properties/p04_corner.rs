//! A corner node (card P4, [`Thing::Corner`](super::Thing::Corner)).

use egui::Ui;

use super::Of;
use super::corners::{Corners, is_made};
use super::hand::Hand;
use super::nodes::{self, Nodes, node_of};
use super::shapes::Shapes;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::kit::panel::MenuRow;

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
        let Some(hand) = Hand::of(of.canvas.as_deref(), cx) else { return };
        // Shapes also hang where two paths cross, and a cap hangs on two nodes.
        let at = node_of(&hand);
        if let Some(at) = at {
            nodes::head(ui, false);
            self.nodes.kind(ui, cx, &hand, at, (false, None));
            nodes::position(ui, cx, &hand, at, false);
            corner_and_handles(ui, cx, &hand, at, (&mut self.corners, &mut self.nodes));
        } else {
            nodes::shape_head(ui);
        }
        self.shapes.show(ui, cx, &hand, (at, false), &mut self.nodes);
    }

    /// The rows behind the three dots of the panel.
    pub(super) fn menu(&self, ui: &Ui) -> Vec<MenuRow> {
        self.shapes.doors.as_ref().map(|doors| doors.show(&Tongue::of(ui)).into()).unwrap_or_default()
    }

    /// Before anything asks what is selected: see [`Properties::tend`](super::Properties::tend).
    pub(super) fn tend(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        self.nodes.tend(ui, cx);
    }
}

/// The sections of the corner and of the handles of the node `at`. A corner that was cut is what one selected it for: it
/// comes first, and the handles are folded.
pub(super) fn corner_and_handles(ui: &mut Ui, cx: &mut PlaceCx<'_>, hand: &Hand, at: (usize, usize), (corners, nodes): (&mut Corners, &mut Nodes)) {
    if is_made(hand, &[at]) {
        corners.show(ui, cx, hand, &[at], None);
        nodes.handles(ui, cx, hand, at, (false, true));
    } else {
        nodes.handles(ui, cx, hand, at, (false, false));
        corners.show(ui, cx, hand, &[at], None);
    }
}
