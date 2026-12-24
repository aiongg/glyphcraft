//! What a click on the paper means for the letter that is drawn.

use craft::behavior::kurbo::Shape as _;
use glyphcraft_model::Shape;

use crate::app::GlyphCraftApp;
use crate::app::models::canvas::EditedGlyph;
use crate::canvas::camera::Camera;
use crate::canvas::tools::tokens::ToolTokens;
use crate::shell::view::ZOOM_RANGE;

/// Whether the edited letter has something under `at`: a point, an anchor or its black.
pub fn touches(glyph: &EditedGlyph, app: &GlyphCraftApp, at: egui::Pos2) -> bool {
    let camera = Camera::new(app.view.canvas, glyph.ascender);
    let p = camera.to_font(at);
    let reach = f64::from(ToolTokens::standard().hit_tolerance) / camera.scale().max(*ZOOM_RANGE.start());
    let near = |x: f64, y: f64| (x - p.x).hypot(y - p.y) <= reach;
    let points = glyph.layer.shapes.iter().any(|s| match s {
        Shape::Path(path) => path.nodes.iter().any(|n| near(n.x, n.y)),
        _ => false,
    });
    let anchors = glyph.layer.anchors.iter().any(|a| near(a.x, a.y));
    points || anchors || glyph.outline.contains(p)
}
