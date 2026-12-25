//! What a click on the paper means for the letter that is drawn.

use craft::behavior::kurbo::Shape as _;
use glyphcraft_model::Shape;
use glyphcraft_tools::node_facts::{locked_handle, on_lock};

use crate::app::GlyphCraftApp;
use crate::app::models::canvas::EditedGlyph;
use crate::canvas::camera::Camera;
use crate::canvas::tools::tokens::ToolTokens;
use crate::shell::view::ZOOM_RANGE;

/// Whether the edited letter has something under `at`: a point or an anchor that shows, its black, or the lock beside a handle.
pub fn touches(glyph: &EditedGlyph, app: &GlyphCraftApp, at: egui::Pos2) -> bool {
    let camera = Camera::new(app.view.canvas, glyph.ascender);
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
    if app.tools.view.locks && locked_handle(&glyph.layer, &app.tools.selection).is_some_and(|locked| on_lock(&locked, &view, on)) {
        return true;
    }
    let anchors = shown.anchors && glyph.layer.anchors.iter().any(|a| near(a.x, a.y));
    points || anchors || glyph.outline.contains(p)
}
