//! The color letters of a finished line, in the colors of one of the font's palettes. A letter is made into a picture that is
//! kept until the font, the size or the palette changes.

use std::cell::RefCell;
use std::collections::HashMap;

use egui::{Color32, ColorImage, Painter, Pos2, Rect, TextureHandle, TextureOptions, pos2};
use glyphcraft_geom::Affine;
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::color::MemoryAssets;
use glyphcraft_kit::engine::color_drawing::raster::rasterise;
use glyphcraft_kit::engine::color_drawing::{ColorFiles, Content, Mode, Sources, cell_mode, content, has_color};
use glyphcraft_kit::engine::model::{Font, Glyph};

/// The most pixels of the longer side of a picture.
const MOST_SIDE: f64 = 2048.0;
/// The most pictures kept: more than the letters of one line.
const KEPT: usize = 256;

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

#[derive(Default)]
pub struct ColorLetters {
    /// With the revision of the font each was made from; `None` for a letter that has nothing to show in color.
    pictures: RefCell<HashMap<Key, (u64, Option<Picture>)>>,
}

impl ColorLetters {
    /// Paints a glyph of a master once for each of `copies`: where its origin lies, and how much of its colors is seen.
    /// False when it is no color letter: nothing is painted then.
    pub fn paint(&self, painter: &Painter, doc: &DocState, (glyph, master): (&str, &str), scale: f32, way: &Way, copies: &[(Pos2, f32)]) -> bool {
        let Some(glyph) = doc.font.glyph(glyph) else { return false };
        // A light text stands on a dark ground, for which a master can have a color of its own.
        let mode = cell_mode(&doc.font, master, way.text.intensity() > 0.5);
        if !(scale.is_finite() && scale > 0.0 && has_color(glyph, &mode)) {
            return false;
        }
        let step = (f64::from(scale * painter.ctx().pixels_per_point()).log2() * 2.0).ceil() as i32;
        let text = way.text.to_srgba_unmultiplied();
        let key = Key { font: doc.id, glyph: glyph.name.clone(), master: master.to_owned(), palette: way.palette, step, text };
        let mut pictures = self.pictures.borrow_mut();
        if pictures.get(&key).is_none_or(|(revision, _)| *revision != doc.revision) {
            if pictures.len() >= KEPT {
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
