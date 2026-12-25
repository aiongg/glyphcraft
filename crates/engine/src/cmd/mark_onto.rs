//! Which glyphs of a font a mark goes onto to make a letter of `glyph.markPlaces`.
//!
//! - The glyph whose character makes the letter's together with the mark: K for Kacute, Acircumflex for Acircumflexacute,
//!   also Acircumflex for Acircumflexdotbelow, since Unicode counts the two orders as one letter.
//! - The letter below as the recipe has it, where that is a single glyph: idotless for iacute, beside i.
//! - None where a mark of the same combining class follows on this one: the circumflex put on Aacute gives another letter
//!   than Acircumflexacute.
//! - None for a character that only stands for another one: A with the ring is Aring, not the sign angstrom.
//!
//! Of several glyphs with one character it is the one the recipes take.

use std::collections::HashMap;

use glyphcraft_model::Font;
use glyphcraft_model::glyphdata::{GlyphData, code_point_name};

use super::mark_places::{Letter, code_of};
use crate::{Result, work};

pub(super) struct Onto<'a> {
    font: &'a Font,
    data: &'a GlyphData,
    mark: Option<u32>,
    /// The first glyph of the font with each character.
    holders: HashMap<u32, &'a str>,
    /// The characters with a decomposition, by its parts.
    composed: HashMap<Vec<u32>, Vec<u32>>,
}

impl<'a> Onto<'a> {
    /// For the mark whose character is `mark`.
    pub fn new(font: &'a Font, data: &'a GlyphData, mark: Option<u32>) -> Result<Self> {
        let mut holders: HashMap<u32, &'a str> = HashMap::new();
        for glyph in font.glyphs.iter() {
            for code in &glyph.unicodes {
                holders.entry(*code).or_insert(&glyph.name);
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
        let codes = self.codes(letter);
        let own: Vec<u32> = codes.iter().copied().filter(|code| !self.stands_for_another(*code)).collect();
        if own.is_empty() && !codes.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<String> = Vec::new();
        let mut add = |name: String| {
            if !out.contains(&name) {
                out.push(name);
            }
        };
        own.into_iter().flat_map(|code| self.without_mark(code)).filter_map(|code| self.glyph_of(code)).for_each(&mut add);
        let mut rest = letter.parts.iter().enumerate().filter(|(i, _)| !letter.slots.contains(i)).map(|(_, part)| part);
        if let (Some(base), None) = (rest.next(), rest.next())
            && self.font.glyph(base).is_some()
        {
            add(base.clone());
        }
        out
    }

    /// The characters of `letter`. A font may have the glyph without its character.
    fn codes(&self, letter: &Letter) -> Vec<u32> {
        let own = self.font.glyph(&letter.name).map(|glyph| glyph.unicodes.clone()).unwrap_or_default();
        if !own.is_empty() {
            return own;
        }
        let plain = self.data.split_suffix(&letter.name).1.is_none();
        let known = || code_of(self.font, self.data, &letter.name).filter(|_| plain);
        letter.code.or_else(known).into_iter().collect()
    }

    /// Whether Unicode has `code` only as another way to write a single other character.
    fn stands_for_another(&self, code: u32) -> bool {
        self.data.canonical_decomposition(code).is_some_and(|parts| parts.len() == 1)
    }

    /// The glyph the recipes take for `code`: with the character and a usual name, with the character, or by the name alone.
    fn glyph_of(&self, code: u32) -> Option<String> {
        let nice = self.data.nice_name(code);
        let holds = |name: &String| self.font.glyph(name).is_some_and(|glyph| glyph.unicodes.contains(&code));
        let usual = [nice.clone(), code_point_name(code)].into_iter().find(holds);
        let first = || self.holders.get(&code).map(|name| (*name).to_string());
        usual.or_else(first).or_else(|| self.font.glyph(&nice).is_some().then_some(nice))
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
