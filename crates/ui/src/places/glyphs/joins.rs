//! What a new letter needs beside its name in a font whose letters join, or are taken apart by its rules.
//!
//! A new letter goes by the kind of name the font gives the letters of its script (`uni067E` beside `uni0628`), and brings
//! the forms its joining type asks for. Where the feature that takes letters apart (`ccmp`) already builds it from a letter
//! without dots and the dots, the font has all it needs: the rule names the letter and its parts, and forms of its own
//! would never be reached.

use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_engine::joined_letters;
use glyphcraft_model::Font;
use glyphcraft_model::glyphdata::{GlyphData, code_point_name};
use serde_json::{Value, json};

use crate::places::PlaceCx;

/// Rules of one page, and pages read: far more than the letters there are.
const PAGE: usize = 1_000;
const PAGES: usize = 50;

/// The kind of name a font gives its letters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Naming {
    /// `peh-ar`
    Nice,
    /// `uni067E`
    Code,
    /// `afii57506`
    Production,
}

/// How the letters of the scripts that join are called, by script.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Names(HashMap<String, Naming>);

impl Names {
    /// The kind of name most letters of each script have. Only letters that join count, so that no other font is read for it.
    pub fn of(font: &Font, data: &GlyphData) -> Names {
        let mut counts: HashMap<String, [usize; 3]> = HashMap::new();
        for glyph in font.glyphs.iter() {
            let Some(code) = glyph.unicodes.first().copied().filter(|c| !joined_letters::forms(*c).is_empty()) else { continue };
            let nice = data.nice_name(code);
            let info = data.lookup(&nice, &[code]);
            let Some(script) = info.script else { continue };
            let [as_nice, as_code, as_production] = counts.entry(script.value).or_default();
            if glyph.name == nice {
                *as_nice += 1;
            } else if glyph.name == code_point_name(code) {
                *as_code += 1;
            } else if glyph.name == info.production_name.value {
                *as_production += 1;
            }
        }
        let kind = |[nice, code, production]: [usize; 3]| {
            if code > nice && code >= production {
                Naming::Code
            } else if production > nice {
                Naming::Production
            } else {
                Naming::Nice
            }
        };
        Names(counts.into_iter().map(|(script, count)| (script, kind(count))).collect())
    }

    /// What the font would call `nice`, a name of the glyph data with or without the ending of a form.
    pub fn name(&self, data: &GlyphData, nice: &str) -> String {
        let (base, ending) = data.split_suffix(nice);
        let info = data.lookup(base, &[]);
        let naming = info.script.as_ref().and_then(|s| self.0.get(&s.value)).copied();
        let own = match (naming, info.unicode) {
            (Some(Naming::Code), Some(code)) => code_point_name(code.value),
            (Some(Naming::Production), Some(_)) => info.production_name.value,
            _ => return nice.to_string(),
        };
        ending.map_or_else(|| own.clone(), |ending| format!("{own}.{ending}"))
    }
}

/// A letter the font lacks and that its rules take apart.
#[derive(Clone, Debug, PartialEq)]
pub struct Split {
    /// What the rule calls it.
    pub name: Arc<str>,
    pub parts: Vec<Arc<str>>,
}

/// The letters the font lacks and `ccmp` replaces wherever they stand, by their characters.
pub fn splits(cx: &mut PlaceCx<'_>, font: &Font, data: &GlyphData) -> HashMap<u32, Split> {
    let mut out = HashMap::new();
    if font.features.is_empty() {
        return out;
    }
    let mut from = 0;
    for _ in 0..PAGES {
        let ask = json!({"feature": "ccmp", "kinds": ["single", "multiple"], "from": from, "limit": PAGE, "glyphs": PAGE});
        let Ok(page) = cx.query("font.features.rules", &ask) else { break };
        for rule in page.get("rules").and_then(Value::as_array).into_iter().flatten() {
            for (name, parts) in read(rule) {
                let code = data.canonical_name(name).and_then(|nice| data.lookup(&nice, &[]).unicode).map(|u| u.value);
                if let Some(code) = code.filter(|_| font.glyph(name).is_none()) {
                    let split = Split { name: name.into(), parts: parts.into_iter().map(Arc::from).collect() };
                    out.entry(code).or_insert(split);
                }
            }
        }
        match page.get("next").and_then(Value::as_u64) {
            Some(next) if next > from => from = next,
            _ => break,
        }
    }
    out
}

/// The letters of each item of a rule under `key`.
fn sets<'r>(rule: &'r Value, key: &str) -> Vec<Vec<&'r str>> {
    fn letters(set: &Value) -> Vec<&str> {
        set.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect()
    }
    rule.get(key).and_then(Value::as_array).into_iter().flatten().map(letters).collect()
}

/// The letters a rule replaces, each with what it becomes. Nothing for a rule that is off or holds for some languages only.
fn read(rule: &Value) -> Vec<(&str, Vec<&str>)> {
    let off = rule.get("disabled").and_then(Value::as_bool) == Some(true) || rule.get("condition").is_some_and(|c| !c.is_null());
    let languages = rule.get("languages").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    if off || languages.into_iter().any(|l| l.trim() != "dflt") {
        return Vec::new();
    }
    let (input, results) = (sets(rule, "input"), sets(rule, "results"));
    let [letters] = input.as_slice() else { return Vec::new() };
    let mut out = Vec::new();
    for (i, name) in letters.iter().enumerate() {
        // A set stands for its letters in turn, a single letter for itself.
        let parts: Option<Vec<&str>> = results.iter().map(|set| set.get(if set.len() == 1 { 0 } else { i }).copied()).collect();
        out.extend(parts.filter(|p| !p.is_empty()).map(|parts| (*name, parts)));
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_called_as_the_font_calls_most_of_their_script() {
        let data = GlyphData::new().unwrap();
        let named = |names: &[(&str, u32)]| {
            let mut font = Font::new("Test");
            for (name, code) in names {
                font.add_glyph(name, vec![*code], 500.0).unwrap();
            }
            let names = Names::of(&font, &data);
            ["peh-ar", "peh-ar.init", "beth-syriac", "dotabove-ar", "a"].map(|nice| names.name(&data, nice))
        };
        let nice = ["peh-ar", "peh-ar.init", "beth-syriac", "dotabove-ar", "a"];
        assert_eq!(named(&[]), nice);
        assert_eq!(named(&[("beh-ar", 0x628), ("teh-ar", 0x62A), ("uni062B", 0x62B)]), nice);
        // Of the Arabic letters most go by their codes; the Syriac ones and the Latin a do not, and dots have no code.
        let coded = named(&[("uni0628", 0x628), ("uni062A", 0x62A), ("theh-ar", 0x62B), ("gamal-syriac", 0x713), ("uni0062", 0x62)]);
        assert_eq!(coded, ["uni067E", "uni067E.init", "beth-syriac", "dotabove-ar", "a"]);
    }

    #[test]
    fn a_rule_is_read_letter_by_letter() {
        let rule = |languages: Value, input: Value, results: &[Value]| {
            let sets: Vec<Value> = results.iter().map(|glyphs| json!({ "glyphs": glyphs })).collect();
            json!({"disabled": false, "condition": null, "languages": languages, "input": [{ "glyphs": input }], "results": sets})
        };
        let one = rule(json!([]), json!(["uni067E"]), &[json!(["uni066E"]), json!(["dots"])]);
        assert_eq!(read(&one), [("uni067E", vec!["uni066E", "dots"])]);
        let many = rule(json!([]), json!(["a", "b"]), &[json!(["x", "y"]), json!(["dots"])]);
        assert_eq!(read(&many), [("a", vec!["x", "dots"]), ("b", vec!["y", "dots"])]);
        assert!(read(&rule(json!(["URD "]), json!(["a"]), &[json!(["x"])])).is_empty());
    }
}
