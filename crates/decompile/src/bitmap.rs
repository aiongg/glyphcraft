//! Colour bitmaps of `sbix` and `CBDT` as iColor layers (`color.open.compiledColorTables`).
//!
//! Each strike size becomes one iColor layer per glyph that has an image at that size, on every
//! master. The image is a layer image whose placement is the inverse of the export's: its
//! bottom-left corner sits at the origin offsets in pixels, and one pixel is
//! `units_per_em ÷ ppem` units. The image files go to [`Decompiled::assets`] under
//! `Images/<table>-<ppem>-<glyph id>.<extension>`.

use std::collections::BTreeSet;
use std::sync::Arc;

use glyphcraft_color::layers::ICOLOR_SIZES;
use glyphcraft_color::{MAX_ASSET_BYTES, MAX_STRIKES};
use glyphcraft_imagery::{ImageFormat, MAX_PIXELS, sniff};
use glyphcraft_model::{Image, Layer, Transform};

use crate::Decompiled;

/// Most image bytes read from the bitmap tables of one font, all strikes together.
pub const MAX_BITMAP_BYTES: usize = 256 << 20;
/// Most strikes read from one table (`glyphcraft_color::MAX_STRIKES`).
pub const MAX_BITMAP_STRIKES: usize = MAX_STRIKES;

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
    let masters: Vec<String> = d.font.masters.iter().map(|m| m.id.as_str().to_string()).collect();
    let units = f64::from(d.font.units_per_em);
    let mut sizes = BTreeSet::new();
    for strike in strikes {
        let scale = units / f64::from(strike.ppem);
        for b in strike.bitmaps {
            let Some(name) = names.get(usize::from(b.gid)) else { continue };
            let path = format!("Images/{table}-{}-{}.{}", strike.ppem, b.gid, b.ext);
            d.assets.insert(path.clone(), b.data);
            let transform =
                Transform::Decomposed { pos: (f64::from(b.x) * scale, f64::from(b.y) * scale), scale: (scale, scale), angle: 0.0, slant: (0.0, 0.0) };
            let Some(mut glyph) = d.font.glyphs.get_mut(name) else { continue };
            for master in &masters {
                let Some(width) = glyph.layers.iter().find(|l| l.id == *master).map(|l| l.width) else { continue };
                let mut layer = Layer::new(master.as_str(), width);
                let mut n = 0usize;
                layer.id = loop {
                    let id = if n == 0 { format!("{master}.icolor{}", strike.ppem) } else { format!("{master}.icolor{}.{n}", strike.ppem) };
                    n += 1;
                    if !glyph.layers.iter().any(|l| l.id == id) {
                        break id;
                    }
                };
                layer.info.name = Some(format!("iColor {}", strike.ppem));
                layer.info.attrs.sbix_size = Some(strike.ppem);
                layer.info.image = Some(Image { path: Some(path.clone()), transform: transform.clone(), ..Image::default() });
                glyph.layers.push(layer);
                sizes.insert(strike.ppem);
            }
        }
    }
    sizes
}
