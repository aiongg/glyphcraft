//! What of the drawing is in sight, and what a click beside the letter means.

use craft::behavior::CanvasView;
use craft::behavior::kurbo::{Point, Shape as _};
use egui::{Order, Rect, Ui};
use glyphcraft_model::Shape;

use crate::app::GlyphCraftApp;
use crate::app::models::canvas::EditedGlyph;
use crate::app::models::text as model;
use crate::canvas::camera::Camera;
use crate::canvas::tools::tokens::ToolTokens;
use crate::shell::view::ZOOM_RANGE;

/// The room over the ascender, as a part of the paper's height, and under the descender, in points: the numbers of the
/// letter stand there.
const OVER: f64 = 0.14;
const UNDER: f64 = 44.0;

/// Puts the letter in the middle of `paper`, at the size it has or, with `fit`, as large as the lines of the font
/// leave room for.
pub fn centre(view: &mut CanvasView, paper: Rect, glyph: &EditedGlyph, fit: bool) {
    let high = f64::from(paper.height());
    let span = (glyph.ascender - glyph.descender).max(1.0);
    if !(paper.is_positive() && high.is_finite() && span.is_finite() && glyph.width.is_finite()) {
        return;
    }
    if !view.rect.is_positive() {
        // The canvas has not drawn yet; without a place on screen it would fit the letter its own way.
        view.rect = paper;
    }
    let over = high * OVER;
    if fit {
        view.zoom = ((high - over - UNDER).max(40.0) / span).clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
    }
    let down = (over - UNDER) / 2.0;
    view.center = Point::new(glyph.width / 2.0, span / 2.0 - down / view.zoom.max(*ZOOM_RANGE.start()));
}

/// Whether the canvas has drawn the word and the letter `held` as they are now.
pub fn is_drawn(app: &GlyphCraftApp, held: &str) -> bool {
    app.models.canvas.glyph.as_ref().is_some_and(|g| g.name == held) && app.models.text.key == model::key(&app.session, &app.view)
}

/// The letter of the word a click of this pass went to: another one than the edited letter, with nothing of the edited
/// letter under the pointer. A drag is no click: a frame may begin on a neighbour.
pub fn neighbour(ui: &Ui, paper: Rect, app: &GlyphCraftApp) -> Option<usize> {
    if !super::peeks::selects(app.view.tool) {
        return None;
    }
    let at = ui.input(|i| (i.pointer.primary_clicked() && i.modifiers.is_none()).then(|| i.pointer.interact_pos()).flatten())?;
    if !paper.contains(at) || ui.ctx().layer_id_at(at).is_some_and(|l| l.order != Order::Background) {
        return None;
    }
    let text = &app.models.text;
    let layout = text.layout.as_ref().filter(|_| text.shown)?;
    let glyph = app.models.canvas.glyph.as_ref()?;
    let camera = Camera::new(app.view.canvas, glyph.ascender);
    let p = camera.to_font(at);
    if !(p.x.is_finite() && p.y.is_finite()) {
        return None;
    }
    let [ox, oy] = text.origin;
    let item = model::item_at(layout, p.x + ox, p.y + oy).filter(|i| Some(*i) != text.edited)?;
    (!touches(glyph, app, at)).then_some(item)
}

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
