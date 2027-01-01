//! *Show Image*: the picture behind the open letter, as its mask and its adjustments show it. Only what lies in the window is
//! calculated ([`glyphcraft_widgets::scans`]); a file that is missing or can't be drawn shows a mark in its place.

use std::sync::Arc;

use egui::epaint::Vertex;
use egui::{Align2, Color32, FontId, Id, Mesh, Pos2, Rect, Shape, Stroke, StrokeKind, TextureHandle, Ui, Vec2, pos2, vec2};
use glyphcraft_kit::engine::model::{self, Image, Layer, LayerSide};
use glyphcraft_kit::engine::scan_view::{self, Look};
use glyphcraft_kit::size;
use glyphcraft_tools::image::ImageGeom;
use glyphcraft_widgets::scans::{File, Have, Page as Read, Scans, Shown, Slot};
use kurbo::Affine;

use crate::open::Open;
use crate::{IMAGE, Page};

/// How a file whose opacity isn't said is drawn, in percent, and how much of that a locked one keeps.
const FAINT: f64 = 50.0;
const LOCKED: f32 = 0.5;
/// The side of the mark for a file that isn't there.
pub(crate) const MARK: f32 = 48.0;
/// Half the side of a handle.
const KNOB: f32 = 2.5;

/// How strongly the rest of a picture shows around its mask while that is open.
const AROUND: f32 = 0.3;
/// The room that is calculated around what is seen of a picture, as a part of it.
const ROOM: f64 = 0.25;

fn of_side(layer: &Layer, side: LayerSide) -> Option<(&Image, bool)> {
    let (image, shapes) = match side {
        LayerSide::Foreground => (layer.info.image.as_ref()?, layer.shapes.as_slice()),
        LayerSide::Background => {
            let background = layer.info.background.as_ref()?;
            (background.image.as_ref()?, background.shapes.as_slice())
        }
        // Its image is that of the side it belongs to.
        LayerSide::Mask | LayerSide::BackgroundMask => return None,
    };
    let empty = !shapes.iter().any(|shape| matches!(shape, model::Shape::Path(_) | model::Shape::Component(_)));
    Some((image, empty))
}

/// Draws the pictures of the open letter: those of the further backgrounds that are seen, that of the front, and over it that of the
/// background while one works there. `selected` is `true` while the one in hand is selected.
pub(crate) fn paint(ui: &Ui, page: &Page<'_>, selected: bool) {
    let Some(open) = Open::of(page) else { return };
    let own = open.glyph.layers.iter().find(|layer| layer.id == open.layer.id).unwrap_or(&open.layer);
    let seen = |layer: &&Layer| layer.id != own.id && layer.info.visible && layer.lies_behind(&open.master.id);
    for behind in open.glyph.layers.iter().filter(seen).filter(|_| page.cx.is_on(IMAGE)) {
        if let Some(image) = &behind.info.image {
            draw(ui, &open, (behind, LayerSide::Foreground), image);
        }
    }
    let sides = [LayerSide::Foreground, LayerSide::Background];
    for side in sides.into_iter().filter(|side| *side == LayerSide::Foreground || *side == open.side.of_image()) {
        let Some((image, empty)) = of_side(own, side) else { continue };
        // The picture whose mask is open is what one looks at.
        if !empty && !page.cx.is_on(IMAGE) && open.side != side.of_mask() {
            continue;
        }
        let geom = draw(ui, &open, (own, side), image);
        if let Some(geom) = geom.filter(|geom| selected && !geom.locked && side == open.side) {
            frame(ui, &open, &geom);
        }
    }
}

fn draw(ui: &Ui, open: &Open<'_>, (layer, side): (&Layer, LayerSide), image: &Image) -> Option<ImageGeom> {
    let (cx, scans) = (open.page.cx, Scans::of(ui.ctx()));
    let corner = ImageGeom::new(image, None).affine * kurbo::Point::ZERO;
    let have = match &image.path {
        Some(path) => {
            let file = File { font: open.doc.id, master: layer.master.clone(), path: path.clone(), page: image.page.unwrap_or(1) };
            scans.file(ui, cx, &file)
        }
        None => Have::Nothing,
    };
    let alpha = (image.alpha.filter(|alpha| alpha.is_finite()).unwrap_or(FAINT).clamp(0.0, 100.0) / 100.0) as f32;
    let color = Color32::WHITE.gamma_multiply(if image.locked { alpha * LOCKED } else { alpha });
    let slot = |around: bool| Slot { id: Id::unique(("scan", open.doc.id, &open.glyph.name, &layer.id, side, around)), rank: u8::from(around) };
    let read = match have {
        Have::Reading => {
            // A file that changed shows as it was until it is read.
            if let Some(shown) = scans.last(ui.ctx(), slot(false)) {
                part(ui, open, image, &shown, color);
            }
            return None;
        }
        Have::Other(format) => {
            mark(ui, open, open.at(corner.x, corner.y), Some(&format!("{format:?}").to_uppercase()));
            return None;
        }
        Have::Nothing => {
            mark(ui, open, open.at(corner.x, corner.y), None);
            return None;
        }
        Have::Ready(read) => read,
    };
    let geom = ImageGeom::new(image, read.size());
    let font = &open.doc.font;
    // Clear pixels stay clear where nothing is calculated.
    if let Some(whole) = read.whole.as_ref().filter(|_| read.opened.is_none() || !scan_view::is_changed(font, image)) {
        uncut(ui, open, &geom, whole, color)?;
        return Some(geom);
    }
    let opened = read.opened.as_ref()?;
    let size = opened.scan.size();
    let look = scan_view::look(font, image, size, opened.unit).ok()?;
    if open.side == side.of_mask() && look.mask.is_some() {
        let around = Look { mask: None, ..look.clone() };
        seen(ui, open, (&scans, slot(true)), &read, (image, &around), color.gamma_multiply(AROUND));
    }
    seen(ui, open, (&scans, slot(false)), &read, (image, &look), color);
    Some(geom)
}

/// Draws what of a scan lies in the window.
fn seen(ui: &Ui, open: &Open<'_>, (scans, slot): (&Scans, Slot), read: &Arc<Read>, (image, look): (&Image, &Look), color: Color32) -> Option<()> {
    let area = look.area(read.opened.as_ref()?.scan.size())?;
    let screen = Affine::new([open.scale, 0.0, 0.0, -open.scale, f64::from(open.origin.x), f64::from(open.origin.y)]) * look.to_font;
    let window = ui.clip_rect();
    let window = kurbo::Rect::new(f64::from(window.left()), f64::from(window.top()), f64::from(window.right()), f64::from(window.bottom()));
    let needs = screen.inverse().transform_rect_bbox(window).expand().intersect(area);
    if !(needs.width() >= 1.0 && needs.height() >= 1.0) {
        return None;
    }
    let room = needs.inflate((needs.width() * ROOM).ceil(), (needs.height() * ROOM).ceil()).intersect(area);
    // In steps, so that a little zooming needs no new picture.
    let by = 1.0 / (screen.determinant().abs().sqrt() * f64::from(ui.ctx().pixels_per_point()));
    let by = ((by.log2() * 2.0).floor() / 2.0).exp2();
    let shown = scans.part(ui.ctx(), slot, read, look, (needs, room), by)?;
    part(ui, open, image, &shown, color);
    Some(())
}

/// Draws a part where the picture lies now.
fn part(ui: &Ui, open: &Open<'_>, image: &Image, shown: &Shown, color: Color32) {
    let place = image.transform.affine() * shown.place;
    let corner = |x: f32, y: f32| {
        let at = place * kurbo::Point::new(f64::from(x), f64::from(y));
        Vertex { pos: open.at(at.x, at.y), uv: pos2(x, y), color }
    };
    quad(ui, &shown.texture, [corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0)]);
}

/// Draws a picture from a texture of the whole file.
fn uncut(ui: &Ui, open: &Open<'_>, geom: &ImageGeom, (texture, [width, height]): &(TextureHandle, [u32; 2]), color: Color32) -> Option<()> {
    let (width, height) = (f64::from(*width), f64::from(*height));
    let part = geom.visible()?;
    let [a, b, c, d] = corners(open, geom)?;
    // The rows of the pixels run down, the picture's own y runs up.
    let corner = |x: f64, y: f64, pos: Pos2| Vertex { pos, uv: pos2((x / width) as f32, (1.0 - y / height) as f32), color };
    quad(ui, texture, [corner(part.x0, part.y0, a), corner(part.x1, part.y0, b), corner(part.x1, part.y1, c), corner(part.x0, part.y1, d)]);
    Some(())
}

fn quad(ui: &Ui, texture: &TextureHandle, corners: [Vertex; 4]) {
    if corners.iter().any(|corner| !corner.pos.is_finite()) {
        return;
    }
    let mut mesh = Mesh::with_texture(texture.id());
    mesh.vertices.extend(corners);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(Shape::mesh(mesh));
}

/// The corners of what is seen of a picture, on the screen.
fn corners(open: &Open<'_>, geom: &ImageGeom) -> Option<[Pos2; 4]> {
    let corners = geom.corners()?.map(|corner| open.at(corner.x, corner.y));
    corners.iter().all(|at| at.x.abs() < 1e6 && at.y.abs() < 1e6).then_some(corners)
}

/// The edge of the selected picture with its eight handles.
fn frame(ui: &Ui, open: &Open<'_>, geom: &ImageGeom) {
    let Some(corners) = corners(open, geom) else { return };
    let look = &open.page.look;
    ui.painter().add(Shape::closed_line(corners.to_vec(), Stroke::new(1.0, look.hand)));
    for (_, knob) in geom.knobs() {
        let square = Rect::from_center_size(open.at(knob.x, knob.y), Vec2::splat(2.0 * KNOB));
        ui.painter().rect(square, 0.0, look.paper, Stroke::new(1.0, look.hand), StrokeKind::Middle);
    }
}

/// The mark for a picture that can't be drawn: a square with a cross, or with the name of its format.
fn mark(ui: &Ui, open: &Open<'_>, at: Pos2, format: Option<&str>) {
    if !(at.x.abs() < 1e6 && at.y.abs() < 1e6) {
        return;
    }
    let (painter, look) = (ui.painter(), &open.page.look);
    let rect = Rect::from_min_size(pos2(at.x, at.y - MARK), vec2(MARK, MARK));
    let stroke = Stroke::new(1.0, look.dot);
    painter.rect(rect, 0.0, look.pane, stroke, StrokeKind::Inside);
    match format {
        Some(format) => {
            painter.text(rect.center(), Align2::CENTER_CENTER, format, FontId::proportional(size::SMALL), look.quiet);
        }
        None => {
            painter.line_segment([rect.left_top(), rect.right_bottom()], stroke);
            painter.line_segment([rect.right_top(), rect.left_bottom()], stroke);
        }
    }
    let words =
        if format.is_some() { "This kind of picture isn\u{2019}t drawn" } else { "The file of this picture is missing or can\u{2019}t be read" };
    if ui.rect_contains_pointer(rect) && !ui.input(|input| input.pointer.any_down()) {
        egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), ui.scope_id().with("picture"), rect).show(|ui| ui.label(words));
    }
}
