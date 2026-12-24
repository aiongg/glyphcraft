//! The Hint tool for PostScript hints. The canvas shows the glyph without its nodes, so everything is said by where the
//! pointer goes; which kind of hint is set comes from the options bar ([`crate::options::Hint`]).
//!
//! | Gesture | Result |
//! |---|---|
//! | drag over the paper, for a horizontal or a vertical stem | a stem hint between the press and the pointer; an edge near an on-curve node takes its place |
//! | click near an on-curve node, for a ghost hint | a ghost hint linked to that node |
//! | click the paper | lets go of the hints |
//! | badges, markers and keys | as [`crate::hint_drag`] says |
//!
//! A stem whose both edges lie on nodes is linked to them. Of several nodes at one height, or one distance from the left,
//! the nearest to the pointer is taken.

use glyphcraft_geom::Point;
use glyphcraft_model::NodeKind;
use serde_json::{Map, Value, json};

use crate::event::{Key, KeyEvent, PointerEvent, PointerKind};
use crate::geometry::{dist, finite};
use crate::hint_drag::{self, HintDrag, path_index};
use crate::options::Hint;
use crate::output::{Action, Invocation, Output, Overlay, OverlayKind, Sign};
use crate::selection::{Item, Selection};
use crate::tool::{Context, Tool};

pub const ID: &str = "hint";

/// The label of the undo step of a new hint.
const LABEL: &str = "Add Hint";

/// An edge of a hint one sets.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Edge {
    /// The y of an edge that lies, the x of one that stands.
    value: f64,
    /// The node there, `[path, node]`.
    node: Option<(usize, usize)>,
    /// Where the node is, or the pointer.
    at: Point,
}

impl Edge {
    fn along(at: Point, horizontal: bool) -> f64 {
        if horizontal { at.y } else { at.x }
    }

    /// The edge at `pos`: that of an on-curve node within the snap distance, else the whole unit.
    fn at(cx: &Context<'_>, pos: Point, horizontal: bool) -> Edge {
        let value = Self::along(pos, horizontal);
        let reach = cx.view.units(cx.settings.snap_distance.max(cx.settings.hit_tolerance));
        let mut best: Option<(f64, f64, Edge)> = None;
        for (shape, path) in cx.scene.paths() {
            let Some(index) = path_index(cx.scene, shape) else { continue };
            for (n, node) in path.nodes.iter().enumerate().filter(|(_, node)| node.kind != NodeKind::OffCurve) {
                let at = node.point();
                let there = Self::along(at, horizontal);
                let (off, away) = ((there - value).abs(), dist(at, pos));
                // Not a number is not near either.
                if !(finite(at) && off <= reach) {
                    continue;
                }
                if best.as_ref().is_none_or(|(o, a, _)| (off, away) < (*o, *a)) {
                    best = Some((off, away, Edge { value: there, node: Some((index, n)), at }));
                }
            }
        }
        best.map_or(Edge { value: value.round(), node: None, at: pos }, |(_, _, edge)| edge)
    }
}

/// A hint one sets with the button down.
#[derive(Clone, Copy, Debug)]
struct New {
    down: Point,
    from: Edge,
    horizontal: bool,
    /// The place in the list the hint gets.
    index: usize,
    begun: bool,
    /// The edges last shown.
    sent: Option<(Edge, Edge)>,
}

impl New {
    /// The command for a stem to `to`, when that differs from what shows; none while it has no thickness.
    fn update(&mut self, cx: &Context<'_>, to: Edge) -> Option<Invocation> {
        let size = to.value - self.from.value;
        if self.sent == Some((self.from, to)) || size == 0.0 || !size.is_finite() {
            return None;
        }
        self.sent = Some((self.from, to));
        let mut params = target(cx);
        match (self.from.node, to.node) {
            (Some(a), Some(b)) if a != b => {
                params.insert("nodes".into(), json!([[[a.0, a.1], [b.0, b.1]]]));
            }
            _ => {
                params.insert("origin".into(), json!(self.from.value));
                params.insert("size".into(), json!(size));
            }
        }
        let id = if self.horizontal { "hint.ps.addHorizontalHint" } else { "hint.ps.addVerticalHint" };
        Some(Invocation::new(id, Value::Object(params)))
    }
}

fn target(cx: &Context<'_>) -> Map<String, Value> {
    let mut params = Map::new();
    params.insert("glyph".into(), json!(cx.scene.glyph));
    params.insert("layer".into(), json!(cx.scene.layer_id));
    params
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Idle,
    /// A hint is changed at one of its markers.
    Moves(Box<HintDrag>),
    /// The paper was pressed.
    Sets(New),
}

#[derive(Debug, Default)]
pub struct HintTool {
    state: State,
    /// The pointer over the paper: its place, whether a hint is under it, and what a ghost hint would link to.
    hover: Option<(Point, bool, Option<Point>)>,
    kind: Hint,
}

impl HintTool {
    fn look(&mut self, cx: &Context<'_>, pos: Point) {
        let on = cx.scene.ps_hints.hit(&cx.view, pos, cx.settings.hit_tolerance).is_some();
        let ghost = (self.kind == Hint::Ghost && !on).then(|| Edge::at(cx, pos, true)).filter(|edge| edge.node.is_some());
        self.hover = Some((pos, on, ghost.map(|edge| edge.at)));
    }

    fn down(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        let mut out = self.cancel();
        out.handled = true;
        if let Some((pressed, drag)) = hint_drag::press(cx, ev) {
            out.extend(pressed);
            if let Some(drag) = drag.filter(|_| !cx.scene.locked) {
                self.state = State::Moves(Box::new(drag));
            }
            return out;
        }
        if !ev.mods.shift && !cx.selection.is_empty() {
            out.push(Action::Select { selection: Selection::new() });
        }
        // Without its hints the glyph shows none that are set either.
        if !cx.scene.locked && cx.scene.ps_hints.shown {
            let horizontal = self.kind != Hint::Vertical;
            let from = Edge::at(cx, ev.pos, horizontal);
            self.state = State::Sets(New { down: ev.pos, from, horizontal, index: cx.scene.ps_hints.hints.len(), begun: false, sent: None });
        }
        out
    }

    /// The button comes up after a press on the paper.
    fn set(&self, cx: &Context<'_>, mut new: New, pos: Point) -> Output {
        let mut out = Output::handled();
        if self.kind == Hint::Ghost {
            let Some((path, node)) = Edge::at(cx, pos, true).node else { return out };
            let mut params = target(cx);
            params.insert("nodes".into(), json!([[path, node]]));
            out.push(Action::Run { invocation: Invocation::new("hint.ps.addHorizontalHint", Value::Object(params)) });
        } else if new.begun {
            let to = Edge::at(cx, pos, new.horizontal);
            out.actions.extend(new.update(cx, to).map(|invocation| Action::Preview { invocation }));
            // Back where it began it has no thickness.
            if new.sent.is_none() || to.value == new.from.value {
                out.push(Action::Cancel);
                return out;
            }
            out.push(Action::Commit);
        } else {
            return out;
        }
        out.push(Action::Select { selection: Selection::from_items([Item::Hint(new.index)]) });
        out
    }
}

impl Tool for HintTool {
    fn id(&self) -> &'static str {
        ID
    }

    fn pointer(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        if !finite(ev.pos) {
            return Output::default();
        }
        if matches!(self.state, State::Idle) {
            self.kind = cx.settings.options.hint;
        }
        match ev.kind {
            PointerKind::Move => {
                self.look(cx, ev.pos);
                Output::default()
            }
            PointerKind::Down => self.down(cx, ev),
            PointerKind::Drag => {
                self.look(cx, ev.pos);
                let ghost = self.kind == Hint::Ghost;
                match &mut self.state {
                    State::Idle => Output::default(),
                    State::Moves(drag) => drag.drag(cx, ev),
                    State::Sets(_) if ghost => Output::handled(),
                    State::Sets(new) => {
                        let mut out = Output::handled();
                        if !new.begun {
                            if dist(cx.view.to_screen(new.down), cx.view.to_screen(ev.pos)) < cx.settings.drag_threshold {
                                return out;
                            }
                            new.begun = true;
                            out.push(Action::Begin { label: LABEL.into() });
                        }
                        let to = Edge::at(cx, ev.pos, new.horizontal);
                        out.actions.extend(new.update(cx, to).map(|invocation| Action::Preview { invocation }));
                        out
                    }
                }
            }
            PointerKind::Up => match std::mem::take(&mut self.state) {
                State::Idle => Output::default(),
                State::Moves(drag) => drag.release(cx, ev),
                State::Sets(new) => self.set(cx, new, ev.pos),
            },
            PointerKind::DoubleClick => Output::handled(),
        }
    }

    fn key(&mut self, cx: &Context<'_>, ev: &KeyEvent) -> Output {
        if ev.pressed && ev.key == Key::Escape && self.busy() {
            let mut out = self.cancel();
            out.handled = true;
            return out;
        }
        if self.busy() {
            return Output::default();
        }
        hint_drag::key(cx, ev).unwrap_or_default()
    }

    fn cancel(&mut self) -> Output {
        self.hover = None;
        match std::mem::take(&mut self.state) {
            State::Moves(drag) => drag.cancel(),
            State::Sets(new) if new.begun => Output::with(Action::Cancel),
            _ => Output::default(),
        }
    }

    fn busy(&self) -> bool {
        !matches!(self.state, State::Idle)
    }

    fn overlays(&self) -> Vec<Overlay> {
        if let State::Moves(drag) = &self.state {
            return drag.overlays();
        }
        let Some((at, on, ghost)) = self.hover else { return Vec::new() };
        let mut out: Vec<Overlay> = ghost.map(|at| Overlay::Marker { kind: OverlayKind::SnapTarget, at }).into_iter().collect();
        if !on {
            out.push(Overlay::Sign { at, sign: if self.kind == Hint::Vertical { Sign::Stand } else { Sign::Lie } });
        }
        out
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use glyphcraft_model::{Layer, Path, Shape};

    use super::*;
    use crate::event::Modifiers;
    use crate::options::ToolOptions;
    use crate::scene::Scene;
    use crate::tool::ToolSettings;
    use crate::view::View;

    /// Drags from `from` to `to`, font units on a rectangle from 100 to 400 and from 0 to 700. What ran, and the last selection.
    fn drag(hint: Hint, from: (f64, f64), to: (f64, f64)) -> (Vec<Action>, Selection) {
        let mut layer = Layer::new("m01", 600.0);
        layer.shapes.push(Shape::Path(Path::rect(100.0, 0.0, 300.0, 700.0)));
        let mut scene = Scene::new("H", "m01", &layer);
        scene.ps_hints.shown = true;
        let settings = ToolSettings { options: ToolOptions { hint, ..ToolOptions::default() }, ..ToolSettings::default() };
        let mut selection = Selection::new();
        let (mut tool, mut done) = (HintTool::default(), Vec::new());
        for (kind, at) in [(PointerKind::Down, from), (PointerKind::Drag, to), (PointerKind::Up, to)] {
            let cx = Context { scene: &scene, view: View::new(1.0, Point::new(300.0, 800.0)), selection: &selection, settings };
            let out = tool.pointer(&cx, &PointerEvent { kind, pos: Point::new(at.0, at.1), mods: Modifiers::NONE });
            for action in out.actions {
                if let Action::Select { selection: to } = &action {
                    selection = to.clone();
                }
                done.push(action);
            }
        }
        (done, selection)
    }

    fn last_run(done: &[Action]) -> Option<(String, Value)> {
        done.iter().rev().find_map(|a| match a {
            Action::Preview { invocation } | Action::Run { invocation } => Some((invocation.id.clone(), invocation.params.clone())),
            _ => None,
        })
    }

    #[test]
    fn a_drag_sets_a_stem_and_links_it_where_both_edges_meet_nodes() {
        let (done, selection) = drag(Hint::Horizontal, (250.0, 300.0), (250.0, 380.0));
        let (id, params) = last_run(&done).unwrap();
        assert_eq!((id.as_str(), params["origin"].as_f64(), params["size"].as_f64()), ("hint.ps.addHorizontalHint", Some(300.0), Some(80.0)));
        assert!(done.contains(&Action::Commit));
        assert_eq!(selection, Selection::from_items([Item::Hint(0)]));

        let (done, _) = drag(Hint::Vertical, (102.0, 350.0), (399.0, 350.0));
        let (id, params) = last_run(&done).unwrap();
        assert_eq!(id, "hint.ps.addVerticalHint");
        assert!(params.get("origin").is_none() && params["nodes"][0].as_array().is_some_and(|pair| pair.len() == 2), "{params}");
    }

    #[test]
    fn a_ghost_needs_a_node_and_a_stem_a_thickness() {
        let (done, _) = drag(Hint::Ghost, (250.0, 698.0), (250.0, 698.0));
        let (id, params) = last_run(&done).unwrap();
        assert_eq!((id.as_str(), params["nodes"].as_array().map(Vec::len)), ("hint.ps.addHorizontalHint", Some(1)));
        assert_eq!(last_run(&drag(Hint::Ghost, (250.0, 350.0), (250.0, 350.0)).0), None);
        // Sideways only: the drag begins, and nothing is left of it.
        let (done, _) = drag(Hint::Horizontal, (150.0, 300.0), (350.0, 300.0));
        assert!(last_run(&done).is_none() && done.contains(&Action::Cancel) && !done.contains(&Action::Commit), "{done:?}");
    }
}
