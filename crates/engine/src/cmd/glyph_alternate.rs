//! Make Alternate (`glyph.makeAlternate`): a second form of a letter that people can switch on. The copy is named for
//! a stylistic set (`O.ss01`), and the feature of that set changes the letter into it.
//!
//! The feature part goes through the commands of the feature code: a set the font lacks, or one it generates, is
//! generated for that tag; in a set written by hand it is a rule of its own (`font.features.addRule`), which is
//! compiled first.
//!
//! `glyph.alternate` reads what a glyph is a form of. A drawing that applies from some weight on is something else: `layers.setAlternate`.

use std::collections::HashSet;

use glyphcraft_features::rules::edit;
use glyphcraft_model::{Features, Font, MAX_NAME_LEN};
use serde_json::{Value, json};

use super::glyph_set::insert_copies;
use super::ligature::Form;
use super::*;
use crate::params::{Params, TargetKind};
use crate::{Result, Session};

const ID: &str = "glyph.makeAlternate";
const LABEL: &str = "Make Alternate";
const READ: &str = "glyph.alternate";
/// Stylistic sets a font can have: ss01 to ss20.
const SETS: u8 = 20;
/// Rules and letters of a set of letters read at a time: the most `font.features.rules` gives.
const RULES: usize = super::features_rules::MAX_PAGE;
const LETTERS: usize = super::features_rules::MAX_SET_GLYPHS;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "glyph.makeAlternate",
            "Make Alternate",
            ["Glyph"],
            None,
            "{glyphs: [names], set?: 1 to 20} gives each glyph a second form that a stylistic set switches on: a copy without code points named for the set (O.ss01), placed after the original, and the substitution in the set's feature. Without `set` it is the first set, the same for all the glyphs, that has no form for any of them, has no name of its own and is not turned off. An alternate of O.ss01 is one more form of O (O.ss02) and starts from the drawing of O.ss01. A set the font lacks is made as a generated feature, a generated one is brought up to date, and one written by hand gets a rule, which is compiled first; a generated salt, aalt and Languagesystems follow. Refused: a glyph that does not export, and two forms of one letter at once → {glyphs: [copies], copies: [{glyph, copy}], feature: tag, added: bool (the feature is new)}",
            has_doc,
            make_alternate
        )
        .targets(&[TargetKind::Glyphs])
        .context(&["canvas"]),
        cmd!(
            query "glyph.alternate",
            "Get Alternate",
            [],
            None,
            "{glyph: name} what a glyph is a form of, and the forms it has, by the rules of the features a reader switches on (stylistic sets, small capitals…) → {alternate: {glyph, of: the glyph it stands for, feature: tag, over: [tags] (features that apply earlier and change that glyph into something else: the form shows only where they are off)}|null, forms: [the same, one for each feature that changes this glyph]}",
            has_doc,
            read
        ),
    ]
}

/// A letter that gets another form.
pub(super) struct Letter {
    /// The glyph whose drawing the form starts from.
    pub from: String,
    /// The glyph the feature changes.
    pub base: String,
}

fn tag(set: u8) -> String {
    format!("ss{set:02}")
}

/// The glyph that `name` is a form of: O for O.ss01, when the font has it; else `name` itself.
fn base_of<'n>(font: &Font, name: &'n str) -> &'n str {
    let form = name.rsplit_once('.').filter(|(base, end)| (1..=SETS).any(|set| tag(set) == *end) && font.glyph(base).is_some());
    form.map_or(name, |(base, _)| base)
}

fn letters(p: &Params, font: &Font) -> Result<Vec<Letter>> {
    let names = p.opt_glyphs("glyphs", font)?.ok_or_else(|| p.bad("`glyphs` is required"))?;
    if names.is_empty() {
        return Err(p.bad("`glyphs` is empty"));
    }
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(names.len());
    for from in names {
        let base = base_of(font, &from).to_string();
        if !seen.insert(base.clone()) {
            return Err(p.bad(format!("two of the glyphs are forms of `{base}`: make their alternates one at a time")));
        }
        for name in [&base, &from] {
            if font.glyph(name).is_some_and(|g| !g.export) {
                return Err(p.bad(format!("`{name}` does not export, so no feature can use it")));
            }
        }
        if edit::letter(&base).is_none() {
            return Err(p.bad(format!("feature code can't write the name `{base}`: rename the glyph first")));
        }
        // The longest ending is that of every set: a dot and the tag.
        if base.len().saturating_add(tag(SETS).len()).saturating_add(1) > MAX_NAME_LEN {
            return Err(p.bad(format!("the name `{base}` is too long for an ending")));
        }
        out.push(Letter { from, base });
    }
    Ok(out)
}

/// What the code of a feature does.
#[derive(Default)]
pub(super) struct Written {
    /// The glyphs its rules change.
    pub changes: HashSet<String>,
    /// A prefix holds rules of it.
    pub in_prefix: bool,
}

pub(super) fn written(s: &mut Session, tag: &str) -> Result<Written> {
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

/// Why the set `tag` can't take a form of each of `letters`, if it can't.
fn in_the_way(font: &Font, tag: &str, written: &Written, letters: &[Letter]) -> Option<String> {
    if font.features.features.iter().any(|e| e.name == tag && e.disabled) {
        return Some(format!("the feature `{tag}` is turned off"));
    }
    letters.iter().find_map(|letter| {
        let name = format!("{}.{tag}", letter.base);
        if font.glyph(&name).is_some() {
            Some(format!("the font already has `{name}`"))
        } else if written.changes.contains(&letter.base) {
            Some(format!("the feature `{tag}` already changes `{}`", letter.base))
        } else {
            None
        }
    })
}

/// Whether somebody gave the set a name, so that it stands for something of its own.
fn is_named(features: &Features, tag: &str) -> bool {
    features.features.iter().any(|e| e.name == tag && (!e.labels.is_empty() || e.code.contains("featureNames")))
}

/// The set the forms go into, and what its code does now.
fn choose(s: &mut Session, p: &Params, asked: Option<u8>, letters: &[Letter]) -> Result<(String, Written)> {
    if let Some(set) = asked {
        let tag = tag(set);
        let written = written(s, &tag)?;
        return match in_the_way(s.font()?, &tag, &written, letters) {
            Some(why) => Err(p.bad(why)),
            None => Ok((tag, written)),
        };
    }
    for tag in (1..=SETS).map(tag) {
        if is_named(&s.font()?.features, &tag) {
            continue;
        }
        let written = written(s, &tag)?;
        if in_the_way(s.font()?, &tag, &written, letters).is_none() {
            return Ok((tag, written));
        }
    }
    Err(p.bad(format!("none of the {SETS} stylistic sets is free for this: give `set` to use one that has a name")))
}

/// Has the feature `tag` change each letter into its form; whether the feature is new.
pub(super) fn write_feature(s: &mut Session, tag: &str, in_prefix: bool, letters: &[Letter], forms: &[String]) -> Result<bool> {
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
pub(super) fn follow(s: &mut Session, tag: &str) -> Result<()> {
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

fn read(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(READ, v)?;
    let glyph = p.opt_str("glyph")?.ok_or_else(|| p.bad("`glyph` is required"))?;
    if s.font()?.glyph(glyph).is_none() {
        return Err(p.bad(format!("there is no glyph `{glyph}`")));
    }
    let (is, has) = super::ligature::forms(s, glyph)?;
    let font = s.font()?;
    // A rule can name glyphs the font lacks.
    let shown = |form: &Form| font.glyph(&form.glyph).is_some() && font.glyph(&form.of).is_some();
    let told = |form: Form| json!({"glyph": form.glyph, "of": form.of, "feature": form.feature, "over": form.over});
    let forms: Vec<Value> = has.into_iter().filter(shown).map(told).collect();
    Ok(json!({"alternate": is.filter(shown).map(told), "forms": forms}))
}

fn make_alternate(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(ID, v)?;
    let asked = p.opt_int("set", 1, i64::from(SETS))?.and_then(|n| u8::try_from(n).ok());
    let letters = letters(&p, s.font()?)?;
    let (tag, written) = choose(s, &p, asked, &letters)?;
    let forms: Vec<String> = letters.iter().map(|l| format!("{}.{tag}", l.base)).collect();
    let made: Vec<(String, String)> = letters.iter().zip(&forms).map(|(l, form)| (l.from.clone(), form.clone())).collect();
    let added = s.one_step(LABEL, |s| {
        // First the glyphs: the feature is written from the glyphs the font has.
        insert_copies(s, LABEL, &made)?;
        write_feature(s, &tag, written.in_prefix, &letters, &forms).map_err(|e| super::info_edit_row::step_error(&p, e))
    })?;
    let copies: Vec<Value> = made.iter().map(|(from, copy)| json!({"glyph": from, "copy": copy})).collect();
    Ok(json!({"glyphs": forms, "copies": copies, "feature": tag, "added": added}))
}
