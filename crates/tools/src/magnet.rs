//! The Magnet tool: links nodes to guides, making power guides, and nodes to PostScript hints,
//! and gives guides bands and markers (`magnet`, `guide.setThickness`, `guide.addMarkers` rows, `docs/plans/M13.md` § 4 › M13.36).
//!
//! | Gesture | Command |
//! |---|---|
//! | drag a node onto a guide, metric line or zone edge | `guide.makePowerGuide` with that line and node |
//! | drag a linked node into empty space | `guide.unlinkPowerGuides` with that node |
//! | double-click a guide, metric line or zone edge | `guide.makePowerGuide` (every node lying on it) |
//! | double-click one that holds links | `guide.unlinkPowerGuides` with it |
//! | Shift+click a node | `hint.ps.addHorizontalHint` with that node alone: a ghost hint |
//! | Shift+drag from one node to another | `hint.ps.addHorizontalHint` or `hint.ps.addVerticalHint` with the two nodes, horizontal when they are further apart vertically |
//! | Shift+drag from a guide | `guide.setThickness`: the band reaches to the pointer |
//! | Alt+click on a guide | `guide.addMarkers` with the place clicked |
//! | Alt+double-click on a guide | `guide.addMarkers` with `auto` |
//!
//! A node under the pointer goes before the guide there. In the Select tool `Shift` and `Alt`
//! drags mean other things, so the guide gestures are the Magnet tool's alone.
//!
//! While a node is dragged, a line runs from it to the pointer and the guide under the pointer is
//! marked. Nothing changes until the release, and each gesture runs one command.

use glyphcraft_geom::Point;
use glyphcraft_model::guide_data::{self, MAX_GUIDE_THICKNESS, MetricLine};
use glyphcraft_model::{Guide, LayerSide};
use serde_json::{Map, Value, json};

use crate::event::{Key, KeyEvent, PointerEvent, PointerKind};
use crate::geometry::{dist, finite, line_distance};
use crate::guide_drag::editable;
use crate::hit::{Hit, hit_test};
use crate::output::{Action, Invocation, Output, Overlay, OverlayKind};
use crate::scene::Scene;
use crate::selection::{GuideRef, GuideScope};
use crate::tool::{Context, Tool};

/// A guide under the pointer, and the nearest point of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuideHit {
    pub guide: GuideRef,
    pub at: Point,
}

/// The unlocked guide nearest to `pos` within the hit tolerance: local guides first on a tie,
/// global ones only where they show.
pub fn guide_at(cx: &Context<'_>, pos: Point) -> Option<GuideHit> {
    let scene = cx.scene;
    if !scene.guides_shown {
        return None;
    }
    let tolerance = cx.view.units(cx.settings.hit_tolerance);
    let local = scene.local_guides().iter().enumerate().map(|(index, g)| (GuideRef { scope: GuideScope::Local, index }, g));
    let global = scene.shown_global_guides().map(|(index, g)| (GuideRef { scope: GuideScope::Global, index }, g));
    let mut best: Option<(f64, GuideHit)> = None;
    for (r, g) in local.chain(global) {
        if g.locked {
            continue;
        }
        let Some((d, foot)) = line_distance(pos, scene.knob(r.scope, g), g.angle) else { continue };
        if d <= tolerance && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, GuideHit { guide: r, at: foot }));
        }
    }
    best.map(|(_, h)| h)
}

/// The metric line or zone edge of the edited master nearest to `pos` within the hit tolerance,
/// a line before a zone on a tie. A master layer's foreground only, and none while the glyph is open inside another one,
/// whose lines are the ones that show.
fn line_at(cx: &Context<'_>, pos: Point) -> Option<(MetricLine, Point)> {
    let scene = cx.scene;
    if scene.placed || scene.side != LayerSide::Foreground || !scene.layer.is_master_layer() {
        return None;
    }
    let font = scene.font()?;
    let master = font.master(&scene.layer.master).ok()?;
    let tolerance = cx.view.units(cx.settings.hit_tolerance);
    let mut best: Option<(f64, MetricLine, Point)> = None;
    for (metric, def) in font.metrics.iter().enumerate() {
        // A line with a glyph filter may not apply to this glyph.
        if def.filter.is_some() {
            continue;
        }
        for zone in [false, true] {
            let line = MetricLine { metric, zone };
            let Some(y) = guide_data::line_position(font, master, line) else { continue };
            let d = (pos.y - y).abs();
            if d <= tolerance && best.is_none_or(|(b, ..)| d < b) {
                best = Some((d, line, Point::new(pos.x, y)));
            }
        }
    }
    best.map(|(_, line, at)| (line, at))
}

fn line_json(line: MetricLine) -> Value {
    json!({"scope": if line.zone { "zone" } else { "metric" }, "index": line.metric})
}

/// The links of the edited master's metric lines and zones.
fn master_line_links(scene: &Scene<'_>) -> Vec<(MetricLine, guide_data::Link)> {
    scene.font().and_then(|f| f.master(&scene.layer.master).ok()).map(guide_data::line_links).unwrap_or_default()
}

/// The address of the guide, else the metric line or zone, under `pos`, and its nearest point.
fn target_at(cx: &Context<'_>, pos: Point) -> Option<(Value, Point)> {
    match guide_at(cx, pos) {
        Some(hit) => Some((guide_json(hit.guide), hit.at)),
        None => line_at(cx, pos).map(|(line, at)| (line_json(line), at)),
    }
}

/// The guide at `r` in the scene.
fn guide<'s>(scene: &'s Scene<'_>, r: GuideRef) -> Option<&'s Guide> {
    match r.scope {
        GuideScope::Local => scene.local_guides().get(r.index),
        GuideScope::Global => scene.global_guides.get(r.index),
    }
}

/// Whether a power guide, metric line or zone of the scene holds the node `(shape, node)` of the edited layer.
pub fn is_linked(scene: &Scene<'_>, shape: usize, node: usize) -> bool {
    let local = scene.local_guides().iter().flat_map(guide_data::links).any(|l| l.glyph.is_none() && (l.shape, l.node) == (shape, node));
    let master_layer = scene.side == LayerSide::Foreground && scene.layer.is_master_layer();
    local
        || (master_layer
            && scene
                .global_guides
                .iter()
                .flat_map(guide_data::links)
                .any(|l| l.glyph.as_deref() == Some(scene.glyph.as_str()) && (l.shape, l.node) == (shape, node)))
        || (master_layer
            && master_line_links(scene).iter().any(|(_, l)| l.glyph.as_deref() == Some(scene.glyph.as_str()) && (l.shape, l.node) == (shape, node)))
}

/// An on-curve or off-curve node under `pos` that can be linked: in an editable, unlocked shape.
fn node_at(cx: &Context<'_>, pos: Point) -> Option<(usize, usize, Point)> {
    let hit = hit_test(cx.scene, &cx.view, pos, cx.settings.hit_tolerance)?;
    match hit.hit {
        Hit::Node { shape, node } | Hit::Handle { shape, node } if !hit.locked && cx.scene.shape_editable(shape) => {
            let at = cx.scene.node(shape, node)?.point();
            Some((shape, node, at))
        }
        _ => None,
    }
}

fn guide_json(r: GuideRef) -> Value {
    json!({"scope": match r.scope { GuideScope::Local => "local", GuideScope::Global => "global" }, "index": r.index})
}

/// The node `(shape, node)` as the hint commands take it: `[path, node]`, paths counted without the components.
fn hint_node(scene: &Scene<'_>, shape: usize, node: usize) -> Option<Value> {
    crate::hint_drag::path_index(scene, shape).map(|path| json!([path, node]))
}

fn invocation(scene: &Scene<'_>, id: &str, extra: Map<String, Value>) -> Invocation {
    let mut params = scene.target();
    params.extend(extra);
    Invocation::new(id, Value::Object(params))
}

fn params(pairs: &[(&str, Value)]) -> Map<String, Value> {
    pairs.iter().map(|(k, v)| ((*k).to_string(), v.clone())).collect()
}

#[derive(Clone, Copy, Debug)]
struct Press {
    shape: usize,
    node: usize,
    /// The node's position.
    at: Point,
    /// The pointer's position at the press.
    start: Point,
    shift: bool,
}

/// A press on a guide: `Shift` pulls out its band, `Alt` marks the place.
#[derive(Clone, Copy, Debug)]
struct GuidePress {
    hit: GuideHit,
    /// The pointer's position at the press.
    start: Point,
    shift: bool,
    /// The pointer has gone past the drag threshold.
    dragged: bool,
    current: Point,
}

#[derive(Clone, Copy, Debug, Default)]
enum State {
    #[default]
    Idle,
    Pressed(Press),
    Dragging {
        press: Press,
        current: Point,
    },
    Guide(GuidePress),
}

/// The Magnet tool.
#[derive(Clone, Debug, Default)]
pub struct MagnetTool {
    state: State,
    /// Where on a guide or line the dragged node would be linked, for the overlay.
    target: Option<Point>,
}

impl Tool for MagnetTool {
    fn id(&self) -> &'static str {
        "magnet"
    }

    fn pointer(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        if !finite(ev.pos) {
            return Output::default();
        }
        match ev.kind {
            PointerKind::Move => Output::default(),
            PointerKind::Down => {
                self.target = None;
                self.state = State::Idle;
                let shift = ev.mods.shift;
                match node_at(cx, ev.pos) {
                    Some((shape, node, at)) if !cx.scene.locked => {
                        self.state = State::Pressed(Press { shape, node, at, start: ev.pos, shift });
                    }
                    // One of the two keys, not both.
                    _ if shift != ev.mods.alt => {
                        if let Some(hit) = editable_guide_at(cx, ev.pos) {
                            self.state = State::Guide(GuidePress { hit, start: ev.pos, shift, dragged: false, current: ev.pos });
                        }
                    }
                    _ => {}
                }
                if self.busy() { Output::handled() } else { Output::default() }
            }
            PointerKind::Drag => {
                let press = match self.state {
                    State::Idle => return Output::default(),
                    State::Guide(mut press) => {
                        press.dragged |= dist(cx.view.to_screen(press.start), cx.view.to_screen(ev.pos)) >= cx.settings.drag_threshold;
                        press.current = ev.pos;
                        self.state = State::Guide(press);
                        return Output::handled();
                    }
                    State::Pressed(press) => {
                        if dist(cx.view.to_screen(press.start), cx.view.to_screen(ev.pos)) < cx.settings.drag_threshold {
                            return Output::handled();
                        }
                        press
                    }
                    State::Dragging { press, .. } => press,
                };
                self.state = State::Dragging { press, current: ev.pos };
                self.target = if press.shift { None } else { target_at(cx, ev.pos).map(|(_, at)| at) };
                Output::handled()
            }
            PointerKind::Up => {
                let state = std::mem::take(&mut self.state);
                self.target = None;
                match state {
                    State::Idle => Output::default(),
                    State::Guide(press) => {
                        let mut out = Output::handled();
                        if let Some(invocation) = guide_release(cx, press, ev.pos) {
                            out.push(Action::Run { invocation });
                        }
                        out
                    }
                    State::Pressed(press) => {
                        let mut out = Output::handled();
                        if let Some(node) = hint_node(cx.scene, press.shape, press.node).filter(|_| press.shift) {
                            let nodes = json!([node]);
                            out.push(Action::Run { invocation: invocation(cx.scene, "hint.ps.addHorizontalHint", params(&[("nodes", nodes)])) });
                        }
                        out
                    }
                    State::Dragging { press, .. } => {
                        let mut out = Output::handled();
                        if let Some(invocation) = release(cx, press, ev.pos) {
                            out.push(Action::Run { invocation });
                        }
                        out
                    }
                }
            }
            PointerKind::DoubleClick => {
                if node_at(cx, ev.pos).is_some() {
                    return Output::default();
                }
                if ev.mods.alt {
                    let Some(hit) = editable_guide_at(cx, ev.pos) else { return Output::default() };
                    let extra = params(&[("guide", guide_json(hit.guide)), ("auto", json!(true))]);
                    return Output::with(Action::Run { invocation: invocation(cx.scene, "guide.addMarkers", extra) });
                }
                let (address, power) = match guide_at(cx, ev.pos) {
                    Some(hit) => (guide_json(hit.guide), guide(cx.scene, hit.guide).is_some_and(guide_data::is_power_guide)),
                    None => match line_at(cx, ev.pos) {
                        Some((line, _)) => (line_json(line), master_line_links(cx.scene).iter().any(|(l, _)| *l == line)),
                        None => return Output::default(),
                    },
                };
                let id = if power { "guide.unlinkPowerGuides" } else { "guide.makePowerGuide" };
                let invocation = invocation(cx.scene, id, params(&[("guides", json!([address]))]));
                Output::with(Action::Run { invocation })
            }
        }
    }

    fn key(&mut self, _cx: &Context<'_>, ev: &KeyEvent) -> Output {
        if ev.pressed && ev.key == Key::Escape && self.busy() {
            self.state = State::Idle;
            self.target = None;
            return Output::handled();
        }
        Output::default()
    }

    fn cancel(&mut self) -> Output {
        self.state = State::Idle;
        self.target = None;
        Output::default()
    }

    fn busy(&self) -> bool {
        !matches!(self.state, State::Idle)
    }

    fn overlays(&self) -> Vec<Overlay> {
        let mut out = Vec::new();
        if let State::Dragging { press, current } = self.state {
            let to = self.target.unwrap_or(current);
            out.push(Overlay::Line { kind: OverlayKind::DrawPreview, from: press.at, to });
            out.push(Overlay::Marker { kind: OverlayKind::SnapTarget, at: press.at });
            if let Some(at) = self.target {
                out.push(Overlay::Marker { kind: OverlayKind::SnapTarget, at });
            }
        }
        if let State::Guide(press) = self.state
            && press.shift
            && press.dragged
        {
            // From the pressed point of the guide to where the second edge would pass it.
            out.push(Overlay::Line { kind: OverlayKind::DrawPreview, from: press.hit.at, to: press.current });
        }
        out
    }
}

/// The guide at `pos` that a gesture may change.
fn editable_guide_at(cx: &Context<'_>, pos: Point) -> Option<GuideHit> {
    guide_at(cx, pos).filter(|hit| guide(cx.scene, hit.guide).is_some_and(|g| editable(cx.scene, hit.guide, g)))
}

/// The command the release of a guide press at `pos` runs: the band's new thickness for a `Shift`
/// drag (the pointer's distance from the guide, positive on the left of its direction, in whole
/// units), a marker for an `Alt` click. `None` when nothing would change.
fn guide_release(cx: &Context<'_>, press: GuidePress, pos: Point) -> Option<Invocation> {
    let g = guide(cx.scene, press.hit.guide)?;
    let knob = cx.scene.knob(press.hit.guide.scope, g);
    let (sin, cos) = g.angle.to_radians().sin_cos();
    let target = ("guide", guide_json(press.hit.guide));
    if press.shift {
        if !press.dragged && dist(cx.view.to_screen(press.start), cx.view.to_screen(pos)) < cx.settings.drag_threshold {
            return None;
        }
        let across = (pos.y - knob.y) * cos - (pos.x - knob.x) * sin;
        if !across.is_finite() {
            return None;
        }
        let thickness = across.round().clamp(-MAX_GUIDE_THICKNESS, MAX_GUIDE_THICKNESS);
        if thickness == guide_data::thickness(g).unwrap_or(0.0) {
            return None;
        }
        return Some(invocation(cx.scene, "guide.setThickness", params(&[target, ("thickness", json!(thickness))])));
    }
    if press.dragged {
        return None;
    }
    let along = ((press.hit.at.x - knob.x) * cos + (press.hit.at.y - knob.y) * sin).round();
    if !along.is_finite() || guide_data::markers(g).iter().any(|m| (m - along).abs() < 0.5) {
        return None;
    }
    Some(invocation(cx.scene, "guide.addMarkers", params(&[target, ("positions", json!([along]))])))
}

/// The command a drag from `press` released at `pos` runs.
fn release(cx: &Context<'_>, press: Press, pos: Point) -> Option<Invocation> {
    let node = json!([press.shape, press.node]);
    if press.shift {
        let (shape, other, at) = node_at(cx, pos)?;
        if (shape, other) == (press.shape, press.node) {
            return None;
        }
        let horizontal = (at.y - press.at.y).abs() >= (at.x - press.at.x).abs();
        let id = if horizontal { "hint.ps.addHorizontalHint" } else { "hint.ps.addVerticalHint" };
        let pair = json!([[hint_node(cx.scene, press.shape, press.node)?, hint_node(cx.scene, shape, other)?]]);
        return Some(invocation(cx.scene, id, params(&[("nodes", pair)])));
    }
    match target_at(cx, pos) {
        Some((address, _)) => Some(invocation(cx.scene, "guide.makePowerGuide", params(&[("guides", json!([address])), ("nodes", json!([node]))]))),
        None if is_linked(cx.scene, press.shape, press.node) => {
            Some(invocation(cx.scene, "guide.unlinkPowerGuides", params(&[("nodes", json!([node]))])))
        }
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::guide_data::Link;
    use glyphcraft_model::{Layer, Node, NodeKind, Path, Shape};

    use super::*;
    use crate::{Modifiers, Selection, ToolSettings, View};

    /// A bar from x 100 to 300 with a vertical guide at x 400.
    fn layer(linked: bool) -> Layer {
        let points = [(100.0, 0.0), (100.0, 100.0), (300.0, 100.0), (300.0, 0.0)];
        let path = Path::new(true, points.iter().map(|(x, y)| Node::new(*x, *y, NodeKind::Line)).collect());
        let mut layer = Layer::new("m01", 600.0);
        layer.shapes.push(Shape::Path(path));
        let mut guide = Guide { x: 400.0, angle: 90.0, ..Guide::default() };
        if linked {
            guide_data::set_links(&mut guide, &[Link::local(0, 2)]).unwrap();
        }
        layer.info.guides.push(guide);
        layer
    }

    fn event(tool: &mut MagnetTool, layer: &Layer, kind: PointerKind, x: f64, y: f64, mods: Modifiers) -> Output {
        let scene = Scene::new("A", "m01", layer);
        let selection = Selection::new();
        let cx = Context { scene: &scene, view: View::default(), selection: &selection, settings: ToolSettings::default() };
        tool.pointer(&cx, &PointerEvent::new(kind, x, y, mods))
    }

    fn drag(tool: &mut MagnetTool, layer: &Layer, from: (f64, f64), to: (f64, f64), mods: Modifiers) -> Option<Invocation> {
        event(tool, layer, PointerKind::Down, from.0, from.1, mods);
        event(tool, layer, PointerKind::Drag, to.0, to.1, mods);
        assert!(tool.busy());
        let out = event(tool, layer, PointerKind::Up, to.0, to.1, mods);
        match out.actions.as_slice() {
            [Action::Run { invocation }] => Some(invocation.clone()),
            [] => None,
            other => panic!("unexpected actions: {other:?}"),
        }
    }

    #[test]
    fn dragging_a_node_onto_a_guide_links_it_and_off_a_guide_unlinks_it() {
        let mut tool = MagnetTool::default();
        let inv = drag(&mut tool, &layer(false), (300.0, 100.0), (401.0, 150.0), Modifiers::NONE).unwrap();
        assert_eq!(inv.id, "guide.makePowerGuide");
        assert_eq!(inv.params["guides"], json!([{"scope": "local", "index": 0}]));
        assert_eq!(inv.params["nodes"], json!([[0, 2]]));
        assert_eq!(inv.params["glyph"], json!("A"));
        // Into empty space: a linked node loses its link, an unlinked one does nothing.
        let inv = drag(&mut tool, &layer(true), (300.0, 100.0), (250.0, 300.0), Modifiers::NONE).unwrap();
        assert_eq!((inv.id.as_str(), &inv.params["nodes"]), ("guide.unlinkPowerGuides", &json!([[0, 2]])));
        assert_eq!(drag(&mut tool, &layer(false), (300.0, 100.0), (250.0, 300.0), Modifiers::NONE), None);
    }

    #[test]
    fn double_click_makes_or_unlinks_a_power_guide() {
        let mut tool = MagnetTool::default();
        for (linked, id) in [(false, "guide.makePowerGuide"), (true, "guide.unlinkPowerGuides")] {
            let out = event(&mut tool, &layer(linked), PointerKind::DoubleClick, 400.0, 500.0, Modifiers::NONE);
            match out.actions.as_slice() {
                [Action::Run { invocation }] => {
                    assert_eq!(invocation.id, id);
                    assert_eq!(invocation.params["guides"], json!([{"scope": "local", "index": 0}]));
                }
                other => panic!("{other:?}"),
            }
        }
    }

    /// The one command of a gesture: its events in order, all with the same modifiers.
    fn gesture(layer: &Layer, events: &[(PointerKind, f64, f64)], mods: Modifiers) -> Vec<Invocation> {
        let mut tool = MagnetTool::default();
        let mut out = Vec::new();
        for &(kind, x, y) in events {
            for action in event(&mut tool, layer, kind, x, y, mods).actions {
                match action {
                    Action::Run { invocation } => out.push(invocation),
                    other => panic!("unexpected action: {other:?}"),
                }
            }
        }
        assert!(!tool.busy());
        out
    }

    #[test]
    fn shift_drag_from_a_guide_pulls_out_its_band() {
        use PointerKind::{Down, Drag, Up};
        let layer = layer(false);
        // The guide runs upwards at x 400, so its left is towards smaller x.
        for (to, thickness) in [(370.4, 30.0), (425.0, -25.0)] {
            let runs = gesture(&layer, &[(Down, 401.0, 500.0), (Drag, to, 520.0), (Up, to, 520.0)], Modifiers::SHIFT);
            let [inv] = runs.as_slice() else { panic!("{runs:?}") };
            assert_eq!(inv.id, "guide.setThickness");
            assert_eq!(inv.params["guide"], json!({"scope": "local", "index": 0}));
            assert_eq!(inv.params["thickness"], json!(thickness));
            assert_eq!(inv.params["glyph"], json!("A"));
        }
        // A click, a drag back onto a guide without a band, and a drag without Shift change nothing.
        assert!(gesture(&layer, &[(Down, 400.0, 500.0), (Up, 400.0, 500.0)], Modifiers::SHIFT).is_empty());
        assert!(gesture(&layer, &[(Down, 400.0, 500.0), (Drag, 370.0, 500.0), (Up, 400.0, 500.0)], Modifiers::SHIFT).is_empty());
        assert!(gesture(&layer, &[(Down, 400.0, 500.0), (Drag, 370.0, 500.0), (Up, 370.0, 500.0)], Modifiers::NONE).is_empty());
        // A locked guide takes no band.
        let mut locked = layer.clone();
        locked.info.guides[0].locked = true;
        assert!(gesture(&locked, &[(Down, 400.0, 500.0), (Drag, 370.0, 500.0), (Up, 370.0, 500.0)], Modifiers::SHIFT).is_empty());
    }

    #[test]
    fn alt_click_marks_a_guide_and_alt_double_click_marks_its_crossings() {
        use PointerKind::{DoubleClick, Down, Drag, Up};
        let mut layer = layer(false);
        let runs = gesture(&layer, &[(Down, 402.0, 250.0), (Up, 402.0, 250.0)], Modifiers::ALT);
        let [inv] = runs.as_slice() else { panic!("{runs:?}") };
        assert_eq!((inv.id.as_str(), &inv.params["positions"]), ("guide.addMarkers", &json!([250.0])));
        assert_eq!(inv.params["guide"], json!({"scope": "local", "index": 0}));
        let runs = gesture(&layer, &[(DoubleClick, 400.0, 250.0)], Modifiers::ALT);
        let [inv] = runs.as_slice() else { panic!("{runs:?}") };
        assert_eq!((inv.id.as_str(), &inv.params["auto"]), ("guide.addMarkers", &json!(true)));
        // A drag is no click, and a place already marked is not marked again.
        assert!(gesture(&layer, &[(Down, 400.0, 250.0), (Drag, 400.0, 300.0), (Up, 400.0, 300.0)], Modifiers::ALT).is_empty());
        guide_data::set_markers(&mut layer.info.guides[0], &[250.0]).unwrap();
        assert!(gesture(&layer, &[(Down, 400.0, 250.0), (Up, 400.0, 250.0)], Modifiers::ALT).is_empty());
    }

    #[test]
    fn shift_gestures_add_ghost_and_stem_hints() {
        let mut tool = MagnetTool::default();
        let layer = layer(false);
        event(&mut tool, &layer, PointerKind::Down, 100.0, 0.0, Modifiers::SHIFT);
        let out = event(&mut tool, &layer, PointerKind::Up, 100.0, 0.0, Modifiers::SHIFT);
        match out.actions.as_slice() {
            [Action::Run { invocation }] => {
                assert_eq!((invocation.id.as_str(), &invocation.params["nodes"]), ("hint.ps.addHorizontalHint", &json!([[0, 0]])))
            }
            other => panic!("{other:?}"),
        }
        // From the bottom-left node to the top-left one: a horizontal stem hint.
        let inv = drag(&mut tool, &layer, (100.0, 0.0), (100.0, 100.0), Modifiers::SHIFT).unwrap();
        assert_eq!(inv.id, "hint.ps.addHorizontalHint");
        assert_eq!(inv.params["nodes"], json!([[[0, 0], [0, 1]]]));
        // From the bottom-left node to the bottom-right one: a vertical stem hint.
        let inv = drag(&mut tool, &layer, (100.0, 0.0), (300.0, 0.0), Modifiers::SHIFT).unwrap();
        assert_eq!(inv.id, "hint.ps.addVerticalHint");
        // The hint commands count paths only: a component before the bar does not shift its number.
        let mut layer = layer;
        layer.shapes.insert(0, Shape::Component(glyphcraft_model::Component::new("base", 0.0, 0.0)));
        let inv = drag(&mut tool, &layer, (100.0, 0.0), (100.0, 100.0), Modifiers::SHIFT).unwrap();
        assert_eq!(inv.params["nodes"], json!([[[0, 0], [0, 1]]]));
    }

    #[test]
    fn metric_lines_and_zone_edges_take_nodes_like_guides() {
        let mut font = glyphcraft_model::Font::new("Test");
        // A new font's x-height is metric 2, at 500 with a zone up to 516.
        font.glyph_mut("A").unwrap().layer_mut("m01").unwrap().shapes = layer(false).shapes;
        let scene = Scene::from_font(&font, "A", None).unwrap();
        let selection = Selection::new();
        let cx = Context { scene: &scene, view: View::default(), selection: &selection, settings: ToolSettings::default() };
        for (to, scope) in [(501.0, "metric"), (517.0, "zone")] {
            let mut tool = MagnetTool::default();
            tool.pointer(&cx, &PointerEvent::new(PointerKind::Down, 100.0, 100.0, Modifiers::NONE));
            tool.pointer(&cx, &PointerEvent::new(PointerKind::Drag, 200.0, to, Modifiers::NONE));
            let out = tool.pointer(&cx, &PointerEvent::new(PointerKind::Up, 200.0, to, Modifiers::NONE));
            match out.actions.as_slice() {
                [Action::Run { invocation }] => {
                    assert_eq!(invocation.id, "guide.makePowerGuide");
                    assert_eq!(invocation.params["guides"], json!([{"scope": scope, "index": 2}]));
                }
                other => panic!("{other:?}"),
            }
        }
    }
}
