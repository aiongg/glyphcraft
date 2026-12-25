//! The colors of a document's letters for `font.proof` with `color`: what each glyph draws on white paper, with the
//! first palette and black as the text color. Plain opaque colors stay outlines; gradients, shadows, patterns,
//! transparent colors and images become one picture of the letter.

use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_color::AssetStore;
use glyphcraft_color::layers::{ColorLayerKind, GlyphColor, glyph_color};
use glyphcraft_geom::Affine;
use glyphcraft_model::{Font, Target};
use glyphcraft_proof::{ColorDrawing, ColorFill, ColorPicture, Colors};
use glyphcraft_render::color::artwork::{self, Item};

use crate::color_drawing::{ColorFiles, Content, Mode, Sources, TEXT, cell_mode, content, has_color, raster};
use crate::interp_cache::InterpCache;

/// Longest side of a letter's picture, in pixels.
const MAX_SIDE: f64 = 2048.0;

/// The letters of a document at one master, instance or place between the masters.
pub(super) struct Letters {
    font: Arc<Font>,
    revision: u64,
    place: Place,
    assets: Arc<dyn AssetStore>,
    /// The document's name of each glyph, by its compiled name; `None` where the letters go by the document's names.
    names: Option<HashMap<String, String>>,
    /// Font units of the drawings asked for, in one of the document's.
    scale: f64,
    files: ColorFiles,
    blends: InterpCache,
}

pub(super) enum Place {
    /// How the letters of a master draw.
    Master(Mode),
    /// The instance at this index.
    Instance(usize),
    /// A place on the axes, in design coordinates.
    Location(Vec<f64>),
}

impl Place {
    /// The master with the id `id`.
    pub(super) fn master(font: &Font, id: &str) -> Place {
        Place::Master(cell_mode(font, id, false))
    }
}

impl Letters {
    /// `names` gives the compiled name of each glyph by its name in the document. The drawings are in the units of the
    /// compiled font, which has `units_per_em` of them.
    pub(super) fn new(
        font: Arc<Font>,
        revision: u64,
        target: Target,
        assets: Arc<dyn AssetStore>,
        names: &HashMap<String, String>,
        units_per_em: f64,
    ) -> Letters {
        let scale = units_per_em / f64::from(font.units_per_em.max(1));
        let place = match target {
            Target::Master(id) => Place::master(&font, &id),
            Target::Instance(index) => Place::Instance(index),
        };
        let names = names.iter().map(|(own, compiled)| (compiled.clone(), own.clone())).collect();
        Letters { names: Some(names), scale, ..Letters::at(font, revision, place, assets) }
    }

    /// The letters at `place`, by the names the document has for them.
    pub(super) fn at(font: Arc<Font>, revision: u64, place: Place, assets: Arc<dyn AssetStore>) -> Letters {
        Letters { font, revision, place, assets, names: None, scale: 1.0, files: ColorFiles::default(), blends: InterpCache::new() }
    }

    /// The document's name of the glyph `name`.
    fn own(&self, name: &str) -> Option<String> {
        self.names.as_ref().map_or_else(|| Some(name.to_string()), |names| names.get(name).cloned())
    }

    fn content(&mut self, name: &str) -> Option<Content> {
        let own = &self.own(name)?;
        let mut sources = Sources { assets: self.assets.as_ref(), files: &mut self.files, text: TEXT, palette: 0 };
        let drawn = match &self.place {
            Place::Master(mode) => content(&self.font, self.font.glyph(own)?, mode, None, &mut sources),
            Place::Instance(_) | Place::Location(_) => {
                let names = std::slice::from_ref(own);
                let view = match &self.place {
                    Place::Location(location) => self.blends.location_color_view(&self.font, self.revision, location, names, self.assets.as_ref()),
                    Place::Instance(index) => self.blends.instance_color_view(&self.font, self.revision, *index, names, self.assets.as_ref()),
                    Place::Master(_) => return None,
                };
                let view = view.ok()?;
                let mode = Mode::Layers { master: view.masters.first()?.id.clone(), kind: ColorLayerKind::FullColor };
                content(&view, view.glyph(own)?, &mode, None, &mut sources)
            }
        };
        drawn.filter(|c| !c.is_empty())
    }
}

impl Colors for Letters {
    fn has(&self, name: &str) -> bool {
        let Some(glyph) = self.own(name).and_then(|own| self.font.glyph(&own)) else { return false };
        match &self.place {
            Place::Master(mode) => has_color(glyph, mode),
            Place::Instance(_) | Place::Location(_) => glyph_color(glyph) != GlyphColor::None,
        }
    }

    fn drawing(&mut self, name: &str, pixels_per_unit: f64) -> Option<ColorDrawing> {
        let to_font = Affine::scale(self.scale);
        match self.content(name)? {
            Content::Items(items) => match fills(&items, to_font) {
                Some(fills) => Some(ColorDrawing::Fills(fills)),
                None => picture(&items, pixels_per_unit * self.scale, to_font).map(ColorDrawing::Picture),
            },
            Content::Bitmap { bitmap, place } => {
                let image = &bitmap.image;
                let place = (to_font * place * Affine::scale_non_uniform(f64::from(image.width), f64::from(image.height))).as_coeffs();
                Some(ColorDrawing::Picture(ColorPicture { width: image.width, height: image.height, pixels: image.pixels.clone(), place }))
            }
        }
    }
}

/// `items` as filled outlines, placed by `to_font`; `None` when one of them is more than an outline in one opaque color.
fn fills(items: &[Item], to_font: Affine) -> Option<Vec<ColorFill>> {
    items
        .iter()
        .map(|item| {
            let Item::Fill(drawable) = item else { return None };
            let [r, g, b, a] = drawable.leaf.solid()?;
            let [outline] = drawable.clips.as_slice() else { return None };
            (a >= 1.0).then(|| ColorFill { segments: super::view_export::segments(&(to_font * outline)), color: [r, g, b] })
        })
        .collect()
}

/// `items` as pixels, `pixels_per_unit` for each of their units or as many as the longest side allows, placed by
/// `to_font`.
fn picture(items: &[Item], pixels_per_unit: f64, to_font: Affine) -> Option<ColorPicture> {
    let bounds = artwork::bounds(items)?;
    let longest = bounds.width().max(bounds.height());
    let scale = pixels_per_unit.min(MAX_SIDE / longest);
    if !(scale.is_finite() && scale > 0.0) {
        return None;
    }
    let side = |units: f64| (units * scale).ceil().clamp(1.0, MAX_SIDE) as u32;
    let (width, height) = (side(bounds.width()), side(bounds.height()));
    // Rows run from the top of the letter down.
    let to_pixels = Affine::new([scale, 0.0, 0.0, -scale, -bounds.x0 * scale, bounds.y1 * scale]);
    let (mut pixels, _) = raster::rasterise(items, to_pixels, width, height, TEXT);
    straighten(&mut pixels);
    let (across, up) = (f64::from(width) / scale, f64::from(height) / scale);
    let place = (to_font * Affine::new([across, 0.0, 0.0, up, bounds.x0, bounds.y1 - up])).as_coeffs();
    Some(ColorPicture { width, height, pixels, place })
}

/// Premultiplied pixels as straight ones.
fn straighten(pixels: &mut [u8]) {
    for [r, g, b, a] in pixels.as_chunks_mut::<4>().0 {
        let a = u32::from(*a);
        if a == 0 || a == 255 {
            continue;
        }
        for c in [r, g, b] {
            *c = u8::try_from((u32::from(*c) * 255 + a / 2) / a).unwrap_or(u8::MAX);
        }
    }
}
