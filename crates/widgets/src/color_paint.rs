//! A color drawing as it looks: its fills, gradients and strokes, over a checkered ground where they let light through.
//! The drawing is made into a picture that is kept until the font or the size changes.

use std::cell::RefCell;
use std::collections::HashMap;

use egui::{Color32, ColorImage, Painter, Pos2, Rect, TextureHandle, TextureOptions, pos2};
use glyphcraft_geom::Affine;
use glyphcraft_kit::Cx;
use glyphcraft_kit::engine::color::{ColorLayerKind, MemoryAssets};
use glyphcraft_kit::engine::color_drawing::raster::{rasterise, silhouette};
use glyphcraft_kit::engine::color_drawing::{ColorFiles, Content, Mode, Sources, content};
use glyphcraft_kit::engine::model::{Font, Glyph, Layer};
use glyphcraft_render::color::artwork::{self, Drawable, Item, Leaf};

/// The most pixels of one picture, and of its longer side.
const MOST_PIXELS: f64 = 4_194_304.0;
const MOST_SIDE: f64 = 2048.0;
/// The side of a square of the checkered ground, in points, and its gray. The other squares are white.
const CHECK: f32 = 6.0;
const GRAY: u8 = 204;
/// The most pictures kept.
const KEPT: usize = 256;

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    font: u64,
    glyph: String,
    layer: String,
    /// The size, in half-octave steps.
    step: i32,
    text: [u8; 4],
    palette: usize,
}

struct Picture {
    revision: u64,
    texture: TextureHandle,
    /// Where it lies, in font units: left, top, right, bottom.
    units: [f64; 4],
}

thread_local! {
    static PICTURES: RefCell<HashMap<Key, Picture>> = RefCell::default();
}

/// Paints the color drawing that `layer` of `glyph` shows. `origin` is where the point (0, 0) of the glyph lies on the
/// screen, `scale` the points of the screen per font unit, `text` the color of the reader's text. False when the layer
/// is no color drawing or has nothing to show, and nothing is painted then: draw the layer as any other.
pub fn paint(painter: &Painter, cx: &Cx<'_>, glyph: &Glyph, layer: &Layer, origin: Pos2, scale: f32, text: Color32) -> bool {
    let Some(doc) = cx.doc() else { return false };
    if !layer.info.attrs.full_color || !(scale.is_finite() && scale > 0.0) {
        return false;
    }
    let ppp = painter.ctx().pixels_per_point();
    let step = (f64::from(scale * ppp).log2() * 2.0).ceil() as i32;
    // A palette the master lacks would draw in the text's color: the first one shows then.
    let chosen = Some(cx.stand.color_palette)
        .filter(|at| *at > 0)
        .filter(|at| glyphcraft_kit::engine::color::palette::read(&doc.font, Some(&layer.master)).is_ok_and(|all| *at < all.palettes().len()));
    let key = Key {
        font: doc.id,
        glyph: glyph.name.clone(),
        layer: layer.id.clone(),
        step,
        text: text.to_srgba_unmultiplied(),
        palette: chosen.unwrap_or(0),
    };
    PICTURES.with_borrow_mut(|pictures| {
        if pictures.get(&key).is_none_or(|picture| picture.revision != doc.revision) {
            let Some((image, units)) = picture(&doc.font, glyph, layer, (f64::from(step) / 2.0).exp2(), ppp, key.text, key.palette) else {
                pictures.remove(&key);
                return false;
            };
            if pictures.len() >= KEPT {
                pictures.clear();
            }
            let texture = painter.ctx().load_texture("color drawing", image, TextureOptions::LINEAR);
            pictures.insert(key.clone(), Picture { revision: doc.revision, texture, units });
        }
        let Some(picture) = pictures.get(&key) else { return false };
        let [left, top, right, bottom] = picture.units.map(|unit| unit as f32 * scale);
        let place = Rect::from_min_max(pos2(origin.x + left, origin.y - top), pos2(origin.x + right, origin.y - bottom));
        painter.image(picture.texture.id(), place, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        true
    })
}

/// The picture at `scale` pixels per font unit, and where it lies in font units.
fn picture(font: &Font, glyph: &Glyph, layer: &Layer, scale: f64, ppp: f32, text: [u8; 4], palette: usize) -> Option<(ColorImage, [f64; 4])> {
    let assets = MemoryAssets::default();
    let mut files = ColorFiles::default();
    let text = text.map(|part| f32::from(part) / 255.0);
    let mut sources = Sources { assets: &assets, files: &mut files, text, palette };
    let mode = Mode::Layers { master: layer.master.clone(), kind: ColorLayerKind::FullColor };
    let Content::Items(items) = content(font, glyph, &mode, Some(layer), &mut sources)? else { return None };
    let bounds = artwork::bounds(&items)?;
    let (width, height) = (bounds.width().max(1.0), bounds.height().max(1.0));
    let scale = scale.min(MOST_SIDE / width.max(height)).min((MOST_PIXELS / (width * height)).sqrt());
    if !(scale.is_finite() && scale > 0.0) {
        return None;
    }
    let across = (width * scale).ceil().clamp(1.0, MOST_SIDE) as u32;
    let down = (height * scale).ceil().clamp(1.0, MOST_SIDE) as u32;
    let to_pixels = Affine::new([scale, 0.0, 0.0, -scale, -bounds.x0 * scale, bounds.y1 * scale]);
    let (mut pixels, _) = rasterise(&items, to_pixels, across, down, text);
    // The squares show as far as the drawing reaches, through whatever of it lets light through.
    let ground = Item::Fill(Drawable { clips: vec![silhouette(&items)], leaf: Leaf::Solid([0.0, 0.0, 0.0, 1.0]) });
    let (covered, _) = rasterise(std::slice::from_ref(&ground), to_pixels, across, down, text);
    let check = ((CHECK * ppp).round() as usize).max(1);
    for (at, (pixel, ground)) in pixels.chunks_exact_mut(4).zip(covered.chunks_exact(4)).enumerate() {
        let through = u32::from(255 - pixel.get(3).copied().unwrap_or(255));
        let under = u32::from(ground.get(3).copied().unwrap_or(0)) * through / 255;
        if under == 0 {
            continue;
        }
        let (x, y) = (at % across as usize, at / across as usize);
        let gray = if (x / check + y / check) % 2 == 1 { u32::from(GRAY) } else { 255 };
        for (part, value) in pixel.iter_mut().enumerate() {
            let add = if part == 3 { under } else { gray * under / 255 };
            *value = (u32::from(*value) + add).min(255) as u8;
        }
    }
    let image = ColorImage::from_rgba_premultiplied([across as usize, down as usize], &pixels);
    let right = bounds.x0 + f64::from(across) / scale;
    let bottom = bounds.y1 - f64::from(down) / scale;
    Some((image, [bounds.x0, bounds.y1, right, bottom]))
}
