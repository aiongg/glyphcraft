//! Small pictures of a letter, for the rows of Layers: its drawing, or one of its shapes in
//! ink over the rest of the letter in a pale tone. It stands on the row, without paper of its own.

use egui::{Color32, Id, Pos2, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use glyphcraft_kit::engine::model::{Font, Glyph, Image, Layer, LayerSide, Mask, metric};
use glyphcraft_kit::engine::scan_view::Look as Scanned;
use glyphcraft_kit::letters::{BezPath, fill};
use glyphcraft_kit::{Cx, Look, icons, size};
use glyphcraft_widgets::color_paint;
use glyphcraft_widgets::scans::{File, Have, Scans, Slot};
use kurbo::{Affine, Shape as _};

/// The height of a row that has a picture.
pub const ROW: f32 = 28.0;
/// The width of a picture.
pub const WIDTH: f32 = 26.0;
/// The room around a mask in the small pictures of it and its scan, as a part of its size.
const AROUND: f64 = 0.06;

/// The place of a picture at the left end of `room`.
pub fn place(room: Rect) -> Rect {
    Rect::from_min_size(pos2(room.left(), room.top() + 2.0), vec2(WIDTH, room.height() - 4.0))
}

/// Fills `outline`, of a drawing `width` units wide, into the place of a picture.
pub fn paint(ui: &Ui, square: Rect, units_per_em: u16, width: f64, outline: &BezPath, colour: Color32) {
    if !ui.is_rect_visible(square) {
        return;
    }
    let (at, scale) = placed(square, units_per_em, width);
    fill(&ui.painter().with_clip_rect(ui.clip_rect().intersect(square)), outline, at, scale, colour);
}

/// Fills a glyph as `layer` of it shows it into the place of a picture. It is filled once and kept until it changes.
pub fn paint_glyph(ui: &Ui, cx: &Cx<'_>, square: Rect, width: f64, glyph: &str, layer: &str, colour: Color32) {
    let Some(doc) = cx.doc().filter(|_| ui.is_rect_visible(square)) else { return };
    let (at, scale) = placed(square, doc.font.units_per_em, width);
    cx.letters.paint(&ui.painter().with_clip_rect(ui.clip_rect().intersect(square)), doc, glyph, layer, at, scale, colour);
}

/// The colors of a color drawing in the place of a picture. False when `layer` is none.
pub fn paint_color(ui: &Ui, cx: &Cx<'_>, square: Rect, units_per_em: u16, glyph: &Glyph, layer: &Layer) -> bool {
    if !ui.is_rect_visible(square) {
        return false;
    }
    let (at, scale) = placed(square, units_per_em, layer.width);
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(square));
    color_paint::paint(&painter, cx, glyph, layer, at, scale, Look::of(ui).ink)
}

/// Where the origin of a drawing `width` units wide lies in the place, and the points per unit. A wide letter is drawn smaller,
/// so that all of it is there.
fn placed(square: Rect, units_per_em: u16, width: f64) -> (Pos2, f32) {
    let scale = (square.height() / (f32::from(units_per_em.max(1)) * 1.25)).min((square.width() - 2.0) / (width as f32).max(1.0));
    (pos2(square.center().x - width as f32 * scale / 2.0, square.top() + square.height() * 0.74), scale)
}

/// What is known of the file of `image`, which lies on `layer`.
pub fn scan_of(ui: &Ui, cx: &Cx<'_>, layer: &Layer, image: &Image) -> Option<Have> {
    let file = File { font: cx.doc()?.id, master: layer.master.clone(), path: image.path.clone()?, page: image.page.unwrap_or(1) };
    Some(Scans::of(ui.ctx()).file(ui, cx, &file))
}

/// The shape of a mask, whether it is hidden or not, or the part of an image without one.
fn mask_outline(image: &Image) -> Option<BezPath> {
    match &image.mask {
        Some(mask) if mask.hidden => Mask::new(mask.shapes.clone()).outline(),
        _ => image.shown_outline(),
    }
}

/// What of the letter the small pictures of a scan and its mask show: the box of the mask, else that of the letter.
fn part(font: &Font, layer: &Layer, outline: Option<&BezPath>) -> kurbo::Rect {
    let of_mask = outline.map(|outline| outline.bounding_box()).filter(|area| area.is_finite() && area.width() > 0.0 && area.height() > 0.0);
    if let Some(area) = of_mask {
        return area.inflate(area.width() * AROUND, area.height() * AROUND);
    }
    let em = f64::from(font.units_per_em);
    let at = |kind: &str, usual: f64| font.master(&layer.master).map_or(usual, |master| font.metric_pos(master, kind, usual));
    let (low, high) = (at(metric::DESCENDER, -em * 0.2), at(metric::ASCENDER, em * 0.8));
    kurbo::Rect::new(0.0, low, layer.width.max(1.0), high.max(low + 1.0))
}

/// Where the origin of the letter lies when `area` of it fills `square`, and the points per unit.
fn framed(square: Rect, area: kurbo::Rect) -> (Pos2, f32) {
    let scale = (f64::from(square.width()) / area.width()).min(f64::from(square.height()) / area.height());
    let middle = area.center();
    (pos2(square.center().x - (middle.x * scale) as f32, square.center().y + (middle.y * scale) as f32), scale as f32)
}

/// The scan of `image` as it is in its file, around the letter, in the place of a picture.
pub fn paint_scan(ui: &Ui, cx: &Cx<'_>, square: Rect, glyph: &str, (layer, side): (&Layer, LayerSide), image: &Image) {
    let (Some(doc), look) = (cx.doc().filter(|_| ui.is_rect_visible(square)), Look::of(ui)) else { return };
    let (at, scale) = framed(square, part(&doc.font, layer, mask_outline(image).as_ref()));
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(square));
    let place = |p: kurbo::Point| pos2(at.x + p.x as f32 * scale, at.y - p.y as f32 * scale);
    let id = Id::unique(("small scan", ui.ctx().viewport_id(), doc.id, glyph, &layer.id, side));
    let (scans, slot) = (Scans::of(ui.ctx()), Slot { id, rank: 2 });
    let shown = match scan_of(ui, cx, layer, image).unwrap_or(Have::Nothing) {
        Have::Reading => scans.last(ui.ctx(), slot),
        Have::Ready(page) => page.uncut().or_else(|| {
            let opened = page.opened.as_ref()?;
            let (size, unit) = (opened.scan.size(), opened.unit);
            let raw = Scanned { steps: Vec::new(), pivot: kurbo::Point::ZERO, mask: None, to_font: to_font(image, size, unit) };
            let screen = Affine::new([f64::from(scale), 0.0, 0.0, -f64::from(scale), f64::from(at.x), f64::from(at.y)]) * raw.to_font;
            let seen = kurbo::Rect::new(f64::from(square.left()), f64::from(square.top()), f64::from(square.right()), f64::from(square.bottom()));
            let needs = screen.inverse().transform_rect_bbox(seen).expand().intersect(raw.area(size)?);
            if !(needs.width() >= 1.0 && needs.height() >= 1.0) {
                return None;
            }
            let by = 1.0 / (screen.determinant().abs().sqrt() * f64::from(ui.ctx().pixels_per_point()));
            scans.part(ui.ctx(), slot, &page, &raw, (needs, needs), by)
        }),
        Have::Other(_) | Have::Nothing => {
            icons::paint(ui.painter(), square.center(), "picture", size::ICON, look.quiet);
            return;
        }
    };
    if let Some(shown) = shown {
        shown.paint(&painter, image, place, Color32::WHITE);
    }
    ui.painter().rect_stroke(square, 0.0, Stroke::new(1.0, look.edge), StrokeKind::Inside);
}

/// From the pixels of a scan to the letter.
fn to_font(image: &Image, (_, height): (u32, u32), unit: f64) -> Affine {
    image.transform.affine() * Affine::new([unit, 0.0, 0.0, -unit, 0.0, unit * f64::from(height)])
}

/// The mask of `image`, white on black, beside [`paint_scan`] and as large.
pub fn paint_mask(ui: &Ui, square: Rect, font: &Font, layer: &Layer, image: &Image, edge: Color32) {
    if !ui.is_rect_visible(square) {
        return;
    }
    let outline = mask_outline(image);
    let (at, scale) = framed(square, part(font, layer, outline.as_ref()));
    ui.painter().rect_filled(square, 0.0, Color32::BLACK);
    if let Some(outline) = outline {
        fill(&ui.painter().with_clip_rect(ui.clip_rect().intersect(square)), &outline, at, scale, Color32::WHITE);
    }
    ui.painter().rect_stroke(square, 0.0, Stroke::new(1.0, edge), StrokeKind::Inside);
}
