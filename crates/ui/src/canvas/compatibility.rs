//! The Master Compatibility view's paint layer (`view.showMasterCompatibility`, rows `editView.masterCompatibility`,
//! `masterCompatibility.*`). It paints `app::models::compatibility`, projected in the edited layer's font units.
//!
//! | Item | Drawn as |
//! |---|---|
//! | each shape of each layer | a wide stroke in the tint of its index; a component also has a checkered fill |
//! | each path segment | green (matches), yellow (turns more than the warning angle) or red (no match) |
//! | start nodes, component centres | a line across the layers of a group |
//! | anchors | a dashed line across the layers of a group |
//! | the selected nodes | a line to the same nodes of the group's other layers |
//! | the ends of shape lines on the layers beside the edited one | dots; a ring around the one under the pointer |
//! | a component base or anchor name the group disagrees on | written in red at its point |
//! | the edited layer's shapes | their number, counted from 1, beside the start node or centre |
//!
//! A line end dragged onto the end of another shape's line on the same layer swaps the two shapes there
//! (`glyph.swapShapes`); the press goes to the view before the tool ([`pointer`]), while the Select or the Text tool is
//! the active one. Another glyph, layer or document and an edit end the drag.

use egui::{Align2, FontId, Pos2, Shape, Stroke, Vec2};
use glyphcraft_geom::Point;
use glyphcraft_tools::{Key, KeyEvent, PointerEvent, PointerKind};
use serde_json::json;

use super::camera::Camera;
use super::layers::PaintCx;
use super::paint::checker::{MAX_FRAME_WORK, checker};
use super::paint::{flatten, screen};
use super::tokens::CompatTokens;
use super::tools::tokens::ToolTokens;
use crate::app::models::compatibility::{CompatibilityModel, EndDrag, LinkEnd, LinkKind, SegmentState};
use crate::app::{GlyphCraftApp, Msg};

/// A drop swaps with the shape whose line end lies within this many end radii.
const DROP_RADII: f32 = 3.0;

/// The draggable line end nearest to `at` (screen points) within `reach`, on layer `only` when given.
fn end_at<'a>(model: &'a CompatibilityModel, camera: &Camera, at: Pos2, reach: f32, only: Option<usize>) -> Option<&'a LinkEnd> {
    let ends = model.links.iter().flat_map(|link| link.ends.iter().filter(move |end| model.draggable(link, end)));
    ends.filter(|end| only.is_none_or(|placed| end.placed == placed))
        .map(|end| (camera.to_screen(Point::new(end.at[0], end.at[1])).distance(at), end))
        .filter(|(d, _)| *d <= reach)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, end)| end)
}

/// How near a press must be to a line end.
fn end_reach(t: &CompatTokens) -> f32 {
    t.end_radius.max(ToolTokens::standard().hit_tolerance)
}

/// The document the window edits and its revision.
fn document(app: &GlyphCraftApp) -> Option<(u64, u64)> {
    app.session.active().map(|d| (d.id, d.revision))
}

fn edited_glyph(app: &GlyphCraftApp) -> Option<&str> {
    super::tools::edited_glyph(app.session.font().ok()?, &app.view)
}

/// Whether the glyph and the state of the document `drag` began in are still the edited ones.
fn still_there(app: &GlyphCraftApp, drag: &EndDrag) -> bool {
    document(app) == drag.document && edited_glyph(app) == Some(drag.glyph.as_str())
}

/// With the tools' own (`tools::apply::sync`): a line end's drag ends when what it would change is no longer there.
pub fn sync(app: &mut GlyphCraftApp) {
    if app.compat_press.as_ref().is_some_and(|drag| !still_there(app, drag)) {
        app.compat_press = None;
    }
}

/// Forgets the last pointer position once the mouse has left the canvas. A position the control channel sent stays, as
/// the window never saw that pointer come.
fn forget_pointer(app: &mut GlyphCraftApp) {
    let Some(ctx) = &app.window else { return };
    let hovered = ctx.input(|i| i.pointer.hover_pos()).is_some_and(|at| app.view.canvas.rect.contains(at));
    let left = std::mem::replace(&mut app.compat_hovered, hovered) && !hovered;
    if left && app.compat_pointer.take().is_some() {
        ctx.request_repaint();
    }
}

/// After the projections: the dragged line end and the difference under the pointer.
pub fn refresh(app: &mut GlyphCraftApp) {
    forget_pointer(app);
    if app.models.compatibility.layers.is_empty() {
        app.compat_pointer = None;
        app.compat_press = None;
    }
    let reach = f64::from(ToolTokens::standard().hit_tolerance) / super::tools::apply::camera(app).scale();
    let drag = app.compat_press.as_ref();
    crate::app::models::compatibility::project_pointer(&mut app.models.compatibility, app.compat_pointer, reach, drag);
}

/// Escape ends a line end's drag without a swap.
pub fn key(app: &mut GlyphCraftApp, ev: &KeyEvent) -> Option<Vec<String>> {
    let ends = ev.pressed && ev.key == Key::Escape && app.compat_press.is_some();
    if ends {
        app.compat_press = None;
    }
    ends.then(Vec::new)
}

/// What a pointer event does here before the tools see it: a press on a line end and what follows until the
/// release. Returns the errors; `None` when the event is the tools'.
pub fn pointer(app: &mut GlyphCraftApp, ev: &PointerEvent) -> Option<Vec<String>> {
    if !app.models.compatibility.layers.is_empty() && ev.pos.x.is_finite() && ev.pos.y.is_finite() {
        app.compat_pointer = Some(ev.pos);
    }
    if app.compat_press.is_some() {
        return match ev.kind {
            PointerKind::Up => Some(drop_end(app, ev)),
            PointerKind::Down => {
                app.compat_press = None;
                down(app, ev)
            }
            PointerKind::Drag | PointerKind::Move | PointerKind::DoubleClick => {
                drag_end(app, ev);
                Some(Vec::new())
            }
        };
    }
    match ev.kind {
        PointerKind::Down => down(app, ev),
        // What is left of a press taken here: after a drag that ended early, and a double click, whose position is from
        // before the click (which may have changed the edited glyph and the tools' coordinates).
        PointerKind::Drag | PointerKind::Up | PointerKind::DoubleClick if app.compat_taken => Some(Vec::new()),
        _ => None,
    }
}

fn down(app: &mut GlyphCraftApp, ev: &PointerEvent) -> Option<Vec<String>> {
    let taken = pressed(app, ev);
    app.compat_taken = taken.is_some();
    taken
}

/// Under the other tools a press near an end is the tool's: it draws, pans or zooms there.
fn pressed(app: &mut GlyphCraftApp, ev: &PointerEvent) -> Option<Vec<String>> {
    let pointing = super::text::text_mode(&app.view) || app.tools.toolbox.active_id() == "select";
    if !pointing || app.tools.toolbox.busy() || app.session.interaction().is_some() {
        return None;
    }
    let camera = super::tools::apply::camera(app);
    let at = camera.to_screen(ev.pos);
    let (model, t) = (&app.models.compatibility, &app.models.canvas_tokens.compat);
    let Some(&LinkEnd { placed, shape: Some(shape), .. }) = end_at(model, &camera, at, end_reach(t), None) else { return None };
    let layer = model.layers.get(placed)?.layer.clone();
    let here = [ev.pos.x, ev.pos.y];
    let glyph = edited_glyph(app)?.to_string();
    let press = EndDrag { document: document(app), glyph, layer, placed, shape, from: here, at: here, moved: false, onto: None };
    app.compat_press = Some(press);
    Some(Vec::new())
}

/// Moves a dragged line end to the pointer and finds the end it would swap with.
fn drag_end(app: &mut GlyphCraftApp, ev: &PointerEvent) {
    let camera = super::tools::apply::camera(app);
    let Some(drag) = app.compat_press.as_mut() else { return };
    if !(ev.pos.x.is_finite() && ev.pos.y.is_finite()) {
        return;
    }
    let at = camera.to_screen(ev.pos);
    let from = camera.to_screen(Point::new(drag.from[0], drag.from[1]));
    drag.at = [ev.pos.x, ev.pos.y];
    drag.moved |= at.distance(from) > ToolTokens::standard().drag_threshold;
    let reach = app.models.canvas_tokens.compat.end_radius * DROP_RADII;
    let model = &app.models.compatibility;
    // The view is projected again when a layer is hidden or shown.
    let same = model.layers.get(drag.placed).is_some_and(|l| l.layer == drag.layer);
    let found = end_at(model, &camera, at, reach, Some(drag.placed)).filter(|_| same).and_then(|end| end.shape);
    drag.onto = found.filter(|shape| *shape != drag.shape);
}

/// A dragged line end released: on another shape's end the two shapes of that layer swap, one undo step.
fn drop_end(app: &mut GlyphCraftApp, ev: &PointerEvent) -> Vec<String> {
    drag_end(app, ev);
    let Some(drag) = app.compat_press.take() else { return Vec::new() };
    let Some(onto) = drag.onto.filter(|_| drag.moved) else { return Vec::new() };
    // The glyph may have changed since the tools were last synced, by a message of the same pass.
    if !still_there(app, &drag) {
        return Vec::new();
    }
    // It repairs the order of this one layer.
    let swap = json!({"glyph": drag.glyph, "layer": drag.layer, "a": drag.shape, "b": onto, "matchLayers": false});
    app.apply_msg(Msg::run("glyph.swapShapes", swap)).err().into_iter().collect()
}

pub fn paint(cx: &PaintCx<'_>) {
    cx.painter.extend(shapes(cx));
}

/// The view's shapes, none while it is off; the labels are painted at once.
pub fn shapes(cx: &PaintCx<'_>) -> Vec<Shape> {
    let model = &**cx.compatibility;
    if !cx.display.master_compatibility || model.layers.is_empty() {
        return Vec::new();
    }
    let t = &cx.tokens.compat;
    let affine = cx.camera.affine();
    let font = FontId::proportional(t.label_size);
    let mut out = Vec::new();
    let mut checker_work = MAX_FRAME_WORK;
    for layer in &model.layers {
        for shape in &layer.shapes {
            let stroke = Stroke::new(t.tint_width, t.tint(shape.index, false));
            let contours = flatten(&shape.outline, affine);
            if shape.component
                && let Some(mesh) = checker(&contours, cx.rect, t.checker, t.tint(shape.index, false), &mut checker_work)
            {
                out.push(Shape::mesh(mesh));
            }
            out.extend(contours.into_iter().map(|contour| Shape::line(contour, stroke)));
            if let Some(at) = shape.label.and_then(|p| screen(cx, p)) {
                let gap = Vec2::new(t.label_gap, -t.label_gap);
                let number = shape.index.saturating_add(1).to_string();
                cx.painter.text(at + gap, Align2::LEFT_BOTTOM, number, font.clone(), t.tint(shape.index, true));
            }
        }
        for segment in &layer.segments {
            let colour = match segment.state {
                SegmentState::Compatible => t.ok,
                SegmentState::Turns => t.warn,
                SegmentState::Incompatible => t.bad,
            };
            out.extend(flatten(&segment.path, affine).into_iter().map(|line| Shape::line(line, Stroke::new(t.segment_width, colour))));
        }
    }
    let line = Stroke::new(t.line_width, t.line);
    for link in model.links.iter().chain(&model.probe) {
        let points: Vec<_> = link.ends.iter().filter_map(|end| screen(cx, end.at)).collect();
        if link.kind == LinkKind::Node {
            out.extend(points.iter().map(|p| Shape::circle_filled(*p, t.end_radius, t.probe)));
        }
        if points.len() >= 2 {
            match link.kind {
                LinkKind::Anchor => out.extend(Shape::dashed_line(&points, line, t.dash, t.dash_gap)),
                LinkKind::Start | LinkKind::Centre => out.push(Shape::line(points, line)),
                LinkKind::Node => out.push(Shape::line(points, Stroke::new(t.line_width, t.probe))),
            }
        }
        let ends = link.ends.iter().filter(|end| model.draggable(link, end)).filter_map(|end| screen(cx, end.at));
        out.extend(ends.map(|p| Shape::circle_filled(p, t.end_radius, t.line)));
        for (at, name) in &link.mismatches {
            if let Some(at) = screen(cx, *at) {
                cx.painter.text(at - Vec2::new(0.0, t.label_gap), Align2::CENTER_BOTTOM, name, font.clone(), t.bad);
            }
        }
    }
    match &model.drag {
        Some(drag) => dragged(cx, model, drag, &mut out),
        None => {
            let pointer = cx.painter.ctx().input(|i| i.pointer.hover_pos()).filter(|at| cx.rect.contains(*at));
            let end = pointer.and_then(|at| end_at(model, &cx.camera, at, end_reach(t), None));
            ring(cx, end, &mut out);
        }
    }
    out
}

/// A ring around a line end.
fn ring(cx: &PaintCx<'_>, end: Option<&LinkEnd>, out: &mut Vec<Shape>) {
    let t = &cx.tokens.compat;
    if let Some(at) = end.and_then(|end| screen(cx, end.at)) {
        out.push(Shape::circle_stroke(at, t.end_ring_radius, Stroke::new(t.segment_width, t.probe)));
    }
}

/// The dragged end: its line's neighbours joined to the pointer, and the end a release would swap with.
fn dragged(cx: &PaintCx<'_>, model: &CompatibilityModel, drag: &EndDrag, out: &mut Vec<Shape>) {
    let t = &cx.tokens.compat;
    let Some(at) = screen(cx, drag.at) else { return };
    let of = |shape: usize| {
        let has = move |end: &LinkEnd| end.placed == drag.placed && end.shape == Some(shape);
        model.links.iter().find_map(|link| link.ends.iter().position(has).map(|i| (link, i)))
    };
    if let Some((link, i)) = of(drag.shape) {
        for k in [i.checked_sub(1), i.checked_add(1)].into_iter().flatten() {
            if let Some(beside) = link.ends.get(k).and_then(|end| screen(cx, end.at)) {
                out.extend(Shape::dashed_line(&[beside, at], Stroke::new(t.segment_width, t.probe), t.dash, t.dash_gap));
            }
        }
    }
    out.push(Shape::circle_filled(at, t.end_radius, t.probe));
    let onto = drag.onto.and_then(of).and_then(|(link, i)| link.ends.get(i));
    ring(cx, onto, out);
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use craft::ui::runtime::commands::CommandRef;
    use egui::epaint::ColorMode;
    use egui::{LayerId, Painter, Pos2, Rect, Shape};
    use glyphcraft_engine::Session;
    use glyphcraft_tools::{Key, KeyEvent, Modifiers, PointerEvent, PointerKind};
    use serde_json::json;

    use super::super::camera::Camera;
    use super::super::layers::PaintCx;
    use super::super::paint::CanvasWords;
    use crate::app::models::compatibility::SegmentState;
    use crate::app::{APP, GlyphCraftApp, Msg, ViewMsg};
    use crate::canvas::tools::ToolInput;

    const RECT: Rect = Rect { min: Pos2::ZERO, max: Pos2 { x: 1280.0, y: 800.0 } };

    fn strokes(shapes: &[Shape], color: egui::Color32) -> usize {
        shapes.iter().filter(|s| matches!(s, Shape::Path(p) if p.stroke.color == ColorMode::Solid(color))).count()
    }

    /// Two masters of `n`; the second master's square has one node more, so its segments do not match from there.
    #[test]
    fn show_master_compatibility_places_every_master_and_colours_the_segments() {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        let run = |app: &mut GlyphCraftApp, id: &str, params: serde_json::Value| app.session.execute(id, &params).unwrap();
        run(&mut app, "font.master.add", json!({}));
        run(&mut app, "glyph.newGlyph", json!({"name": "n.test"}));
        let font = app.session.font().unwrap();
        let (m0, m1) = (font.masters[0].id.clone(), font.masters[1].id.clone());
        run(&mut app, "path.addRectangle", json!({"glyph": "n.test", "layer": m0, "x": 100, "y": 0, "width": 200, "height": 500}));
        run(&mut app, "path.addRectangle", json!({"glyph": "n.test", "layer": m1, "x": 100, "y": 0, "width": 300, "height": 500}));
        run(&mut app, "anchor.add", json!({"glyph": "n.test", "layer": m0, "name": "top", "x": 200, "y": 600}));
        app.sent.push(Msg::View(ViewMsg::SelectGlyph("n.test".into())));
        app.drain();
        assert!(app.models.compatibility.layers.is_empty(), "the view starts off");

        app.sent.push(Msg::Shell(CommandRef::with_params("view.showMasterCompatibility", json!({}))));
        app.drain();
        let model = app.models.compatibility.clone();
        assert_eq!(model.layers.len(), 2, "both masters are placed");
        assert!(model.layers[0].current && !model.layers[1].current);
        let states: Vec<SegmentState> = model.layers.iter().flat_map(|l| l.segments.iter().map(|s| s.state)).collect();
        assert_eq!(states.len(), 8, "four segments per square");
        assert!(states.iter().all(|s| *s == SegmentState::Compatible), "two rectangles match: {states:?}");
        assert_eq!(model.links.len(), 2, "one start-node line and one anchor line");
        assert_eq!(model.links[1].mismatches.len(), 1, "the anchor only one master has is named");

        // The labels need the fonts, which a context has after its first pass.
        let ctx = egui::Context::default();
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        let painter = Painter::new(ctx, LayerId::background(), RECT);
        let mut view = app.view.canvas;
        view.rect = RECT;
        let words = CanvasWords::default();
        let overlay_words = crate::canvas::overlays::OverlayWords::default();
        let cx = PaintCx {
            painter: &painter,
            rect: RECT,
            camera: Camera::new(view, app.models.canvas.glyph.as_ref().map_or(0.0, |g| g.ascender)),
            model: &app.models.canvas,
            tokens: &app.models.canvas_tokens,
            display: app.view.display,
            edit_background: false,
            words: &words,
            tools: &app.tools.view,
            text: &app.models.text,
            overlays: crate::canvas::overlays::Painted { data: &app.overlays.data, words: &overlay_words },
            hinting: crate::canvas::hinting::HintPaint { model: &app.models.hint_canvas, view: &app.view.hinting, tokens: &app.models.hint_tokens },
            compatibility: &app.models.compatibility,
        };
        let shapes = super::shapes(&cx);
        assert_eq!(strokes(&shapes, cx.tokens.compat.ok), 8, "every segment green");

        app.sent.push(Msg::Shell(CommandRef::with_params("view.showMasterCompatibility", json!({"on": false}))));
        app.drain();
        assert!(app.models.compatibility.layers.is_empty(), "off again");
    }

    fn pointer(app: &mut GlyphCraftApp, kind: PointerKind, at: [f64; 2]) {
        let pos = glyphcraft_geom::Point::new(at[0], at[1]);
        app.sent.push(Msg::Tool(ToolInput::Pointer(PointerEvent { kind, pos, mods: Modifiers::NONE })));
        app.drain();
        assert!(app.status.is_empty(), "{}", app.status);
    }

    /// The left edges of the paths of a layer of `n.test`, in order.
    fn lefts(app: &GlyphCraftApp, layer: &str) -> Vec<f64> {
        lefts_of(app, "n.test", layer)
    }

    fn lefts_of(app: &GlyphCraftApp, glyph: &str, layer: &str) -> Vec<f64> {
        let glyph = app.session.font().unwrap().glyph(glyph).unwrap();
        let shapes = &glyph.layers.iter().find(|l| l.id == layer).unwrap().shapes;
        let left = |s: &glyphcraft_engine::model::Shape| match s {
            glyphcraft_engine::model::Shape::Path(p) => p.nodes.iter().map(|n| n.x).fold(f64::INFINITY, f64::min),
            _ => f64::NAN,
        };
        shapes.iter().map(left).collect()
    }

    fn run(app: &mut GlyphCraftApp, id: &str, params: serde_json::Value) {
        app.session.execute(id, &params).unwrap();
    }

    /// The Master Compatibility view of `n.test` and the ids of its two masters: two squares a master, the second master's
    /// in the other order.
    fn crossed() -> (GlyphCraftApp, String, String) {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        run(&mut app, "font.master.add", json!({}));
        run(&mut app, "glyph.newGlyph", json!({"name": "n.test"}));
        let font = app.session.font().unwrap();
        let (m0, m1) = (font.masters[0].id.clone(), font.masters[1].id.clone());
        for (layer, xs) in [(&m0, [0, 400]), (&m1, [400, 0])] {
            for x in xs {
                run(&mut app, "path.addRectangle", json!({"glyph": "n.test", "layer": layer, "x": x, "y": 0, "width": 100, "height": 100}));
            }
        }
        app.sent.push(Msg::View(ViewMsg::SelectGlyph("n.test".into())));
        app.sent.push(Msg::Shell(CommandRef::with_params("view.showMasterCompatibility", json!({"on": true}))));
        app.view.canvas.rect = RECT;
        app.view.canvas.zoom = 0.5;
        app.drain();
        (app, m0, m1)
    }

    /// Dragging one line end onto the other swaps the shapes there, in one undo step. A press elsewhere reaches the tool,
    /// and the probe follows the selection.
    #[test]
    fn dragging_a_line_end_onto_another_swaps_the_shapes_of_that_layer() {
        let (mut app, m0, m1) = crossed();
        let model = app.models.compatibility.clone();
        assert_eq!(model.links.len(), 2, "a line per shape");
        // The lines cross: the first shape's end lies right of the second's on the other master only.
        let x = |link: usize, end: usize| model.links[link].ends[end].at[0];
        assert!(x(0, 0) < x(1, 0) && x(0, 1) > x(1, 1));

        let (from, to) = (model.links[0].ends[1].at, model.links[1].ends[1].at);
        pointer(&mut app, PointerKind::Down, from);
        pointer(&mut app, PointerKind::Drag, [(from[0] + to[0]) / 2.0, from[1]]);
        assert!(app.models.compatibility.drag.as_ref().is_some_and(|d| d.onto.is_none()), "between the ends nothing would swap");
        pointer(&mut app, PointerKind::Drag, to);
        assert_eq!(app.models.compatibility.drag.as_ref().and_then(|d| d.onto), Some(1));
        pointer(&mut app, PointerKind::Up, to);
        assert_eq!((lefts(&app, &m0), lefts(&app, &m1)), (vec![0.0, 400.0], vec![0.0, 400.0]), "the other master only");
        let x = |app: &GlyphCraftApp, link: usize, end: usize| app.models.compatibility.links[link].ends[end].at[0];
        assert!(x(&app, 0, 1) < x(&app, 1, 1), "the crossing is gone");
        app.sent.push(Msg::run("edit.undo", json!({})));
        app.drain();
        assert_eq!(lefts(&app, &m1), [400.0, 0.0], "one undo step");

        // A press on the edited layer's own end, and a drop on nothing, swap nothing.
        let own = model.links[0].ends[0].at;
        pointer(&mut app, PointerKind::Down, own);
        assert!(app.compat_press.is_none(), "the edited layer's ends are the tool's");
        pointer(&mut app, PointerKind::Up, own);
        pointer(&mut app, PointerKind::Down, from);
        pointer(&mut app, PointerKind::Up, [from[0], from[1] + 300.0]);
        assert_eq!(lefts(&app, &m1), [400.0, 0.0]);

        app.tools.selection = glyphcraft_tools::Selection::new();
        app.tools.selection.points.insert((0, 0));
        app.drain();
        let probe = app.models.compatibility.probe.clone();
        assert_eq!((probe.len(), probe[0].ends.len()), (1, 2), "the selected node's line");
        app.tools.selection = glyphcraft_tools::Selection::new();
        app.drain();
        assert!(app.models.compatibility.probe.is_empty());
    }

    /// A line end's drag is of the glyph and the state of the document it began in: a change of either ends it, also one
    /// of the same pass as the release. Escape ends it, and what is left of the press never reaches the tool.
    #[test]
    fn a_line_end_drag_ends_with_what_it_would_change() {
        let (mut app, m0, m1) = crossed();
        run(&mut app, "glyph.newGlyph", json!({"name": "m.test"}));
        for layer in [&m0, &m1] {
            for x in [0, 400] {
                run(&mut app, "path.addRectangle", json!({"glyph": "m.test", "layer": layer, "x": x, "y": 0, "width": 100, "height": 100}));
            }
        }
        let ends = |app: &GlyphCraftApp| [0, 1].map(|link| app.models.compatibility.links[link].ends[1].at);
        let event = |kind, at: [f64; 2]| PointerEvent { kind, pos: glyphcraft_geom::Point::new(at[0], at[1]), mods: Modifiers::NONE };
        let select = |app: &mut GlyphCraftApp, glyph: &str| app.sent.push(Msg::View(ViewMsg::SelectGlyph(glyph.into())));
        let drag = |app: &mut GlyphCraftApp| {
            let [from, to] = ends(app);
            pointer(app, PointerKind::Down, from);
            pointer(app, PointerKind::Drag, to);
            assert_eq!(app.models.compatibility.drag.as_ref().and_then(|d| d.onto), Some(1));
            to
        };
        let unchanged = |app: &GlyphCraftApp| {
            assert!(app.compat_press.is_none());
            assert_eq!((lefts(app, &m1), lefts_of(app, "m.test", &m1)), (vec![400.0, 0.0], vec![0.0, 400.0]));
        };

        select(&mut app, "n.test");
        app.drain();
        let to = drag(&mut app);
        select(&mut app, "m.test");
        pointer(&mut app, PointerKind::Up, to);
        unchanged(&app);

        select(&mut app, "n.test");
        app.drain();
        let to = drag(&mut app);
        select(&mut app, "m.test");
        app.drain();
        unchanged(&app);
        pointer(&mut app, PointerKind::Up, to);
        unchanged(&app);

        select(&mut app, "n.test");
        app.drain();
        let to = drag(&mut app);
        run(&mut app, "path.addRectangle", json!({"glyph": "n.test", "layer": m0, "x": 800, "y": 0, "width": 100, "height": 100}));
        app.drain();
        unchanged(&app);
        pointer(&mut app, PointerKind::Up, to);
        unchanged(&app);
        run(&mut app, "edit.undo", json!({}));
        app.drain();

        let to = drag(&mut app);
        let escape = KeyEvent::press(Key::Escape, Modifiers::NONE);
        assert_eq!(crate::canvas::tools::apply::key(&mut app, escape), Some(Vec::new()), "the control channel's key");
        unchanged(&app);
        for kind in [PointerKind::Drag, PointerKind::Up, PointerKind::DoubleClick] {
            assert_eq!(super::pointer(&mut app, &event(kind, to)), Some(Vec::new()), "{kind:?}");
        }

        // Under another tool the press is the tool's.
        app.sent.push(Msg::View(ViewMsg::SelectTool("hand")));
        app.drain();
        let [from, _] = ends(&app);
        for kind in [PointerKind::Down, PointerKind::Up, PointerKind::DoubleClick] {
            assert_eq!(super::pointer(&mut app, &event(kind, from)), None, "{kind:?}");
        }
    }
}
