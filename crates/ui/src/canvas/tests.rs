//! The canvas's drawing: what each display state paints, from the projected model through the paint layers.

use std::sync::Arc;

use craft::behavior::CanvasView;
use craft::behavior::kurbo::Point;
use craft::host::Host;
use craft::ui::runtime::commands::CommandRef;
use egui::epaint::ColorMode;
use egui::{Color32, LayerId, Painter, Pos2, Rect, Shape};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Node, NodeKind, Path, Shape as ModelShape};
use serde_json::{Value, json};

use super::camera::Camera;
use super::layers::PaintCx;
use super::paint::{self, CanvasWords};
use crate::app::models::canvas::{Placeholder, State};
use crate::app::{APP, GlyphCraftApp, Msg, ViewMsg};

fn app() -> GlyphCraftApp {
    GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()))
}

fn run(app: &mut GlyphCraftApp, id: &str, params: Value) {
    app.sent.push(Msg::run(id, params));
    app.drain();
    assert!(app.status.is_empty(), "{id}: {}", app.status);
}

fn shell(app: &mut GlyphCraftApp, id: &str, params: Value) {
    app.sent.push(Msg::Shell(CommandRef::with_params(id, params)));
    app.drain();
    assert!(app.status.is_empty(), "{id}: {}", app.status);
}

fn edit(app: &mut GlyphCraftApp, glyph: &str) {
    app.sent.push(Msg::View(ViewMsg::SelectGlyph(glyph.into())));
    app.drain();
}

/// The canvas rect the tests paint into.
const RECT: Rect = Rect { min: Pos2::ZERO, max: Pos2 { x: 1280.0, y: 800.0 } };

/// The shapes `layer` paints for `app`'s canvas, the view at the app's canvas view placed in [`RECT`].
fn painted(app: &GlyphCraftApp, layer: fn(&PaintCx<'_>) -> Vec<Shape>) -> Vec<Shape> {
    // Labels need the fonts, which a context has after its first pass.
    let ctx = egui::Context::default();
    ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    let painter = Painter::new(ctx, LayerId::background(), RECT);
    let mut view = app.view.canvas;
    view.rect = RECT;
    let top = app.models.canvas.glyph.as_ref().map_or(0.0, |g| g.ascender);
    let words = CanvasWords::default();
    let overlay_words = super::overlays::OverlayWords::default();
    let hint_tokens = crate::canvas::hinting::tokens::HintTokens::standard();
    let cx = PaintCx {
        painter: &painter,
        rect: RECT,
        camera: Camera::new(view, top),
        model: &app.models.canvas,
        tokens: &app.models.canvas_tokens,
        display: super::text::display(&app.view),
        edit_background: app.view.edits_background(),
        words: &words,
        tools: &app.tools.view,
        text: &app.models.text,
        overlays: super::overlays::Painted { data: &app.overlays.data, words: &overlay_words },
        hinting: crate::canvas::hinting::HintPaint { model: &app.models.hint_canvas, view: &app.view.hinting, tokens: &hint_tokens },
        compatibility: &app.models.compatibility,
    };
    layer(&cx)
}

/// How many shapes are drawn in `color`, as fill or stroke.
fn count(shapes: &[Shape], color: Color32) -> usize {
    shapes
        .iter()
        .filter(|s| match s {
            Shape::Path(p) => p.fill == color || p.stroke.color == ColorMode::Solid(color),
            Shape::Rect(r) => r.fill == color || r.stroke.color == color,
            Shape::Circle(c) => c.fill == color || c.stroke.color == color,
            Shape::LineSegment { stroke, .. } => stroke.color == color,
            _ => false,
        })
        .count()
}

fn components_app() -> GlyphCraftApp {
    let mut app = app();
    for name in ["base", "empty", "comp"] {
        run(&mut app, "glyph.newGlyph", json!({"name": name}));
    }
    run(&mut app, "path.addRectangle", json!({"glyph": "base", "x": 0, "y": 0, "width": 200, "height": 200}));
    run(&mut app, "glyph.addComponent", json!({"glyph": "comp", "component": "base"}));
    run(&mut app, "path.addRectangle", json!({"glyph": "A", "x": 100, "y": 100, "width": 200, "height": 200}));
    for x in [400, 700] {
        let shape = app.session.font().unwrap().glyph("A").unwrap().layers[0].shapes.len();
        run(&mut app, "glyph.addComponent", json!({"glyph": "A", "component": "base"}));
        run(&mut app, "component.move", json!({"glyph": "A", "components": [shape], "dx": x, "dy": 0}));
    }
    run(&mut app, "anchor.add", json!({"glyph": "A", "name": "top", "x": 150, "y": 500}));
    run(&mut app, "anchor.add", json!({"glyph": "A", "name": "_bottom", "x": 150, "y": 0}));
    edit(&mut app, "A");
    shell(&mut app, "view.setZoom", json!({"size": 1000, "center": [450, 250]}));
    app
}

#[test]
fn components_and_anchors_draw_by_state() {
    let mut app = components_app();
    let t = app.models.canvas_tokens.clone();
    let states: Vec<State> = app.models.canvas.glyph.as_ref().unwrap().components.iter().map(|c| c.state).collect();
    assert_eq!(states, vec![State::Manual, State::Manual], "moved components are placed by hand");
    assert_eq!(count(&painted(&app, paint::components::shapes), t.component_manual), 2);

    // Anchors: a filled diamond on the x-height, a hollow one on the baseline.
    let anchors = painted(&app, paint::anchors::shapes);
    let diamonds = |hollow: bool| {
        anchors
            .iter()
            .filter(|s| matches!(s, Shape::Path(p) if p.points.len() == 4 && if hollow { p.stroke.color == ColorMode::Solid(t.anchor) } else { p.fill == t.anchor }))
            .count()
    };
    assert_eq!((diamonds(false), diamonds(true)), (1, 1));
    shell(&mut app, "view.showAnchors", json!({"on": false}));
    assert!(painted(&app, paint::anchors::shapes).is_empty(), "View › Show Anchors off hides them");

    // One alone in its glyph goes up and down, and has the color for that; beside another one it is aligned in both directions, and
    // green. A component of an empty glyph is a crossed box.
    edit(&mut app, "comp");
    assert!(count(&painted(&app, paint::components::shapes), t.component_shiftable) >= 1);
    run(&mut app, "glyph.addComponent", json!({"glyph": "comp", "component": "base"}));
    assert!(count(&painted(&app, paint::components::shapes), t.component_aligned) >= 1);
    run(&mut app, "glyph.addComponent", json!({"glyph": "comp", "component": "empty"}));
    let marks = &app.models.canvas.glyph.as_ref().unwrap().components;
    assert_eq!(marks.last().map(|m| m.state), Some(State::Placeholder(Placeholder::Empty)));
    assert_eq!(count(&painted(&app, paint::components::shapes), t.component_placeholder), 3, "box and cross");
}

/// The names of the labels among `shapes`.
fn labels(shapes: &[Shape]) -> Vec<String> {
    shapes.iter().filter_map(|s| if let Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None }).collect()
}

/// Selected components draw a wider outline in the selection colour, selected anchors a ring and their name; Escape, which
/// enters text mode, draws none of it.
#[test]
fn the_selection_marks_components_and_anchors() {
    let mut app = components_app();
    run(&mut app, "glyph.addComponent", json!({"glyph": "A", "component": "base"}));
    run(&mut app, "component.move", json!({"glyph": "A", "components": [3], "dx": 1000, "dy": 0}));
    let t = app.models.canvas_tokens.clone();
    let selection = super::tools::tokens::ToolTokens::standard().selection;
    let wide = |app: &GlyphCraftApp| {
        painted(app, paint::components::shapes)
            .iter()
            .filter(|s| matches!(s, Shape::Path(p) if p.stroke.color == ColorMode::Solid(selection) && p.stroke.width == t.component_selected_width))
            .count()
    };
    let fills = |app: &GlyphCraftApp| painted(app, paint::components::shapes).iter().filter(|s| matches!(s, Shape::Mesh(_))).count();
    assert_eq!((wide(&app), fills(&app)), (0, 3), "each component is filled lightly");
    assert!(labels(&painted(&app, paint::anchors::shapes)).is_empty(), "an unselected anchor shows no name");

    shell(&mut app, "selection.set", json!({"shapes": [1, 3], "anchors": ["top"]}));
    assert_eq!(wide(&app), 2);
    assert_eq!(count(&painted(&app, paint::components::shapes), t.component_manual), 1, "the third keeps its state's colour");
    let anchors = painted(&app, paint::anchors::shapes);
    assert_eq!(labels(&anchors), ["top"]);
    assert_eq!(count(&anchors, selection), 1, "one ring");

    crate::control::dispatch(&mut app, "ui.key", &json!({"key": "Escape"})).unwrap();
    app.drain();
    assert_eq!((wide(&app), fills(&app)), (0, 0), "text mode marks nothing");
    assert!(labels(&painted(&app, paint::anchors::shapes)).is_empty());
}

/// A click inside a placeholder selects its component, so the Info box names the base glyph.
#[test]
fn a_click_on_a_placeholder_selects_its_component() {
    let mut app = components_app();
    run(&mut app, "glyph.addComponent", json!({"glyph": "A", "component": "empty"}));
    run(&mut app, "component.move", json!({"glyph": "A", "components": [3], "dx": 0, "dy": -600}));
    app.view.canvas = CanvasView::new(RECT, Point::new(400.0, 400.0), 1.0);
    let box_corner = app.models.canvas.glyph.as_ref().unwrap().components.last().unwrap().placeholder.unwrap()[0];
    let at = [box_corner[0] + 30.0, box_corner[1] + 200.0];
    let events = json!([{"kind": "down", "x": at[0], "y": at[1]}, {"kind": "up", "x": at[0], "y": at[1]}]);
    crate::control::dispatch(&mut app, "ui.pointer", &json!({ "events": events })).unwrap();
    app.drain();
    assert!(app.view.selected().selection.shapes.contains(&3), "{:?}", app.view.selected().selection);
    assert_eq!(app.models.palette.info_box.component.as_ref().and_then(|c| c.base.as_deref()), Some("empty"));
    let selection = super::tools::tokens::ToolTokens::standard().selection;
    assert_eq!(count(&painted(&app, paint::components::shapes), selection), 3, "its box and cross are in the selection colour");
}

#[test]
fn handle_size_scales_nodes_and_extra_nodes_mark_crossings() {
    let mut app = app();
    run(&mut app, "path.addRectangle", json!({"glyph": "A", "x": 0, "y": 0, "width": 200, "height": 200}));
    run(&mut app, "path.addRectangle", json!({"glyph": "A", "x": 100, "y": 100, "width": 200, "height": 200}));
    edit(&mut app, "A");
    let side = |app: &GlyphCraftApp| {
        painted(app, paint::nodes::shapes)
            .iter()
            .find_map(|s| match s {
                Shape::Rect(r) if r.fill == app.models.canvas_tokens.node_corner => Some(r.rect.width()),
                _ => None,
            })
            .unwrap()
    };
    let regular = side(&app);
    run(&mut app, "settings.set", json!({"id": "appearance.handleSize", "value": "large"}));
    assert!((side(&app) - regular * 1.5).abs() < 1e-3, "a larger handle size paints larger node marks");

    let extra = app.models.canvas_tokens.extra_node;
    assert_eq!(app.models.canvas.glyph.as_ref().unwrap().extra_nodes.len(), 2, "two squares cross twice");
    assert_eq!(count(&painted(&app, paint::nodes::shapes), extra), 0, "Extra Nodes start hidden");
    shell(&mut app, "view.showExtraNodes", json!({}));
    assert_eq!(count(&painted(&app, paint::nodes::shapes), extra), 2);

    // Two overlapping rectangles, one inside the other's span on both axes, cross four times.
    run(&mut app, "glyph.newGlyph", json!({"name": "plus"}));
    run(&mut app, "path.addRectangle", json!({"glyph": "plus", "x": 0, "y": 100, "width": 300, "height": 100}));
    run(&mut app, "path.addRectangle", json!({"glyph": "plus", "x": 100, "y": 0, "width": 100, "height": 300}));
    edit(&mut app, "plus");
    assert_eq!(count(&painted(&app, paint::nodes::shapes), extra), 4);
}

#[test]
fn editing_the_background_tints_the_canvas_and_shows_the_foreground_behind() {
    let mut app = app();
    run(&mut app, "path.addRectangle", json!({"glyph": "A", "x": 0, "y": 0, "width": 200, "height": 200}));
    edit(&mut app, "A");
    let t = app.models.canvas_tokens.clone();
    let background_outlines = |app: &GlyphCraftApp| count(&painted(app, paint::background::shapes), t.background_outline);
    assert_eq!(background_outlines(&app), 0, "an empty background draws nothing");

    shell(&mut app, "path.editBackground", json!({}));
    let glyph = app.models.canvas.glyph.as_ref().unwrap();
    assert!(glyph.layer.shapes.is_empty(), "the edited side is the empty background");
    assert_eq!(background_outlines(&app), 1, "the foreground is the outline behind");
    shell(&mut app, "view.showBackground", json!({"on": false}));
    assert_eq!(background_outlines(&app), 0, "Show Background hides it");
    shell(&mut app, "view.showBackground", json!({"on": true}));

    shell(&mut app, "path.editBackground", json!({"on": false}));
    assert_eq!(app.models.canvas.glyph.as_ref().unwrap().layer.shapes.len(), 1);
    app.sent.push(Msg::Shell(CommandRef::with_params("path.editBackground", json!({"on": 1}))));
    app.drain();
    assert!(app.status.contains("`on` must be true or false"), "{}", app.status);
}

#[test]
fn zoom_commands_place_font_points_on_screen() {
    let mut app = app();
    edit(&mut app, "A");
    shell(&mut app, "view.setZoom", json!({"size": 2000, "center": [250, 300]}));
    let top = app.models.canvas.glyph.as_ref().unwrap().ascender;
    let mut view: CanvasView = app.view.canvas;
    view.rect = RECT;
    let camera = Camera::new(view, top);
    assert_eq!(camera.scale(), 2.0);
    let centre = camera.to_screen(Point::new(250.0, 300.0));
    assert!((centre - RECT.center()).length() < 1e-3, "the centre font point is at the canvas centre: {centre:?}");
    shell(&mut app, "view.scrollTo", json!({"dx": 20, "dy": 10}));
    let mut view = app.view.canvas;
    view.rect = RECT;
    let moved = Camera::new(view, top).to_screen(Point::new(250.0, 300.0));
    assert!((moved - centre - egui::vec2(20.0, 10.0)).length() < 1e-3, "content moves right and down: {moved:?}");
    shell(&mut app, "view.zoomIn", json!({}));
    assert!((app.view.canvas.zoom - 2.0 * std::f64::consts::SQRT_2).abs() < 1e-9);
    app.sent.push(Msg::Shell(CommandRef::with_params("view.setZoom", json!({"size": 0}))));
    app.drain();
    assert!(app.status.contains("more than 0"), "{}", app.status);
}

#[test]
fn a_scoped_metric_hides_its_line_in_glyphs_outside_the_scope() {
    let mut app = app();
    edit(&mut app, "A");
    let lines = |app: &GlyphCraftApp| app.models.canvas.glyph.as_ref().unwrap().lines.clone();
    let plain = lines(&app).len();
    assert!(plain >= 5, "the default metric lines: {plain}");
    run(&mut app, "font.metrics.add", json!({"category": "x-height", "name": "Small x", "scope": "name == 'B'"}));
    let master = app.session.font().unwrap().masters[0].id.clone();
    run(&mut app, "font.master.setMetric", json!({"masters": [master], "metric": "Small x", "position": 420}));
    assert_eq!(lines(&app).len(), plain, "a metric scoped to B shows no line in A");
    run(&mut app, "font.metrics.set", json!({"metric": "Small x", "scope": "name == 'A'"}));
    assert!(lines(&app).iter().any(|(_, y)| *y == 420.0), "a metric scoped to A shows its line in A");
}

/// A per-script ascender replaces the master's line for glyphs of that script: the canvas draws one ascender line at
/// it, its zone moves with it, and the tools snap to it.
#[test]
fn a_greek_ascender_replaces_the_masters_line_in_a_greek_glyph() {
    let mut app = app();
    app.session
        .edit("setup", |font| {
            let m = Arc::make_mut(&mut font.masters).first_mut().unwrap();
            m.params.set("ascender", glyphcraft_engine::model::plist::Value::String("greek: 705".into()));
            font.glyph_mut("A")?.info.script = Some("greek".into());
            Ok(())
        })
        .unwrap();
    edit(&mut app, "A");
    let glyph = app.models.canvas.glyph.clone().unwrap();
    let ascenders: Vec<f64> = glyph.lines.iter().filter(|(name, _)| name == "ascender").map(|(_, y)| *y).collect();
    assert_eq!(ascenders, vec![705.0], "one ascender line, at the Greek value: {:?}", glyph.lines);
    assert!(glyph.zones.iter().any(|&(bottom, top)| bottom == 705.0 && top > 705.0), "the zone moves: {:?}", glyph.zones);
    assert!(!glyph.zones.iter().any(|&(bottom, _)| bottom == 800.0), "no zone at the master's ascender: {:?}", glyph.zones);
    let font = app.session.font().unwrap();
    let scene = super::tools::scene(font, app.session.glyph_data().ok().as_deref(), &app.view, None).unwrap();
    assert!(scene.metric_lines.contains(&705.0) && !scene.metric_lines.contains(&800.0), "{:?}", scene.metric_lines);
    let view = glyphcraft_tools::View::default();
    let s = glyphcraft_tools::snap(&scene, &view, glyphcraft_geom::Point::new(50.0, 703.0), &glyphcraft_tools::Moving::default(), 4.0);
    assert_eq!(s.point.y, 705.0, "a drag near 705 snaps to the Greek ascender");

    // A Latin glyph keeps the master's line.
    edit(&mut app, "B");
    let lines = &app.models.canvas.glyph.as_ref().unwrap().lines;
    assert!(lines.iter().any(|(name, y)| name == "ascender" && *y == 800.0), "{lines:?}");
}

/// The canvas is filled with its stored colour, and Fill Preview and the outline have the stored foreground stroke colour
/// (`view.fillColorFromSettings`).
#[test]
fn the_canvas_and_the_fill_take_the_appearance_colours() {
    let mut app = app();
    // High enough to lie inside RECT at the unfitted view: the fill is clipped to the canvas, the stroke is not.
    run(&mut app, "path.addRectangle", json!({"glyph": "A", "x": 100, "y": 500, "width": 200, "height": 200}));
    run(&mut app, "settings.set", json!({"id": "appearance.color.canvas.light", "value": "#ffeedd"}));
    run(&mut app, "settings.set", json!({"id": "appearance.color.foregroundStroke.light", "value": "#123456"}));
    edit(&mut app, "A");
    app.sent.push(Msg::View(ViewMsg::SelectTool("hand")));
    app.drain();
    let canvas = Color32::from_rgb(0xff, 0xee, 0xdd);
    let ink = Color32::from_rgb(0x12, 0x34, 0x56);
    assert_eq!(count(&painted(&app, paint::background::canvas_shapes), canvas), 1);
    assert!(app.view.display.fill_preview && app.tools.view.fills, "Fill Preview fills under the Hand tool");
    let outline = painted(&app, paint::outline::shapes);
    let filled = outline.iter().any(|s| matches!(s, Shape::Mesh(m) if m.vertices.iter().any(|v| v.color == ink)));
    assert!(filled, "the fill takes the foreground colour");
    assert_eq!(count(&outline, ink), 0, "a letter filled in full has no stroke: it would be bolder than its neighbours");
    app.sent.push(Msg::View(ViewMsg::SelectTool("select")));
    app.drain();
    assert!(count(&painted(&app, paint::outline::shapes), ink) >= 1, "the stroke takes it too");
}

/// The active master's Master Background Color is painted over the canvas colour, its Dark form on a dark canvas and
/// the light form again while Always use Light Mode keeps Edit View light; a master without one sets nothing.
#[test]
fn the_active_master_colours_the_canvas_for_the_appearance_in_use() {
    let mut app = app();
    run(&mut app, "font.master.add", json!({"name": "Bold"}));
    let bold = app.session.font().unwrap().masters[1].id.clone();
    let add = |name: &str, value: &str| json!({"scope": "master", "targets": bold, "name": name, "value": value});
    run(&mut app, "font.customParameters.add", add("Master Background Color", "#336699"));
    run(&mut app, "font.customParameters.add", add("Master Background Color Dark", "20, 30, 40, 255"));
    edit(&mut app, "A");
    let light = Color32::from_rgb(0x33, 0x66, 0x99);
    let dark = Color32::from_rgb(20, 30, 40);
    assert_eq!(app.models.canvas_tokens.master_canvas, None, "the first master sets no background");

    shell(&mut app, "view.selectMaster", json!({"master": 1}));
    assert_eq!(app.models.canvas_tokens.master_canvas, Some(light));
    let shapes = painted(&app, paint::background::canvas_shapes);
    assert_eq!(shapes.len(), 2, "the canvas colour, then the master's");
    assert_eq!(count(&shapes, light), 1);

    app.set_system_dark(true);
    app.drain();
    assert_eq!(app.models.canvas_tokens.master_canvas, Some(dark));
    run(&mut app, "settings.set", json!({"id": "appearance.alwaysLightModeEditView", "value": true}));
    assert_eq!(app.models.canvas_tokens.master_canvas, Some(light), "a canvas kept light takes the light value");
}

/// A drag's badge is painted beside the pointer: a filled box and its text (drag badges).
#[test]
fn a_drag_badge_is_painted_beside_the_pointer() {
    let mut app = app();
    edit(&mut app, "A");
    app.tools.view.overlays = vec![glyphcraft_tools::Overlay::Badge { at: glyphcraft_geom::Point::new(0.0, 0.0), text: "x:30 y:-20".into() }];
    let shapes = painted(&app, super::badges::shapes);
    let t = super::tools::tokens::ToolTokens::standard();
    let boxes: Vec<Rect> =
        shapes.iter().filter_map(|s| if let Shape::Rect(r) = s { (r.fill == t.badge_fill).then_some(r.rect) } else { None }).collect();
    let texts: Vec<(String, Pos2)> =
        shapes.iter().filter_map(|s| if let Shape::Text(text) = s { Some((text.galley.text().to_string(), text.pos)) } else { None }).collect();
    assert_eq!(boxes.len(), 1, "{shapes:?}");
    assert_eq!(texts.len(), 1, "{shapes:?}");
    assert_eq!(texts[0].0, "x:30 y:-20");
    assert!(boxes[0].contains(texts[0].1), "the text sits on its box");
    assert!(boxes[0].width() > 0.0 && boxes[0].height() > 0.0);
    // Off the pointer: the box starts right of and below the pointer's screen position.
    let mut view = app.view.canvas;
    view.rect = RECT;
    let top = app.models.canvas.glyph.as_ref().map_or(0.0, |g| g.ascender);
    let pointer = Camera::new(view, top).to_screen(glyphcraft_geom::Point::new(0.0, 0.0));
    assert!(boxes[0].min.x > pointer.x && boxes[0].min.y > pointer.y, "{:?} {pointer:?}", boxes[0]);
}

/// Glyph A on three masters along Weight, its rectangle moving and widening; Medium shown with the Higher-Order
/// Interpolation tool.
fn interpolation_app() -> GlyphCraftApp {
    let mut app = app();
    run(&mut app, "font.axes.add", json!({"name": "Weight", "tag": "wght", "value": 0}));
    for _ in 0..2 {
        run(&mut app, "font.master.add", json!({}));
    }
    for (master, weight, x, width) in [(0, 300, 100, 100), (1, 400, 200, 200), (2, 700, 300, 300)] {
        // Not through `run`: the masters not placed yet share a location, which the status line says.
        app.session.execute("font.master.setAxisLocation", &json!({"masters": [master], "location": {"wght": weight}})).unwrap();
        let layer = app.session.font().unwrap().masters[master].id.clone();
        run(&mut app, "path.addRectangle", json!({"glyph": "A", "layer": layer, "x": x, "y": 0, "width": width, "height": 500}));
    }
    edit(&mut app, "A");
    shell(&mut app, "view.selectMaster", json!({"master": 1}));
    app.sent.push(Msg::View(ViewMsg::SelectTool(glyphcraft_tools::hoi::ID)));
    app.drain();
    let ascender = app.models.canvas.glyph.as_ref().unwrap().ascender;
    app.view.canvas = CanvasView::new(RECT, Point::new(350.0, ascender - 250.0), 0.8);
    app
}

fn pointer(app: &mut GlyphCraftApp, kind: glyphcraft_tools::PointerKind, x: f64, y: f64) {
    let ev = glyphcraft_tools::PointerEvent::new(kind, x, y, glyphcraft_tools::Modifiers::NONE);
    app.sent.push(Msg::Tool(crate::canvas::tools::ToolInput::Pointer(ev)));
    app.drain();
    assert!(app.status.is_empty(), "{}", app.status);
}

#[test]
fn the_interpolation_tool_marks_the_layer_its_neighbours_and_the_paths_between() {
    use super::hoi::tokens::HoiTokens;
    let mut app = interpolation_app();
    let t = HoiTokens::standard();
    let diamonds = |app: &GlyphCraftApp| {
        let shapes = painted(app, super::hoi::shapes);
        [count(&shapes, t.below), count(&shapes, t.here), count(&shapes, t.above)]
    };
    assert_eq!(diamonds(&app), [4, 4, 4]);
    let shapes = painted(&app, super::hoi::shapes);
    assert_eq!(count(&shapes, t.linear_knob), 8, "a knob on each node's path up and down");
    assert!(count(&shapes, t.line) > 8, "the paths are dotted");
    assert_eq!(count(&shapes, t.curve), 0);

    shell(&mut app, "view.selectMaster", json!({"master": 2}));
    assert_eq!(diamonds(&app), [4, 4, 0], "the heaviest master has no layer above");
    shell(&mut app, "view.selectMaster", json!({"master": 0}));
    assert_eq!(diamonds(&app), [0, 4, 4]);

    app.sent.push(Msg::View(ViewMsg::SelectTool("select")));
    app.drain();
    assert!(painted(&app, super::hoi::shapes).is_empty(), "only with the tool");
}

#[test]
fn a_dragged_knob_bends_the_path_and_the_context_menu_sets_the_type() {
    use glyphcraft_tools::PointerKind::{Down, Drag, Up};
    use glyphcraft_tools::hoi::Kind;

    use super::hoi::tokens::HoiTokens;
    use crate::app::context_menu::{INTERPOLATION, Space, invoke_choice, open_canvas};
    let mut app = interpolation_app();
    let t = HoiTokens::standard();
    let spans = |app: &GlyphCraftApp| app.models.canvas.hoi.clone().unwrap().spans;
    let at = spans(&app).iter().position(|s| s.toward == glyphcraft_tools::hoi::Toward::Down && s.node == 0).unwrap();
    let knob = spans(&app)[at].knobs[0];
    pointer(&mut app, Down, knob.x, knob.y);
    pointer(&mut app, Drag, knob.x + 20.0, knob.y + 60.0);
    pointer(&mut app, Up, knob.x + 20.0, knob.y + 60.0);
    let bent = &spans(&app)[at];
    assert_eq!((bent.kind, bent.knobs[0].y), (Kind::IntermediatePoint, knob.y + 60.0));
    assert!(count(&painted(&app, super::hoi::shapes), t.curve) >= 1, "the curve is drawn");
    let lower = app.session.font().unwrap().masters[0].id.clone();
    let hoi = app.models.palette.info_box.hoi.as_ref().unwrap();
    assert_eq!((hoi.layer.as_str(), hoi.kind.as_str()), (lower.as_str(), "intermediatePoint"), "the Info box shows the picked knob's curve");

    open_canvas(&mut app, bent.knobs[0], Space::Font).unwrap();
    invoke_choice(&mut app, INTERPOLATION, Some("rotation"), |app, msg| app.run_now(msg, false)).unwrap();
    assert_eq!(spans(&app)[at].kind, Kind::Rotation);
    run(&mut app, "edit.undo", json!({}));
    run(&mut app, "edit.undo", json!({}));
    assert_eq!(spans(&app)[at].kind, Kind::Linear, "the drag was one undo step");

    shell(&mut app, "hoi.selectAxis", json!({"axis": "wght"}));
    app.sent.push(Msg::Shell(CommandRef::with_params("hoi.selectAxis", json!({"axis": "none"}))));
    app.drain();
    assert!(app.status.contains("no axis"), "{}", app.status);
}

/// Glyph `_part.bar` with a Width property from 200 to 600 and an anchor of that name at the bar's end; A holds a square
/// (shape 0) and a component of it at Width 400 (shape 1). One point per unit on screen.
fn smart_app() -> GlyphCraftApp {
    let mut app = app();
    run(&mut app, "glyph.newGlyph", json!({"name": "_part.bar"}));
    let wide = app.session.execute("layers.addBackupLayer", &json!({"glyphs": ["_part.bar"], "name": "Wide"})).unwrap();
    let wide = wide["layer"].as_str().unwrap().to_string();
    let master = app.session.font().unwrap().masters[0].id.clone();
    run(&mut app, "smartGlyph.addProperty", json!({"glyph": "_part.bar", "name": "Width", "min": 200, "max": 600}));
    for (layer, width, pole) in [(&master, 200, "min"), (&wide, 600, "max")] {
        run(&mut app, "path.addRectangle", json!({"glyph": "_part.bar", "layer": layer, "x": 0, "y": 0, "width": width, "height": 100}));
        run(&mut app, "anchor.add", json!({"glyph": "_part.bar", "layer": layer, "name": "Width", "x": width, "y": 50}));
        run(&mut app, "smartGlyph.setLayerPole", json!({"glyph": "_part.bar", "layer": layer, "property": "Width", "pole": pole}));
    }
    run(&mut app, "path.addRectangle", json!({"glyph": "A", "x": 100, "y": 600, "width": 50, "height": 50}));
    run(&mut app, "glyph.addComponent", json!({"glyph": "A", "component": "_part.bar"}));
    run(&mut app, "smartComponent.setValue", json!({"glyph": "A", "component": 1, "property": "Width", "value": 400}));
    edit(&mut app, "A");
    app.view.canvas = CanvasView::new(RECT, Point::new(400.0, 400.0), 1.0);
    app
}

fn drag(app: &mut GlyphCraftApp, from: [f64; 2], to: [f64; 2]) {
    let events = json!([
        {"kind": "down", "x": from[0], "y": from[1]},
        {"kind": "drag", "x": to[0], "y": to[1]},
        {"kind": "up", "x": to[0], "y": to[1]},
    ]);
    crate::control::dispatch(app, "ui.pointer", &json!({ "events": events })).unwrap();
    app.drain();
    assert!(app.status.is_empty(), "{}", app.status);
}

fn layer_a(app: &GlyphCraftApp) -> glyphcraft_engine::model::Layer {
    app.session.font().unwrap().glyph("A").unwrap().layers[0].clone()
}

/// A selected smart component has a grey dot at its property's anchor; dragging it sets the value the command sets, in
/// one undo step.
#[test]
fn a_smart_handle_drag_equals_the_command() {
    let mut app = smart_app();
    let grey = super::tools::tokens::ToolTokens::standard().smart_handle;
    assert_eq!(count(&painted(&app, super::smart::shapes), grey), 0, "nothing is selected");
    shell(&mut app, "selection.set", json!({"shapes": [1]}));
    assert_eq!(count(&painted(&app, super::smart::shapes), grey), 1);
    assert_eq!(app.tools.view.marks.handles, [glyphcraft_geom::Point::new(400.0, 50.0)]);
    let undo = |app: &GlyphCraftApp| app.session.inspect()["documents"][0]["undo"].as_array().map_or(0, Vec::len);
    let steps = undo(&app);
    drag(&mut app, [400.0, 50.0], [500.0, 50.0]);
    let mut headless = smart_app();
    run(&mut headless, "smartComponent.setValue", json!({"glyph": "A", "component": 1, "property": "Width", "value": 500}));
    assert_eq!(layer_a(&app).shapes, layer_a(&headless).shapes);
    assert_eq!(undo(&app), steps + 1);
    assert_eq!(app.tools.view.marks.handles, [glyphcraft_geom::Point::new(500.0, 50.0)], "the handle follows");
}

/// The box of a smart component: its right knob sets Width, and its top knob, without a Height property, does nothing.
/// The box and its eight knobs show with Show Bounding Box and the Select tool only.
#[test]
fn box_knobs_set_the_size_properties() {
    let mut app = smart_app();
    let t = super::tools::tokens::ToolTokens::standard();
    let drawn = |app: &GlyphCraftApp| count(&painted(app, super::bounding_box::shapes), t.bounding_box);
    shell(&mut app, "selection.set", json!({"shapes": [1]}));
    assert_eq!(drawn(&app), 0);
    shell(&mut app, "view.showBoundingBox", json!({"on": true}));
    assert_eq!(drawn(&app), 9, "the box and eight knobs");
    let before = layer_a(&app);
    drag(&mut app, [200.0, 106.0], [200.0, 206.0]);
    assert_eq!(layer_a(&app).shapes, before.shapes, "no Height property: no resize");
    drag(&mut app, [406.0, 50.0], [506.0, 50.0]);
    let mut headless = smart_app();
    run(&mut headless, "smartComponent.setValue", json!({"glyph": "A", "component": 1, "property": "Width", "value": 500}));
    assert_eq!(layer_a(&app).shapes, layer_a(&headless).shapes);

    app.sent.push(Msg::View(ViewMsg::SelectTool("rotate")));
    app.drain();
    let origin = painted(&app, super::bounding_box::shapes);
    assert_eq!((count(&origin, t.bounding_box), count(&origin, t.transform_origin)), (0, 3), "the Rotate tool shows its fixed point");
    let at = |app: &GlyphCraftApp| app.tools.view.marks.origin.map(|o| (o.at.x, o.at.y));
    assert_eq!(at(&app), Some((250.0, 50.0)));
    shell(&mut app, "transform.setOrigin", json!({"point": [10, 20]}));
    assert_eq!(at(&app), Some((10.0, 20.0)), "the placed point");
    shell(&mut app, "transform.setOrigin", json!({"mode": "box", "boxPoint": "left", "point": null}));
    assert_eq!(at(&app), Some((0.0, 50.0)), "a box point puts it aside");
}

/// Info for Selection opens the settings of a selected smart component, the settings of a smart glyph with nothing
/// selected, and the Selection Info panel otherwise.
#[test]
fn info_for_selection_opens_the_smart_settings() {
    let mut app = smart_app();
    let panel = |app: &GlyphCraftApp| {
        app.view.workspace.layout().panel_state(&crate::shell::dock::PanelId::SelectionInfo) != craft::behavior::dock::PanelState::Hidden
    };
    shell(&mut app, "edit.infoForSelection", json!({"open": false}));
    shell(&mut app, "selection.set", json!({"shapes": [1]}));
    shell(&mut app, "edit.infoForSelection", json!({}));
    let smart = app.view.components.smart_component.take().expect("the component's settings");
    assert_eq!((smart.glyph.as_str(), smart.components.as_slice()), ("A", [1].as_slice()));
    assert!(!panel(&app));

    edit(&mut app, "_part.bar");
    shell(&mut app, "edit.infoForSelection", json!({}));
    assert_eq!(app.view.components.smart_glyph.take().map(|g| g.glyph).as_deref(), Some("_part.bar"));
    assert!(!panel(&app));

    edit(&mut app, "A");
    shell(&mut app, "edit.infoForSelection", json!({}));
    assert!(app.view.components.smart_component.is_none() && app.view.components.smart_glyph.is_none());
    assert!(panel(&app));
}

/// A selected anchor shows the marks that attach there around it, on the edited glyph and the text's other glyphs with
/// that anchor; a drag moves them, and the setting takes them away (`appearance.markCloudOnAnchorSelection`).
#[test]
fn a_selected_anchor_shows_its_mark_cloud() {
    let mut app = app();
    for (name, anchor, y) in [("gravecomb", "_top", 500), ("acutecomb", "_top", 520), ("tildecomb", "_top", 540), ("dotbelowcomb", "_bottom", 0)] {
        run(&mut app, "glyph.newGlyph", json!({"name": name}));
        run(&mut app, "path.addRectangle", json!({"glyph": name, "x": 0, "y": y, "width": 40, "height": 20}));
        run(&mut app, "anchor.add", json!({"glyph": name, "name": anchor, "x": 10, "y": y}));
    }
    run(&mut app, "anchor.add", json!({"glyph": "A", "name": "top", "x": 150, "y": 700}));
    run(&mut app, "anchor.add", json!({"glyph": "A", "name": "bottom", "x": 150, "y": 0}));
    app.sent.push(Msg::View(ViewMsg::SelectGlyph("A".into())));
    app.drain();
    shell(&mut app, "selection.set", json!({"anchors": ["top"]}));
    app.project();
    let parts = app.tools.view.cloud.parts.clone();
    assert_eq!(parts.iter().map(|p| (p.item, p.at)).collect::<Vec<_>>(), [(None, [150.0, 700.0])]);
    let outline = &parts[0].shape.outline;
    assert_eq!(outline.elements().iter().filter(|e| matches!(e, glyphcraft_geom::PathEl::MoveTo(_))).count(), 3, "three marks have _top");
    let starts: Vec<f64> = outline
        .elements()
        .iter()
        .filter_map(|e| match e {
            glyphcraft_geom::PathEl::MoveTo(p) => Some(p.x),
            _ => None,
        })
        .collect();
    assert!(starts.iter().all(|x| (x + 10.0).abs() < 1e-9 || (x - 30.0).abs() < 1e-9), "around the anchor: {starts:?}");
    app.view.canvas = CanvasView::new(RECT, Point::new(400.0, 400.0), 1.0);
    assert_eq!(painted(&app, super::mark_cloud::shapes).len(), 4, "one fill and three outlines");

    run(&mut app, "selection.move", json!({"glyph": "A", "anchors": ["top"], "dx": 20, "dy": 0}));
    app.project();
    assert_eq!(app.tools.view.cloud.parts[0].at, [170.0, 700.0]);

    run(&mut app, "settings.set", json!({"id": "appearance.displayMarkCloud", "value": false}));
    app.project();
    assert!(app.tools.view.cloud.parts.is_empty(), "off shows none");
}

/// The cloud shows on a letter beside the edited one at an anchor that it has from a part only where the font that is
/// built has it: not in a UFO whose filter list does not pass anchors on.
#[test]
fn the_mark_cloud_shows_what_the_built_font_places() {
    let mut app = app();
    for name in ["acutecomb", "comp"] {
        run(&mut app, "glyph.newGlyph", json!({"name": name}));
    }
    run(&mut app, "path.addRectangle", json!({"glyph": "acutecomb", "x": 0, "y": 500, "width": 40, "height": 20}));
    run(&mut app, "anchor.add", json!({"glyph": "acutecomb", "name": "_top", "x": 10, "y": 500}));
    run(&mut app, "anchor.add", json!({"glyph": "A", "name": "top", "x": 150, "y": 700}));
    run(&mut app, "glyph.addComponent", json!({"glyph": "comp", "component": "A"}));
    edit(&mut app, "A");
    shell(&mut app, "editView.setText", json!({"glyphs": ["A", "comp"]}));
    shell(&mut app, "editView.setCursor", json!({"index": 0}));
    shell(&mut app, "selection.set", json!({"anchors": ["top"]}));
    let mut items = |format: glyphcraft_model::SourceFormat| {
        let set = |font: &mut glyphcraft_model::Font| {
            font.source.format = format;
            Ok(())
        };
        app.session.edit("the kind of source", set).unwrap();
        app.project();
        app.tools.view.cloud.parts.iter().map(|p| p.item).collect::<Vec<_>>()
    };
    assert_eq!(items(glyphcraft_model::SourceFormat::Native), [None, Some(1)]);
    assert_eq!(items(glyphcraft_model::SourceFormat::Ufo), [None]);
}

/// Show all glyphs that use this glyph as a component opens them in a new tab, in font order.
#[test]
fn the_users_of_a_glyph_open_in_a_tab() {
    let mut app = components_app();
    let tabs = app.view.tabs().tabs().len();
    shell(&mut app, "glyph.showGlyphsUsingAsComponent", json!({"glyph": "base"}));
    assert_eq!(app.view.tabs().tabs().len(), tabs + 1);
    let shown: Vec<&str> = (0..app.view.tab().text.len()).filter_map(|i| app.view.tab().text.item_glyph(i)).collect();
    assert_eq!(shown, ["A", "comp"]);
    app.sent.push(Msg::Shell(CommandRef::with_params("glyph.showGlyphsUsingAsComponent", json!({"glyph": "comp"}))));
    app.drain();
    assert!(app.status.contains("no glyph uses"), "{}", app.status);
}

/// The canvas as Edit draws it: nodes are marks with an edge.
fn hollow(app: &mut GlyphCraftApp) -> super::tokens::Hollow {
    let mark = super::tokens::Hollow {
        inside: Color32::WHITE,
        node: Color32::BLUE,
        smooth: Color32::BLUE,
        handle: Color32::GRAY,
        node_width: 1.2,
        handle_width: 1.1,
        selected_scale: 1.15,
        anchor: Color32::GREEN,
        anchor_width: 1.5,
        anchor_name: Color32::GRAY,
        glyph: Color32::TRANSPARENT,
        warn: Color32::ORANGE,
        apart: false,
    };
    app.models.canvas_tokens.hollow = Some(mark);
    mark
}

/// The start marks among `shapes`, whose edge has `color`: the middle of the back and the way to the tip.
fn starts(shapes: &[Shape], color: Color32) -> Vec<(Pos2, egui::Vec2)> {
    shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Path(p) if p.closed && p.stroke.color == ColorMode::Solid(color) => {
                let rest = &p.points[1..];
                let back = rest.iter().fold(egui::Vec2::ZERO, |sum, p| sum + p.to_vec2()) / rest.len() as f32;
                Some((back.to_pos2(), (p.points[0] - back.to_pos2()).normalized()))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn the_start_of_a_path_is_an_arrowhead_that_moves_and_turns_with_it() {
    let mut app = app();
    run(&mut app, "path.addRectangle", json!({"glyph": "A", "x": 0, "y": 0, "width": 200, "height": 300}));
    edit(&mut app, "A");
    let node = hollow(&mut app).node;
    let squares = |app: &GlyphCraftApp| painted(app, paint::nodes::shapes).iter().filter(|s| matches!(s, Shape::Rect(_))).count();
    let path = |app: &GlyphCraftApp| match &app.models.canvas.glyph.as_ref().unwrap().layer.shapes[0] {
        ModelShape::Path(p) => p.clone(),
        _ => panic!("a path"),
    };
    // On the screen y runs down.
    let along = |app: &GlyphCraftApp| {
        let (path, at) = (path(app), path(app).start());
        let next = path.nodes[(at + 1) % path.nodes.len()].point() - path.nodes[at].point();
        egui::vec2(next.x as f32, -next.y as f32).normalized()
    };
    let mut seen = Vec::new();
    for step in ["", "path.makeNodeFirst", "path.reverseContours"] {
        match step {
            "" => {}
            "path.makeNodeFirst" => run(&mut app, step, json!({"glyph": "A", "point": [0, 2]})),
            _ => run(&mut app, step, json!({"glyph": "A"})),
        }
        hollow(&mut app);
        let found = starts(&painted(&app, paint::nodes::shapes), node);
        assert_eq!((found.len(), squares(&app)), (1, 3), "{step}: one arrowhead in place of one square");
        assert!((found[0].1 - along(&app)).length() < 1e-3, "{step}: {found:?}, {:?}", along(&app));
        seen.push(found[0]);
    }
    assert!((seen[0].0 - seen[1].0).length() > 20.0, "it stands at the new first node: {seen:?}");
    assert!((seen[1].1 - seen[2].1).length() > 0.5, "it points the other way: {seen:?}");
}

#[test]
fn a_smooth_start_is_a_drop_and_a_path_of_one_node_has_none() {
    let mut app = app();
    run(&mut app, "path.addEllipse", json!({"glyph": "A", "x": 0, "y": 0, "width": 300, "height": 300}));
    edit(&mut app, "A");
    let node = hollow(&mut app).node;
    let shapes = painted(&app, paint::nodes::shapes);
    let round = shapes.iter().any(|s| matches!(s, Shape::Path(p) if p.points.len() > 8));
    assert_eq!((starts(&shapes, node).len(), round), (1, true));

    let one = |closed: bool, count: usize| {
        let nodes = (0..count).map(|n| Node::new(100.0 * n as f64, 0.0, NodeKind::Line)).collect();
        ModelShape::Path(Path::new(closed, nodes))
    };
    for (closed, count, marks) in [(false, 1, 0), (true, 1, 0), (false, 2, 1)] {
        app.session
            .edit("a path", |font| {
                font.glyph_mut("A")?.layers[0].shapes = vec![one(closed, count)];
                Ok(())
            })
            .unwrap();
        app.drain();
        edit(&mut app, "A");
        hollow(&mut app);
        assert_eq!(starts(&painted(&app, paint::nodes::shapes), node).len(), marks, "{count} nodes, closed: {closed}");
    }
}

/// A path that was cut at a node shows it: a stroke lies across each end, although both are at one place.
#[test]
fn the_ends_of_an_open_path_have_strokes_across_them() {
    let mut app = app();
    run(&mut app, "path.addRectangle", json!({"glyph": "A", "x": 0, "y": 0, "width": 200, "height": 300}));
    edit(&mut app, "A");
    for (closed, count) in [(true, 0), (false, 2)] {
        let nodes = [(0.0, 0.0), (200.0, 0.0), (200.0, 300.0), (0.0, 0.0)].map(|(x, y)| Node::new(x, y, NodeKind::Line)).to_vec();
        app.session
            .edit("a path", |font| {
                font.glyph_mut("A")?.layers[0].shapes = vec![ModelShape::Path(Path::new(closed, nodes))];
                Ok(())
            })
            .unwrap();
        app.drain();
        edit(&mut app, "A");
        hollow(&mut app);
        let color = app.models.canvas_tokens.open_end;
        let strokes =
            painted(&app, paint::nodes::shapes).iter().filter(|s| matches!(s, Shape::LineSegment { stroke, .. } if stroke.color == color)).count();
        assert_eq!(strokes, count, "closed: {closed}");
    }
}

/// Path Direction marks the long segments of every path. A path that keeps the masters from matching shows without it.
#[test]
fn the_direction_shows_on_every_long_segment_and_a_fault_shows_by_itself() {
    let mut app = app();
    run(&mut app, "path.addRectangle", json!({"glyph": "A", "x": 0, "y": 0, "width": 200, "height": 10}));
    run(&mut app, "path.addRectangle", json!({"glyph": "A", "x": 0, "y": 200, "width": 200, "height": 200}));
    edit(&mut app, "A");
    shell(&mut app, "view.setZoom", json!({"size": 1000, "center": [100, 200]}));
    let mark = hollow(&mut app);
    assert!(painted(&app, paint::directions::shapes).is_empty(), "off at the start");
    app.view.display.unlike = Some(super::Unlike::Direction { shape: 1 });
    let warned = painted(&app, paint::directions::shapes);
    assert_eq!((warned.len(), count(&warned, mark.warn)), (4, 4), "only the path that is named");
    shell(&mut app, "view.showPathDirection", json!({}));
    let mark = hollow(&mut app);
    let all = painted(&app, paint::directions::shapes);
    assert_eq!((count(&all, mark.handle), count(&all, mark.warn)), (6, 0), "the short sides of the first have none");

    app.view.display.unlike = Some(super::Unlike::Start { shape: 1, begin: Some(2) });
    let nodes = painted(&app, paint::nodes::shapes);
    assert_eq!((starts(&nodes, mark.node).len(), starts(&nodes, mark.warn).len()), (1, 1));
    let dashes = nodes.iter().filter(|s| matches!(s, Shape::LineSegment { stroke, .. } if stroke.color == mark.warn)).count();
    assert!(dashes > 6, "a dashed ring where the others begin: {dashes}");
}

/// A closed path of two curves that meet at the node 3, and a line back.
fn bowl(marked: bool, handle: f64) -> ModelShape {
    let points = [(-300.0, 300.0), (-300.0, 120.0), (-100.0, 0.0), (0.0, 0.0), (handle, 0.0), (400.0, 150.0), (400.0, 400.0)];
    let kind = |n: usize| if n.is_multiple_of(3) { NodeKind::Curve } else { NodeKind::OffCurve };
    let mut nodes: Vec<Node> = points.iter().enumerate().map(|(n, &(x, y))| Node::new(x, y, kind(n))).collect();
    nodes[0].kind = NodeKind::Line;
    nodes[3].smooth = true;
    nodes[3].set_super_smooth(marked);
    ModelShape::Path(Path::new(true, nodes))
}

/// A super-smooth node is a star where it was drawn, with a dot where the outline passes and the drawn path under the
/// outline. One that has no such place is the ordinary node it is, with the outline of a star behind it.
#[test]
fn a_super_smooth_node_is_a_star_with_the_drawn_path_and_a_dot() {
    // Marked, the length of a handle, and whether the outline passes elsewhere.
    for (marked, handle, elsewhere) in [(false, 250.0, false), (true, 250.0, true), (true, 0.0, false)] {
        for edged in [false, true] {
            let what = format!("marked: {marked}, handle: {handle}, marks with an edge: {edged}");
            let mut app = app();
            app.session
                .edit("a path", |font| {
                    font.glyph_mut("A")?.layers[0].shapes = vec![bowl(marked, handle)];
                    Ok(())
                })
                .unwrap();
            app.drain();
            edit(&mut app, "A");
            shell(&mut app, "view.setZoom", json!({"size": 1000, "center": [50, 200]}));
            if edged {
                hollow(&mut app);
            }
            let t = app.models.canvas_tokens.clone();
            let shapes = painted(&app, paint::nodes::shapes);
            let stars: Vec<Pos2> = shapes
                .iter()
                .filter_map(|s| match s {
                    Shape::Vec(parts) => parts.iter().find_map(|p| if let Shape::Mesh(m) = p { Some(m.vertices[0].pos) } else { None }),
                    _ => None,
                })
                .collect();
            let radius = |s: &Shape| if let Shape::Circle(c) = s { Some((c.center, c.radius)) } else { None };
            let circles: Vec<(Pos2, f32)> = shapes.iter().filter_map(radius).collect();
            let dots: Vec<Pos2> = circles.iter().filter(|(_, r)| *r < t.handle_radius * 0.9).map(|(at, _)| *at).collect();
            let smooth = circles.iter().filter(|(_, r)| *r == t.smooth_node_radius).count();
            let drawn = count(&painted(&app, paint::outline::shapes), t.handle_line);
            let has = usize::from(elsewhere);
            assert_eq!((stars.len(), dots.len(), drawn, smooth), (has, has, has, 1 - has), "{what}");
            let gray =
                |s: &Shape| matches!(s, Shape::Path(p) if p.closed && p.points.len() == 10 && p.stroke.color == ColorMode::Solid(t.handle_line));
            let node = shapes.iter().position(|s| radius(s).is_some_and(|(_, r)| r == t.smooth_node_radius));
            let behind = shapes.iter().position(gray);
            assert_eq!(behind.is_some(), marked && !elsewhere, "{what}");
            assert!(behind.is_none() || behind < node, "{what}: the star lies under the node");
            if elsewhere {
                assert!((stars[0] - dots[0]).length() > 2.0, "{what}: {stars:?} {dots:?}");
            }
            shell(&mut app, "view.showNodes", json!({"on": false}));
            assert_eq!(count(&painted(&app, paint::outline::shapes), t.handle_line), 0, "{what}: without nodes only the outline shows");
        }
    }
}

/// The key on a corner between two lines changes nothing, and the status line says why.
#[test]
fn the_super_smooth_key_beside_a_line_says_why_it_does_nothing() {
    let mut app = app();
    run(&mut app, "path.addRectangle", json!({"glyph": "A", "x": 0, "y": 0, "width": 200, "height": 200}));
    edit(&mut app, "A");
    shell(&mut app, "selection.set", json!({"points": [[0, 0]]}));
    let before = layer_a(&app);
    let _ = crate::control::dispatch(&mut app, "ui.key", &json!({"key": "Return", "alt": true, "shift": true}));
    app.drain();
    assert!(app.status.contains("only a node between two curves"), "{}", app.status);
    assert_eq!(layer_a(&app), before);
}
