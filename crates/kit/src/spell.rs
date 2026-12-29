//! A letter of a line as text, for the clipboard and for the titles of tabs and lines.

use std::sync::OnceLock;

use glyphcraft_engine::model::Font;
use glyphcraft_engine::model::glyphdata::GlyphData;

/// The character the name of a glyph stands for. A name with a suffix is another glyph than its character.
fn by_name(name: &str) -> Option<char> {
    static DATA: OnceLock<Option<GlyphData>> = OnceLock::new();
    let data = DATA.get_or_init(|| GlyphData::new().ok()).as_ref()?;
    if let Some(code) = data.record(name).and_then(|record| record.unicode) {
        return char::from_u32(code);
    }
    let text = data.name_to_text(name);
    let mut characters = text.chars();
    characters.next().filter(|_| characters.next().is_none() && !name.contains('.'))
}

/// The character of a letter, else `/name`. A character the font has no glyph for stays itself.
pub fn written(font: Option<&Font>, letter: &str) -> String {
    let character = match font.and_then(|font| font.glyph(letter)) {
        Some(glyph) => glyph.unicodes.first().copied().and_then(char::from_u32),
        None => by_name(letter),
    };
    character.filter(|c| !c.is_control()).map_or_else(|| format!("/{letter} "), String::from)
}
