//! What a click on the paper means for the letter that is drawn.

use craft::behavior::kurbo::Shape as _;
use glyphcraft_model::Shape;
use glyphcraft_tools::bbox::{knob_points, shown_box};
use glyphcraft_tools::node_facts::{locked_handle, on_lock};
use glyphcraft_tools::{Hit, hit_test_with_corners, pick_test};

use crate::app::GlyphCraftApp;
use crate::app::context_menu::scene_of;
use crate::app::models::canvas::EditedGlyph;
use crate::canvas::camera::Camera;
use crate::canvas::images;
use crate::canvas::tools::apply;
use crate::canvas::tools::tokens::ToolTokens;
use crate::shell::view::ZOOM_RANGE;

/// Whether the edited letter has something under `at`: a point or an anchor that shows, its black, or the lock beside a handle.
pub fn touches(glyph: &EditedGlyph, app: &GlyphCraftApp, at: egui::Pos2) -> bool {
    let camera = Camera::new(app.view.canvas, glyph.ascender).placed(app.view.place());
    let p = camera.to_font(at);
    let reach = f64::from(ToolTokens::standard().hit_tolerance) / camera.scale().max(*ZOOM_RANGE.start());
    let near = |x: f64, y: f64| (x - p.x).hypot(y - p.y) <= reach;
    let shown = crate::canvas::tools::scene_options(&app.view);
    let points = shown.nodes
        && glyph.layer.shapes.iter().any(|s| match s {
            Shape::Path(path) => path.nodes.iter().any(|n| near(n.x, n.y)),
            _ => false,
        });
    let view = crate::canvas::tools::apply::tools_view(&camera);
    let on = glyphcraft_geom::Point::new(p.x, p.y);
    if app.tools.view.locks && locked_handle(&glyph.layer, &app.view.selected().selection).is_some_and(|locked| on_lock(&locked, &view, on)) {
        return true;
    }
    let anchors = shown.anchors && glyph.layer.anchors.iter().any(|a| near(a.x, a.y));
    points || anchors || glyph.outline.contains(p)
}

/// Whether a press of Select at `at` takes something of the edited letter wherever it stands on the paper, also in the room
/// of another letter: what the tool picks there (a node, a handle, a segment, an anchor, a component, a guide), a handle of
/// a smart component, or a knob of the box around what is selected.
pub fn takes_press(app: &GlyphCraftApp, at: egui::Pos2) -> bool {
    let Some((scene, selection)) = scene_of(app) else { return false };
    let camera = apply::camera(app);
    let view = apply::tools_view(&camera);
    let p = camera.to_font(at);
    let on = glyphcraft_geom::Point::new(p.x, p.y);
    let reach = f64::from(ToolTokens::standard().hit_tolerance);
    let near = |p: glyphcraft_geom::Point| (view.to_screen(p) - view.to_screen(on)).hypot() <= reach;
    pick_test(&scene, &view, on, reach, true).is_some()
        || app.tools.smart.handles.iter().any(|handle| near(handle.at))
        || (app.view.display.bounding_box
            && shown_box(&scene, selection).is_some_and(|room| knob_points(room, view.units(1.0)).iter().any(|(_, knob)| near(*knob))))
}

/// Whether a component of the edited letter is under `at`. A locked one takes no press, and a double click still opens it.
pub fn on_component(app: &GlyphCraftApp, at: egui::Pos2) -> bool {
    let Some((scene, _)) = scene_of(app) else { return false };
    let camera = apply::camera(app);
    let p = camera.to_font(at);
    let on = glyphcraft_geom::Point::new(p.x, p.y);
    let hit = hit_test_with_corners(&scene, &apply::tools_view(&camera), on, f64::from(ToolTokens::standard().hit_tolerance));
    hit.is_some_and(|hit| matches!(hit.hit, Hit::Component { .. }))
}

/// Whether the image of the edited letter is under `at` and takes a press there.
pub fn on_image(app: &GlyphCraftApp, at: egui::Pos2) -> bool {
    let p = apply::camera(app).to_font(at);
    let on = glyphcraft_geom::Point::new(p.x, p.y);
    images::current(app).is_some_and(|(_, image, shows)| shows && !image.locked && image.contains(on))
}
