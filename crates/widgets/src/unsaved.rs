//! What a font has changed since it was last saved: its glyphs as letters to show, and the other parts by name.

use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::model::Font;

use crate::blocks::Sign;

pub struct Unsaved {
    /// In the order of the font; those that were deleted come last, in gray.
    pub glyphs: Vec<Sign>,
    pub parts: Vec<&'static str>,
}

/// A glyph of `font` as a letter to show.
pub fn sign(font: &Font, name: &str, there: bool) -> Sign {
    let code = font.glyph(name).and_then(|glyph| glyph.unicodes.first().copied());
    let letter = code.and_then(char::from_u32).filter(|c| !c.is_control() && !c.is_whitespace());
    Sign { letter: letter.map(String::from).unwrap_or_default(), name: name.to_owned(), there, ..Sign::default() }
}

pub fn unsaved(doc: &DocState) -> Unsaved {
    // A file without masks and adjustments has pictures in their place.
    let whole = doc.saved_whole();
    let (now, saved) = (&*doc.font, &*whole);
    let differs = now.glyphs.iter().filter(|glyph| saved.glyphs.get(&glyph.name).is_none_or(|old| **old != ***glyph));
    let mut glyphs: Vec<Sign> = differs.map(|glyph| sign(now, &glyph.name, true)).collect();
    let deleted = saved.glyphs.iter().filter(|glyph| now.glyphs.get(&glyph.name).is_none());
    glyphs.extend(deleted.map(|glyph| sign(saved, &glyph.name, false)));
    let mut parts = Vec::new();
    if now.kerning != saved.kerning {
        parts.push("Kerning");
    }
    // Something else changed when neither of the two tells why the font counts as changed.
    if glyphs.is_empty() && parts.is_empty() {
        parts.push(if now.same_as(saved) { "Masks and adjustments" } else { "Font settings" });
    }
    Unsaved { glyphs, parts }
}
