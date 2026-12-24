//! Letters with marks that have a code of their own (é, й, ή) and that the font could have: it has the letter and the
//! marks, and each mark has a place to sit.

use std::sync::{Arc, OnceLock};

use glyphcraft_engine::components::compose::components_for;
use glyphcraft_engine::language_list::letter;
use glyphcraft_model::glyphdata::{Category, GlyphData};

use super::known::Known;
use crate::places::shared::doc::Doc;
use crate::places::shared::weights::Weight;

/// The first code that is made of others, and the last one looked at.
const CODES: std::ops::RangeInclusive<u32> = 0xC0..=0x1_FFFF;

/// A letter the font lacks.
#[derive(Clone, Debug, PartialEq)]
pub struct Unbuilt {
    pub code: u32,
    pub name: Arc<str>,
    /// The letter as one writes it, without the marks.
    pub letter: Arc<str>,
    /// What it is built from: the letter, which may be a form of it such as a dotless one, and the marks.
    pub parts: Vec<Arc<str>>,
}

/// Every code that Unicode takes apart into a letter and marks, with those.
fn table(data: &GlyphData) -> &'static [(u32, Vec<u32>)] {
    static TABLE: OnceLock<Vec<(u32, Vec<u32>)>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mark = |code: &u32| data.by_code_point(*code).and_then(|r| r.category) == Some(Category::Mark);
        CODES
            .filter_map(|code| data.full_canonical_decomposition(code).map(|parts| (code, parts)))
            .filter(|(_, parts)| parts.len() > 1 && parts.iter().skip(1).all(mark))
            .collect()
    })
}

/// What Unicode takes the character `code` apart into, a letter and its marks; `None` for one that is whole.
pub fn apart(data: &GlyphData, code: u32) -> Option<&'static [u32]> {
    let table = table(data);
    let at = table.binary_search_by_key(&code, |(c, _)| *c).ok()?;
    table.get(at).map(|(_, parts)| parts.as_slice())
}

/// The character `codes`, a letter and its marks, are written as; `None` when there is none.
pub fn whole(data: &GlyphData, codes: &[u32]) -> Option<char> {
    table(data).iter().find(|(_, parts)| parts == codes).and_then(|(code, _)| char::from_u32(*code))
}

/// The combination `codes` as words are written, for a font that `has` those characters: with the character it has a code
/// for, else with as many marks in the letter as Unicode can put there (`ó` with a dot beside it), in whatever order the
/// marks come. A font without them writes the letter and each mark.
pub fn spelled(data: &GlyphData, codes: &[u32], has: impl Fn(char) -> bool) -> String {
    let typed: String = codes.iter().filter_map(|c| char::from_u32(*c)).collect();
    let one = whole(data, codes).map(String::from);
    one.into_iter().chain(letter(&typed)).find(|text| text.chars().all(&has)).unwrap_or(typed)
}

/// The marks no script owns: any letter may carry them.
pub fn general(code: u32) -> bool {
    matches!(code, 0x300..=0x36F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}

/// The characters of old encodings that show an Arabic mark by itself or on a bar.
pub fn pictures_marks(code: u32) -> bool {
    matches!(code, 0xFC5E..=0xFC63 | 0xFCF2..=0xFCF4 | 0xFE70..=0xFE7F)
}

/// The characters of old encodings for the joined forms and ligatures of Arabic letters. One types the letters; a font may
/// still have its forms under these codes.
pub fn old_form(code: u32) -> bool {
    matches!(code, 0xFB50..=0xFDFF | 0xFE80..=0xFEFC)
}

/// Whether Unicode has letters of `script` with such marks.
pub fn takes_general(data: &GlyphData, script: &str) -> bool {
    let of = |parts: &[u32]| parts.first().is_some_and(|c| data.script_for_code_point(*c) == Some(script));
    table(data).iter().any(|(_, parts)| parts.get(1).is_some_and(|m| general(*m)) && of(parts))
}

/// The letters the font could have and lacks, in the order of their codes.
pub fn unbuilt(known: &Known, doc: &Doc, weight: &Weight) -> Vec<Unbuilt> {
    let glyph = |code: u32| char::from_u32(code).and_then(|c| doc.letter(c)).cloned();
    let mut out = Vec::new();
    for (code, apart) in table(&known.data) {
        if glyph(*code).is_some() {
            continue;
        }
        let Some(letter) = apart.first().and_then(|c| glyph(*c)) else { continue };
        let name = known.data.nice_name(*code);
        if known.font.glyph(&name).is_some() {
            continue;
        }
        let Ok(Some(parts)) = components_for(&known.font, &known.data, &name) else { continue };
        let parts: Vec<Arc<str>> = parts.iter().map(|p| Arc::from(p.as_str())).collect();
        if parts.len() > 1 && known.assemble(weight, &parts).is_some() {
            out.push(Unbuilt { code: *code, name: name.as_str().into(), letter, parts });
        }
    }
    out
}
