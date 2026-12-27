//! Part of `text_session`: what only this area uses of it.

pub use glyphcraft_engine_base::text_session::*;

use glyphcraft_model::Font;
use glyphcraft_textlayout::{Charmap, Item, MAX_ITEMS, TextError, parse};
use serde_json::{Map, Value};

/// Most features one tab keeps active.
pub const MAX_ACTIVE_FEATURES: usize = 256;

/// The glyphs `names` as text on one line, for a tab's title: a glyph that has a character shows it, any other shows
/// `/name`, with a space between a name and a character after it.
pub fn text_of<'a>(font: &Font, names: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = String::new();
    let mut named = false;
    for name in names {
        let c = font.glyph(name).and_then(|g| g.unicodes.iter().find_map(|u| char::from_u32(*u).filter(|c| stands_alone(*c))));
        match c {
            Some(c) => {
                if named {
                    out.push(' ');
                }
                out.push(c);
            }
            None => {
                out.push('/');
                out.push_str(name);
            }
        }
        named = c.is_none();
    }
    out
}

/// Whether `c` can be read by itself in a line of text: not a control character, a private-use one or a combining mark.
fn stands_alone(c: char) -> bool {
    let unreadable = matches!(c, '\u{300}'..='\u{36F}' | '\u{1AB0}'..='\u{1AFF}' | '\u{1DC0}'..='\u{1DFF}' | '\u{200B}'..='\u{200F}'
        | '\u{2028}'..='\u{202E}' | '\u{20D0}'..='\u{20FF}' | '\u{E000}'..='\u{F8FF}' | '\u{FE20}'..='\u{FE2F}' | '\u{FEFF}' | '\u{F0000}'..='\u{10FFFF}');
    !c.is_control() && !unreadable
}

/// The items one of the parameters `text` (`/name` escapes read), `chars` (every character as typed) or `glyphs` (glyph
/// names) gives; `None` when none of them is there.
pub fn parse_items(font: &Font, p: &Map<String, Value>) -> std::result::Result<Option<Vec<Item>>, String> {
    let present = |k: &str| p.get(k).is_some_and(|v| !v.is_null());
    if ["text", "chars", "glyphs"].iter().filter(|k| present(k)).count() > 1 {
        return Err("give one of `text`, `chars` and `glyphs`".into());
    }
    let string = |k: &str| match p.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        Some(_) => Err(format!("`{k}` must be a string")),
    };
    if let Some(text) = string("text")? {
        return parse(font, text, MAX_ITEMS).map(Some).map_err(|e| e.to_string());
    }
    if let Some(chars) = string("chars")? {
        if chars.chars().nth(MAX_ITEMS).is_some() {
            return Err(TextError::TooManyItems { limit: MAX_ITEMS }.to_string());
        }
        let map = Charmap::new(font);
        return Ok(Some(chars.chars().map(|c| map.item(c)).collect()));
    }
    let Some(glyphs) = p.get("glyphs").filter(|v| !v.is_null()) else { return Ok(None) };
    let list = glyphs.as_array().ok_or("`glyphs` must be a list of glyph names")?;
    if list.len() > MAX_ITEMS {
        return Err(TextError::TooManyItems { limit: MAX_ITEMS }.to_string());
    }
    let mut out = Vec::with_capacity(list.len());
    for name in list {
        let name = name.as_str().ok_or("`glyphs` must be a list of glyph names")?;
        if font.glyph(name).is_none() {
            return Err(format!("no glyph named `{name}`"));
        }
        out.push(glyph_item(font, name));
    }
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
    use super::*;

    /// Characters stand together, a name has its slash, and a space parts it from a character after it.
    #[test]
    fn a_line_of_glyphs_shows_characters_and_the_names_of_the_others() {
        let mut font = Font::new("T");
        for (name, code) in [("H", Some(0x48)), ("a", Some(0x61)), ("a.sc", None), ("acutecomb", Some(0x301))] {
            if font.glyph(name).is_none() {
                assert!(font.add_glyph(name, code.into_iter().collect(), 500.0).is_ok());
            }
        }
        assert_eq!(text_of(&font, ["H", "a"]), "Ha");
        assert_eq!(text_of(&font, ["H", "a.sc", "a", "acutecomb", "gone"]), "H/a.sc a/acutecomb/gone");
        assert_eq!(text_of(&font, []), "");
    }
}
