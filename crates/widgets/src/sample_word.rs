//! The word that shows what a style looks like, put together from what `font.glyphOutlines` answers.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use egui::Ui;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::letters::BezPath;
use glyphcraft_kit::{Cx, Value, json};

use crate::asked::Asked;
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

/// The most names that are set in their styles at once.
const MOST_WORDS: usize = 200;

/// Names, each set in its own style.
#[derive(Default)]
pub struct StyleWords {
    words: HashMap<String, Word>,
}

#[derive(Default)]
struct Word {
    asked: Asked,
    from: Option<Rc<Value>>,
    word: Option<Sample>,
}

impl StyleWords {
    /// Has the word of `name` read in the style at `location`, the design coordinates by axis tag. `key` tells it from the
    /// others.
    pub fn ask(&mut self, ui: &Ui, cx: &Cx<'_>, font: &Font, key: &str, name: &str, location: &Value) {
        if self.words.len() >= MOST_WORDS && !self.words.contains_key(key) {
            return;
        }
        // A name whose letters the font lacks stays in the letters of the window.
        let letters = name.chars().filter(|letter| !letter.is_whitespace());
        if !letters.clone().all(|letter| font.encoded_glyph(u32::from(letter)).is_some()) || letters.count() == 0 {
            self.words.remove(key);
            return;
        }
        let glyphs: Vec<String> =
            name.chars().filter_map(|letter| font.encoded_glyph(u32::from(letter))).map(|glyph| glyph.name.to_string()).collect();
        let own = self.words.entry(key.to_owned()).or_default();
        let Some(answer) = own.asked.get(ui, cx, "font.glyphOutlines", &json!({ "glyphs": glyphs, "location": location })) else { return };
        if !own.from.as_ref().is_some_and(|from| Rc::ptr_eq(from, &answer.value)) {
            let word = read(&glyphs, font.units_per_em, &answer);
            let drawn = |(glyph, (_, path)): (&String, &(f64, Arc<BezPath>))| glyph == "space" || !path.elements().is_empty();
            own.word = (word.letters.len() == glyphs.len() && glyphs.iter().zip(&word.letters).all(drawn)).then_some(word);
            own.from = Some(answer.value);
        }
    }

    pub fn word(&self, key: &str) -> Option<&Sample> {
        self.words.get(key)?.word.as_ref()
    }
}
