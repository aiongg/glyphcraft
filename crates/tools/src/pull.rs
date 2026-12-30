//! `Alt`+drag pulls a handle out of a node, with the Select tool and with the Draw tool.
//!
//! The straight segment on the side of the drag becomes a curve (`path.convertSegmentToCurveInAllMasters`: the masters go on
//! matching, and the other ones keep their shape), and its handle at the node follows the pointer. `Shift` keeps the handle to
//! steps of 45°, in an italic also to the italic angle; else it snaps level or upright with its node, or along the slant ([`crate::snap::snap_to_nodes`]) unless `Ctrl` is held. Which
//! side it is, is settled when the drag begins. A node without a straight segment gives the nearest of its handles, which then
//! moves alone; a smooth node becomes a corner. The drag is one interaction, so one undo step.

use glyphcraft_geom::{Point, Vec2};
use glyphcraft_model::NodeKind;
use serde_json::{Map, Value, json};

use crate::draw::{constrain, params};
use crate::event::Modifiers;
use crate::geometry::{dist, finite};
use crate::output::{Action, Invocation, Output, Overlay, offset_badge};
use crate::selection::{Item, Selection};
use crate::snap::{Snap, snap_to_nodes};
use crate::tool::Context;

/// A handle shorter than this, in font units, is none.
const SHORTEST: f64 = 0.5;

/// A handle the node can give.
#[derive(Clone, Copy, Debug)]
struct Side {
    /// The straight segment to turn into a curve first, by its end node.
    line: Option<usize>,
    /// Which way the segment leaves the node.
    way: Vec2,
    /// The indices of the handle and of the node once the segment is a curve.
    handle: usize,
    node: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct Pull {
    shape: usize,
    /// The node, and where it is.
    at: Point,
    smooth: bool,
    down: Point,
    sides: Vec<Side>,
    side: Option<Side>,
    /// Glyph and layer, for every command's parameters.
    base: Map<String, Value>,
    last: Option<Point>,
    pub last_pos: Point,
    snap: Option<Snap>,
    begun: bool,
}

fn unit(v: Vec2) -> Option<Vec2> {
    let length = v.hypot();
    (length.is_finite() && length > 0.0).then(|| v / length)
}

impl Pull {
    /// The pull for a press at `down` on a node. `corner`: only of a corner with a straight segment beside it, whose drag with
    /// `Alt` means nothing else. `None` when the node has nothing to give.
    pub fn of(cx: &Context<'_>, (shape, node): (usize, usize), down: Point, corner: bool) -> Option<Self> {
        let scene = cx.scene;
        if scene.locked || !scene.shape_editable(shape) || scene.shape_locked(shape) {
            return None;
        }
        let path = scene.path(shape)?;
        let own = path.nodes.get(node).filter(|own| own.on_curve())?;
        let has = |kind: NodeKind| path.nodes.iter().any(|one| one.kind == kind);
        // The command makes the same choice.
        let quadratic = has(NodeKind::QCurve) || (!has(NodeKind::Curve) && scene.draws_quadratic());
        let count = path.nodes.len();
        let mut sides = Vec::new();
        for segment in path.segments() {
            for forward in [true, false] {
                if (if forward { segment.start } else { segment.end }) != node {
                    continue;
                }
                let far = path.nodes.get(if forward { segment.end } else { segment.start })?.point();
                if segment.is_line() {
                    // The new handles stand before the end node, or at the end of the list for the segment that closes the path.
                    let new = if quadratic { 1 } else { 2 };
                    let (first, after) =
                        if segment.end == 0 { (count, node) } else { (segment.end, if forward { node } else { node.checked_add(new)? }) };
                    let handle = if forward { first } else { first.checked_add(new)?.checked_sub(1)? };
                    sides.extend(unit(far - own.point()).map(|way| Side { line: Some(segment.end), way, handle, node: after }));
                } else if let Some(&handle) = if forward { segment.handles.first() } else { segment.handles.last() } {
                    let there = path.nodes.get(handle)?.point();
                    let way = unit(there - own.point()).or_else(|| unit(far - own.point()));
                    sides.extend(way.map(|way| Side { line: None, way, handle, node }));
                }
            }
        }
        let straight = sides.iter().any(|side| side.line.is_some());
        if corner && (own.smooth || !straight) {
            return None;
        }
        if straight {
            sides.retain(|side| side.line.is_some());
        }
        (!sides.is_empty()).then(|| Self {
            shape,
            at: own.point(),
            smooth: own.smooth,
            down,
            sides,
            side: None,
            base: scene.target(),
            last: None,
            last_pos: down,
            snap: None,
            begun: false,
        })
    }

    /// Whether the pointer went far enough for a drag. The side is settled then.
    fn begins(&mut self, cx: &Context<'_>, pos: Point) -> bool {
        if self.side.is_none() && dist(cx.view.to_screen(self.down), cx.view.to_screen(pos)) >= cx.settings.drag_threshold {
            let way = pos - self.down;
            self.side = self.sides.iter().copied().max_by(|a, b| a.way.dot(way).total_cmp(&b.way.dot(way)));
        }
        self.side.is_some()
    }

    /// Takes the drag to `pos`. Nothing happens before it has gone far enough.
    pub fn update(&mut self, cx: &Context<'_>, pos: Point, mods: Modifiers) -> Output {
        let mut out = Output::handled();
        if !finite(pos) || !self.begins(cx, pos) {
            return out;
        }
        let Some(side) = self.side else { return out };
        self.last_pos = pos;
        let to = self.at + (pos - self.down);
        self.snap = None;
        let to = if mods.shift {
            constrain(self.at, to, cx.scene.slant)
        } else if mods.ctrl {
            to
        } else {
            let snap = snap_to_nodes(&cx.view, &[self.at], to, cx.scene.slant, cx.settings.snap_distance);
            let to = snap.point;
            self.snap = Some(snap);
            to
        };
        if !finite(to) || self.last == Some(to) || dist(to, self.at) < SHORTEST {
            return out;
        }
        if !self.begun {
            self.begun = true;
            out.push(Action::Begin { label: LABEL.into() });
        }
        let first = self.last.replace(to).is_none();
        let step = |command: &str, extra: Value| json!({"command": command, "params": params(&self.base, extra)});
        let mut steps = Vec::new();
        if let Some(end) = side.line {
            steps.push(step("path.convertSegmentToCurveInAllMasters", json!({"segments": [[self.shape, end]]})));
        }
        if self.smooth {
            steps.push(step("path.toggleNodeTypeKeepingOutline", json!({"points": [[self.shape, side.node]], "to": "corner"})));
        }
        steps.push(step("selection.setPosition", json!({"points": [[self.shape, side.handle]], "x": to.x, "y": to.y})));
        out.push(Action::Preview { invocation: Invocation::new("command.batch", json!({"label": LABEL, "steps": steps})) });
        if first {
            // The nodes have other numbers now.
            out.push(Action::Select { selection: Selection::from_items([Item::Point(self.shape, side.handle)]) });
        }
        out
    }

    pub fn finish(&self) -> Option<Action> {
        self.begun.then_some(Action::Commit)
    }

    pub fn cancel(&self) -> Option<Action> {
        self.begun.then_some(Action::Cancel)
    }

    pub fn overlays(&self) -> Vec<Overlay> {
        let mut out = crate::select::snap_overlays(self.snap.as_ref());
        if let Some(to) = self.last {
            out.push(offset_badge(self.last_pos, to.x - self.at.x, to.y - self.at.y));
        }
        out
    }
}

const LABEL: &str = "Pull Out Handle";
