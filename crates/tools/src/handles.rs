//! Handles the pointer reaches before the active tool: the line ends of the Master Compatibility view, the edited
//! side's placed image, the gradient knobs of selected full-colour paths and the TrueType Instructor's badges. The
//! window's canvas and the headless driver both hand events here first and give the toolbox only what [`Handles`] does
//! not take. Rows `image.directManipulation`, `image.lockedNotSelectable`, `color.fullColor.gradientCanvasKnobs`,
//! `masterCompatibility.*` and `hinting.tt.instructions.*`.
//!
//! | Gesture | Result |
//! |---|---|
//! | Select tool press on a gradient knob (nearest within the hit tolerance, at least the knob's radius) | drags it: `attributes.setGradientPosition` on that path, one interaction |
//! | Select tool press on a width point or an edge of its stroke | selects the point and nothing else; a drag changes it ([`crate::width_drag`]) |
//! | Select tool press on the image where no node, segment, anchor, component or guide lies | selects the image and nothing else; a drag moves it (`image.setTransform`) |
//! | Select tool press on a knob of the selected image, Show Bounding Box on | scales it about the opposite knob; with `Ctrl+Alt`, crops it (`image.setCrop`) |
//! | Rotate or Scale tool drag with the image selected and nothing else | turns or scales the image |
//! | arrow keys with the image selected | `selection.move` with `image: true` by the font's increments (plain, `Shift`, `Cmd`) |
//! | `Delete` or `Backspace` with the image selected | `edit.delete` with `image: true` |
//! | Select tool drag of a compatibility line end (a layer beside the edited one) onto another shape's end of that layer, within 3 end radii | `glyph.swapShapes` of the two shapes there; `Escape` ends the drag |
//! | Instructor click on a badge of the current direction | selects its instruction (`Shift`: toggles) |
//! | Instructor badge dropped on a node or handle | `hint.tt.moveInstruction` to that point; on its own point nothing |
//! | `Delete` or `Backspace` with instructions selected (Instructor) | `hint.tt.deleteInstructions`; then none is selected |
//!
//! A locked image, or one that is not shown, takes nothing. Every drag starts after the drag threshold and ends as one
//! undo step; the geometry is [`crate::image`]'s.

use glyphcraft_geom::{Point, Shape as _};
use glyphcraft_model::{GradientKind, Layer, LayerSide, Shape, ShapeId};
use serde_json::{Map, Value, json};

use crate::event::{Key, KeyEvent, PointerEvent, PointerKind};
use crate::hit::pick_test;
use crate::image::{DragKind, ImageDrag, ImageGeom};
use crate::output::{Action, Invocation, Output};
use crate::selection::Selection;
use crate::tool::Context;
use crate::tt_instructor::TtDirection;
use crate::view::View;
use crate::width_drag::{self, Place, WidthDrag};

/// The undo label of a gradient knob drag.
pub const GRADIENT_LABEL: &str = "Set Gradient Position";
/// The command a gradient knob drag runs.
pub const GRADIENT_COMMAND: &str = "attributes.setGradientPosition";
/// A gradient knob's radius in screen points: a press this near takes it even when the hit tolerance is smaller.
pub const KNOB_RADIUS: f64 = 5.0;
/// A compatibility line end's radius in screen points.
pub const COMPAT_END_RADIUS: f64 = 3.5;
/// A dragged line end swaps with an end this many end radii away.
const COMPAT_DROP_RADII: f64 = 3.0;
/// The Instructor's badges, in screen points: radius, distance from the point for a badge beside it, and the gap
/// between stacked badges.
pub const TT_BADGE_RADIUS: f64 = 6.0;
pub const TT_BADGE_OFFSET: f64 = 16.0;
pub const TT_BADGE_GAP: f64 = 2.5;
/// The TrueType Instructor's tool id.
const INSTRUCTOR: &str = "trueTypeInstructor";

/// The draggable end of a compatibility line: a path's start node or a component's centre on a layer beside the edited
/// one, in the edited layer's font units.
#[derive(Clone, Debug, PartialEq)]
pub struct CompatEnd {
    pub at: Point,
    /// The layer's id: ends swap only with ends of the same layer.
    pub layer: String,
    /// The shape's index in that layer's shapes.
    pub shape: usize,
}

/// One TrueType instruction's badge, as `hint.displayItems` places it.
#[derive(Clone, Debug, PartialEq)]
pub struct TtBadge {
    /// The instruction's index in the layer's list.
    pub index: usize,
    pub id: ShapeId,
    /// The point the badge is placed from, in font units.
    pub anchor: Point,
    /// A horizontal instruction's badge sits below its anchor, a vertical one's to the left.
    pub horizontal: bool,
    /// The badge stands [`TT_BADGE_OFFSET`] away from its anchor (every kind but a stem or shift with a reference).
    pub offset: bool,
    /// Its place in a stack of badges on one spot, from 0.
    pub slot: usize,
    /// The node the instruction moves, as `[path, node]`.
    pub target_node: Option<(usize, usize)>,
}

impl TtBadge {
    /// Where the badge is drawn, in screen points.
    pub fn screen_at(&self, view: &View) -> Point {
        let (sx, sy) = if self.horizontal { (0.0, 1.0) } else { (-1.0, 0.0) };
        let away = if self.offset { TT_BADGE_OFFSET } else { 0.0 } + (TT_BADGE_RADIUS * 2.0 + TT_BADGE_GAP) * self.slot as f64;
        let at = view.to_screen(self.anchor);
        Point::new(at.x + sx * away, at.y + sy * away)
    }
}

/// The edited side's placed image as the tools see it.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneImage {
    pub geom: ImageGeom,
    /// Drawn now: View › Show Image is on, or the side has no paths and no components.
    pub shown: bool,
}

/// Which point of a gradient a knob places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnobEnd {
    /// A linear gradient's start, or a radial gradient's origin.
    Start,
    /// A linear gradient's end.
    End,
}

/// One gradient knob: path `shape` of the edited layer, the point it places, where it is (font units), and the
/// gradient's start and, for a linear gradient, its end.
#[derive(Clone, Debug, PartialEq)]
pub struct GradientKnob {
    pub shape: usize,
    pub end: KnobEnd,
    pub at: Point,
    pub start: Point,
    pub finish: Option<Point>,
}

/// The paths a selection names: those selected whole or with a selected node or handle.
pub fn selected_paths(selection: &Selection) -> Vec<usize> {
    let mut paths: Vec<usize> = selection.points.iter().map(|&(s, _)| s).chain(selection.shapes.iter().copied()).collect();
    paths.sort_unstable();
    paths.dedup();
    paths
}

/// The knobs of the paths `selected` of `layer`: two for a linear gradient, one for a radial gradient's origin, none
/// for a conic one. None on the background or on a layer that is not full colour; a path without width or height
/// has none. Positions come from the path's bounds, curve extremes included, as the command converts them.
pub fn gradient_knobs(layer: &Layer, selected: &[usize], side: LayerSide) -> Vec<GradientKnob> {
    if side == LayerSide::Background || !layer.info.attrs.full_color {
        return Vec::new();
    }
    let mut out = Vec::new();
    for &i in selected {
        let Some(Shape::Path(path)) = layer.shapes.get(i) else { continue };
        let Some(gradient) = path.info.attrs.gradient.as_ref() else { continue };
        let Ok(bez) = path.to_bez() else { continue };
        let b = bez.bounding_box();
        if !(b.width() > 0.0 && b.height() > 0.0) {
            continue;
        }
        let at = |p: Point| Point::new(b.x0 + b.width() * p.x, b.y0 + b.height() * p.y);
        match gradient.kind {
            GradientKind::Linear { start, end } => {
                let (s, e) = (at(start), at(end));
                out.push(GradientKnob { shape: i, end: KnobEnd::Start, at: s, start: s, finish: Some(e) });
                out.push(GradientKnob { shape: i, end: KnobEnd::End, at: e, start: s, finish: Some(e) });
            }
            GradientKind::Radial { start, .. } => {
                let s = at(start);
                out.push(GradientKnob { shape: i, end: KnobEnd::Start, at: s, start: s, finish: None });
            }
            GradientKind::Conic { .. } => {}
        }
    }
    out.retain(|k| k.at.x.is_finite() && k.at.y.is_finite());
    out
}

/// The parameters of `attributes.setGradientPosition` that put `knob` at `to`: a linear knob moves its own end and
/// keeps the other; the radial knob moves the start circle and the end circle with it.
pub fn gradient_params(glyph: &str, layer: &str, knob: &GradientKnob, to: Point) -> Value {
    let (start, end) = match (knob.end, knob.finish) {
        (KnobEnd::Start, Some(e)) => (to, Some(e)),
        (KnobEnd::End, _) => (knob.start, Some(to)),
        (KnobEnd::Start, None) => (to, None),
    };
    let mut params = json!({"glyph": glyph, "layer": layer, "shapes": [knob.shape], "start": [start.x, start.y]});
    if let (Some(e), Value::Object(o)) = (end, &mut params) {
        o.insert("end".into(), json!([e.x, e.y]));
    }
    params
}

/// The targets image commands take for the scene's edited side: `glyph`, `layer` and, on the background, `side`.
pub fn image_targets(cx: &Context<'_>) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("glyph".into(), json!(cx.scene.glyph));
    m.insert("layer".into(), json!(cx.scene.layer_id));
    if cx.scene.side == LayerSide::Background {
        m.insert("side".into(), json!("background"));
    }
    m
}

#[derive(Clone, Debug, PartialEq)]
enum Grab {
    Image(ImageDrag),
    Width(WidthDrag),
    Knob { knob: GradientKnob, glyph: String, layer: String },
}

/// A press on a handle, until the release.
#[derive(Clone, Debug, PartialEq)]
struct Pressed {
    grab: Grab,
    /// The press on screen, for the drag threshold.
    from: Point,
    /// The pointer went past the drag threshold and the interaction began.
    began: bool,
}

/// A compatibility line end being dragged.
#[derive(Clone, Debug, PartialEq)]
struct EndPress {
    end: CompatEnd,
    /// The press on screen.
    from: Point,
    moved: bool,
    /// The shape of the same layer whose end lies under the pointer.
    onto: Option<usize>,
}

/// A press on an Instructor badge.
#[derive(Clone, Debug, PartialEq)]
struct BadgePress {
    index: usize,
    from: Point,
    shift: bool,
    moved: bool,
}

/// Whether the image is selected, which instructions are, and the handle drag in progress.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Handles {
    image_selected: bool,
    /// The selected width point of a stroke.
    width: Option<Place>,
    pressed: Option<Pressed>,
    compat: Option<EndPress>,
    badge: Option<BadgePress>,
    /// The selected instructions of the edited layer.
    instructions: Vec<Picked>,
}

/// A selected instruction: its index in the layer's list, and the one it is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Picked {
    index: usize,
    id: ShapeId,
}

impl Handles {
    /// The edited side's image is selected (and nothing else is).
    pub fn image_selected(&self) -> bool {
        self.image_selected
    }

    /// Selects the image. [`Handles::sync`] drops it where the edited side has none that can be selected.
    pub fn select_image(&mut self) {
        self.image_selected = true;
        self.width = None;
    }

    /// The selected width point (nothing else is selected then).
    pub fn width_point(&self) -> Option<Place> {
        self.width
    }

    /// The selected instructions of the edited layer (the Instructor's selection), in the order they were picked.
    pub fn instructions(&self) -> Vec<usize> {
        self.instructions.iter().map(|one| one.index).collect()
    }

    /// A press on a handle, a compatibility line end or a badge waits for its release.
    pub fn busy(&self) -> bool {
        self.pressed.is_some() || self.compat.is_some() || self.badge.is_some()
    }

    /// Forgets the image and instruction selections and every drag, without actions: another glyph, layer or side is
    /// edited.
    pub fn reset(&mut self) {
        self.image_selected = false;
        self.width = None;
        self.pressed = None;
        self.compat = None;
        self.badge = None;
        self.instructions.clear();
    }

    /// Forgets the drag only: its interaction could not begin or ended elsewhere.
    pub fn drop_drag(&mut self) {
        self.pressed = None;
    }

    /// Ends a drag in progress: `Cancel` when its interaction began. A line end's or a badge's drag, which has no
    /// interaction, ends without a swap or a move.
    pub fn cancel(&mut self) -> Output {
        let quiet = self.compat.take().is_some() | self.badge.take().is_some();
        match self.pressed.take() {
            Some(p) if p.began => Output::with(Action::Cancel),
            Some(_) => Output::handled(),
            None if quiet => Output::handled(),
            None => Output::default(),
        }
    }

    /// Finds the selected instructions in the layer as it is now, and drops the image selection when it no longer
    /// applies: something else is selected, or the image is gone, hidden or locked.
    pub fn sync(&mut self, cx: &Context<'_>) {
        // One without an id is in no document, where nothing changes its index. Without the Instructor there are no badges.
        self.instructions.retain_mut(|one| {
            if let Some(badge) = cx.scene.tt_badges.iter().find(|badge| badge.id == one.id && !one.id.is_none()) {
                one.index = badge.index;
            }
            one.id.is_none() || cx.scene.layer.info.hints.iter().any(|hint| hint.id == one.id)
        });
        if self.image_selected && !(cx.selection.is_empty() && selectable(cx)) {
            self.image_selected = false;
        }
        if self.width.is_some_and(|place| !cx.selection.is_empty() || !width_drag::marks(&cx.scene.layer).iter().any(|mark| mark.place == place)) {
            self.width = None;
        }
    }

    /// A pointer event with tool `tool` current. `None` when no handle takes it; the toolbox gets it then. A press
    /// while a drag is still open (its release was lost) cancels that drag first; when no handle takes the press, the
    /// output carries only that `Cancel`, is not `handled`, and the toolbox gets the press after it.
    ///
    /// `busy` says the toolbox has a gesture running or an interaction is open: no handle takes a press then, unless the
    /// interaction is that of its own open drag.
    pub fn pointer(&mut self, cx: &Context<'_>, tool: &str, ev: &PointerEvent, busy: bool) -> Option<Output> {
        if let Some(out) = self.compat_pointer(cx, tool, ev, busy) {
            return Some(out);
        }
        if let Some(out) = self.badge_pointer(cx, ev) {
            return Some(out);
        }
        match ev.kind {
            PointerKind::Down => {
                // A press during someone else's gesture goes to the toolbox, which ends its own first.
                let others = busy && !self.pressed.as_ref().is_some_and(|p| p.began);
                let mut out = self.cancel();
                out.handled = false;
                let taken = if others { None } else { self.press_handle(cx, tool, ev) };
                let taken = taken.or_else(|| self.press_badge(cx, tool, ev, busy));
                if let Some(taken) = taken {
                    out.extend(taken);
                }
                (out.handled || !out.actions.is_empty()).then_some(out)
            }
            PointerKind::Drag if self.pressed.is_some() => Some(self.drag(cx, ev, false)),
            PointerKind::Up if self.pressed.is_some() => Some(self.drag(cx, ev, true)),
            _ => None,
        }
    }

    /// A key for the selected image: arrows move it by the font's increments, `Delete` or `Backspace` removes it.
    /// `None` when no image is selected, a drag runs (here or in the toolbox, `tool_busy`), or the key is another.
    ///
    /// Before that, `Escape` ends a compatibility line end's drag, and with the Instructor (`tool`) `Delete` or
    /// `Backspace` deletes the selected instructions.
    pub fn key(&mut self, cx: &Context<'_>, tool: &str, ev: &KeyEvent, tool_busy: bool) -> Option<Output> {
        if ev.pressed && ev.key == Key::Escape && self.compat.take().is_some() {
            return Some(Output::handled());
        }
        if let Some(out) = self.delete_instructions(cx, tool, ev, tool_busy) {
            return Some(out);
        }
        let m = ev.mods;
        if ev.pressed
            && self.pressed.is_none()
            && !tool_busy
            && matches!(ev.key, Key::Delete | Key::Backspace)
            && !(m.ctrl || m.shift || m.cmd)
            && let Some(place) = self.width.take()
        {
            return Some(Output::with(Action::Run { invocation: width_drag::removal(place, image_targets(cx), m.alt) }));
        }
        if !ev.pressed || self.pressed.is_some() || tool_busy || !self.image_selected || !selectable(cx) {
            return None;
        }
        let mut params = image_targets(cx);
        let id = match ev.key {
            Key::Left | Key::Right | Key::Up | Key::Down => {
                let [plain, big, huge] = cx.settings.increments;
                let step = if m.cmd {
                    huge
                } else if m.shift {
                    big
                } else {
                    plain
                };
                if !step.is_finite() {
                    return None;
                }
                let (dx, dy) = match ev.key {
                    Key::Left => (-step, 0.0),
                    Key::Right => (step, 0.0),
                    Key::Up => (0.0, step),
                    _ => (0.0, -step),
                };
                params.insert("dx".into(), json!(dx));
                params.insert("dy".into(), json!(dy));
                "selection.move"
            }
            Key::Delete | Key::Backspace if !(m.ctrl || m.alt || m.shift || m.cmd) => "edit.delete",
            _ => return None,
        };
        params.insert("image".into(), json!(true));
        Some(Output::with(Action::Run { invocation: Invocation::new(id, Value::Object(params)) }))
    }

    fn press_handle(&mut self, cx: &Context<'_>, tool: &str, ev: &PointerEvent) -> Option<Output> {
        self.width = None;
        self.press_knob(cx, tool, ev).or_else(|| self.press_width(cx, tool, ev)).or_else(|| self.press_image(cx, tool, ev))
    }

    fn press_width(&mut self, cx: &Context<'_>, tool: &str, ev: &PointerEvent) -> Option<Output> {
        if tool != "select" {
            return None;
        }
        let drag = WidthDrag::at(&cx.scene.layer, &cx.view, ev.pos, cx.settings.hit_tolerance, || image_targets(cx))?;
        self.width = Some(drag.place());
        self.image_selected = false;
        self.pressed = Some(Pressed { grab: Grab::Width(drag), from: cx.view.to_screen(ev.pos), began: false });
        Some(Output::with(Action::Select { selection: Selection::new() }))
    }

    fn press_knob(&mut self, cx: &Context<'_>, tool: &str, ev: &PointerEvent) -> Option<Output> {
        if tool != "select" {
            return None;
        }
        let knobs = gradient_knobs(&cx.scene.layer, &selected_paths(cx.selection), cx.scene.side);
        let tolerance = cx.settings.hit_tolerance.max(KNOB_RADIUS);
        let at = cx.view.to_screen(ev.pos);
        let knob = knobs
            .into_iter()
            .map(|k| ((cx.view.to_screen(k.at) - at).hypot(), k))
            .filter(|(d, _)| d.is_finite() && *d <= tolerance)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, k)| k)?;
        let grab = Grab::Knob { knob, glyph: cx.scene.glyph.clone(), layer: cx.scene.layer_id.clone() };
        self.pressed = Some(Pressed { grab, from: at, began: false });
        Some(Output::handled())
    }

    fn press_image(&mut self, cx: &Context<'_>, tool: &str, ev: &PointerEvent) -> Option<Output> {
        let Some(image) = cx.scene.image.as_ref() else {
            self.image_selected = false;
            return None;
        };
        let geom = &image.geom;
        let selected = self.image_selected && selectable(cx);
        let tolerance = cx.settings.hit_tolerance;
        match tool {
            "select" if image.shown && !geom.locked => {
                if selected
                    && cx.settings.bounding_box
                    && let Some(knob) = geom.knob_at(ev.pos, &cx.view, tolerance)
                {
                    let kind = if ev.mods.ctrl && ev.mods.alt { DragKind::Crop(knob) } else { DragKind::Knob(knob) };
                    self.start(cx, kind, ev.pos, geom.clone());
                    return Some(Output::handled());
                }
                // The layer's own objects lie above the image.
                if pick_test(cx.scene, &cx.view, ev.pos, tolerance, false).is_some() || !geom.contains(ev.pos) {
                    self.image_selected = false;
                    return None;
                }
                self.image_selected = true;
                self.start(cx, DragKind::Move, ev.pos, geom.clone());
                Some(Output::with(Action::Select { selection: Selection::new() }))
            }
            "rotate" | "scale" if selected && cx.selection.is_empty() => {
                let kind = if tool == "rotate" { DragKind::Rotate } else { DragKind::Scale };
                self.start(cx, kind, ev.pos, geom.clone());
                Some(Output::handled())
            }
            _ => None,
        }
    }

    fn start(&mut self, cx: &Context<'_>, kind: DragKind, pos: Point, geom: ImageGeom) {
        let mut drag = ImageDrag::new(kind, pos, geom, image_targets(cx));
        drag.reach = cx.view.units(cx.settings.drag_threshold);
        self.pressed = Some(Pressed { grab: Grab::Image(drag), from: cx.view.to_screen(pos), began: false });
    }

    /// A drag event, or the release when `up`: begins the interaction past the drag threshold, previews the command,
    /// and on the release commits it.
    fn drag(&mut self, cx: &Context<'_>, ev: &PointerEvent, up: bool) -> Output {
        let Some(mut p) = self.pressed.take() else { return Output::default() };
        let mut out = Output::handled();
        if !p.began {
            let moved = (cx.view.to_screen(ev.pos) - p.from).hypot();
            if moved.is_nan() || moved < cx.settings.drag_threshold {
                if !up {
                    self.pressed = Some(p);
                }
                return out;
            }
            let label = match &p.grab {
                Grab::Image(d) => d.label(),
                Grab::Width(_) => width_drag::LABEL,
                Grab::Knob { .. } => GRADIENT_LABEL,
            };
            out.push(Action::Begin { label: label.into() });
            p.began = true;
        }
        let step = match &p.grab {
            Grab::Image(d) => d.invocation(ev.pos, ev.mods),
            Grab::Width(d) => d.invocation(ev.pos, ev.mods),
            Grab::Knob { knob, glyph, layer } => Some(Invocation::new(GRADIENT_COMMAND, gradient_params(glyph, layer, knob, ev.pos))),
        };
        if let Some(invocation) = step {
            out.push(Action::Preview { invocation });
        }
        if up {
            out.push(Action::Commit);
        } else {
            self.pressed = Some(p);
        }
        out
    }
}

impl Handles {
    fn compat_pointer(&mut self, cx: &Context<'_>, tool: &str, ev: &PointerEvent, busy: bool) -> Option<Output> {
        if self.compat.is_some() {
            match ev.kind {
                PointerKind::Up => {
                    self.drag_end(cx, ev);
                    let press = self.compat.take()?;
                    let mut out = Output::handled();
                    if let Some(onto) = press.onto.filter(|_| press.moved) {
                        let swap = json!({"glyph": cx.scene.glyph, "layer": press.end.layer, "a": press.end.shape, "b": onto});
                        out.push(Action::Run { invocation: Invocation::new("glyph.swapShapes", swap) });
                    }
                    return Some(out);
                }
                PointerKind::Down => self.compat = None,
                PointerKind::Drag | PointerKind::Move | PointerKind::DoubleClick => {
                    self.drag_end(cx, ev);
                    return Some(Output::handled());
                }
            }
        }
        if ev.kind != PointerKind::Down || tool != "select" || busy {
            return None;
        }
        let at = cx.view.to_screen(ev.pos);
        let reach = COMPAT_END_RADIUS.max(cx.settings.hit_tolerance);
        let end = nearest_end(&cx.scene.compat_ends, &cx.view, at, reach, None)?.clone();
        self.compat = Some(EndPress { end, from: at, moved: false, onto: None });
        Some(Output::handled())
    }

    /// Moves a dragged line end to the pointer and finds the end it would swap with.
    fn drag_end(&mut self, cx: &Context<'_>, ev: &PointerEvent) {
        let Some(press) = self.compat.as_mut() else { return };
        if !(ev.pos.x.is_finite() && ev.pos.y.is_finite()) {
            return;
        }
        let at = cx.view.to_screen(ev.pos);
        press.moved |= (at - press.from).hypot() > cx.settings.drag_threshold;
        let found = nearest_end(&cx.scene.compat_ends, &cx.view, at, COMPAT_END_RADIUS * COMPAT_DROP_RADII, Some(&press.end.layer));
        // A script can change the shapes meanwhile: their numbers then stand for others.
        let there = cx.scene.compat_ends.iter().any(|end| (&end.layer, end.shape, end.at) == (&press.end.layer, press.end.shape, press.end.at));
        press.onto = found.map(|end| end.shape).filter(|shape| there && *shape != press.end.shape);
    }

    fn press_badge(&mut self, cx: &Context<'_>, tool: &str, ev: &PointerEvent, busy: bool) -> Option<Output> {
        if tool != INSTRUCTOR || busy || cx.scene.side != LayerSide::Foreground {
            return None;
        }
        let at = cx.view.to_screen(ev.pos);
        let horizontal = cx.settings.tt_direction == TtDirection::Horizontal;
        let reach = TT_BADGE_RADIUS + cx.settings.hit_tolerance * 0.5;
        // The topmost badge of the current direction: the last drawn.
        let badge = cx.scene.tt_badges.iter().rev().find(|b| b.horizontal == horizontal && (b.screen_at(&cx.view) - at).hypot() <= reach)?;
        self.badge = Some(BadgePress { index: badge.index, from: at, shift: ev.mods.shift, moved: false });
        Some(Output::handled())
    }

    /// The events after a press on a badge, until the release: a click selects the instruction, a drop on a node or
    /// handle moves it there.
    fn badge_pointer(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Option<Output> {
        let press = self.badge.as_mut()?;
        let at = cx.view.to_screen(ev.pos);
        match ev.kind {
            PointerKind::Drag | PointerKind::Move => {
                press.moved |= (at - press.from).hypot() > cx.settings.drag_threshold;
                Some(Output::handled())
            }
            PointerKind::DoubleClick => Some(Output::handled()),
            PointerKind::Down => {
                self.badge = None;
                None
            }
            PointerKind::Up => {
                let press = self.badge.take()?;
                let mut out = Output::handled();
                if !press.moved {
                    let id = cx.scene.tt_badges.iter().find(|b| b.index == press.index).map(|b| b.id).unwrap_or_default();
                    let picked = Picked { index: press.index, id };
                    if press.shift {
                        if let Some(i) = self.instructions.iter().position(|one| one.index == press.index) {
                            self.instructions.remove(i);
                        } else {
                            self.instructions.push(picked);
                        }
                    } else {
                        self.instructions = vec![picked];
                    }
                    return Some(out);
                }
                let Some(node) = drop_point(cx, at) else { return Some(out) };
                let own = cx.scene.tt_badges.iter().find(|b| b.index == press.index).and_then(|b| b.target_node);
                if own != Some(node) {
                    let params = json!({"glyph": cx.scene.glyph, "layer": cx.scene.layer_id, "instruction": press.index, "point": [node.0, node.1]});
                    out.push(Action::Run { invocation: Invocation::new("hint.tt.moveInstruction", params) });
                }
                Some(out)
            }
        }
    }

    fn delete_instructions(&mut self, cx: &Context<'_>, tool: &str, ev: &KeyEvent, tool_busy: bool) -> Option<Output> {
        let m = ev.mods;
        if !ev.pressed || !matches!(ev.key, Key::Delete | Key::Backspace) || m.shift || m.alt || m.cmd || m.ctrl || tool_busy {
            return None;
        }
        if tool != INSTRUCTOR || cx.scene.side != LayerSide::Foreground {
            return None;
        }
        let selected: Vec<usize> =
            self.instructions.iter().map(|one| one.index).filter(|&i| cx.scene.tt_badges.iter().any(|b| b.index == i)).collect();
        if selected.is_empty() {
            return None;
        }
        self.instructions.clear();
        let params = json!({"glyph": cx.scene.glyph, "layer": cx.scene.layer_id, "instructions": selected});
        Some(Output::with(Action::Run { invocation: Invocation::new("hint.tt.deleteInstructions", params) }))
    }
}

/// The end nearest to `at` (screen points) within `reach`, on layer `only` when given.
fn nearest_end<'e>(ends: &'e [CompatEnd], view: &View, at: Point, reach: f64, only: Option<&str>) -> Option<&'e CompatEnd> {
    ends.iter()
        .filter(|end| only.is_none_or(|layer| end.layer == layer))
        .map(|end| ((view.to_screen(end.at) - at).hypot(), end))
        .filter(|(d, _)| d.is_finite() && *d <= reach)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, end)| end)
}

/// The node or handle of the edited layer nearest to `at` (screen points) within the hit tolerance, as `[path, node]`
/// with paths counted without the components.
fn drop_point(cx: &Context<'_>, at: Point) -> Option<(usize, usize)> {
    let paths = cx.scene.layer.shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None });
    let mut best: Option<(f64, (usize, usize))> = None;
    for (p, path) in paths.enumerate() {
        for (n, node) in path.nodes.iter().enumerate() {
            let d = (cx.view.to_screen(Point::new(node.x, node.y)) - at).hypot();
            if d.is_finite() && d <= cx.settings.hit_tolerance && best.is_none_or(|(b, _)| d < b) {
                best = Some((d, (p, n)));
            }
        }
    }
    best.map(|(_, node)| node)
}

/// Whether the scene's image can be selected: there is one, it is shown and it is not locked.
fn selectable(cx: &Context<'_>) -> bool {
    cx.scene.image.as_ref().is_some_and(|i| i.shown && !i.geom.locked)
}
