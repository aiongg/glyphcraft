//! Part of `cmd::bitmap_strikes`: what more than one area uses of it.

use glyphcraft_geom::Shape as _;
use glyphcraft_io_bitmap::{Bitmap, BitmapFont, BitmapGlyph, Property, PropertyValue};
use glyphcraft_model::Font;
use glyphcraft_model::strike::{self, BitmapStrike, StrikeValue};

/// Resolution assumed for a strike that states none, in dots per inch: a point is then a pixel.
const DEFAULT_DPI: u32 = 72;

/// A strike as the bitmap writers take it.
pub fn to_bitmap_font(font: &Font, strike: &BitmapStrike) -> BitmapFont {
    let [x, y] = strike.resolution;
    let resolution = (if x == 0 { DEFAULT_DPI } else { x }, if y == 0 { DEFAULT_DPI } else { y });
    let point_size = if strike.point_size > 0.0 { strike.point_size } else { f64::from(strike.ppem) * 72.0 / f64::from(resolution.1.max(1)) };
    let name = if strike.name.is_empty() { font.family_name.trim().replace(['\n', '\r'], " ") } else { strike.name.clone() };
    let properties: Vec<Property> = strike
        .properties
        .iter()
        .map(|p| Property {
            name: p.name.clone(),
            value: match &p.value {
                StrikeValue::Integer(i) => PropertyValue::Integer(*i),
                StrikeValue::Text(t) => PropertyValue::Text(t.clone()),
            },
        })
        .collect();
    let mut file = BitmapFont {
        name: if name.is_empty() { "Untitled".into() } else { name },
        pixel_size: strike.ppem,
        point_size,
        resolution,
        depth: strike.depth,
        ascent: strike.ascent,
        descent: strike.descent,
        properties,
        glyphs: Vec::with_capacity(strike.glyphs.len()),
    };
    let unicode = file.codes_are_unicode();
    file.glyphs = strike
        .glyphs
        .iter()
        .map(|g| BitmapGlyph {
            name: g.glyph.clone(),
            encoding: g.code.or_else(|| if unicode { font.glyph(&g.glyph).and_then(|f| f.unicodes.first().copied()) } else { None }),
            advance: g.advance,
            scalable_width: g.scalable_width,
            bitmap: Bitmap { width: g.width, height: g.height, left: g.left, bottom: g.bottom, depth: strike.depth, data: g.data.clone() },
        })
        .collect();
    file
}
