//! Which glyphs of a font a mark goes onto to make a letter of `glyph.markPlaces`.
//!
//! - The glyph whose character makes the letter's together with the mark: K for Kacute, Acircumflex for Acircumflexacute,
//!   also Acircumflex for Acircumflexdotbelow, since Unicode counts the two orders as one letter.
//! - The letter below as the recipe has it, where that is a single glyph: idotless for iacute, beside i.
//! - None where a mark of the same combining class follows on this one: the circumflex put on Aacute gives another letter
//!   than Acircumflexacute.

use std::collections::HashMap;

use glyphcraft_model::Font;
use glyphcraft_model::glyphdata::GlyphData;

use super::mark_places::Letter;
use crate::{Result, work};

pub(super) struct Onto<'a> {
    font: &'a Font,
    data: &'a GlyphData,
    mark: Option<u32>,
    /// The glyphs of the font by each of their characters.
    holders: HashMap<u32, Vec<&'a str>>,
    /// The characters with a decomposition, by its parts.
    composed: HashMap<Vec<u32>, Vec<u32>>,
}

impl<'a> Onto<'a> {
    /// For the mark whose character is `mark`.
    pub fn new(font: &'a Font, data: &'a GlyphData, mark: Option<u32>) -> Result<Self> {
        let mut holders: HashMap<u32, Vec<&'a str>> = HashMap::new();
        for glyph in font.glyphs.iter() {
            for code in &glyph.unicodes {
                holders.entry(*code).or_default().push(&glyph.name);
            }
        }
        let mut composed: HashMap<Vec<u32>, Vec<u32>> = HashMap::new();
        for code in data.decomposable() {
            work::check()?;
            if let Some(parts) = data.full_canonical_decomposition(code) {
                composed.entry(parts).or_default().push(code);
            }
        }
        Ok(Self { font, data, mark, holders, composed })
    }

    /// The names of the glyphs that become `letter` with the mark, each once.
    pub fn of(&self, letter: &Letter) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut add = |name: &str| {
            if !out.iter().any(|there| there == name) {
                out.push(name.to_string());
            }
        };
        for code in letter.code.map(|code| self.without_mark(code)).unwrap_or_default() {
            for name in self.holders.get(&code).into_iter().flatten() {
                add(name);
            }
            // A font may have the glyph without its character.
            let name = self.data.nice_name(code);
            if self.font.glyph(&name).is_some() {
                add(&name);
            }
        }
        let mut rest = letter.parts.iter().enumerate().filter(|(i, _)| !letter.slots.contains(i)).map(|(_, part)| part);
        if let (Some(base), None) = (rest.next(), rest.next())
            && self.font.glyph(base).is_some()
        {
            add(base);
        }
        out
    }

    /// The characters that are `code` without its last mark of this kind; none where they would become another letter with it.
    fn without_mark(&self, code: u32) -> Vec<u32> {
        let (Some(mark), Some(mut parts)) = (self.mark, self.data.full_canonical_decomposition(code)) else { return Vec::new() };
        let Some(at) = parts.iter().rposition(|part| *part == mark) else { return Vec::new() };
        let class = self.data.canonical_combining_class(mark);
        if parts.iter().skip(at.saturating_add(1)).any(|after| self.data.canonical_combining_class(*after) == class) {
            return Vec::new();
        }
        parts.remove(at);
        let mut out = self.composed.get(&parts).cloned().unwrap_or_default();
        if let [base] = parts.as_slice() {
            out.insert(0, *base);
        }
        out
    }
}
