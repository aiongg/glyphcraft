//! Handles the pointer reaches before the active tool: the edited side's placed image and the gradient knobs of
//! selected full-colour paths. The window's canvas and the headless driver both hand events here first and give the
//! toolbox only what [`Handles`] does not take. Rows `image.directManipulation`, `image.lockedNotSelectable` and
//! `color.fullColor.gradientCanvasKnobs`.
//!
//! | Gesture | Result |
//! |---|---|
//! | Select tool press on a gradient knob (nearest within the hit tolerance, at least the knob's radius) | drags it: `attributes.setGradientPosition` on that path, one interaction |
//! | Select tool press on the image where no node, segment, anchor, component or guide lies | selects the image and nothing else; a drag moves it (`image.setTransform`) |
//! | Select tool press on a knob of the selected image, Show Bounding Box on | scales it about the opposite knob; with `Ctrl+Alt`, crops it (`image.setCrop`) |
//! | Rotate or Scale tool drag with the image selected and nothing else | turns or scales the image |
//! | arrow keys with the image selected | `selection.move` with `image: true` by the font's increments (plain, `Shift`, `Cmd`) |
//! | `Delete` or `Backspace` with the image selected | `edit.delete` with `image: true` |
//!
//! A locked image, or one that is not shown, takes nothing. Every drag starts after the drag threshold and ends as one
//! undo step; the geometry is [`crate::image`]'s.

use glyphcraft_geom::{Point, Shape as _};
use glyphcraft_model::{GradientKind, Layer, LayerSide, Shape};
use serde_json::{Map, Value, json};

use crate::event::{Key, KeyEvent, PointerEvent, PointerKind};
use crate::hit::hit_test;
use crate::image::{DragKind, ImageDrag, ImageGeom};
use crate::output::{Action, Invocation, Output};
use crate::selection::Selection;
use crate::tool::Context;

/// The undo label of a gradient knob drag.
pub const GRADIENT_LABEL: &str = "Set Gradient Position";
/// The command a gradient knob drag runs.
pub const GRADIENT_COMMAND: &str = "attributes.setGradientPosition";
/// A gradient knob's radius in screen points: a press this near takes it even when the hit tolerance is smaller.
pub const KNOB_RADIUS: f64 = 5.0;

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

/// Whether the image is selected and the handle drag in progress.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Handles {
    image_selected: bool,
    pressed: Option<Pressed>,
}

impl Handles {
    /// The edited side's image is selected (and nothing else is).
    pub fn image_selected(&self) -> bool {
        self.image_selected
    }

    /// A handle drag is in progress.
    pub fn busy(&self) -> bool {
        self.pressed.is_some()
    }

    /// Forgets the image selection and the drag, without actions: another glyph, layer or side is edited, or the
    /// interaction ended elsewhere.
    pub fn reset(&mut self) {
        self.image_selected = false;
        self.pressed = None;
    }

    /// Forgets the drag only: its interaction could not begin or ended elsewhere.
    pub fn drop_drag(&mut self) {
        self.pressed = None;
    }

    /// Ends a drag in progress: `Cancel` when its interaction began.
    pub fn cancel(&mut self) -> Output {
        match self.pressed.take() {
            Some(p) if p.began => Output::with(Action::Cancel),
            Some(_) => Output::handled(),
            None => Output::default(),
        }
    }

    /// Drops the image selection when it no longer applies: something else is selected, or the image is gone,
    /// hidden or locked.
    pub fn sync(&mut self, cx: &Context<'_>) {
        if self.image_selected && !(cx.selection.is_empty() && selectable(cx)) {
            self.image_selected = false;
        }
    }

    /// A pointer event with tool `tool` current. `None` when no handle takes it; the toolbox gets it then. A press
    /// while a drag is still open (its release was lost) cancels that drag first; when no handle takes the press, the
    /// output carries only that `Cancel`, is not `handled`, and the toolbox gets the press after it.
    pub fn pointer(&mut self, cx: &Context<'_>, tool: &str, ev: &PointerEvent) -> Option<Output> {
        match ev.kind {
            PointerKind::Down => {
                let mut out = self.cancel();
                out.handled = false;
                if let Some(taken) = self.press_knob(cx, tool, ev).or_else(|| self.press_image(cx, tool, ev)) {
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
    pub fn key(&mut self, cx: &Context<'_>, ev: &KeyEvent, tool_busy: bool) -> Option<Output> {
        if !ev.pressed || self.pressed.is_some() || tool_busy || !self.image_selected || !selectable(cx) {
            return None;
        }
        let mut params = image_targets(cx);
        let m = ev.mods;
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
                if hit_test(cx.scene, &cx.view, ev.pos, tolerance).is_some() || !geom.contains(ev.pos) {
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
        let drag = ImageDrag::new(kind, pos, geom, image_targets(cx));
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
                Grab::Knob { .. } => GRADIENT_LABEL,
            };
            out.push(Action::Begin { label: label.into() });
            p.began = true;
        }
        let step = match &p.grab {
            Grab::Image(d) => d.invocation(ev.pos, ev.mods),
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

/// Whether the scene's image can be selected: there is one, it is shown and it is not locked.
fn selectable(cx: &Context<'_>) -> bool {
    cx.scene.image.as_ref().is_some_and(|i| i.shown && !i.geom.locked)
}
