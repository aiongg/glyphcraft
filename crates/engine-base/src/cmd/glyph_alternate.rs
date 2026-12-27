//! Part of `cmd::glyph_alternate`: what more than one area uses of it.

use std::collections::HashSet;

use serde_json::{Value, json};

use super::*;
use crate::{Result, Session};

/// Rules and letters of a set of letters read at a time: the most `font.features.rules` gives.
const RULES: usize = super::features_rules::MAX_PAGE;
const LETTERS: usize = super::features_rules::MAX_SET_GLYPHS;

/// A letter that gets another form.
pub struct Letter {
    /// The glyph whose drawing the form starts from.
    pub from: String,
    /// The glyph the feature changes.
    pub base: String,
}

/// What the code of a feature does.
#[derive(Default)]
pub struct Written {
    /// The glyphs its rules change.
    pub changes: HashSet<String>,
    /// A prefix holds rules of it.
    pub in_prefix: bool,
}

pub fn written(s: &mut Session, tag: &str) -> Result<Written> {
    let mut out = Written::default();
    let mut from = 0;
    loop {
        let page = s.execute("font.features.rules", &json!({"feature": tag, "from": from, "limit": RULES, "glyphs": LETTERS}))?;
        for rule in page.get("rules").and_then(Value::as_array).into_iter().flatten() {
            out.in_prefix |= rule.pointer("/entry/kind").and_then(Value::as_str) == Some("prefix");
            let sets = rule.get("input").and_then(Value::as_array).into_iter().flatten();
            let names = sets.filter_map(|set| set.get("glyphs")?.as_array()).flatten().filter_map(Value::as_str);
            out.changes.extend(names.map(str::to_string));
        }
        match page.get("next").and_then(Value::as_u64) {
            Some(next) if next > from => from = next,
            _ => return Ok(out),
        }
    }
}

/// Has the feature `tag` change each letter into its form; whether the feature is new.
pub fn write_feature(s: &mut Session, tag: &str, in_prefix: bool, letters: &[Letter], forms: &[String]) -> Result<bool> {
    let entries = &s.font()?.features.features;
    let has = entries.iter().any(|e| e.name == tag);
    let generated = entries.iter().position(|e| e.name == tag && e.automatic);
    if let Some(index) = generated {
        s.execute("font.features.updateEntry", &json!({"kind": "feature", "name": tag, "index": index}))?;
    } else if has || in_prefix {
        let bases: Vec<&str> = letters.iter().map(|l| l.base.as_str()).collect();
        // One letter by its name, several as a list, which holds no more than the command takes.
        let item = |names: Vec<&str>| match names.as_slice() {
            [one] => json!([one]),
            list => json!([list]),
        };
        for (from, to) in bases.chunks(LETTERS).zip(forms.chunks(LETTERS)) {
            let (input, results) = (item(from.to_vec()), item(to.iter().map(String::as_str).collect()));
            s.execute("font.features.addRule", &json!({"feature": tag, "input": input, "results": results}))?;
        }
    } else {
        s.execute("font.features.addFeature", &json!({"tag": tag, "automatic": true}))?;
    }
    follow(s, tag)?;
    Ok(!has && !in_prefix)
}

/// Brings the generated entries that are written from other features up to date.
pub fn follow(s: &mut Session, tag: &str) -> Result<()> {
    // aalt reads salt, which repeats the first set.
    for (kind, name) in [("feature", "salt"), ("feature", "aalt"), ("prefix", "Languagesystems")] {
        if name == "salt" && tag != "ss01" {
            continue;
        }
        let features = &s.font()?.features;
        let entries = if kind == "prefix" { &features.prefixes } else { &features.features };
        let generated = entries.iter().position(|e| e.name == name && e.automatic);
        if let Some(index) = generated {
            s.execute("font.features.updateEntry", &json!({"kind": kind, "name": name, "index": index}))?;
        }
    }
    Ok(())
}
