//! Crop Picture: the frame on the picture behind a letter. Its knobs move its edges, a drag inside it moves all of it, Enter keeps
//! it and Escape leaves the picture as it was. Meanwhile all of the picture shows, pale outside the frame.

use egui::{CursorIcon, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use glyphcraft_geom::{Affine, Point, Rect as Area};
use glyphcraft_model::LayerSide;
use glyphcraft_tools::Modifiers;
use glyphcraft_tools::image::{DragKind, ImageDrag, ImageGeom};
use glyphcraft_window::edit::Crop;
use serde_json::{Map, Value};

use super::Draw;
use crate::canvas;
use crate::canvas::images::PlacedImage;
use crate::canvas::images::files::Loaded;
use crate::canvas::images::tokens::ImageTokens;
use crate::places::PlaceCx;
use crate::places::tokens::Look;

/// What was done to the frame.
pub enum Cropped {
    /// It is elsewhere: `[x, y, width, height]` in the picture's pixels.
    Frame([f64; 4]),
    Keep,
    Leave,
}

/// Side of what takes a press on a knob, in screen points.
const GRIP: f32 = 14.0;
/// The share of the paper's colour that lies over what the frame cuts off.
const WASH: f32 = 0.7;

/// All of a picture as `image.getInfo` tells of it, in its pixels. `None` while its size is unknown.
pub(crate) fn whole_of(image: &Value) -> Option<[f64; 4]> {
    let number = |key: &str| image.get(key).and_then(Value::as_f64);
    Some([0.0, 0.0, number("pixelWidth")?, number("pixelHeight")?])
}

/// The part that shows of it: its crop as far as it lies on the picture, else all of it.
pub(crate) fn frame_of(image: &Value) -> Option<[f64; 4]> {
    let whole @ [_, _, width, height] = whole_of(image)?;
    let stored: Option<Vec<f64>> = image.get("crop").and_then(Value::as_array).map(|crop| crop.iter().filter_map(Value::as_f64).collect());
    let Some([x, y, w, h]) = stored.and_then(|crop| <[f64; 4]>::try_from(crop).ok()) else { return Some(whole) };
    let cut = Area::new(x, y, x + w, y + h).intersect(Area::new(0.0, 0.0, width, height));
    Some(if cut.width() > 0.0 && cut.height() > 0.0 { [cut.x0, cut.y0, cut.width(), cut.height()] } else { whole })
}

/// The parts of `whole` around `hole`, which lies in it.
fn around(whole: Area, hole: Area) -> impl Iterator<Item = Area> {
    [
        Area::new(whole.x0, whole.y0, whole.x1, hole.y0),
        Area::new(whole.x0, hole.y1, whole.x1, whole.y1),
        Area::new(whole.x0, hole.y0, hole.x0, hole.y1),
        Area::new(hole.x1, hole.y0, whole.x1, hole.y1),
    ]
    .into_iter()
    .filter(|part| part.width() > 0.0 && part.height() > 0.0)
}

/// The corners of `part` of a picture on the screen; `place` maps the picture's pixels there.
fn corners(part: Area, place: Affine) -> Vec<Pos2> {
    let at = |x, y| {
        let p = place * Point::new(x, y);
        Pos2::new(p.x as f32, p.y as f32)
    };
    vec![at(part.x0, part.y0), at(part.x1, part.y0), at(part.x1, part.y1), at(part.x0, part.y1)]
}

impl Draw {
    /// The frame `crop` over the canvas in `room`. It leaves when its picture is not the one the canvas can change any more.
    pub(super) fn cropping(&mut self, ui: &mut Ui, room: Rect, crop: &Crop, cx: &mut PlaceCx<'_>) -> Option<Cropped> {
        let look = Look::of(ui);
        let app = cx.old_window();
        let Some((target, geom, on)) = canvas::images::current(app) else { return Some(Cropped::Leave) };
        let same = *target.glyph == *crop.glyph && target.layer == crop.layer && target.side == LayerSide::Foreground;
        let Ok(font) = app.session.font() else { return Some(Cropped::Leave) };
        if !same || !on || geom.locked || font.glyph(&crop.glyph).is_none_or(|glyph| glyph.info.locked) {
            return Some(Cropped::Leave);
        }
        let image = canvas::tools::active_layer(font, &app.view).and_then(|layer| canvas::images::side_image(layer, LayerSide::Foreground));
        // Another file on the layer is another picture than the one the frame was put on.
        let Some(image) = image.filter(|image| image.path.as_deref() == Some(crop.path.as_str())) else { return Some(Cropped::Leave) };
        let loaded = app.images.files.peek(&crop.path);
        if matches!(loaded, Some(Loaded::Failed(_) | Loaded::Unsupported { .. })) {
            return Some(Cropped::Leave);
        }
        let picture = PlacedImage::new(image, loaded);
        // The file may still be read; and only the letters show while Space is held.
        let (width, height) = geom.size?;
        if self.clean || app.models.canvas.glyph.is_none() {
            return None;
        }
        let framed = ImageGeom { crop: Some(crop.rect), ..geom.clone() };
        let (whole, shown, frame) = (Area::new(0.0, 0.0, width, height), geom.visible()?, framed.visible()?);
        let camera = canvas::tools::apply::camera(app);
        let to_screen = camera.affine();
        let place = to_screen * geom.affine;
        if !place.as_coeffs().iter().all(|v| v.is_finite()) {
            return None;
        }
        let painter = ui.painter().with_clip_rect(room);
        let t = ImageTokens::standard();
        // What the crop leaves out now; the canvas draws the rest.
        for part in around(whole, shown) {
            canvas::images::draw(&painter, &PlacedImage { visible: Some(part), ..picture.clone() }, to_screen, &t);
        }
        let wash = look.paper.gamma_multiply(WASH);
        for part in around(whole, frame) {
            painter.add(Shape::convex_polygon(corners(part, place), wash, Stroke::NONE));
        }
        painter.add(Shape::closed_line(corners(frame, place), Stroke::new(t.outline_width, look.hold)));

        let id = ui.scope_id().with("glyphcraftCrop");
        let mut wish = None;
        // These sense clicks too, or the press would reach the canvas under them, where a tool would move the picture. The picture
        // takes it, over that the frame, over that its knobs.
        let under = ui.interact(Rect::from_points(&corners(whole, place)).intersect(room), id.with("picture"), Sense::click_and_drag());
        self.over |= under.hovered() || under.dragged();
        let bounds = Rect::from_points(&corners(frame, place)).intersect(room);
        let inside = ui.interact(bounds, id, Sense::click_and_drag());
        let in_picture = |at: Pos2| framed.to_image(camera.to_font(at));
        if inside.drag_started() {
            let press = ui.input(|i| i.pointer.press_origin()).and_then(in_picture);
            self.crop_press = press.filter(|p| frame.contains(*p)).map(|p| (crop.rect, (p.x, p.y)));
        }
        if inside.dragged()
            && let Some(([x, y, w, h], (from_x, from_y))) = self.crop_press
            && let Some(now) = inside.interact_pointer_pos().and_then(in_picture)
        {
            let x = (x + (now.x - from_x).round()).min(width - w).max(0.0);
            let y = (y + (now.y - from_y).round()).min(height - h).max(0.0);
            wish = Some(Cropped::Frame([x, y, w, h]));
        }
        self.over |= inside.hovered() || inside.dragged();
        for (at, (knob, point)) in framed.knobs().into_iter().enumerate() {
            let spot = camera.to_screen(point);
            if !(spot.x.is_finite() && spot.y.is_finite()) || !room.contains(spot) {
                continue;
            }
            painter.rect_filled(Rect::from_center_size(spot, Vec2::splat(t.knob_size)), 0.0, look.hold);
            let grip = ui.interact(Rect::from_center_size(spot, Vec2::splat(GRIP)), id.with(at), Sense::click_and_drag());
            let grip = grip.on_hover_cursor(CursorIcon::Crosshair);
            if grip.dragged()
                && let Some(to) = grip.interact_pointer_pos()
            {
                let drag = ImageDrag::new(DragKind::Crop(knob), point, framed.clone(), Map::new());
                let rect = drag.invocation(camera.to_font(to), Modifiers::NONE);
                let rect = rect.and_then(|call| serde_json::from_value::<[f64; 4]>(call.params.get("rect")?.clone()).ok());
                wish = rect.map(Cropped::Frame).or(wish);
            }
            self.over |= grip.hovered() || grip.dragged();
        }
        wish.filter(|wish| !matches!(wish, Cropped::Frame(rect) if *rect == crop.rect))
    }
}
