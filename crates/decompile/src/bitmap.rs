//! Colour bitmaps of `sbix` and `CBDT` as iColor layers (`color.open.compiledColorTables`).
//!
//! Each strike size becomes one iColor layer per glyph that has an image at that size, on every
//! master. The image is a layer image whose placement is the inverse of the export's: its
//! bottom-left corner sits at the origin offsets in pixels, and one pixel is
//! `units_per_em ÷ ppem` units. The image files go to [`Decompiled::assets`] under
//! `Images/<table>-<ppem>-<glyph id>.<extension>`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_color::layers::ICOLOR_SIZES;
use glyphcraft_color::{MAX_ASSET_BYTES, MAX_STRIKES};
use glyphcraft_imagery::{ImageFormat, MAX_PIXELS, sniff};
use glyphcraft_model::{Glyph, Image, Layer, Transform};

use crate::Decompiled;

/// Most image bytes read from the bitmap tables of one font, all strikes together.
pub const MAX_BITMAP_BYTES: usize = 256 << 20;
/// Most strikes read from one table (`glyphcraft_color::MAX_STRIKES`).
pub const MAX_BITMAP_STRIKES: usize = MAX_STRIKES;

/// Most layers the images of one table add: every image gets one on each master, and glyphs and
/// strikes can share images.
pub const MAX_COLOR_LAYERS: usize = 500_000;

/// The font's masters by id, with their place in the font.
pub(crate) fn masters_by_id(font: &glyphcraft_model::Font) -> HashMap<String, usize> {
    font.masters.iter().enumerate().map(|(i, m)| (m.id.as_str().to_string(), i)).collect()
}

/// Adds a layer with the id `<master>.<suffix>` for each master `glyph` has a layer of, as wide as
/// that layer and filled in by `dress`. Returns how many; `None`, adding nothing, when they are
/// more than `room`, which the added ones are taken from.
pub(crate) fn add_color_layers(
    glyph: &mut Glyph,
    masters: &HashMap<String, usize>,
    suffix: &str,
    room: &mut usize,
    dress: impl Fn(&mut Layer),
) -> Option<usize> {
    let mut bases: Vec<(usize, String, f64)> =
        glyph.layers.iter().filter_map(|l| Some((*masters.get(l.id.as_str())?, l.id.clone(), l.width))).collect();
    // In the font's order of masters; of two layers with one id, the first.
    bases.sort_by_key(|b| b.0);
    bases.dedup_by_key(|b| b.0);
    *room = room.checked_sub(bases.len())?;
    let count = bases.len();
    let mut taken: HashSet<String> = glyph.layers.iter().map(|l| l.id.clone()).collect();
    for (_, master, width) in bases {
        let mut layer = Layer::new(master.as_str(), width);
        let mut n = 0usize;
        layer.id = format!("{master}.{suffix}");
        while !taken.insert(layer.id.clone()) {
            n += 1;
            layer.id = format!("{master}.{suffix}.{n}");
        }
        dress(&mut layer);
        glyph.layers.push(layer);
    }
    Some(count)
}

/// One glyph's image in a strike.
pub(crate) struct Bitmap {
    pub gid: u16,
    /// Pixels from the glyph origin to the image's left edge.
    pub x: i32,
    /// Pixels from the baseline to the image's bottom edge.
    pub y: i32,
    pub data: Arc<[u8]>,
    /// File extension of the image's format.
    ext: &'static str,
}

impl Bitmap {
    /// A bitmap from a table's image bytes, or why the bytes cannot be used: not an image this
    /// app reads, one above the file or pixel limits.
    pub fn new(gid: u16, x: i32, y: i32, data: Arc<[u8]>) -> Result<Self, String> {
        if data.len() > MAX_ASSET_BYTES {
            return Err(format!("its image is {} bytes; at most {MAX_ASSET_BYTES} are read", data.len()));
        }
        let info = sniff(&data).map_err(|e| format!("its image cannot be used: {e}"))?;
        let ext = match info.format {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Tiff => "tif",
            _ => return Err("its image is not a PNG, JPEG or TIFF image".into()),
        };
        if u64::from(info.width).saturating_mul(u64::from(info.height)) > MAX_PIXELS {
            return Err(format!("its image has {}×{} pixels; at most {MAX_PIXELS} are read", info.width, info.height));
        }
        Ok(Self { gid, x, y, data, ext })
    }
}

/// The images of one size.
pub(crate) struct BitmapStrike {
    pub ppem: u16,
    pub bitmaps: Vec<Bitmap>,
}

/// Whether `ppem` is a size an iColor layer can have; otherwise the reader leaves the strike out.
pub(crate) fn size_ok(ppem: u16) -> bool {
    ICOLOR_SIZES.contains(&ppem)
}

/// The iColor layers of `strikes`, added to the glyphs of `d.font` with their image files in
/// `d.assets`. `table` names the source table in file names (`sbix`, `cbdt`). Returns the sizes
/// that got layers.
pub(crate) fn attach(d: &mut Decompiled, table: &str, strikes: Vec<BitmapStrike>) -> BTreeSet<u16> {
    let names: Vec<String> = d.font.glyphs.as_arcs().iter().map(|g| g.name.clone()).collect();
    let masters = masters_by_id(&d.font);
    let mut room = MAX_COLOR_LAYERS;
    let units = f64::from(d.font.units_per_em);
    let mut sizes = BTreeSet::new();
    for strike in strikes {
        let scale = units / f64::from(strike.ppem);
        for b in strike.bitmaps {
            let Some(name) = names.get(usize::from(b.gid)) else { continue };
            let path = format!("Images/{table}-{}-{}.{}", strike.ppem, b.gid, b.ext);
            let transform =
                Transform::Decomposed { pos: (f64::from(b.x) * scale, f64::from(b.y) * scale), scale: (scale, scale), angle: 0.0, slant: (0.0, 0.0) };
            let Some(mut glyph) = d.font.glyphs.get_mut(name) else { continue };
            let added = add_color_layers(&mut glyph, &masters, &format!("icolor{}", strike.ppem), &mut room, |layer| {
                layer.info.name = Some(format!("iColor {}", strike.ppem));
                layer.info.attrs.sbix_size = Some(strike.ppem);
                layer.info.image = Some(Image { path: Some(path.clone()), transform, ..Image::default() });
            });
            let Some(added) = added else {
                d.warnings.push(format!(
                    "the `{table}` images make more than {MAX_COLOR_LAYERS} layers: the later glyphs of the strike of {} pixels per em and the later strikes are left out",
                    strike.ppem
                ));
                return sizes;
            };
            if added > 0 {
                sizes.insert(strike.ppem);
            }
            d.assets.insert(path, b.data);
        }
    }
    sizes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_layers_follow_the_masters_and_stop_at_the_room_left() {
        let masters: HashMap<String, usize> = [("m01".to_string(), 0), ("m02".to_string(), 1)].into();
        let mut g = Glyph::new("a");
        // The second master's layer first, a layer of no master, and an id the new layers would get.
        g.layers = [("m02", 500.0), ("m01", 300.0), ("m01.svg", 10.0)].map(|(id, width)| Layer { id: id.into(), ..Layer::new("m01", width) }).into();
        let mut room = 3;
        assert_eq!(add_color_layers(&mut g, &masters, "svg", &mut room, |l| l.info.attrs.svg = true), Some(2));
        let made: Vec<(&str, &str, f64)> =
            g.layers.iter().filter(|l| l.info.attrs.svg).map(|l| (l.id.as_str(), l.master.as_str(), l.width)).collect();
        assert_eq!(made, [("m01.svg.1", "m01", 300.0), ("m02.svg", "m02", 500.0)]);
        // Two more do not fit in the one left: nothing is added.
        assert_eq!((add_color_layers(&mut g, &masters, "svg", &mut room, |_| {}), room, g.layers.len()), (None, 1, 5));
    }
}
