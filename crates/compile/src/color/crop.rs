//! The crop of an iColor layer's image, applied at export: `sbix`, `CBDT` and SBIX to SVG hold
//! only the pixels the crop shows, placed where the layer shows them. Images converted to PNG are
//! decoded here too, so one limit holds for all decoding of a table.
//!
//! Row: `image.ignoredAtExport`.

use std::collections::HashMap;

use glyphcraft_imagery::{MAX_PIXELS, Rgba8, decode_rgba, sniff, to_png};

/// How close to a whole pixel a crop edge counts as on it, so arithmetic noise adds no pixel.
const EDGE_TOLERANCE: f64 = 1e-6;

/// A rectangle of whole pixels, `x` and `y` from the image's bottom-left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Area {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// The pixels of a `width × height` image that `crop` (`[x, y, width, height]` in image pixels
/// from the bottom-left) shows: all of them without a crop, else those it touches. `None` when it
/// shows none.
pub(super) fn shown(crop: Option<[f64; 4]>, width: u32, height: u32) -> Option<Area> {
    let Some([x, y, w, h]) = crop else { return Some(Area { x: 0, y: 0, width, height }) };
    if ![x, y, w, h].iter().all(|v| v.is_finite()) || w <= 0.0 || h <= 0.0 {
        return None;
    }
    let span = |from: f64, len: f64, side: u32| {
        let low = (from + EDGE_TOLERANCE).floor().max(0.0);
        let high = (from + len - EDGE_TOLERANCE).ceil().min(f64::from(side));
        // Both are whole and within `0..=side` when they are in order, so the casts are exact.
        (high > low).then_some((low as u32, (high - low) as u32))
    };
    let (x, width) = span(x, w, width)?;
    let (y, height) = span(y, h, height)?;
    Some(Area { x, y, width, height })
}

/// Most pixels one table decodes. Glyphs that take turns at a few large sheets decode them again
/// and again, as the sheets do not all fit in [`Sheets`].
const MAX_DECODED_PIXELS: u64 = 64 * MAX_PIXELS;

/// Images decoded for one table, by stored path, so glyphs cut from one sheet decode it once. They
/// hold at most [`MAX_PIXELS`] pixels together.
#[derive(Default)]
pub(super) struct Sheets {
    decoded: HashMap<String, Rgba8>,
    pixels: u64,
    /// The pixels decoded so far, those of failed images and of sheets decoded again included.
    spent: u64,
}

impl Sheets {
    /// The `area` of the image `bytes`, stored at `path`, as a PNG file.
    pub fn crop(&mut self, path: &str, bytes: &[u8], area: Area) -> Result<Vec<u8>, String> {
        if !self.decoded.contains_key(path) {
            let info = sniff(bytes).map_err(|e| e.to_string())?;
            self.spent = self.spent.saturating_add(u64::from(info.width).saturating_mul(u64::from(info.height)));
            if self.spent > MAX_DECODED_PIXELS {
                return Err(format!("the table's images take more than {MAX_DECODED_PIXELS} pixels of decoding"));
            }
            let image = decode_rgba(bytes, MAX_PIXELS).map_err(|e| e.to_string())?;
            let pixels = u64::from(image.width) * u64::from(image.height);
            if self.pixels.saturating_add(pixels) > MAX_PIXELS {
                self.decoded.clear();
                self.pixels = 0;
            }
            self.pixels = self.pixels.saturating_add(pixels);
            self.decoded.insert(path.to_string(), image);
        }
        let image = self.decoded.get(path).ok_or("the image was not decoded")?;
        let cut = cut(image, area).ok_or("the crop reaches outside the decoded image")?;
        to_png(&cut).map_err(|e| e.to_string())
    }
}

/// The `area` of `image`, whose rows run from the top. `None` when the area is not inside it.
fn cut(image: &Rgba8, area: Area) -> Option<Rgba8> {
    if area.x.checked_add(area.width)? > image.width {
        return None;
    }
    let top = image.height.checked_sub(area.y.checked_add(area.height)?)?;
    let stride = (image.width as usize).checked_mul(4)?;
    let start = (area.x as usize).checked_mul(4)?;
    let len = (area.width as usize).checked_mul(4)?;
    let mut pixels = Vec::new();
    for row in image.pixels.chunks_exact(stride.max(1)).skip(top as usize).take(area.height as usize) {
        pixels.extend_from_slice(row.get(start..start.checked_add(len)?)?);
    }
    Some(Rgba8 { width: area.width, height: area.height, pixels })
}

#[cfg(test)]
mod tests {
    use glyphcraft_color::export::{CbdtPlan, SbixPlan, SvgDocument, SvgPlan, SvgSource};
    use glyphcraft_color::layers::{ColorLayerKind, with_kind};
    use glyphcraft_color::{MemoryAssets, strike};
    use glyphcraft_model::{Font, Image, Layer, LayerAttrs, ResolvedGlyph, Transform};
    use skrifa::GlyphId;
    use skrifa::raw::tables::bitmap::{BitmapContent, BitmapDataFormat};
    use skrifa::raw::tables::cbdt::Cbdt;
    use skrifa::raw::tables::cblc::Cblc;
    use skrifa::raw::tables::sbix::Sbix;
    use skrifa::raw::tables::svg::Svg;
    use skrifa::raw::{FontData, FontRead};

    use super::super::{GlyphOrder, cbdt, sbix, svg};
    use super::*;

    #[test]
    fn every_bitmap_table_holds_the_cropped_pixels_where_the_layer_shows_them() {
        // A 300 × 8 sheet, wider than CBDT holds, whose pixels say where they are.
        let pixels = (0..8u32).flat_map(|row| (0..300u32).flat_map(move |x| [x as u8, row as u8, 7, 255])).collect();
        let mut assets = MemoryAssets::new();
        assets.insert("sheet.png", to_png(&Rgba8 { width: 300, height: 8, pixels }).unwrap());

        let mut font = Font::new("Cropped");
        let master = font.masters.first().unwrap().id.clone();
        let k = 1000.0 / 64.0;
        for (glyph, crop) in [("A", [4.0, 2.0, 6.0, 3.0]), ("B", [400.0, 0.0, 6.0, 3.0])] {
            let mut layer = Layer::new(&master, 600.0);
            layer.id = format!("{glyph} color");
            layer.info.attrs = with_kind(&LayerAttrs::default(), Some(ColorLayerKind::IColor(64)));
            let transform = Transform::Decomposed { pos: (50.0, -100.0), scale: (k, k), angle: 0.0, slant: (0.0, 0.0) };
            layer.info.image = Some(Image { path: Some("sheet.png".into()), transform, crop: Some(crop), ..Image::default() });
            font.glyph_mut(glyph).unwrap().layers.push(layer);
        }
        let glyphs: Vec<ResolvedGlyph> = [".notdef", "A", "B"].into_iter().map(|n| ResolvedGlyph::new(n, 600.0)).collect();
        let order = GlyphOrder::new(&glyphs, &[]).unwrap();
        let expected: Vec<u8> = (3..6u8).flat_map(|row| (4..10u8).flat_map(move |x| [x, row, 7, 255])).collect();
        let check = |png: &[u8]| {
            let image = decode_rgba(png, MAX_PIXELS).unwrap();
            assert_eq!((image.width, image.height), (6, 3));
            assert_eq!(image.pixels, expected);
        };
        let left_out = |warnings: &[String]| {
            assert!(warnings.iter().any(|w| w.starts_with("glyph `B`") && w.contains("shows nothing")), "{warnings:#?}");
        };
        let gid = GlyphId::new(1);
        let strikes = || strike::strikes(&font, &master);

        let mut warnings = Vec::new();
        let bytes = sbix::build(&SbixPlan { strikes: strikes() }, &order, &assets, 1000, &mut warnings).unwrap();
        let table = Sbix::read(FontData::new(&bytes), 3).unwrap();
        let strike = table.strikes().get(0).unwrap();
        let data = strike.glyph_data(gid).unwrap().unwrap();
        // The crop's bottom-left is at (112.5, −68.75) units, at 0.064 pixels per unit.
        assert_eq!((data.origin_offset_x(), data.origin_offset_y()), (7, -4));
        check(data.data());
        assert!(strike.glyph_data(GlyphId::new(2)).unwrap().is_none());
        left_out(&warnings);

        let mut warnings = Vec::new();
        let out = cbdt::build(&CbdtPlan { strikes: strikes() }, &order, &assets, 1000, &mut warnings).unwrap();
        let cblc = Cblc::read(FontData::new(&out.cblc)).unwrap();
        let table = Cbdt::read(FontData::new(&out.cbdt)).unwrap();
        let data = table.data(&cblc.bitmap_sizes()[0].location(cblc.offset_data(), gid).unwrap()).unwrap();
        let BitmapContent::Data(BitmapDataFormat::Png, png) = data.content else { panic!("PNG data") };
        check(png);
        left_out(&warnings);

        let document = |glyph: &str| SvgDocument { glyph: glyph.into(), source: SvgSource::Bitmap { layer: format!("{glyph} color"), ppem: 64 } };
        let plan = SvgPlan { palette: Vec::new(), documents: vec![document("A"), document("B")] };
        let mut warnings = Vec::new();
        let bytes = svg::build(&font, &plan, &order, &assets, &mut warnings).unwrap().unwrap();
        let table = Svg::read(FontData::new(&bytes)).unwrap();
        let text = std::str::from_utf8(table.glyph_data(gid).unwrap()).unwrap();
        assert!(text.contains(r#"<image width="6" height="3" transform="matrix(15.625 0 0 -15.625 112.5 -21.875)""#), "{text}");
        left_out(&warnings);
    }

    #[test]
    fn a_crop_shows_the_pixels_it_touches_within_the_image() {
        let area = |x, y, width, height| Some(Area { x, y, width, height });
        assert_eq!(shown(None, 100, 50), area(0, 0, 100, 50));
        assert_eq!(shown(Some([10.5, 0.0, 20.0, 5.2]), 100, 50), area(10, 0, 21, 6));
        assert_eq!(shown(Some([-5.0, 40.0, 500.0, 500.0]), 100, 50), area(0, 40, 100, 10));
        assert_eq!(shown(Some([9.999_999_999, 2.0, 10.000_000_002, 3.0]), 100, 50), area(10, 2, 10, 3));
        for nothing in [[200.0, 0.0, 5.0, 5.0], [0.0, -9.0, 5.0, 5.0], [0.0, 0.0, 0.0, 5.0], [0.0, 0.0, 5.0, -5.0], [f64::NAN, 0.0, 5.0, 5.0]] {
            assert_eq!(shown(Some(nothing), 100, 50), None, "{nothing:?}");
        }
    }

    #[test]
    fn crops_count_rows_from_the_bottom_and_decode_a_sheet_once() {
        // 3 × 2 pixels, each with its own red value, rows from the top.
        let pixels = [1u8, 2, 3, 4, 5, 6].into_iter().flat_map(|r| [r, 0, 0, 255]).collect();
        let png = to_png(&Rgba8 { width: 3, height: 2, pixels }).unwrap();
        let mut sheets = Sheets::default();
        let mut reds = |bytes: &[u8], x, y, width, height| {
            let out = sheets.crop("sheet.png", bytes, Area { x, y, width, height }).unwrap();
            let out = decode_rgba(&out, MAX_PIXELS).unwrap();
            assert_eq!((out.width, out.height), (width, height));
            out.pixels.iter().step_by(4).copied().collect::<Vec<_>>()
        };
        assert_eq!(reds(&png, 1, 0, 2, 1), [5, 6]);
        // The second crop of the sheet does not read its bytes again.
        assert_eq!(reds(&[], 0, 1, 2, 1), [1, 2]);
        assert!(sheets.crop("sheet.png", &[], Area { x: 2, y: 0, width: 2, height: 1 }).is_err());
        // A table stops decoding at its limit; what is decoded stays usable.
        sheets.spent = MAX_DECODED_PIXELS;
        let one = Area { x: 0, y: 0, width: 1, height: 1 };
        assert!(sheets.crop("other.png", &png, one).unwrap_err().contains("decoding"));
        assert!(sheets.crop("sheet.png", &[], one).is_ok());
        sheets.spent = 0;
        assert!(sheets.crop("broken.png", b"\x89PNG", Area { x: 0, y: 0, width: 1, height: 1 }).is_err());
    }
}
