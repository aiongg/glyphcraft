//! Alternates in Turn: a letter shows another of its drawings each time it comes again. The rules, which
//! [`glyphcraft_features::turns`] writes into `calt`, can be edited by hand.

use glyphcraft_features::turns::{self, MAX_FORMS, MAX_REACH, MAX_TURN_RULES, Turning, Turns};
use serde_json::{Value, json};

use super::*;
use crate::params::Params;

pub const ID: &str = "font.features.setAlternatesInTurn";
const READ: &str = "font.features.alternatesInTurn";
const LABEL: &str = "Alternates in Turn";
/// Most letters that take turns.
const MAX_LETTERS: usize = 5_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "font.features.setAlternatesInTurn",
            "Alternates in Turn…",
            [],
            None,
            "{letters?: [{glyph: name, forms?: [names] (its alternates in the order of their turns; default: those named .ss01 to .ss20, .alt, .alt2…)}] (default: every glyph with such alternates; [] takes the rules away), reach?: 1 to 30 (default 10; how many places back a letter is looked for, spaces included)} write rules into the feature calt that give a letter another of its drawings each time it comes again: `banana` shows a, a.ss01, a.ss02. They stand in place of those written before; other code in calt stays → {letters: [{glyph, forms}], rules: number}",
            has_doc,
            set
        ),
        cmd!(
            query "font.features.alternatesInTurn",
            "Get Alternates in Turn",
            [],
            None,
            "{} the glyphs whose alternates take turns, by the rules in calt, and those that could → {on: bool, letters: [{glyph, forms}], reach, possible: [{glyph, forms}]}",
            has_doc,
            read
        ),
    ]
}

fn listed(letters: &[Turning]) -> Value {
    letters.iter().map(|one| json!({"glyph": one.glyph, "forms": one.forms})).collect()
}

fn read(s: &mut Session, v: &Value) -> Result<Value> {
    Params::new(READ, v)?;
    let font = s.font()?;
    let turns = turns::read(&font.features);
    let on = turns.is_some();
    let turns = turns.unwrap_or_default();
    Ok(json!({"on": on, "letters": listed(&turns.letters), "reach": turns.reach, "possible": listed(&turns::found(font))}))
}

fn set(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(ID, v)?;
    let font = s.font()?;
    let reach = p.opt_int("reach", 1, MAX_REACH as i64)?.and_then(|reach| usize::try_from(reach).ok());
    let found = turns::found(font);
    let letters = match p.opt_array("letters")? {
        None => found,
        Some(given) if given.len() > MAX_LETTERS => return Err(p.bad(format!("more than {MAX_LETTERS} letters"))),
        Some(given) => given.iter().map(|one| letter(&p, font, &found, one)).collect::<Result<_>>()?,
    };
    if letters.is_empty() && p.opt_array("letters")?.is_none() {
        return Err(p.bad("no glyph has an alternate: name them a.ss01, a.ss02…"));
    }
    let turns = Turns { letters, reach: reach.or_else(|| turns::read(&font.features).map(|turns| turns.reach)).unwrap_or(turns::REACH) };
    let rules = turns::rules(&turns);
    if rules > MAX_TURN_RULES {
        return Err(p.bad(format!("this would be {rules} rules, more than {MAX_TURN_RULES}: choose fewer letters or a smaller `reach`")));
    }
    let next = turns::write(&font.features, &turns, font);
    let written = turns::read(&next).unwrap_or_default();
    if let Some(entry) = next.features.iter().position(|entry| entry.name == turns::FEATURE) {
        let entry = glyphcraft_features::source_map::EntryRef { kind: glyphcraft_features::source_map::EntryKind::Feature, index: entry };
        super::features_rules_edit::accept(s, &p, &next, &[(entry, None)], "the rules for alternates in turn don't compile")?;
    }
    super::features_rules_edit::store(s, LABEL, next)?;
    Ok(json!({"letters": listed(&written.letters), "rules": if written.letters.is_empty() { 0 } else { rules }}))
}

fn letter(p: &Params, font: &glyphcraft_model::Font, found: &[Turning], v: &Value) -> Result<Turning> {
    let glyph = v.get("glyph").and_then(Value::as_str).ok_or_else(|| p.bad("each of `letters` has a `glyph`"))?;
    let known = |name: &str| {
        let there = font.glyph(name).is_some_and(|glyph| glyph.export);
        if there { Ok(()) } else { Err(p.bad(format!("the font exports no glyph `{name}`"))) }
    };
    known(glyph)?;
    let forms = match v.get("forms").filter(|forms| !forms.is_null()) {
        None => found.iter().find(|one| one.glyph == glyph).map(|one| one.forms.clone()).unwrap_or_default(),
        Some(forms) => {
            let forms: Option<Vec<String>> = forms.as_array().and_then(|forms| forms.iter().map(|one| one.as_str().map(str::to_owned)).collect());
            forms.ok_or_else(|| p.bad("`forms` is a list of glyph names"))?
        }
    };
    if forms.is_empty() {
        return Err(p.bad(format!("`{glyph}` has no alternate")));
    }
    if forms.len() >= MAX_FORMS {
        return Err(p.bad(format!("`{glyph}` has {} alternates; at most {} take turns", forms.len(), MAX_FORMS - 1)));
    }
    forms.iter().try_for_each(|form| known(form))?;
    Ok(Turning { glyph: glyph.to_owned(), forms })
}
