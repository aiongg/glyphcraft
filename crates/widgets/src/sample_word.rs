//! The word that shows what a style looks like, put together from what `font.glyphOutlines` answers.

use std::sync::Arc;

use glyphcraft_kit::Value;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::letters::BezPath;

use crate::blocks::Sample;

/// The word that is set, and the most letters set of a font that lacks it.
const WORD: &str = "Hamburg";

/// The glyphs of the word in this font; those of its first letters when it has none of them.
pub fn names(font: &Font) -> Vec<String> {
    let glyph = |letter: char| font.glyphs.iter().find(|glyph| glyph.unicodes.contains(&u32::from(letter))).map(|glyph| glyph.name.to_string());
    let own: Vec<String> = WORD.chars().filter_map(glyph).collect();
    if !own.is_empty() {
        return own;
    }
    let letters = font.glyphs.iter().filter(|glyph| glyph.unicodes.iter().any(|code| char::from_u32(*code).is_some_and(char::is_alphabetic)));
    letters.take(WORD.len()).map(|glyph| glyph.name.to_string()).collect()
}

/// The word of `names` from the answer about them. A letter that couldn't be drawn there leaves no room.
pub fn read(names: &[String], em: u16, answer: &Value) -> Sample {
    let glyphs = answer.get("glyphs").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let mut word = Sample { letters: Vec::new(), width: 0.0, em: f64::from(em.max(1)) };
    for name in names {
        let Some(glyph) = glyphs.iter().find(|glyph| glyph.get("name").and_then(Value::as_str) == Some(name)) else { continue };
        let Some(path) = glyph.get("outline").and_then(Value::as_str).and_then(|path| BezPath::from_svg(path).ok()) else { continue };
        let Some(width) = glyph.get("width").and_then(Value::as_f64).filter(|width| width.is_finite()) else { continue };
        word.letters.push((word.width, Arc::new(path)));
        word.width += width.max(0.0);
    }
    word
}
