//! The width points between the nodes of a stroke under the pointer: where each one and the edges of its stroke lie, and the
//! drags that move it along its segment and make the stroke wider there (`1.4.2`).
//!
//! | Gesture | Command |
//! |---|---|
//! | drag the point | `path.setPenPoint` with `near`: it moves along its segment, as far as its neighbours |
//! | drag an edge | `path.setPenPoint` with `left` and `right`, both changed by as much; `Alt`: that edge alone |
//! | `Delete` or `Backspace` with a point selected | `path.removePenPoints`; `Alt`: on every master |

use glyphcraft_geom::{Point, Vec2};
use glyphcraft_model::node_width::MAX_NODE_WIDTH;
use glyphcraft_model::{Layer, Shape, width_points};
use serde_json::{Map, Value, json};

use crate::event::Modifiers;
use crate::output::Invocation;
use crate::view::View;

/// The undo label of a drag.
pub const LABEL: &str = "Set Width Point";
/// An edge is drawn and taken at least this far from its point, in screen points: a thin stroke can be made wider too.
pub const LEAST_EDGE: f64 = 11.0;
/// How near a press takes a point or an edge, in screen points.
const REACH: f64 = 5.0;

/// A width point's address: the shape, the node that ends its segment and its number there.
pub type Place = (usize, usize, usize);

/// A width point as the canvas draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WidthMark {
    pub place: Place,
    /// On the path.
    pub at: Point,
    /// Of length 1, from the path to the stroke's left edge.
    pub to_left: Vec2,
    /// The distances to the left and the right edge.
    pub sides: [f64; 2],
}

impl WidthMark {
    /// Where the edge `side` is taken: 0 the left one, 1 the right one.
    pub fn edge(&self, side: usize, view: &View) -> Point {
        let wide = self.sides.get(side).copied().unwrap_or(0.0).max(view.units(LEAST_EDGE));
        self.at + self.to_left * if side == 0 { wide } else { -wide }
    }
}

/// The width points of the strokes of `layer`.
pub fn marks(layer: &Layer) -> Vec<WidthMark> {
    let mut out = Vec::new();
    for (shape, path) in layer.shapes.iter().enumerate() {
        let Shape::Path(path) = path else { continue };
        if path.info.locked || !path.nodes.iter().any(width_points::stated) {
            continue;
        }
        let path = path.resolved();
        for run in width_points::runs(&path) {
            let Some(segment) = path.segment_ending_at(run.end) else { continue };
            for (index, point) in run.points.iter().enumerate() {
                if let Some((at, to_left)) = width_points::place(&segment, point.at) {
                    out.push(WidthMark { place: (shape, run.end, index), at, to_left, sides: point.sides });
                }
            }
        }
    }
    out
}

/// What of a width point is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Point,
    Edge(usize),
}

/// A press on a width point or an edge of its stroke.
#[derive(Clone, Debug, PartialEq)]
pub struct WidthDrag {
    mark: WidthMark,
    part: Part,
    /// The press, in units.
    from: Point,
    /// `glyph`, `layer` and `side`.
    targets: Map<String, Value>,
}

impl WidthDrag {
    /// The width point or edge nearest to `pos`, unless a node or a handle lies nearer.
    pub fn at(layer: &Layer, view: &View, pos: Point, tolerance: f64, targets: impl FnOnce() -> Map<String, Value>) -> Option<Self> {
        let at = view.to_screen(pos);
        let away = |point: Point| (view.to_screen(point) - at).hypot();
        let parts = |mark: WidthMark| {
            let edges = [0, 1].map(|side| (away(mark.edge(side, view)), Part::Edge(side), mark));
            std::iter::once((away(mark.at), Part::Point, mark)).chain(edges)
        };
        let (far, part, mark) =
            marks(layer).into_iter().flat_map(parts).filter(|(far, ..)| *far <= REACH.max(tolerance)).min_by(|a, b| a.0.total_cmp(&b.0))?;
        let nodes = layer.shapes.iter().filter_map(|shape| if let Shape::Path(path) = shape { Some(&path.nodes) } else { None });
        if nodes.flatten().any(|node| away(Point::new(node.x, node.y)) < far) {
            return None;
        }
        Some(Self { mark, part, from: pos, targets: targets() })
    }

    pub fn place(&self) -> Place {
        self.mark.place
    }

    /// The command for the pointer at `pos`; the drag's steps all start from what was there at the press.
    pub fn invocation(&self, pos: Point, mods: Modifiers) -> Option<Invocation> {
        let moved = pos - self.from;
        if !(moved.x.is_finite() && moved.y.is_finite()) {
            return None;
        }
        let mut params = self.targets.clone();
        let (shape, node, index) = self.mark.place;
        params.insert("widthPoint".into(), json!([shape, node, index]));
        match self.part {
            Part::Point => {
                let near = self.mark.at + moved;
                params.insert("near".into(), json!([near.x, near.y]));
            }
            Part::Edge(side) => {
                let along = moved.dot(self.mark.to_left) * if side == 0 { 1.0 } else { -1.0 };
                let held = self.mark.sides.get(side).copied()?;
                // Whole units at the edge that is held.
                let by = (held + along).round().max(0.0) - held;
                for (at, name) in ["left", "right"].into_iter().enumerate() {
                    if at == side || !mods.alt {
                        let wide = (self.mark.sides.get(at).copied()? + by).clamp(0.0, MAX_NODE_WIDTH);
                        params.insert(name.into(), json!(wide));
                    }
                }
            }
        }
        Some(Invocation::new("path.setPenPoint", Value::Object(params)))
    }
}

/// Takes out the width point at `place`; `every`: on every master.
pub fn removal((shape, node, index): Place, mut targets: Map<String, Value>, every: bool) -> Invocation {
    targets.insert("widthPoints".into(), json!([[shape, node, index]]));
    if every {
        targets.insert("matchLayers".into(), json!(true));
    }
    Invocation::new("path.removePenPoints", Value::Object(targets))
}
