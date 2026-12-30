//! A font of empty glyphs. It takes the place of a file that is being read, so that no box is seen where its characters are
//! written.

/// The most glyphs a font can have.
const MOST: usize = 0xFFFF;

/// A font with an empty glyph for every character of `spans`, which are in rising order.
pub fn font(spans: &[(u32, u32)]) -> Vec<u8> {
    let longest = spans.iter().map(|(from, to)| to.saturating_sub(*from) as usize + 1).max().unwrap_or(0);
    // Every span begins at glyph 1 again: they are all alike.
    let glyphs = u16::try_from((longest + 1).min(MOST)).unwrap_or(u16::MAX);
    let mut head = Vec::new();
    for word in [1u16, 0, 1, 0, 0, 0, 0x5F0F, 0x3CF5, 0, 1000] {
        head.extend(word.to_be_bytes());
    }
    // The dates, the box, the style, the smallest size, the direction, the form of `loca` and of the glyphs.
    head.extend([0; 16 + 8 + 2 + 2 + 2 + 2 + 2]);
    let mut hhea = Vec::new();
    for word in [1u16, 0, 880, (-120i16).cast_unsigned(), 0, 500] {
        hhea.extend(word.to_be_bytes());
    }
    hhea.extend([0; 22]);
    hhea.extend(1u16.to_be_bytes());
    let mut hmtx = 500u16.to_be_bytes().to_vec();
    hmtx.resize(2 + 2 * usize::from(glyphs), 0);
    let mut maxp = 0x5000u32.to_be_bytes().to_vec();
    maxp.extend(glyphs.to_be_bytes());
    let count = u32::try_from(spans.len()).unwrap_or(0);
    let mut cmap = Vec::new();
    for word in [0u16, 1, 3, 10, 0, 12, 12, 0] {
        cmap.extend(word.to_be_bytes());
    }
    for number in [16 + 12 * count, 0, count] {
        cmap.extend(number.to_be_bytes());
    }
    for (from, to) in spans {
        for number in [*from, *to, 1] {
            cmap.extend(number.to_be_bytes());
        }
    }
    let tables: [(&[u8; 4], Vec<u8>); 5] = [(b"cmap", cmap), (b"head", head), (b"hhea", hhea), (b"hmtx", hmtx), (b"maxp", maxp)];
    let mut font = 0x0001_0000u32.to_be_bytes().to_vec();
    for word in [5u16, 64, 2, 16] {
        font.extend(word.to_be_bytes());
    }
    let mut at = 12 + 16 * tables.len();
    for (tag, bytes) in &tables {
        font.extend(*tag);
        for number in [0, at, bytes.len()] {
            font.extend(u32::try_from(number).unwrap_or(0).to_be_bytes());
        }
        at += bytes.len().next_multiple_of(4);
    }
    for (_, bytes) in &tables {
        font.extend(bytes);
        font.resize(font.len().next_multiple_of(4), 0);
    }
    font
}

#[cfg(test)]
mod tests {
    use skrifa::instance::{LocationRef, Size};
    use skrifa::{FontRef, GlyphId, MetadataProvider};

    /// A fault here would show as boxes in every text whose font is being read.
    #[test]
    fn every_character_of_the_spans_has_an_empty_glyph_with_a_width() {
        let bytes = super::font(&[(0x915, 0x939), (0x1B170, 0x1B2FB)]);
        let font = FontRef::new(&bytes).unwrap();
        for code in [0x915u32, 0x939, 0x1B170, 0x1B2FB] {
            let glyph = font.charmap().map(code).unwrap();
            assert_ne!(glyph, GlyphId::NOTDEF);
            assert_eq!(font.glyph_metrics(Size::unscaled(), LocationRef::default()).advance_width(glyph), Some(500.0));
        }
        assert!(font.charmap().map(0x93Au32).is_none());
    }
}
