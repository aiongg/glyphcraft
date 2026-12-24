//! Letters asked for at once: what a ready-made glyph set, a language or a list of names brings. New from Glyph Sets
//! makes a font of them, and the window counts them beforehand by the same rules.

use std::collections::{BTreeSet, HashSet};

use glyphcraft_model::Font;
use glyphcraft_model::glyphdata::sets::{GlyphSet, Language};
use glyphcraft_model::glyphdata::{Error, GlyphData, items};

/// The character every language that has figures or punctuation writes between its words.
const SPACE: u32 = 0x20;

/// A letter a set, a language or a text asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Letter {
    pub name: String,
    /// Small capitals, joined forms and alternates have none.
    pub code: Option<u32>,
}

/// The glyphs of a set. One with a code point takes the glyph data's name for it, one without the glyph data's nice name;
/// either keeps the set's name where the glyph data does not know it.
pub fn of_set(data: &GlyphData, set: &GlyphSet) -> Vec<Letter> {
    let letter = |name: &str, code: Option<u32>| match code {
        Some(code) => Letter { name: data.by_code_point(code).map_or_else(|| name.to_string(), |r| r.name), code: Some(code) },
        None => Letter { name: data.canonical_name(name).unwrap_or_else(|| name.to_string()), code: None },
    };
    set.glyphs.iter().map(|g| letter(&g.name, g.code_point)).collect()
}

/// The code points a new font needs for texts in a language: its letters, the marks they carry, its figures and its
/// punctuation, and the space. Joined forms and conjuncts have no code points, so they are not among them.
pub fn codes_of_language(language: &Language) -> BTreeSet<u32> {
    let all = [&language.characters, &language.marks, &language.figures, &language.punctuation];
    let writes = |c: &u32| char::from_u32(*c).is_some_and(|c| !c.is_whitespace() && !c.is_control());
    let mut codes: BTreeSet<u32> = all.into_iter().flatten().copied().filter(writes).collect();
    if !codes.is_empty() {
        codes.insert(SPACE);
    }
    codes
}

/// [`codes_of_language`] with the glyph data's names.
pub fn of_language(data: &GlyphData, language: &Language) -> Vec<Letter> {
    codes_of_language(language).into_iter().map(|code| Letter { name: data.nice_name(code), code: Some(code) }).collect()
}

/// The glyphs of a text as Add Glyphs reads it: names, characters, `uniXXXX` and ranges. Recipes are left out.
pub fn of_text(data: &GlyphData, text: &str) -> Result<Vec<Letter>, Error> {
    let wanted = items::resolve(data, &items::parse(text)?, false)?.glyphs;
    Ok(wanted.into_iter().map(|w| Letter { code: w.code_points.first().copied(), name: w.name }).collect())
}

/// `letters`, each once: a name or a code point that was there before is left out.
pub fn once(letters: impl IntoIterator<Item = Letter>) -> Vec<Letter> {
    let (mut names, mut codes) = (HashSet::new(), HashSet::new());
    let mut out = Vec::new();
    for letter in letters {
        if names.contains(&letter.name) || letter.code.is_some_and(|c| codes.contains(&c)) {
            continue;
        }
        names.insert(letter.name.clone());
        codes.extend(letter.code);
        out.push(letter);
    }
    out
}

/// The parts the glyph data builds `name` from, whether or not `font` has them; empty for a letter drawn as one.
pub fn parts(font: &Font, data: &GlyphData, name: &str) -> Vec<String> {
    glyphcraft_components::compose::composition_of(font, data, name).ok().flatten().unwrap_or_default()
}
