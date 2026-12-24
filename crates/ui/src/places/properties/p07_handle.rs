//! A handle that is selected alone (card P7, [`Thing::Handle`](super::Thing::Handle)).

use craft::ui::runtime::env::Env;
use egui::Ui;
use glyphcraft_tools::node_facts::owner;
use serde_json::json;

use super::Of;
use super::hand::Hand;
use super::nodes::{self, Grip, NodeWords, Nodes};
use super::p05_smooth::curvature;
use crate::places::PlaceCx;
use crate::places::kit::Icon;
use crate::places::kit::panel::{IconButton, Kind, Number, Section, pair, what};

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    nodes: Nodes,
    grip: Grip,
}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<NodeWords>();
        let Some(hand) = Hand::of(of.canvas.as_deref(), cx) else { return };
        let Some((shape, handle)) = hand.selection.points.first().copied() else { return };
        let Some(path) = hand.path(shape) else { return };
        let point = |n: usize| path.nodes.get(n).map(|n| n.point());
        let Some(to) = point(handle) else { return };
        // A stray handle, or one in the middle of a quadratic curve, belongs to no node.
        let node = owner(path, handle).and_then(|node| Some((node, path.nodes.get(node)?)));
        let side = path.segments().into_iter().find(|seg| seg.handles.contains(&handle));
        let incoming = node.is_some_and(|(node, _)| side.as_ref().is_some_and(|seg| seg.end == node));
        let kind = node.map_or("", |(_, node)| if node.smooth { words.of_smooth.as_str() } else { words.of_corner.as_str() });
        what(ui, Kind::Icon(Icon::Handle), words.handle.as_str(), kind, Vec::new());

        let still = node.map_or_else(|| nodes::is_still(&hand, (shape, handle)), |(node, _)| nodes::is_still(&hand, (shape, node)));
        // Beside a line the handle of a smooth node keeps to the line, and one of a corner can be made to.
        let locked = node.filter(|(node, _)| nodes::is_beside_line(path, *node)).map(|(_, node)| node.smooth);
        let (length, angle, lock) = Section::bare(ui, "handle.arm", |ui| {
            let ([left, right], slot) = pair(ui);
            let now = node.map(|(node, own)| {
                let arm = to - own.point();
                // One that lies on its node points at the other end of the segment.
                let far = side.as_ref().and_then(|seg| point(if seg.end == node { seg.start } else { seg.end }));
                let along = if arm.hypot() > 0.0 { arm } else { far.map_or(arm, |far| far - own.point()) };
                (arm.hypot(), nodes::angle_of(along))
            });
            let off = still || now.is_none();
            let sign = if incoming { Icon::HandleIn } else { Icon::HandleOut };
            let length = Number::new(words.length.as_str(), now.map(|now| now.0)).icon(sign).range(0.0..=nodes::LONGEST).off(off).show(ui, left);
            let angle = Number::new(words.angle.as_str(), now.map(|now| now.1)).icon(Icon::Angle).unit("°");
            let angle = angle.off(off || locked == Some(true)).show(ui, right);
            let sign = if locked == Some(true) { Icon::Lock } else { Icon::Unlocked };
            let lock = IconButton::new(sign, words.lock_angle.as_str()).on(locked == Some(true)).off(still || locked.is_none());
            let turn = |turn, long| now.map(|now| (turn, now, long));
            (length.and_then(|to| turn(to, true)), angle.and_then(|to| turn(to, false)), lock.show(ui, slot).clicked())
        });
        if let (Some((turn, now, long)), Some((_, own))) = (length.or(angle), node) {
            let turn = self.grip.turned(turn, now, long);
            nodes::set_handle(cx, &hand, (shape, handle), own.point(), turn, &words);
        }
        if let (true, Some((node, _)), Some(locked)) = (lock, node, locked) {
            self.nodes.keep_number(&hand, (shape, handle));
            let to = if locked { "corner" } else { "smooth" };
            cx.run("path.toggleNodeType", hand.own(&json!({ "points": [[shape, node]], "to": to })));
        }
        nodes::position(ui, cx, &hand, (shape, handle), still);
        curvature(ui, &hand, cx);
    }

    /// Before anything asks what is selected: see [`Properties::tend`](super::Properties::tend).
    pub(super) fn tend(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        self.nodes.tend(ui, cx);
    }
}
