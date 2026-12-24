//! The outline of a grid cell, filled by the nonzero rule in the surface's ink ([`nonzero`]). A glyph with a colour
//! drawing (`canvas::color::cell_color`) is drawn in colour instead. A strike bitmap ([`paint_strike`]) is one texture
//! per bitmap, its pixels sharp, tinted with the ink.

use craft::ui::primitives::ContentPainterCx;
use egui::{Mesh, Pos2, Rect, Shape, pos2};

use craft::ui::primitives::TextureCache;

use crate::app::models::font_view::{CellArt, StrikeCell, StrikeShown};
use crate::canvas::images::PlacedImage;
use crate::canvas::images::tokens::ImageTokens;
use crate::canvas::paint::fill::nonzero;

/// The share of the cell the font's ascender-to-descender height takes.
const FILL_SHARE: f32 = 0.8;
/// The share of the cell everything the glyphs reach takes, accents above the ascender included.
const REACH_SHARE: f32 = 0.94;
/// The status bar's height: this share of the cell, at least [`STATUS_MIN`] points.
const STATUS_SHARE: f32 = 0.06;
const STATUS_MIN: f32 = 2.0;
/// The incompatibility corner's legs: this share of the cell, between the two lengths in points.
const CORNER_SHARE: f32 = 0.14;
const CORNER_MIN: f32 = 6.0;
const CORNER_MAX: f32 = 14.0;
/// Widest and tallest strike bitmap a cell draws, in pixels; a larger one leaves the cell empty.
pub const MAX_STRIKE_CELL_SIDE: u16 = 512;

/// The vertical extent a cell shows, in font units: the font's ascender and descender, and how far the glyphs reach
/// past them. Every cell of a grid is drawn in one frame, so the glyphs have one size and one baseline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellFrame {
    ascender: f32,
    descender: f32,
    top: f32,
    bottom: f32,
}

impl CellFrame {
    pub fn new(ascender: f32, descender: f32) -> CellFrame {
        CellFrame { ascender, descender, top: ascender, bottom: descender }
    }

    /// The frame with room for an outline from `bottom` to `top`.
    pub fn with_reach(self, [top, bottom]: [f32; 2]) -> CellFrame {
        CellFrame { top: self.top.max(top), bottom: self.bottom.min(bottom), ..self }
    }
}

/// The scale from font units to points and the glyph origin on screen of a glyph `width` wide in `rect`: the
/// ascender-to-descender height centred, moved and made smaller as far as the frame's reach needs.
fn place(width: f32, frame: CellFrame, rect: Rect) -> Option<(f32, Pos2)> {
    let CellFrame { ascender, descender, top, bottom } = frame;
    let height = ascender - descender;
    if !(height.is_finite() && height > 0.0) {
        return None;
    }
    let mut scale = (rect.height() * FILL_SHARE / height).min(rect.height() * REACH_SHARE / (top - bottom));
    if width > 0.0 && width * scale > rect.width() * FILL_SHARE {
        scale = rect.width() * FILL_SHARE / width;
    }
    let left = rect.center().x - width.max(0.0) * scale / 2.0;
    let margin = rect.height() * (1.0 - REACH_SHARE) / 2.0;
    let baseline = rect.center().y + (ascender + descender) / 2.0 * scale;
    let baseline = baseline.max(rect.top() + margin + top * scale).min(rect.bottom() - margin + bottom * scale);
    (scale.is_finite() && scale > 0.0).then_some((scale, pos2(left, baseline)))
}

/// [`place`] in a frame from `descender` to `ascender`, for a sign that stands in the place of a glyph.
pub fn stand(width: f32, ascender: f32, descender: f32, rect: Rect) -> Option<(f32, Pos2)> {
    place(width, CellFrame::new(ascender, descender), rect)
}

/// Draws the glyph's placed image in `rect`, behind the glyph, placed as the glyph `width` wide is, clipped to the
/// cell.
pub fn paint_image(cx: &ContentPainterCx<'_>, rect: Rect, image: &PlacedImage, width: f32, frame: CellFrame) {
    let Some((scale, origin)) = place(width, frame, rect) else { return };
    let (s, x, y) = (f64::from(scale), f64::from(origin.x), f64::from(origin.y));
    let to_screen = glyphcraft_geom::Affine::new([s, 0.0, 0.0, -s, x, y]);
    let tokens = ImageTokens::standard();
    let tokens = tokens.with_marker((rect.height() * tokens.cell_marker_share).min(tokens.marker_size));
    crate::canvas::images::draw(&cx.painter.with_clip_rect(rect), image, to_screen, &tokens);
}

/// [`paint_in`] a frame from `descender` to `ascender`.
pub fn paint(cx: &ContentPainterCx<'_>, rect: Rect, art: &CellArt, ascender: f32, descender: f32) {
    paint_in(cx, rect, art, CellFrame::new(ascender, descender));
}

/// Fills `art` in `rect` with the painter's ink, or draws the glyph in colour when it has a colour drawing.
pub fn paint_in(cx: &ContentPainterCx<'_>, rect: Rect, art: &CellArt, frame: CellFrame) {
    let Some((scale, origin)) = place(art.width, frame, rect) else { return };
    if let Some(color) = &art.color {
        let (s, x, y) = (f64::from(scale), f64::from(origin.x), f64::from(origin.y));
        let to_screen = glyphcraft_geom::Affine::new([s, 0.0, 0.0, -s, x, y]);
        crate::canvas::color::paint::draw(&cx.painter.with_clip_rect(rect), color, to_screen, crate::canvas::color::TEXT);
        return;
    }
    let to_screen = |[x, y]: [f32; 2]| pos2(origin.x + x * scale, origin.y - y * scale);
    let contours: Vec<Vec<Pos2>> = art.contours.iter().map(|c| c.iter().chain(c.first()).copied().map(to_screen).collect()).collect();
    // A glyph may reach past the sides of its cell, not past its top and bottom.
    let clip = cx.painter.clip_rect();
    let clip = Rect::from_x_y_ranges(clip.x_range(), clip.y_range().intersection(rect.y_range()));
    if let Some(mesh) = nonzero(&contours, clip, cx.ink(), cx.painter.pixels_per_point()) {
        cx.painter.add(Shape::mesh(mesh));
    }
}

/// Where a strike bitmap lies in `rect`: the strike's line band centred in the cell and the advance centred across
/// it, each pixel `shown.magnification` points, or less when the band or the bitmap would not fit.
pub fn strike_rect(rect: Rect, cell: &StrikeCell, shown: &StrikeShown) -> Option<Rect> {
    if cell.width == 0 || cell.height == 0 || cell.width > MAX_STRIKE_CELL_SIDE || cell.height > MAX_STRIKE_CELL_SIDE {
        return None;
    }
    let band = (shown.ascent + shown.descent).max(1) as f32;
    let across = cell.advance.max(i32::from(cell.width)).max(1) as f32;
    let fit = (rect.height() * FILL_SHARE / band).min(rect.width() * FILL_SHARE / across);
    let pixel = f32::from(shown.magnification.max(1)).min(fit);
    if !(pixel.is_finite() && pixel > 0.0) {
        return None;
    }
    let baseline = rect.center().y - band * pixel / 2.0 + shown.ascent as f32 * pixel;
    let origin = rect.center().x - cell.advance.max(0) as f32 * pixel / 2.0;
    let left = origin + cell.left as f32 * pixel;
    let top = baseline - (cell.bottom + i32::from(cell.height)) as f32 * pixel;
    let placed = Rect::from_min_size(pos2(left, top), egui::vec2(f32::from(cell.width) * pixel, f32::from(cell.height) * pixel));
    (placed.min.is_finite() && placed.max.is_finite()).then_some(placed)
}

/// Draws a strike bitmap in `rect` in the painter's ink: a level of 0 is clear, the depth's top level opaque.
pub fn paint_strike(cx: &ContentPainterCx<'_>, rect: Rect, cell: &StrikeCell, shown: &StrikeShown) {
    let Some(placed) = strike_rect(rect, cell, shown) else { return };
    let texture = strike_texture(cx.painter.ctx(), "glyphcraftStrikeCell", cell);
    let mut mesh = Mesh::with_texture(texture);
    mesh.add_rect_with_uv(placed, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), cx.ink());
    cx.painter.with_clip_rect(rect).add(Shape::mesh(mesh));
}

/// The texture of a strike bitmap, one texel a pixel, white with the level as its alpha, to be tinted when drawn.
/// `kind` keeps the textures of different users of the cache apart: `cell.id` is unique only among one user's.
pub fn strike_texture(ctx: &egui::Context, kind: &'static str, cell: &StrikeCell) -> egui::TextureId {
    let (w, h) = (cell.width, cell.height);
    TextureCache::texture_with(ctx, (kind, cell.id, w, h), egui::TextureOptions::NEAREST, || {
        let top = u16::from(glyphcraft_engine::model::strike::max_level(cell.depth)).max(1);
        let mut rgba = Vec::with_capacity(usize::from(w) * usize::from(h) * 4);
        let probe = glyphcraft_engine::model::strike::StrikeGlyph {
            width: w,
            height: h,
            data: cell.data.clone(),
            ..glyphcraft_engine::model::strike::StrikeGlyph::empty("", 0)
        };
        for y in 0..h {
            for x in 0..w {
                let level = u16::from(probe.pixel(cell.depth, x, y));
                let alpha = (level.min(top) * 255 / top) as u8;
                rgba.extend_from_slice(&[255, 255, 255, alpha]);
            }
        }
        egui::ColorImage::from_rgba_unmultiplied([usize::from(w), usize::from(h)], &rgba)
    })
}

/// Where the status bar of a cell drawn in `rect` lies: along its foot, the cell's width.
pub fn status_bar(rect: Rect) -> Rect {
    let height = (rect.height() * STATUS_SHARE).max(STATUS_MIN).min(rect.height().max(0.0));
    Rect::from_min_max(pos2(rect.left(), rect.bottom() - height), rect.max)
}

/// What the status bar of a cell drawn in `rect` leaves of it.
pub fn above_status(rect: Rect) -> Rect {
    Rect::from_min_max(rect.min, pos2(rect.right(), status_bar(rect).top()))
}

/// Draws the status bar in the status colour `[r, g, b, a]`.
pub fn paint_status(cx: &ContentPainterCx<'_>, rect: Rect, [r, g, b, a]: [u8; 4]) {
    cx.painter.rect_filled(status_bar(rect), 0.0, egui::Color32::from_rgba_unmultiplied(r, g, b, a));
}

/// The corner that marks a glyph whose layers cannot interpolate: the triangle at the cell's top left.
pub fn incompatible_corner(rect: Rect) -> [Pos2; 3] {
    let side = (rect.height().min(rect.width()).max(0.0) * CORNER_SHARE).clamp(CORNER_MIN, CORNER_MAX);
    [rect.min, rect.min + egui::vec2(side, 0.0), rect.min + egui::vec2(0.0, side)]
}

/// Draws the incompatibility corner.
pub fn paint_incompatible(cx: &ContentPainterCx<'_>, rect: Rect) {
    let mut mesh = Mesh::default();
    for p in incompatible_corner(rect) {
        mesh.colored_vertex(p, crate::canvas::tokens::CompatTokens::standard().bad);
    }
    mesh.add_triangle(0, 1, 2);
    cx.painter.add(Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use egui::{Rect, pos2};

    use super::{CellFrame, place};

    /// Accents above the ascender stay inside the cell, and a glyph without one keeps the same size and baseline.
    #[test]
    fn a_cell_has_room_for_accents_above_the_ascender() {
        let rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(64.0, 64.0));
        let plain = CellFrame::new(810.0, -190.0);
        let (scale, origin) = place(400.0, plain, rect).expect("placed");
        assert!(origin.y - 1100.0 * scale < 0.0, "the fixture's accent is cut off without room for it");
        let grid = plain.with_reach([1100.0, -260.0]);
        let (scale, origin) = place(400.0, grid, rect).expect("placed");
        assert!(origin.y - 1100.0 * scale > 0.0 && origin.y + 260.0 * scale < 64.0, "{scale} {origin:?}");
        assert_eq!(place(400.0, grid.with_reach([700.0, 0.0]), rect), Some((scale, origin)), "a capital without an accent");
        let (scale, origin) = place(400.0, grid.with_reach([3000.0, 0.0]), rect).expect("placed");
        assert!(origin.y - 3000.0 * scale > 0.0, "a glyph taller than the grid's frame is made smaller");
    }
}
