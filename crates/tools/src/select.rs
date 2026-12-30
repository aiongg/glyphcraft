//! The Select tool (`V`): click, `Shift`-click, marquee, double-click, and dragging the selection.
//!
//! Gestures (`[[tool]] select` and `docs/spec/03a` § 6, § 7, with the M3 answers):
//!
//! | Gesture | Result |
//! |---|---|
//! | click an object | select it; a segment selects its two end nodes |
//! | `Shift`+click | toggle it in the selection: an object that is not selected joins at the press, one that is leaves at the release |
//! | `Shift`+drag from an object | add it to the selection and drag the selection |
//! | click the fitted outline of a corner, cap or segment component or of a brush, `Shift`+click | select it, toggle it; a drag from it moves nothing |
//! | drag on empty canvas | marquee: nodes, handles and anchors inside; `Shift` toggles them, `Alt` takes on-curve nodes only and components too, `Ctrl` turns the marquee |
//! | drag an object | `selection.move` in one interaction; snapping and magnetic guides ([`crate::magnetic`]) unless `Ctrl` is held; a badge beside the pointer gives the offset (`x:… y:…`) |
//! | drag with `Shift` held, or pressed during the drag | the drag stays horizontal or vertical, whichever is nearer (a lone handle: on the horizontal or vertical through its node), and snaps along it only; in a master with an italic angle that angle is one more way (not for a lone handle) |
//! | drag a component that automatic alignment sets beside the others | it is taken out of alignment and moved, as one step ([`crate::free_parts`]); one an anchor holds, or alone on its layer, stays |
//! | `Alt` held at mouse-down | the drag moves a copy (`duplicate: true`) |
//! | `Alt` held at mouse-down, with nothing to copy (lone nodes, no whole segment) | only the selected points move (`mode: pointsOnly`) |
//! | `Ctrl+Alt` at mouse-down, or `Alt` pressed during the drag | nudge (`mode: nudge`) |
//! | drag handles only, `Alt` held | each moves freely and alone: its node becomes a corner |
//! | click the lock beside a handle ([`crate::node_facts::locked_handle`]) | the node becomes a corner, and the handle is free |
//! | drag handles only, `Ctrl+Alt` held | the opposite handle of a smooth node mirrors the moved one (`mode: mirror`) |
//! | `Alt` held at mouse-down on a corner with a straight segment beside it, selected alone | a handle is pulled out of it ([`crate::pull`]) |
//! | drag handles only | they snap level or upright with the own node of the one under the pointer, to nothing else |
//! | `Alt`+drag a curve segment, selected alone | `path.reshapeSegment`: the handle lengths change, the nodes stay |
//! | an open end dropped on another open end | the move and `path.connectNodes` as one step |
//! | `Alt`+click a line segment | `path.convertSegmentToCurve`; with `Shift` one handle is horizontal and the other vertical (`orthogonal`) |
//! | double-click a node | a corner between straight segments stays, any other node `path.toggleNodeType` (`Alt`: `path.toggleNodeTypeKeepingOutline`) |
//! | `Shift`+double-click an on-curve node | `path.toggleSuperSmooth` |
//! | double-click a segment | select its whole path |
//! | double-click a component, a locked one too | `component.editBaseGlyph`: its base glyph is edited, an accent or a part with no place in text where it stands, any other in the text |
//! | double-click the fitted outline of a corner, cap or segment component or of a brush | `cornerComponent.editGlyph` (a cap too), `segmentComponent.editGlyph`, `brush.editGlyph`: its glyph is edited, where the copy stands when its place alone puts it there |
//! | double-click an anchor | `anchor.editName`: its name is typed on the canvas |
//! | drag a guide's knob, or the guide elsewhere; double-click it | see [`crate::guide_drag`] |
//! | drag a smart handle of a selected smart component | `smartComponent.setValue` in one interaction |
//! | click or drag a PostScript hint's badge or marker, `Shift`+press on a marker and drag to move the selected hints; `Tab`, `Delete` with hints selected | see [`crate::hint_drag`] |
//! | `Escape` during a gesture | cancel it |
//!
//! Presses on the bounding box's knobs and just outside it go to [`crate::bbox`] first, then
//! Tunni lines and `Shift`+`Alt` presses on nodes to [`crate::drag_aids`], which also gives
//! drags the lever (`Cmd`) and the points that follow a move.

use glyphcraft_geom::{Point, Vec2};
use serde_json::{Value, json};

use crate::attachment;
use crate::event::{Key, KeyEvent, Modifiers, PointerEvent, PointerKind};
use crate::free_parts::Freed;
use crate::geometry::Way;
use crate::geometry::{dist, finite, rect_corners};
use crate::guide_drag::GuideDrag;
use crate::hint_drag::HintDrag;
use crate::hit::{Hit, HitResult, hit_test_with_corners, pick_test, stroke_test};
use crate::magnetic::Magnetic;
use crate::node_facts::{between_lines, change_type, locked_handle, on_lock, owner};
use crate::output::{Action, Invocation, Output, Overlay, OverlayKind, offset_badge};
use crate::pull::Pull;
use crate::scene::Scene;
use crate::selection::{Item, Selection, in_region, path_points};
use crate::snap::{HoldAxis, Moving, Snap, SnapKind, snap, snap_along, snap_on_slant, snap_to_nodes};
use crate::tool::{Context, Tool, ToolSettings};

/// How a drag moves points (`selection.move`'s `mode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveMode {
    Normal,
    PointsOnly,
    Nudge,
    Mirror,
    /// The nodes of the dragged handles become corners, and the handles move as in `Normal`.
    Free,
}

impl MoveMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            MoveMode::Normal | MoveMode::Free => "normal",
            MoveMode::PointsOnly => "pointsOnly",
            MoveMode::Nudge => "nudge",
            MoveMode::Mirror => "mirror",
        }
    }
}

/// How far a move goes, in font units. `along`: it goes up or down along the slant, and the command finds the way sideways
/// for each layer by the slant of its master.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct By {
    pub dx: f64,
    pub dy: f64,
    pub along: bool,
}

/// The parameters of `selection.move` for `selection` in `scene`.
pub fn move_params(scene: &Scene, selection: &Selection, by: By, mode: MoveMode, duplicate: bool) -> Value {
    let mut m = selection.targets(scene);
    m.insert("dx".into(), json!(if by.along { 0.0 } else { by.dx }));
    m.insert("dy".into(), json!(by.dy));
    if by.along {
        m.insert("alongSlant".into(), json!(true));
    }
    if !matches!(mode, MoveMode::Normal | MoveMode::Free) {
        m.insert("mode".into(), json!(mode.as_str()));
    }
    if duplicate {
        m.insert("duplicate".into(), json!(true));
    }
    Value::Object(m)
}

#[derive(Clone, Debug)]
struct Press {
    down: Point,
    /// The point that snaps: the grabbed node, handle or anchor, else the pointer.
    grab: Point,
    hit: HitResult,
    mods: Modifiers,
    /// The press's event time.
    time: Option<f64>,
    /// A straight line that wasn't selected before the press: a drag from it draws a frame.
    fresh_line: bool,
    selection: Selection,
    /// What the release selects, unless the press becomes a drag: a plain click on an object of a
    /// larger selection selects only that object, a `Shift` click on a selected one drops it.
    on_click: Option<Selection>,
    /// What a drag does to the pressed guide, when it moves or turns that guide alone.
    guide: Option<GuideDrag>,
}

#[derive(Clone, Debug)]
struct Drag {
    down: Point,
    grab: Point,
    /// The node of the lone handle being dragged.
    handle_node: Option<Point>,
    selection: Selection,
    moving: Moving,
    alt_at_start: bool,
    nudge_at_start: bool,
    duplicate: bool,
    /// `Alt` at mouse-down with nothing to copy: only the selected points move.
    points_only: bool,
    /// The nodes of such a move that slide between their handles.
    between: Option<crate::drag_aids::Between>,
    /// Only handles are dragged: `Alt` frees them, `Ctrl+Alt` mirrors them.
    handles_only: bool,
    /// The nodes the grabbed one of them can stand level or upright with: its own, two for the only handle of a segment.
    own_nodes: Vec<Point>,
    /// The smooth nodes of the dragged handles.
    smooth_nodes: Vec<(usize, usize)>,
    last_pos: Point,
    last_sent: Option<(By, MoveMode)>,
    snap: Option<Snap>,
    /// The component nodes near the dragged point, shown as snap markers.
    component_markers: Vec<Point>,
    /// The open end being dragged, when the drag may close or join paths.
    end: Option<(usize, usize)>,
    lever: crate::drag_aids::Lever,
    followers: crate::drag_aids::Followers,
    /// The components the drag takes out of automatic alignment.
    freed: Option<Freed>,
    magnetic: Magnetic,
    timing: crate::suggestions::Timing,
}

#[derive(Clone, Debug)]
struct Marquee {
    start: Point,
    current: Point,
    /// The marquee's turn, in radians.
    angle: f64,
    /// While `Ctrl` turns the marquee: the pointer's angle and the marquee's angle when `Ctrl`
    /// went down, and the marquee's extents then.
    turning: Option<(f64, f64, f64, f64)>,
    extend: bool,
    nodes_only: bool,
    base: Selection,
    last: Selection,
}

impl Marquee {
    fn extents(&self) -> (f64, f64) {
        if let Some((_, _, u, v)) = self.turning {
            return (u, v);
        }
        let (c, s) = (self.angle.cos(), self.angle.sin());
        let (dx, dy) = (self.current.x - self.start.x, self.current.y - self.start.y);
        (dx * c + dy * s, -dx * s + dy * c)
    }

    fn new(start: Point, mods: Modifiers, base: Selection) -> Self {
        Self { start, current: start, angle: 0.0, turning: None, extend: mods.shift, nodes_only: mods.alt, last: base.clone(), base }
    }

    fn polygon(&self) -> [Point; 4] {
        let (u, v) = self.extents();
        rect_corners(self.start, self.angle, u, v)
    }

    fn update(&mut self, pos: Point, ctrl: bool) {
        let pointer_angle = |p: Point, start: Point| (p.y - start.y).atan2(p.x - start.x);
        if ctrl {
            if self.turning.is_none() {
                let (u, v) = self.extents();
                self.turning = Some((pointer_angle(self.current, self.start), self.angle, u, v));
            }
            if let Some((from, base, _, _)) = self.turning {
                let a = base + pointer_angle(pos, self.start) - from;
                if a.is_finite() {
                    self.angle = a;
                }
            }
        } else {
            self.turning = None;
            self.current = pos;
        }
    }

    fn selection(&self, scene: &Scene) -> Selection {
        let region = in_region(scene, &self.polygon(), self.nodes_only, self.nodes_only);
        if self.extend {
            let mut s = self.base.clone();
            for item in region.items() {
                s.toggle(item);
            }
            s
        } else {
            region
        }
    }
}

#[derive(Clone, Debug, Default)]
enum State {
    #[default]
    Idle,
    Pressed(Box<Press>),
    Dragging(Box<Drag>),
    Marquee(Box<Marquee>),
    Guide(Box<GuideDrag>),
    Smart(Box<SmartDrag>),
    Hint(Box<HintDrag>),
    Reshape(Box<Reshape>),
    Pull(Box<Pull>),
}

/// Where a handle at `grab` goes that keeps its direction from `node`: beside `to` on its own line, and never through the
/// node. `None` for a handle that lies on its node, which has no direction.
fn on_its_line(node: Point, grab: Point, to: Point) -> Option<Point> {
    let own = grab - node;
    let length = own.hypot();
    if !(length.is_finite() && length >= 1.0) {
        return None;
    }
    let along = ((to - node).dot(own) / length).max(1.0);
    Some(node + own * (along / length)).filter(|point| finite(*point))
}

/// `t` is held this far inside a segment being reshaped (the command's range).
const RESHAPE_MIN_T: f64 = 0.01;

/// A drag on a curve segment: `path.reshapeSegment` previews in one interaction, the segment's point at `t` following the
/// pointer. With `Alt` the handles only change their length.
#[derive(Clone, Debug)]
struct Reshape {
    shape: usize,
    node: usize,
    t: f64,
    lengths_only: bool,
    down: Point,
    /// The segment's point at `t` when the drag began.
    grab: Point,
    last: Option<Point>,
}

impl Reshape {
    /// The reshape for a press on `hit`, when it is an unlocked curve segment.
    fn press(scene: &Scene, hit: &HitResult, down: Point, lengths_only: bool) -> Option<Self> {
        let Hit::Segment { shape, node, t, line: false, .. } = hit.hit else { return None };
        if hit.locked || scene.locked {
            return None;
        }
        let path = scene.path(shape)?;
        let seg = path.segment_ending_at(node)?;
        let curve = path.nodes.get(node).is_some_and(|n| match n.kind {
            glyphcraft_model::NodeKind::Curve => seg.handles.len() == 2,
            glyphcraft_model::NodeKind::QCurve => !seg.handles.is_empty(),
            _ => false,
        });
        if !curve || !t.is_finite() {
            return None;
        }
        let t = t.clamp(RESHAPE_MIN_T, 1.0 - RESHAPE_MIN_T);
        let grab = seg.eval(t).filter(|p| finite(*p)).unwrap_or(hit.at);
        Some(Self { shape, node, t, lengths_only, down, grab, last: None })
    }

    /// `Shift` keeps the move level or upright.
    fn update(&mut self, cx: &Context<'_>, pos: Point, mods: Modifiers) -> Option<Invocation> {
        let to = Point::new(self.grab.x + pos.x - self.down.x, self.grab.y + pos.y - self.down.y);
        let to = if mods.shift { crate::geometry::lock(self.grab, to, cx.scene.slant).1 } else { to };
        if !finite(to) || self.last == Some(to) {
            return None;
        }
        self.last = Some(to);
        let mut params = Selection::new().targets(cx.scene);
        params.insert("segment".into(), json!([self.shape, self.node]));
        params.insert("t".into(), json!(self.t));
        params.insert("to".into(), json!([to.x, to.y]));
        if !self.lengths_only {
            params.insert("turn".into(), json!(true));
        }
        Some(Invocation::new("path.reshapeSegment", Value::Object(params)))
    }
}

/// A smart handle being dragged: `smartComponent.setValue` previews in one interaction.
#[derive(Clone, Debug)]
struct SmartDrag {
    handle: crate::SmartHandle,
    down: Point,
    begun: bool,
    last: Option<f64>,
}

impl SmartDrag {
    fn update(&mut self, cx: &Context<'_>, pos: Point) -> Output {
        let mut out = Output::handled();
        if !self.begun {
            if dist(cx.view.to_screen(self.down), cx.view.to_screen(pos)) < cx.settings.drag_threshold {
                return out;
            }
            self.begun = true;
            out.push(Action::Begin { label: "Smart Handle".into() });
        }
        if let Some(value) = self.handle.value_at(pos)
            && self.last != Some(value)
        {
            self.last = Some(value);
            let params = json!({
                "glyph": cx.scene.glyph, "layer": cx.scene.layer.id, "component": self.handle.shape,
                "property": self.handle.property, "value": value,
            });
            out.push(Action::Preview { invocation: Invocation::new("smartComponent.setValue", params) });
        }
        out
    }
}

/// What a press at `pos` selects.
fn pick(cx: &Context<'_>, pos: Point) -> Option<HitResult> {
    pick_test(cx.scene, &cx.view, pos, cx.settings.hit_tolerance, true).or_else(|| stroke_test(cx.scene, pos, true))
}

/// The locked component at `pos`. Nothing picks it, and a double click still opens it: the lock holds the copy in its
/// place and says nothing of the glyph it copies.
fn locked_component(cx: &Context<'_>, pos: Point) -> Option<HitResult> {
    hit_test_with_corners(cx.scene, &cx.view, pos, cx.settings.hit_tolerance).filter(|hit| matches!(hit.hit, Hit::Component { .. }))
}

/// The Select tool.
#[derive(Clone, Debug, Default)]
pub struct SelectTool {
    state: State,
    hover: Option<HitResult>,
    /// A press or drag on the bounding box's knobs ([`crate::bbox`]).
    knobs: Option<crate::bbox::BoxDrag>,
    /// A Tunni line drag or a slide ([`crate::drag_aids`]).
    aid: Option<crate::drag_aids::AidDrag>,
    /// This is the Select All Layers tool ([`crate::all_layers`]).
    all_layers: bool,
}

impl SelectTool {
    /// The Select All Layers tool: the same gestures, with the edits made on every matching layer
    /// ([`crate::all_layers`]).
    pub fn all_layers() -> Self {
        Self { all_layers: true, ..Self::default() }
    }

    fn handle_pointer(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        // The release of the gesture before was lost: it ends first, whatever takes this press.
        if ev.kind == PointerKind::Down && self.busy() {
            let mut out = self.cancel();
            out.extend(self.handle_pointer(cx, ev));
            return out;
        }
        if !self.all_layers {
            if let Some(out) = crate::bbox::route(&mut self.knobs, cx, ev) {
                return out;
            }
            if let Some(out) = crate::drag_aids::route(&mut self.aid, cx, ev) {
                return out;
            }
        }
        match ev.kind {
            PointerKind::Move => {
                if matches!(self.state, State::Idle) {
                    // Something locked shows that it is, where a press takes nothing else.
                    let locked = || hit_test_with_corners(cx.scene, &cx.view, ev.pos, cx.settings.hit_tolerance);
                    self.hover = pick(cx, ev.pos).or_else(locked);
                }
                Output::default()
            }
            PointerKind::Down => self.down(cx, ev),
            PointerKind::Drag => self.drag(cx, ev),
            PointerKind::Up => self.up(cx, ev),
            PointerKind::DoubleClick => self.double_click(cx, ev),
        }
    }

    /// `out` as this tool asks for it: in the Select All Layers tool, its edits on every matching layer.
    fn asked(&self, cx: &Context<'_>, out: Output) -> Output {
        if self.all_layers { crate::all_layers::output_in_all_layers(cx.scene, out) } else { out }
    }

    fn down(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        let mut out = self.cancel();
        out.handled = true;
        let scene = cx.scene;
        if !scene.locked
            && !self.all_layers
            && ev.mods.is_empty()
            && let Some(locked) = locked_handle(&scene.layer, cx.selection).filter(|l| on_lock(l, &cx.view, ev.pos))
        {
            out.push(Action::Run { invocation: crate::convert::to_corner(scene, locked.shape, locked.node) });
            // The handle stays selected, not its node.
            out.push(Action::Select { selection: cx.selection.clone() });
            return out;
        }
        let near = |p: Point| dist(cx.view.to_screen(p), cx.view.to_screen(ev.pos)) <= cx.settings.hit_tolerance;
        if !scene.locked
            && let Some(handle) = scene.smart_handles.iter().find(|h| near(h.at))
        {
            self.state = State::Smart(Box::new(SmartDrag { handle: handle.clone(), down: ev.pos, begun: false, last: None }));
            return out;
        }
        if let Some((pressed, drag)) = crate::hint_drag::press(cx, ev) {
            out.extend(pressed);
            if let Some(drag) = drag {
                self.state = State::Hint(Box::new(drag));
            }
            return out;
        }
        let Some(hit) = pick(cx, ev.pos) else {
            let base = if ev.mods.shift { cx.selection.clone() } else { Selection::new() };
            if !ev.mods.shift && !cx.selection.is_empty() {
                out.push(Action::Select { selection: Selection::new() });
            }
            self.state = State::Marquee(Box::new(Marquee::new(ev.pos, ev.mods, base)));
            return out;
        };
        let items = hit.items();
        let mut selection = cx.selection.clone();
        let mut on_click = None;
        if hit.selected_in(cx.selection) {
            if ev.mods.shift {
                let mut without = selection.clone();
                for item in &items {
                    without.remove(item);
                }
                on_click = Some(without);
            } else if selection.len() > items.len() {
                on_click = Some(Selection::from_items(items));
            }
        } else if ev.mods.shift {
            for item in items {
                selection.insert(item);
            }
            out.push(Action::Select { selection: selection.clone() });
        } else {
            selection = Selection::from_items(items);
            out.push(Action::Select { selection: selection.clone() });
        }
        let grab = match hit.hit {
            Hit::Node { .. } | Hit::Handle { .. } | Hit::Implied { .. } | Hit::Anchor { .. } => hit.at,
            _ => ev.pos,
        };
        // A knob dragged with other objects selected moves them all, and so does a guide that Shift
        // added to them; Alt duplicates.
        let guide = match hit.hit {
            Hit::Guide { guide } if !ev.mods.alt => {
                let knob = crate::guide_drag::guide(scene, guide).is_some_and(|g| crate::guide_drag::on_knob(cx, guide.scope, g, ev.pos));
                if (knob || ev.mods.shift || cx.settings.rulers.is_some()) && selection.len() > 1 {
                    None
                } else {
                    GuideDrag::press(cx, guide, ev.pos, hit.at)
                }
            }
            _ => None,
        };
        let fresh_line = matches!(hit.hit, Hit::Segment { line: true, .. }) && !ev.mods.shift && !ev.mods.alt && !hit.selected_in(cx.selection);
        self.state = State::Pressed(Box::new(Press {
            down: ev.pos,
            grab,
            hit,
            mods: ev.mods,
            time: cx.settings.event_time,
            fresh_line,
            selection,
            on_click,
            guide,
        }));
        out
    }

    fn drag(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        let mut out = Output::handled();
        match &mut self.state {
            State::Idle => out.handled = false,
            State::Pressed(press) => {
                let moved = dist(cx.view.to_screen(press.down), cx.view.to_screen(ev.pos));
                if moved < cx.settings.drag_threshold {
                    return out;
                }
                if let Some(mut guide) = press.guide.take() {
                    out.push(Action::Begin { label: guide.label().into() });
                    move_guide(&mut guide, cx, ev.pos, ev.mods, &mut out);
                    self.state = State::Guide(Box::new(guide));
                    return out;
                }
                // A corner component moves with its node and an extra node with its paths, not by itself.
                if cx.scene.locked || matches!(press.hit.hit, Hit::Attachment { .. } | Hit::ExtraNode { .. }) {
                    return out;
                }
                let mods = press.mods;
                if press.fresh_line {
                    let mut frame = Marquee::new(press.down, mods, Selection::new());
                    frame.update(ev.pos, false);
                    frame.last = frame.selection(cx.scene);
                    out.push(Action::Select { selection: frame.last.clone() });
                    self.state = State::Marquee(Box::new(frame));
                    return out;
                }
                let pulls = mods.alt && !mods.shift && !mods.ctrl && !self.all_layers && press.selection.len() == 1;
                if let Hit::Node { shape, node } = press.hit.hit
                    && pulls
                    && !press.hit.locked
                    && let Some(mut pull) = Pull::of(cx, (shape, node), press.down, true)
                {
                    out.extend(pull.update(cx, ev.pos, ev.mods));
                    self.state = State::Pull(Box::new(pull));
                    return out;
                }
                let freed = if mods.alt { None } else { Freed::of(cx.scene, &press.selection, self.all_layers) };
                let frees = |shape: usize| freed.as_ref().is_some_and(|f| f.shapes.contains(&shape));
                if press.hit.locked && !matches!(press.hit.hit, Hit::Component { shape } if frees(shape)) {
                    return out;
                }
                if let Some(freed) = &freed {
                    press.selection = freed.moves.clone();
                }
                let alone = press.selection == Selection::from_items(press.hit.items());
                if !(mods.alt && mods.ctrl)
                    && alone
                    && let Some(mut reshape) = Reshape::press(cx.scene, &press.hit, press.down, mods.alt)
                {
                    out.push(Action::Begin { label: "Reshape Segment".into() });
                    if let Some(inv) = reshape.update(cx, ev.pos, ev.mods) {
                        out.push(Action::Preview { invocation: inv });
                    }
                    self.state = State::Reshape(Box::new(reshape));
                    return out;
                }
                let copyable = press.selection.has_copyable_part(cx.scene);
                let duplicate = mods.alt && !mods.ctrl && copyable;
                let nudge_at_start = mods.alt && mods.ctrl;
                let handles_only = press.selection.is_handles_only(cx.scene);
                let points_only = mods.alt && !mods.ctrl && !copyable && !handles_only;
                let between = if points_only { crate::drag_aids::Between::of(cx.scene, &press.selection) } else { None };
                let only = press.selection.points.iter().next().copied().filter(|_| press.selection.len() == 1);
                // The ends need not meet on the other layers, so the Select All Layers tool joins none.
                let joins = !duplicate && !self.all_layers;
                let end = only.filter(|&(s, n)| joins && cx.scene.is_open_end(s, n));
                let followers = if duplicate {
                    Default::default()
                } else {
                    crate::drag_aids::Followers::new(cx.scene, &press.selection, cx.settings.power_nudge)
                };
                let mut moving = Moving::from_selection(cx.scene, &press.selection);
                // The nodes that follow the move are no targets either.
                moving.points.extend(followers.offsets(1.0, 1.0).into_iter().map(|(at, _)| at));
                // Handles alone line nothing else up.
                let magnetic = if handles_only {
                    Magnetic::default()
                } else {
                    let point = matches!(press.hit.hit, Hit::Node { .. } | Hit::Handle { .. } | Hit::Implied { .. } | Hit::Anchor { .. });
                    Magnetic::new(cx.scene, &press.selection, &moving, press.grab, point)
                };
                let smooth_nodes = if handles_only { smooth_nodes(cx.scene, &press.selection) } else { Vec::new() };
                let drag = Drag {
                    magnetic,
                    timing: crate::suggestions::Timing::new(press.time),
                    down: press.down,
                    grab: press.grab,
                    handle_node: crate::suggestions::single_handle_node(cx.scene, &press.selection),
                    moving,
                    selection: std::mem::take(&mut press.selection),
                    alt_at_start: mods.alt,
                    nudge_at_start,
                    duplicate,
                    points_only,
                    between,
                    smooth_nodes,
                    own_nodes: if handles_only { own_nodes(cx.scene, &press.hit.hit) } else { Vec::new() },
                    handles_only,
                    last_pos: ev.pos,
                    last_sent: None,
                    snap: None,
                    component_markers: Vec::new(),
                    end,
                    lever: crate::drag_aids::Lever::new(press.down),
                    followers,
                    freed,
                };
                out.push(Action::Begin { label: if duplicate { "Duplicate".into() } else { "Move".into() } });
                let mut drag = Box::new(drag);
                if let Some(inv) = drag.update(cx, ev.pos, ev.mods) {
                    out.push(Action::Preview { invocation: inv });
                }
                self.state = State::Dragging(drag);
            }
            State::Dragging(drag) => {
                if let Some(inv) = drag.update(cx, ev.pos, ev.mods) {
                    out.push(Action::Preview { invocation: inv });
                }
            }
            State::Marquee(m) => {
                m.update(ev.pos, ev.mods.ctrl);
                let s = m.selection(cx.scene);
                if s != m.last {
                    m.last = s.clone();
                    out.push(Action::Select { selection: s });
                }
            }
            State::Guide(guide) => move_guide(guide, cx, ev.pos, ev.mods, &mut out),
            State::Smart(smart) => out.actions.extend(smart.update(cx, ev.pos).actions),
            State::Hint(hint) => out.extend(hint.drag(cx, ev)),
            State::Pull(pull) => out.extend(pull.update(cx, ev.pos, ev.mods)),
            State::Reshape(reshape) => {
                if let Some(inv) = reshape.update(cx, ev.pos, ev.mods) {
                    out.push(Action::Preview { invocation: inv });
                }
            }
        }
        out
    }

    fn up(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        let mut out = Output::handled();
        match std::mem::take(&mut self.state) {
            State::Idle => out.handled = false,
            State::Pressed(press) => {
                let press = *press;
                if let Hit::Segment { shape, node, line: true, .. } = press.hit.hit
                    && press.mods.alt
                    && !press.hit.locked
                {
                    let mut params = Selection::new().targets(cx.scene);
                    params.insert("segments".into(), json!([[shape, node]]));
                    if press.mods.shift {
                        params.insert("orthogonal".into(), json!(true));
                    }
                    out.push(Action::Run { invocation: Invocation::new("path.convertSegmentToCurve", Value::Object(params)) });
                } else if let Some(selection) = press.on_click {
                    out.push(Action::Select { selection });
                }
            }
            State::Dragging(mut drag) => {
                // Without its time, so that the release lands where the last drag event showed.
                let untimed = Context { settings: ToolSettings { event_time: None, ..cx.settings }, ..*cx };
                let preview = drag.update(&untimed, ev.pos, ev.mods);
                let target = drag.snap.as_ref().filter(|s| s.kind == Some(SnapKind::Node)).and_then(|s| s.node);
                match (drag.end, target) {
                    (Some(a), Some(b)) if a != b && cx.scene.is_open_end(b.0, b.1) => {
                        let (by, mode) = drag.last_sent.unwrap_or((By::default(), MoveMode::Normal));
                        let moved = Invocation::new("selection.move", move_params(cx.scene, &drag.selection, by, mode, false));
                        // The points that followed the drag stay where it brought them.
                        let moved = if mode == MoveMode::Normal { drag.followers.attach(cx.scene, moved, by) } else { moved };
                        let mut steps = match moved.params.get("steps").and_then(Value::as_array) {
                            Some(steps) => steps.clone(),
                            None => vec![json!({"command": moved.id, "params": moved.params})],
                        };
                        let mut connect = Selection::new().targets(cx.scene);
                        connect.insert("points".into(), json!([[a.0, a.1], [b.0, b.1]]));
                        steps.push(json!({"command": "path.connectNodes", "params": Value::Object(connect)}));
                        let batch = json!({"label": "Connect Nodes", "steps": steps});
                        out.push(Action::Preview { invocation: Invocation::new("command.batch", batch) });
                    }
                    _ => {
                        if let Some(inv) = preview {
                            out.push(Action::Preview { invocation: inv });
                        }
                    }
                }
                // Back where it was: the components are not freed for nothing.
                let nowhere = drag.freed.is_some() && drag.last_sent.is_none_or(|(by, _)| by.dx == 0.0 && by.dy == 0.0);
                out.push(if nowhere { Action::Cancel } else { Action::Commit });
            }
            State::Marquee(mut m) => {
                m.update(ev.pos, ev.mods.ctrl);
                let s = m.selection(cx.scene);
                if s != m.last {
                    out.push(Action::Select { selection: s });
                }
            }
            State::Guide(mut guide) => {
                move_guide(&mut guide, cx, ev.pos, ev.mods, &mut out);
                out.push(Action::Commit);
            }
            State::Smart(mut smart) => {
                if smart.begun {
                    out.actions.extend(smart.update(cx, ev.pos).actions);
                    out.push(Action::Commit);
                }
            }
            State::Hint(hint) => out.extend(hint.release(cx, ev)),
            State::Pull(mut pull) => {
                out.extend(pull.update(cx, ev.pos, ev.mods));
                out.actions.extend(pull.finish());
            }
            State::Reshape(mut reshape) => {
                if let Some(inv) = reshape.update(cx, ev.pos, ev.mods) {
                    out.push(Action::Preview { invocation: inv });
                }
                out.push(Action::Commit);
            }
        }
        out
    }

    fn double_click(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        let mut out = self.cancel();
        out.handled = true;
        let Some(hit) = pick(cx, ev.pos).or_else(|| locked_component(cx, ev.pos)) else { return out };
        match hit.hit {
            Hit::Node { shape, node } if !hit.locked => {
                let mut params = cx.scene.target();
                let (id, params) = if ev.mods.shift {
                    if ev.mods.alt || !cx.scene.path(shape).and_then(|p| p.nodes.get(node)).is_some_and(|n| n.on_curve()) {
                        return out;
                    }
                    params.insert("points".into(), json!([[shape, node]]));
                    ("path.toggleSuperSmooth", Value::Object(params))
                } else if ev.mods.alt {
                    params.insert("points".into(), json!([[shape, node]]));
                    ("path.toggleNodeTypeKeepingOutline", Value::Object(params))
                } else if cx.scene.path(shape).is_some_and(|path| between_lines(path, node)) {
                    return out;
                } else {
                    change_type(&[(shape, node)], params)
                };
                out.push(Action::Run { invocation: Invocation::new(id, params) });
            }
            Hit::Segment { shape, .. } | Hit::Implied { shape, .. } => out.push(Action::Select { selection: path_points(cx.scene, shape) }),
            Hit::Component { shape } if !ev.mods.shift => {
                out.push(Action::Run { invocation: Invocation::new("component.editBaseGlyph", json!({"component": shape})) });
            }
            Hit::Attachment { hint } if !ev.mods.shift => {
                if let Some(kind) = cx.scene.layer.info.hints.get(hint).and_then(attachment::kind) {
                    let (id, key) = kind.edits();
                    out.push(Action::Run { invocation: Invocation::new(id, json!({ key: hint })) });
                }
            }
            Hit::Anchor { name } if !ev.mods.shift && !cx.scene.locked => {
                out.push(Action::Run { invocation: Invocation::new("anchor.editName", json!({"anchor": name})) });
            }
            Hit::Guide { guide } => {
                if let Some(invocation) = crate::guide_drag::double_click(cx, guide, ev.pos) {
                    out.push(Action::Run { invocation });
                }
            }
            _ => {}
        }
        out
    }
}

impl Drag {
    /// Moves the drag to `pos` and returns the preview to run, if it differs from the last one.
    fn update(&mut self, cx: &Context<'_>, pos: Point, mods: Modifiers) -> Option<Invocation> {
        if !finite(pos) {
            return None;
        }
        self.last_pos = pos;
        let suggesting = self.timing.ready(cx.settings.suggest_activation, cx.settings.event_time, cx.view.to_screen(pos));
        let pos = self.lever.apply(cx, pos, mods);
        let target = Point::new(self.grab.x + pos.x - self.down.x, self.grab.y + pos.y - self.down.y);
        let stretched = self.handle_node.filter(|_| mods.alt && !mods.ctrl).and_then(|node| on_its_line(node, self.grab, target));
        // A lone handle keeps to the directions through its node.
        let slant = cx.scene.slant;
        let from = self.handle_node.unwrap_or(self.grab);
        let held = mods.shift.then(|| crate::geometry::lock(from, target, slant));
        // Moving along the italic angle goes by the height, so that each master follows its own angle.
        let along = self.handle_node.is_none() && held.is_some_and(|(way, _)| way == Way::Slant);
        let axis = held.filter(|(way, _)| *way == Way::Square).map(|_| (HoldAxis::of(from, target), from));
        let target = held.map_or(target, |(_, to)| to);
        self.component_markers = if mods.ctrl || self.handles_only {
            Vec::new()
        } else {
            crate::snap::component_markers(cx.scene, &cx.view, target, &self.moving, cx.settings.snap_distance)
        };
        self.snap = if stretched.is_some() {
            None
        } else if along {
            let distance = if mods.ctrl || self.handles_only { 0.0 } else { cx.settings.snap_distance };
            Some(snap_on_slant(cx.scene, &cx.view, self.grab, target, slant, &self.moving, distance))
        } else if mods.ctrl || (held.is_some() && axis.is_none()) {
            None
        } else if self.handles_only && axis.is_some() {
            None
        } else if let Some((axis, _)) = axis {
            Some(snap_along(cx.scene, &cx.view, target, axis, &self.moving, cx.settings.snap_distance))
        } else {
            let plain = if self.handles_only {
                snap_to_nodes(&cx.view, &self.own_nodes, target, slant, cx.settings.snap_distance)
            } else {
                snap(cx.scene, &cx.view, target, &self.moving, cx.settings.snap_distance)
            };
            let free = !self.handles_only || (self.handle_node.is_some() && plain.kind.is_none());
            // A copy leaves the dragged points where they were.
            let shown = match self.last_sent {
                Some((by, _)) if !self.duplicate => (by.dx, by.dy),
                _ => (0.0, 0.0),
            };
            let dragged = crate::suggestions::Dragged { selection: &self.selection, moving: &self.moving, grab: self.grab, shown };
            Some(if suggesting && free && !mods.cmd {
                crate::suggestions::refine(cx.scene, &cx.view, dragged, target, plain, cx.settings.snap_distance)
            } else {
                plain
            })
        };
        if let Some(s) = &mut self.snap
            && !along
        {
            self.magnetic.apply(s, target, axis.map(|a| a.0), cx.view.units(cx.settings.snap_distance));
        }
        let to = stretched.unwrap_or_else(|| self.snap.as_ref().map_or(target, |s| s.point));
        let (dx, dy) = (to.x - self.grab.x, to.y - self.grab.y);
        if !(dx.is_finite() && dy.is_finite()) {
            return None;
        }
        let mode = if self.handles_only {
            match (mods.alt, mods.ctrl) {
                (true, true) => MoveMode::Mirror,
                (true, false) if stretched.is_none() => MoveMode::Free,
                _ => MoveMode::Normal,
            }
        } else if self.points_only {
            MoveMode::PointsOnly
        } else if self.nudge_at_start || (!self.alt_at_start && mods.alt) {
            MoveMode::Nudge
        } else {
            MoveMode::Normal
        };
        let by = By { dx, dy, along };
        let sent = (by, mode);
        if self.last_sent == Some(sent) {
            return None;
        }
        self.last_sent = Some(sent);
        if mode == MoveMode::PointsOnly
            && let Some(between) = &self.between
        {
            return between.moved(cx.scene, Vec2::new(dx, dy), false);
        }
        let inv = Invocation::new("selection.move", move_params(cx.scene, &self.selection, by, mode, self.duplicate));
        let inv = if mode == MoveMode::Normal { self.followers.attach(cx.scene, inv, by) } else { inv };
        if mode == MoveMode::Free && !self.smooth_nodes.is_empty() {
            let steps: Vec<Value> =
                self.smooth_nodes.iter().map(|&(s, n)| crate::convert::to_corner(cx.scene, s, n)).chain([inv]).map(step).collect();
            return Some(Invocation::new("command.batch", json!({"label": "Move", "steps": steps})));
        }
        Some(match &self.freed {
            Some(freed) => freed.before(inv),
            None => inv,
        })
    }
}

impl Tool for SelectTool {
    fn id(&self) -> &'static str {
        if self.all_layers { crate::all_layers::ID } else { "select" }
    }

    fn pointer(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output {
        if !finite(ev.pos) {
            return Output::default();
        }
        let out = self.handle_pointer(cx, ev);
        self.asked(cx, out)
    }

    fn key(&mut self, cx: &Context<'_>, ev: &KeyEvent) -> Output {
        if ev.pressed && ev.key == Key::Escape && self.busy() {
            let mut out = self.cancel();
            out.handled = true;
            return out;
        }
        if !self.busy()
            && let Some(out) = crate::hint_drag::key(cx, ev)
        {
            return out;
        }
        if self.all_layers {
            // The Edit View keys, which the toolbox would run on the edited layer alone. Sliding is not in this tool.
            let settings = ToolSettings { slide: false, ..cx.settings };
            if let Some(action) = crate::keymap::edit_view_key(&Context { settings, ..*cx }, ev, true) {
                return self.asked(cx, Output::with(action));
            }
        }
        Output::default()
    }

    fn modifiers(&mut self, cx: &Context<'_>, mods: Modifiers) -> Output {
        if let Some(knobs) = &mut self.knobs {
            return knobs.modifiers(cx, mods);
        }
        let mut out = Output::default();
        match &mut self.state {
            State::Dragging(drag) => {
                let pos = drag.last_pos;
                if let Some(inv) = drag.update(cx, pos, mods) {
                    out.push(Action::Preview { invocation: inv });
                }
            }
            State::Marquee(m) => {
                let pos = m.current;
                if !mods.ctrl {
                    m.update(pos, false);
                }
            }
            State::Guide(guide) => {
                let pos = guide.last_pos;
                move_guide(guide, cx, pos, mods, &mut out);
            }
            State::Pull(pull) => {
                let pos = pull.last_pos;
                out.extend(pull.update(cx, pos, mods));
            }
            _ => {}
        }
        self.asked(cx, out)
    }

    fn cancel(&mut self) -> Output {
        let mut out = crate::bbox::cancel(&mut self.knobs);
        out.extend(crate::drag_aids::cancel(&mut self.aid));
        self.hover = None;
        match std::mem::take(&mut self.state) {
            State::Dragging(_) | State::Guide(_) | State::Reshape(_) => out.push(Action::Cancel),
            State::Smart(smart) if smart.begun => out.push(Action::Cancel),
            State::Hint(hint) => out.extend(hint.cancel()),
            State::Pull(pull) => out.actions.extend(pull.cancel()),
            State::Marquee(m) => {
                let m = *m;
                if m.last != m.base {
                    out.push(Action::Select { selection: m.base });
                }
            }
            State::Idle | State::Pressed(_) | State::Smart(_) => {}
        }
        out
    }

    fn busy(&self) -> bool {
        self.knobs.is_some() || self.aid.is_some() || !matches!(self.state, State::Idle)
    }

    fn overlays(&self) -> Vec<Overlay> {
        if let Some(knobs) = &self.knobs {
            return knobs.overlays();
        }
        match &self.state {
            State::Marquee(m) => vec![Overlay::Polygon { kind: OverlayKind::Marquee, points: m.polygon().to_vec() }],
            State::Dragging(drag) => {
                let mut out: Vec<Overlay> =
                    drag.component_markers.iter().map(|&at| Overlay::Marker { kind: OverlayKind::ComponentNode, at }).collect();
                out.extend(snap_overlays(drag.snap.as_ref()));
                // How far the selection has moved (the copy, for an Alt-drag).
                if let Some((by, _)) = drag.last_sent {
                    out.push(offset_badge(drag.last_pos, by.dx, by.dy));
                }
                out
            }
            State::Guide(guide) => {
                let mut out = snap_overlays(guide.snap.as_ref());
                out.extend(guide.badge().map(|text| Overlay::Badge { at: guide.last_pos, text }));
                out
            }
            State::Idle => match &self.hover {
                Some(h) => vec![Overlay::Marker { kind: if h.locked { OverlayKind::HoverLocked } else { OverlayKind::Hover }, at: h.at }],
                None => Vec::new(),
            },
            State::Hint(hint) => hint.overlays(),
            State::Pull(pull) => pull.overlays(),
            State::Pressed(_) | State::Smart(_) | State::Reshape(_) => Vec::new(),
        }
    }
}

fn step(inv: Invocation) -> Value {
    json!({"command": inv.id, "params": inv.params})
}

/// The nodes beside the handle a press is on.
fn own_nodes(scene: &Scene, hit: &Hit) -> Vec<Point> {
    let Hit::Handle { shape, node } = *hit else { return Vec::new() };
    let Some(path) = scene.path(shape) else { return Vec::new() };
    let of = |segment: &glyphcraft_geom::Segment| {
        let start = (segment.handles.first() == Some(&node)).then_some(segment.start);
        [start, (segment.handles.last() == Some(&node)).then_some(segment.end)]
    };
    path.segments().iter().flat_map(of).flatten().filter_map(|own| path.nodes.get(own)).map(|own| own.point()).collect()
}

/// The smooth nodes the handles in `selection` belong to.
fn smooth_nodes(scene: &Scene, selection: &Selection) -> Vec<(usize, usize)> {
    let nodes = selection.points.iter().filter_map(|&(s, h)| {
        let path = scene.path(s)?;
        owner(path, h).filter(|&n| path.nodes.get(n).is_some_and(|n| n.smooth)).map(|n| (s, n))
    });
    nodes.collect::<std::collections::BTreeSet<_>>().into_iter().collect()
}

/// Takes the drag of a guide to `pos`. A guide that comes back from its ruler is selected again.
fn move_guide(guide: &mut GuideDrag, cx: &Context<'_>, pos: Point, mods: Modifiers, out: &mut Output) {
    let gone = guide.gone();
    if let Some(invocation) = guide.update(cx, pos, mods) {
        out.push(Action::Preview { invocation });
    }
    if gone && !guide.gone() {
        out.push(Action::Select { selection: Selection::from_items([Item::Guide(guide.guide())]) });
    }
}

/// The lines and the target marker of a snap.
pub(crate) fn snap_overlays(snap: Option<&Snap>) -> Vec<Overlay> {
    let Some(s) = snap else { return Vec::new() };
    let mut v: Vec<Overlay> = s.lines.iter().map(|&(from, to)| Overlay::Line { kind: OverlayKind::SnapLine, from, to }).collect();
    if let Some(at) = s.marker {
        v.push(Overlay::Marker { kind: OverlayKind::SnapTarget, at });
    }
    v
}
