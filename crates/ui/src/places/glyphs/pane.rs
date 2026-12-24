//! What a letter is, as one says it, and the codes one types for it: for the fields of
//! [`properties`](crate::places::properties) and the cells of the table.

use std::rc::Rc;
use std::sync::Arc;

use serde_json::{Value, json};

use super::fields::{batch, step};
use super::{Glyphs, GlyphsWords, fill, strings};
use crate::places::PlaceCx;

/// Which way letters are read, as the font keeps it.
pub const DIRECTIONS: [&str; 5] = ["LTR", "RTL", "BIDI", "VTR", "VTL"];
/// Most codes one letter is given by typing.
const MAX_CODES: usize = 16;

/// What a letter is, as one says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KindOf {
    Capital,
    Small,
    Letter,
    Figure,
    Punctuation,
    Symbol,
    Mark,
    Space,
    Other,
    /// What the glyph data says.
    ByName,
}

impl KindOf {
    pub const ALL: [KindOf; 10] = [
        KindOf::Capital,
        KindOf::Small,
        KindOf::Letter,
        KindOf::Figure,
        KindOf::Punctuation,
        KindOf::Symbol,
        KindOf::Mark,
        KindOf::Space,
        KindOf::Other,
        KindOf::ByName,
    ];

    pub fn read(category: Option<&str>, case: Option<&str>) -> KindOf {
        match (category, case) {
            (Some("Letter"), Some("upper")) => KindOf::Capital,
            (Some("Letter"), Some("lower")) => KindOf::Small,
            (Some("Letter"), _) => KindOf::Letter,
            (Some("Number"), _) => KindOf::Figure,
            (Some("Punctuation"), _) => KindOf::Punctuation,
            (Some("Symbol"), _) => KindOf::Symbol,
            (Some("Mark"), _) => KindOf::Mark,
            (Some("Separator" | "Space"), _) => KindOf::Space,
            _ => KindOf::Other,
        }
    }

    /// The category and the case it is kept as.
    pub fn kept(self) -> (Value, Value) {
        let (category, case) = match self {
            KindOf::Capital => ("Letter", Some("upper")),
            KindOf::Small => ("Letter", Some("lower")),
            KindOf::Letter => ("Letter", Some("noCase")),
            KindOf::Figure => ("Number", None),
            KindOf::Punctuation => ("Punctuation", None),
            KindOf::Symbol => ("Symbol", None),
            KindOf::Mark => ("Mark", None),
            KindOf::Space => ("Separator", None),
            KindOf::Other => ("Other", None),
            KindOf::ByName => return (Value::Null, Value::Null),
        };
        (json!(category), json!(case))
    }

    pub fn words(self, words: &GlyphsWords) -> &str {
        match self {
            KindOf::Capital => words.capital.as_str(),
            KindOf::Small => words.small.as_str(),
            KindOf::Letter => words.letter.as_str(),
            KindOf::Figure => words.figure.as_str(),
            KindOf::Punctuation => words.punctuation.as_str(),
            KindOf::Symbol => words.symbol.as_str(),
            KindOf::Mark => words.accent.as_str(),
            KindOf::Space => words.blank.as_str(),
            KindOf::Other => words.other.as_str(),
            KindOf::ByName => words.by_code.as_str(),
        }
    }
}

/// The codes in `text`: `00C4`, `U+00C4` or the letter itself, several with spaces or commas between them. No text is no
/// code; `None` for anything else.
pub fn codes_of(text: &str) -> Option<Vec<u32>> {
    let mut out = Vec::new();
    for word in text.split([' ', ',']).filter(|w| !w.is_empty()) {
        let mut chars = word.chars();
        let code = if let (Some(c), None) = (chars.next(), chars.next()) {
            u32::from(c)
        } else {
            let hex = word.strip_prefix("U+").or_else(|| word.strip_prefix("u+")).unwrap_or(word);
            let hex = Some(hex).filter(|h| (4..=6).contains(&h.len()) && h.chars().all(|c| c.is_ascii_hexdigit()))?;
            u32::from_str_radix(hex, 16).ok().filter(|c| char::from_u32(*c).is_some())?
        };
        if !out.contains(&code) {
            out.push(code);
        }
    }
    (out.len() <= MAX_CODES).then_some(out)
}

impl Glyphs {
    /// Gives `name` the codes in `text`. A letter that had one of them loses it, in the same step.
    pub(super) fn recode(name: &Arc<str>, text: &str, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        let Some(codes) = codes_of(text) else {
            cx.say(words.bad_code.as_str());
            return;
        };
        let doc = Rc::clone(&cx.view.doc);
        let mut steps = Vec::new();
        let mut lost = Vec::new();
        for glyph in doc.font.glyphs.iter().filter(|g| *g.name != **name && g.unicodes.iter().any(|c| codes.contains(c))) {
            let left: Vec<u32> = glyph.unicodes.iter().copied().filter(|c| !codes.contains(c)).collect();
            steps.push(step("glyph.setUnicodes", json!({ "glyphs": [glyph.name], "unicodes": left })));
            lost.push(glyph.name.clone());
        }
        steps.push(step("glyph.setUnicodes", json!({ "glyphs": [&**name], "unicodes": codes })));
        cx.edit(batch(words.code.as_str(), &steps));
        if !lost.is_empty() {
            cx.say(fill(words.code_taken.as_str(), "letter", &lost.join(", ")));
        }
    }

    /// Brings the sides of the letters in line with what they follow, at every weight.
    pub(super) fn set_right(&mut self, names: &[Arc<str>], cx: &mut PlaceCx<'_>) {
        cx.run("glyph.updateMetricsForAllMasters", json!({ "glyphs": strings(names) }));
    }
}

#[cfg(test)]
mod tests {
    use super::codes_of;

    #[test]
    fn a_code_is_hex_or_the_letter_itself() {
        for (text, codes) in [
            ("00C4", Some(vec![0xC4])),
            ("U+1E9E", Some(vec![0x1E9E])),
            ("Ä", Some(vec![0xC4])),
            ("0041, 0391 0041", Some(vec![0x41, 0x391])),
            ("", Some(vec![])),
            ("C4", None),
            ("D800", None),
            ("hello", None),
        ] {
            assert_eq!(codes_of(text), codes, "{text}");
        }
    }
}
