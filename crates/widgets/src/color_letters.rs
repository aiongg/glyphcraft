//! The color letters of a finished line, in the colors of one of the font's palettes. A letter is made into a picture that is
//! kept until the font, the size or the palette changes.

use std::cell::RefCell;
use std::collections::HashMap;

use egui::{Color32, ColorImage, Painter, Pos2, Rect, TextureHandle, TextureOptions, pos2};
use glyphcraft_geom::Affine;
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::color::{ColorLayerKind, MemoryAssets};
use glyphcraft_kit::engine::color_drawing::raster::rasterise;
use glyphcraft_kit::engine::color_drawing::{ColorFiles, Content, Mode, Sources, cell_mode, content, has_color};
use glyphcraft_kit::engine::model::{Font, Glyph};

/// The most pixels of the longer side of a picture.
const MOST_SIDE: f64 = 2048.0;
/// The most pictures kept: more than the letters of one line.
const KEPT: usize = 256;
/// The most pictures kept for the lines of Edit and the Glyphs view: more than a large window shows of small cells.
const KEPT_IN_VIEWS: usize = 1024;

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    font: u64,
    glyph: String,
    master: String,
    palette: usize,
    /// The size, in half-octave steps.
    step: i32,
    text: [u8; 4],
}

struct Picture {
    texture: TextureHandle,
    /// Where it lies, in font units: left, top, right, bottom.
    units: [f64; 4],
}

/// How the letters of a line look.
pub struct Way {
    pub palette: usize,
    /// The color of the reader's text, for the parts of a letter that take it.
    pub text: Color32,
    pub upside_down: bool,
}

thread_local! {
    static VIEWS: ColorLetters = ColorLetters { most: KEPT_IN_VIEWS, pictures: RefCell::default() };
}

/// Whether the letter has a color drawing in this master. Asked of every letter in sight, so it looks at its layers and its components only.
fn drawn_in_color(doc: &DocState, glyph: &str, master: &str) -> bool {
    let layers = Mode::Layers { master: master.to_owned(), kind: ColorLayerKind::FullColor };
    doc.font.glyph(glyph).is_some_and(|glyph| has_color(&doc.font, glyph, &layers))
}

/// Paints a letter's color drawing in the colors of the first palette, its origin at `at`. False for a letter without
/// one, or one that shows nothing: nothing is painted then, and the caller draws the normal drawing.
pub fn colored(painter: &Painter, doc: &DocState, (glyph, master): (&str, &str), at: Pos2, scale: f32, text: Color32) -> bool {
    let way = Way { palette: 0, text, upside_down: false };
    drawn_in_color(doc, glyph, master) && VIEWS.with(|views| views.paint(painter, doc, (glyph, master), scale, &way, &[(at, 1.0)]))
}

/// [`colored`] with the letter placed in `rect` as the outline of a cell is (`Letters::paint_in`).
pub fn colored_in(painter: &Painter, doc: &DocState, (glyph, master): (&str, &str), rect: Rect, text: Color32) -> bool {
    let upm = f32::from(doc.font.units_per_em.max(1));
    let scale = rect.height() / (upm * 1.5);
    let width = doc.font.glyph(glyph).and_then(|g| g.layers.iter().find(|layer| layer.id == master)).map_or(0.0, |layer| layer.width);
    let at = pos2(rect.center().x - width as f32 * scale / 2.0, rect.top() + rect.height() * 0.74);
    colored(&painter.with_clip_rect(painter.clip_rect().intersect(rect)), doc, (glyph, master), at, scale, text)
}

pub struct ColorLetters {
    /// The most pictures kept.
    most: usize,
    /// With the revision of the font each was made from; `None` for a letter that has nothing to show in color.
    pictures: RefCell<HashMap<Key, (u64, Option<Picture>)>>,
}

impl Default for ColorLetters {
    fn default() -> Self {
        Self { most: KEPT, pictures: RefCell::default() }
    }
}

impl ColorLetters {
    /// Paints a glyph of a master once for each of `copies`: where its origin lies, and how much of its colors is seen.
    /// False when it is no color letter: nothing is painted then.
    pub fn paint(&self, painter: &Painter, doc: &DocState, (glyph, master): (&str, &str), scale: f32, way: &Way, copies: &[(Pos2, f32)]) -> bool {
        let Some(glyph) = doc.font.glyph(glyph) else { return false };
        // A light text stands on a dark ground, for which a master can have a color of its own.
        let mode = cell_mode(&doc.font, master, way.text.intensity() > 0.5);
        if !(scale.is_finite() && scale > 0.0 && has_color(&doc.font, glyph, &mode)) {
            return false;
        }
        let step = (f64::from(scale * painter.ctx().pixels_per_point()).log2() * 2.0).ceil() as i32;
        let text = way.text.to_srgba_unmultiplied();
        let key = Key { font: doc.id, glyph: glyph.name.clone(), master: master.to_owned(), palette: way.palette, step, text };
        let mut pictures = self.pictures.borrow_mut();
        if pictures.get(&key).is_none_or(|(revision, _)| *revision != doc.revision) {
            if pictures.len() >= self.most {
                pictures.clear();
            }
            let made = picture(&doc.font, glyph, &mode, (f64::from(step) / 2.0).exp2(), way.palette, text);
            let made =
                made.map(|(image, units)| Picture { texture: painter.ctx().load_texture("color letter", image, TextureOptions::LINEAR), units });
            pictures.insert(key.clone(), (doc.revision, made));
        }
        let Some((_, Some(picture))) = pictures.get(&key) else { return false };
        let [left, top, right, bottom] = picture.units.map(|unit| unit as f32 * scale);
        for &(at, share) in copies {
            // Upside down, the picture is turned about the origin of the letter.
            let (place, part) = if way.upside_down {
                (Rect::from_min_max(pos2(at.x - right, at.y + bottom), pos2(at.x - left, at.y + top)), [pos2(1.0, 1.0), pos2(0.0, 0.0)])
            } else {
                (Rect::from_min_max(pos2(at.x + left, at.y - top), pos2(at.x + right, at.y - bottom)), [pos2(0.0, 0.0), pos2(1.0, 1.0)])
            };
            let [min, max] = part;
            painter.image(picture.texture.id(), place, Rect { min, max }, Color32::WHITE.gamma_multiply(share));
        }
        true
    }
}

/// The picture at `scale` pixels per font unit, and where it lies in font units.
fn picture(font: &Font, glyph: &Glyph, mode: &Mode, scale: f64, palette: usize, text: [u8; 4]) -> Option<(ColorImage, [f64; 4])> {
    let assets = MemoryAssets::default();
    let mut files = ColorFiles::default();
    let text = text.map(|part| f32::from(part) / 255.0);
    let mut sources = Sources { assets: &assets, files: &mut files, text, palette };
    let Content::Items(items) = content(font, glyph, mode, None, &mut sources)? else { return None };
    let boxes = items.iter().filter_map(|item| item.bounds());
    let bounds = boxes.filter(|area| [area.x0, area.y0, area.x1, area.y1].iter().all(|side| side.is_finite())).reduce(|a, b| a.union(b))?;
    let (width, height) = (bounds.width().max(1.0), bounds.height().max(1.0));
    let scale = scale.min(MOST_SIDE / width.max(height));
    if !(scale.is_finite() && scale > 0.0) {
        return None;
    }
    let across = (width * scale).ceil().clamp(1.0, MOST_SIDE) as u32;
    let down = (height * scale).ceil().clamp(1.0, MOST_SIDE) as u32;
    let to_pixels = Affine::new([scale, 0.0, 0.0, -scale, -bounds.x0 * scale, bounds.y1 * scale]);
    let (pixels, _) = rasterise(&items, to_pixels, across, down, text);
    let image = ColorImage::from_rgba_premultiplied([across as usize, down as usize], &pixels);
    Some((image, [bounds.x0, bounds.y1, bounds.x0 + f64::from(across) / scale, bounds.y1 - f64::from(down) / scale]))
}
