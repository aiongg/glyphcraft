//! The selection's bounding box with its knobs, and the point transformations are about.
//!
//! | Item | Drawn as | When |
//! |---|---|---|
//! | bounding box | a rectangle a few points outside the selection, `bounding_box` | the Select tool, View › Show Bounding Box on, more than one item or a whole shape selected |
//! | knobs | eight filled squares on its corners and side centres | with the box, unless the glyph is locked |
//! | origin | a ring with a crosshair, `transform_origin` | the Rotate and Scale tools: the point that a drag, the buttons and the menu turn or scale about |
//! | reference point | a crosshair, `transform_origin` | other tools, while the origin is a placed point |
//!
//! [`refresh`] works out what to draw when the document, the selection, the tool or the origin changed; positions come
//! from [`glyphcraft_tools::bbox`], so the box and its knobs are where the Select tool finds them. Text mode draws none.
//! A selected image has a box of its own (`canvas::images`).

use egui::{Pos2, Rect as ScreenRect, Shape, Stroke, Vec2};
use glyphcraft_engine::cmd::transform::tool_origin;
use glyphcraft_geom::{Point, Rect};
use glyphcraft_tools::Selection;
use glyphcraft_tools::bbox::{drawn_box, knob_points, shown_box};

use super::layers::PaintCx;
use super::paint::screen;
use super::tools::{Target, scene, target};
use crate::app::GlyphCraftApp;
use crate::shell::palette::{OriginMode, TransformSettings};

/// The point a transformation is about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Origin {
    pub at: Point,
    /// The Rotate or Scale tool is chosen: a drag is about this point.
    pub active: bool,
}

/// What the canvas marks around the selection, in font units.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    /// The selection's box, as measured; it is drawn a few points outside.
    pub frame: Option<Rect>,
    pub knobs: bool,
    pub origin: Option<Origin>,
    /// The selected smart components' handles (`canvas::smart`).
    pub handles: Vec<Point>,
}

/// What the marks were worked out from.
#[derive(Clone, Debug, PartialEq)]
pub struct MarksKey {
    doc: Option<(u64, u64)>,
    target: Target,
    selection: Selection,
    focus: Option<Vec<usize>>,
    tool: &'static str,
    boxed: bool,
    image: bool,
    transform: TransformSettings,
    interaction: bool,
}

/// Brings `ToolView::marks` up to date. Runs after each drain.
pub fn refresh(app: &mut GlyphCraftApp) {
    let target = target(&app.session, &app.view).filter(|_| !super::text::text_mode(&app.view));
    let Some(target) = target else {
        app.tools.marks_key = None;
        if app.tools.view.marks != Marks::default() {
            app.tools.view.marks = Marks::default();
        }
        return;
    };
    let key = MarksKey {
        doc: app.session.active().map(|d| (d.id, d.revision)),
        target,
        selection: app.view.selected().selection.clone(),
        focus: app.view.selected().focus.clone(),
        tool: app.tools.toolbox.base_id(),
        boxed: app.view.display.bounding_box,
        image: app.view.selected().image,
        transform: app.view.palette.transform.clone(),
        interaction: app.session.interaction().is_some(),
    };
    if app.tools.marks_key.as_ref() == Some(&key) {
        return;
    }
    let marks = marks(app, &key);
    app.tools.view.marks = marks;
    app.tools.marks_key = Some(key);
}

fn marks(app: &mut GlyphCraftApp, key: &MarksKey) -> Marks {
    crate::canvas::smart::update(&mut app.tools.smart, &app.session, &app.view, &app.view.selected().selection);
    let mut out = Marks { handles: app.tools.smart.handles.iter().map(|h| h.at).collect(), ..Marks::default() };
    let freehand = matches!(key.tool, "rotate" | "scale");
    let boxed = key.boxed && key.tool == "select" && !key.image && (key.selection.len() > 1 || !key.selection.shapes.is_empty());
    let placed = key.transform.mode == OriginMode::Reference && key.transform.point.is_some();
    // A placed image is no part of the box, so a point of the box is none of it.
    let marked = placed || (freehand && !key.image);
    let data = app.session.glyph_data().ok();
    if (boxed || marked)
        && let Ok(font) = app.session.font()
        && let Some(scene) = scene(font, data.as_deref(), &app.view, app.view.selected().focus.as_ref())
    {
        if boxed {
            out.frame = shown_box(&scene, &key.selection);
            out.knobs = !scene.locked;
        }
        if marked {
            let fixed = tool_origin(&key.transform.origin_param(), font, data.as_deref(), &scene, &key.selection);
            out.origin = fixed.at(&scene, &key.selection).map(|at| Origin { at, active: freehand });
        }
    }
    // A drag is about the point the origin had when it began.
    if freehand
        && marked
        && key.interaction
        && let Some(began) = app.tools.view.marks.origin.filter(|o| o.active)
    {
        out.origin = Some(began);
    }
    out
}

/// The paint layer of the box, its knobs and the origin.
pub fn paint(cx: &PaintCx<'_>) {
    cx.painter.extend(shapes(cx));
}

pub fn shapes(cx: &PaintCx<'_>) -> Vec<Shape> {
    let t = cx.tokens.tools;
    let marks = &cx.tools.marks;
    let mut out = Vec::new();
    let units = 1.0 / cx.camera.scale();
    if let Some(frame) = marks.frame.filter(|_| units.is_finite() && units > 0.0) {
        let r = drawn_box(frame, units);
        let corners: Option<Vec<Pos2>> = [[r.x0, r.y0], [r.x1, r.y0], [r.x1, r.y1], [r.x0, r.y1]].iter().map(|p| screen(cx, *p)).collect();
        if let Some(corners) = corners {
            out.push(Shape::closed_line(corners, Stroke::new(t.bounding_box_width, t.bounding_box)));
        }
        if marks.knobs {
            let knobs = knob_points(frame, units).into_iter().filter_map(|(_, p)| screen(cx, [p.x, p.y]));
            out.extend(knobs.map(|at| Shape::rect_filled(ScreenRect::from_center_size(at, Vec2::splat(t.knob_size)), 0.0, t.bounding_box)));
        }
    }
    if let Some(origin) = marks.origin
        && let Some(at) = screen(cx, [origin.at.x, origin.at.y])
    {
        let stroke = Stroke::new(t.selection_width, t.transform_origin);
        let arm = if origin.active { t.transform_origin_radius * 1.6 } else { t.transform_origin_radius };
        out.push(Shape::line_segment([at - Vec2::new(arm, 0.0), at + Vec2::new(arm, 0.0)], stroke));
        out.push(Shape::line_segment([at - Vec2::new(0.0, arm), at + Vec2::new(0.0, arm)], stroke));
        if origin.active {
            out.push(Shape::circle_stroke(at, t.transform_origin_radius, stroke));
        }
    }
    out
}
