//! Unicode variation sequences: the font's list, its form in source files
//! (`public.unicodeVariationSequences`) and the sequences `.uvNNN` glyph names stand for
//! (docs/spec/31-glyphslib-crosswalk.md).

use std::collections::{BTreeMap, HashMap};

use glyphcraft_plist::{Dict, Value};
use serde::{Deserialize, Serialize};

use crate::Font;

/// The key of a UFO's font lib, and of a `.glyphs` file's font user data.
pub const VARIATION_SEQUENCES_KEY: &str = "public.unicodeVariationSequences";

/// Most sequences one font may list.
pub const MAX_VARIATION_SEQUENCES: usize = 1 << 17;

/// A character followed by a variation selector, and the glyph the pair selects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariationSequence {
    pub base: u32,
    pub selector: u32,
    pub glyph: String,
}

/// Is `c` a variation selector: VS1 to VS256, or a Mongolian free variation selector.
pub fn is_variation_selector(c: u32) -> bool {
    matches!(c, 0x180B..=0x180D | 0x180F | 0xFE00..=0xFE0F | 0xE0100..=0xE01EF)
}

/// A code point written as hexadecimal digits.
fn hex(text: &str) -> Option<u32> {
    let plain = !text.is_empty() && text.len() <= 6 && text.bytes().all(|b| b.is_ascii_hexdigit());
    plain.then(|| u32::from_str_radix(text, 16).ok()).flatten().filter(|c| *c <= 0x10_FFFF)
}

/// The sequences of a source file's value, `{selector: {base: glyph}}` with both numbers in
/// hexadecimal, ordered by selector and base. `None` when any part is not of that form, a pair
/// is given twice or there are too many: the value then stays as the file has it.
pub fn variation_sequences_from_value(value: &Value) -> Option<Vec<VariationSequence>> {
    let mut out: BTreeMap<(u32, u32), String> = BTreeMap::new();
    for (selector, bases) in &value.as_dict()?.entries {
        let selector = hex(selector.as_str()).filter(|c| is_variation_selector(*c))?;
        for (base, glyph) in &bases.as_dict()?.entries {
            let glyph = glyph.as_str().filter(|g| !g.is_empty())?;
            if out.len() >= MAX_VARIATION_SEQUENCES || out.insert((selector, hex(base.as_str())?), glyph.to_string()).is_some() {
                return None;
            }
        }
    }
    Some(out.into_iter().map(|((selector, base), glyph)| VariationSequence { base, selector, glyph }).collect())
}

/// The source files' value for `sequences`; `None` when there are none.
pub fn variation_sequences_to_value(sequences: &[VariationSequence]) -> Option<Value> {
    let mut selectors: BTreeMap<u32, BTreeMap<u32, &str>> = BTreeMap::new();
    for s in sequences {
        selectors.entry(s.selector).or_default().insert(s.base, &s.glyph);
    }
    let mut out = Dict::new();
    for (selector, bases) in selectors {
        let mut inner = Dict::new();
        for (base, glyph) in bases {
            inner.insert(format!("{base:04X}"), Value::String(glyph.into()));
        }
        out.insert(format!("{selector:04X}"), Value::Dict(inner));
    }
    (!out.entries.is_empty()).then_some(Value::Dict(out))
}

/// The base glyph name and selector of a `name.uvNNN` glyph name: 001 to 016 are VS1 to VS16,
/// 017 to 256 the supplementary selectors.
fn from_name(name: &str) -> Option<(&str, u32)> {
    let (base, number) = name.rsplit_once(".uv")?;
    if number.len() != 3 || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = number.parse().ok()?;
    match n {
        1..=16 => Some((base, 0xFE00 + n - 1)),
        17..=256 => Some((base, 0xE0100 + n - 17)),
        _ => None,
    }
}

/// The sequences the font stands for, ordered by selector and base: the listed ones, and in a
/// font that is not from UFO sources those of exported `.uvNNN` glyphs whose base glyph has a
/// code point. A listed sequence wins over a name. The flag is true for one that a name gave.
pub fn effective_variation_sequences(font: &Font) -> Vec<(VariationSequence, bool)> {
    let mut out: BTreeMap<(u32, u32), (String, bool)> = BTreeMap::new();
    if !crate::is_ufo_family(font.source.format) {
        let codes: HashMap<&str, u32> = font.glyphs.iter().filter_map(|g| Some((g.name.as_str(), *g.unicodes.first()?))).collect();
        for g in font.glyphs.iter().filter(|g| g.export) {
            let Some((base, selector)) = from_name(&g.name) else { continue };
            if let Some(code) = codes.get(base) {
                out.insert((selector, *code), (g.name.clone(), true));
            }
        }
    }
    for s in &font.info.variation_sequences {
        out.insert((s.selector, s.base), (s.glyph.clone(), false));
    }
    out.into_iter().map(|((selector, base), (glyph, named))| (VariationSequence { base, selector, glyph }, named)).collect()
}
