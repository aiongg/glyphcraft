//! Letters with marks that have a code of their own (é, й, ή) and that the font could have: it has the letter and the
//! marks, and each mark has a place to sit.

use std::sync::{Arc, OnceLock};

use glyphcraft_engine::components::compose::components_for;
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
        if parts.len() > 1 && known.compose(weight, &parts).is_some() {
            out.push(Unbuilt { code: *code, name: name.as_str().into(), letter, parts });
        }
    }
    out
}
