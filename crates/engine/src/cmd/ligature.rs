//! Ligatures (`docs/spec/12-feature-code.md` › Ligatures): `glyph.makeLigature`, `glyph.setLigatureFeature`,
//! `glyph.ligature`, and the rules for ligatures that `glyph.addGlyphs` adds.
//!
//! A ligature is a glyph and the rule that joins its letters into it. What counts as one is what the feature code says; a
//! glyph no rule leads to is one by its name (`glyphcraft_features::auto::rule_of_name`).
//!
//! The name of a new ligature is one that generated code reads as these letters in this feature, so that Update writes the
//! same rule again. Where no name does, as for letters of two sets, the rule is written into the feature on its own.

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_components::compose::{composite_glyph, is_mark};
use glyphcraft_features::EntryKind;
use glyphcraft_features::auto::{AutoContext, POSITIONAL_SUFFIXES, place_of, rule_of_name};
use glyphcraft_features::rules::edit;
use glyphcraft_model::glyphdata::{Direction as Written, GlyphData};
use glyphcraft_model::{Alignment, Component, Font, Glyph, KernWrite, MAX_NAME_LEN, Shape, glyph_props, insert_by_sort_key};
use glyphcraft_spacing::kerning::{Direction, GroupSide, KernIndex, Position, facing};
use serde_json::{Value, json};

use super::glyph_alternate::follow;
use super::*;
use crate::params::Params;
use crate::{Result, Session};

const MAKE: &str = "glyph.makeLigature";
const LABEL: &str = "Make Ligature";
const MOVE: &str = "glyph.setLigatureFeature";
const READ: &str = "glyph.ligature";
/// The features a ligature can be put in.
pub const FEATURES: [&str; 4] = ["liga", "dlig", "hlig", "rlig"];
/// The features programs apply unless somebody turns them off.
const ON: [&str; 7] = ["ccmp", "locl", "rlig", "liga", "clig", "calt", "rclt"];
/// Most letters one ligature joins.
pub const MAX_LETTERS: usize = 16;
/// How deep ligatures of ligatures are taken apart.
const MAX_NESTED: usize = 8;
/// The maker of the rules, in the comments of the code.
const MAKER: &str = "Ligatures";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "glyph.makeLigature",
            "Make Ligature",
            [],
            None,
            "{letters: [names] (2 to 16 glyphs that stand side by side, in reading order, as they show; a ligature among them counts as its letters), feature?: \"liga\"|\"dlig\"|\"hlig\"|\"rlig\" (for a new one; default liga, and rlig for a lam with an alef)} makes one glyph of the letters and the rule that joins them. The glyph holds the letters as components in every master, at their kerned distance; kerned letters are placed by hand. It is kerned as its first letter on one side and its last on the other: their groups and the pairs they have by themselves. A letter with such pairs and no group gets a group together with the ligature. Its name has the feature as its ending where generated code would put it elsewhere (t_t.liga). A ligature the font has is left as it is; one without a rule gets the rule. Generated code is brought up to date, code written by hand gets a rule, and a rule for alternates stands behind the feature that makes them. Refused: a space or an accent alone, a glyph that does not export, and a feature that is turned off → {glyph, letters: [names], feature: tag, made: bool (the glyph is new), ruled: bool (the rule is new), off: bool (programs leave this feature off until somebody turns it on), missing: [master ids] (masters in which a letter has nothing to show)}",
            has_doc,
            make
        ),
        cmd!(
            "glyph.setLigatureFeature",
            "Set Ligature Feature",
            [],
            None,
            "{glyph: name, feature: \"liga\"|\"dlig\"|\"hlig\"|\"rlig\"} moves a ligature to another feature: its rules go from the code of the one to the code of the other, and the glyph is renamed where its name decides the feature (t_t.liga is t_t in dlig). A ligature without a rule gets one. Refused: a rule in shared or included code, and a new name that is taken → {glyph: the name it has now, was: the name it had, letters: [names], feature: tag, from: tag|null, off: bool}",
            has_doc,
            set_feature
        ),
        cmd!(
            query "glyph.ligature",
            "Get Ligature",
            [],
            None,
            "{glyph: name | letters: [names] (in reading order, as they show), at?: index} the ligature a glyph is, or the one these letters become; with `at`, the longest one a rule makes of the letter at this place and those beside it → {ligature: {glyph, letters: [names], feature: tag, off: bool (programs leave this feature off until somebody turns it on), written: bool (false: the name says it is one, but no rule makes it), origin: \"hand\"|\"app\"|\"generated\"|null, why: string|null (why its feature can't be changed)}|null}",
            has_doc,
            read
        ),
    ]
}

/// A rule that joins letters into a glyph.
struct Found {
    id: String,
    glyph: String,
    letters: Vec<String>,
    feature: String,
    origin: String,
    /// Why its feature can't be changed.
    why: Option<String>,
}

fn strings(v: Option<&Value>) -> impl Iterator<Item = &str> {
    v.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
}

fn items<'v>(rule: &'v Value, key: &str) -> &'v [Value] {
    rule.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

fn off(tag: &str) -> bool {
    !ON.contains(&tag)
}

/// The rules of `kinds` that name `glyph` and count wherever their feature is on, those in included files too.
fn rules_naming(s: &mut Session, glyph: &str, kinds: &[&str]) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    let mut included = true;
    let mut from = 0;
    loop {
        let asked = json!({
            "glyph": glyph, "kinds": kinds, "from": from, "limit": super::features_rules::MAX_PAGE,
            "glyphs": super::features_rules::MAX_SET_GLYPHS, "included": included,
        });
        let page = match s.execute("font.features.rules", &asked) {
            // A file that can't be read leaves the code of the font.
            Err(_) if included => {
                included = false;
                continue;
            }
            page => page?,
        };
        let next = page.get("next").and_then(Value::as_u64).filter(|next| *next > from);
        let everywhere = |rule: &&Value| {
            let languages = items(rule, "languages");
            rule.get("disabled") != Some(&json!(true))
                && rule.get("condition").is_none_or(Value::is_null)
                && (languages.is_empty() || languages.iter().any(|l| l == "dflt"))
        };
        out.extend(items(&page, "rules").iter().filter(everywhere).cloned());
        match next {
            Some(next) => from = next,
            None => return Ok(out),
        }
    }
}

/// The feature a rule belongs to: the one it is written in, else one that runs its lookup, first one that is on by default.
fn feature_of(rule: &Value) -> Option<String> {
    let written = rule.get("feature").and_then(Value::as_str);
    let used: Vec<&str> = strings(rule.get("usedIn")).collect();
    written.or_else(|| used.iter().find(|t| !off(t)).or_else(|| used.first()).copied()).map(str::to_string)
}

fn takes(input: &[Vec<&str>], letters: &[String]) -> bool {
    input.len() == letters.len() && input.iter().zip(letters).all(|(set, letter)| set.contains(&letter.as_str()))
}

/// The rules that join letters into `glyph`, or that join exactly `letters`, those of features that are on by default first.
fn ligatures(s: &mut Session, glyph: Option<&str>, letters: Option<&[String]>) -> Result<Vec<Found>> {
    let Some(named) = glyph.or_else(|| letters?.first().map(String::as_str)) else { return Ok(Vec::new()) };
    found_by(s, named, |made, input| match letters {
        Some(letters) => takes(input, letters).then(|| letters.to_vec()),
        None if made == named => Some(input.iter().filter_map(|set| set.first()).map(|name| (*name).to_string()).collect()),
        None => None,
    })
}

/// The longest ligature a rule makes of the letter `at` a place of `letters` and those beside it.
fn around(s: &mut Session, letters: &[String], at: usize) -> Result<Option<Found>> {
    let Some(named) = letters.get(at) else { return Ok(None) };
    let found = found_by(s, named, |_, input| {
        let first = (at + 1).saturating_sub(input.len());
        (first..=at).filter_map(|from| letters.get(from..from.checked_add(input.len())?)).find(|some| takes(input, some)).map(<[String]>::to_vec)
    })?;
    // Of those of one length the first counts.
    Ok(found.into_iter().rev().max_by_key(|f| f.letters.len()))
}

/// The ligatures of the rules that name the glyph `named`. `letters` says which letters one joins, by its glyph and what the rule
/// takes at each place, or that it does not count.
fn found_by(s: &mut Session, named: &str, letters: impl Fn(&str, &[Vec<&str>]) -> Option<Vec<String>>) -> Result<Vec<Found>> {
    let mut out = Vec::new();
    for rule in rules_naming(s, named, &["ligature"])? {
        if !items(&rule, "before").is_empty() || !items(&rule, "after").is_empty() {
            continue;
        }
        let [result] = items(&rule, "results") else { continue };
        let results: Vec<&str> = strings(result.get("glyphs")).collect();
        let [made] = results.as_slice() else { continue };
        let input: Vec<Vec<&str>> = items(&rule, "input").iter().map(|set| strings(set.get("glyphs")).collect()).collect();
        let Some(joined) = letters(made, &input) else { continue };
        let Some(feature) = feature_of(&rule) else { continue };
        let text = |key: &str| rule.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        let origin = text("origin");
        let why = if rule.get("included") == Some(&json!(true)) {
            Some("its rule stands in a file the feature code includes".to_string())
        } else if rule.pointer("/entry/kind").and_then(Value::as_str) != Some("feature") {
            Some("its rule stands in code that features share: change it in Features".to_string())
        } else if origin != "generated" && rule.get("editable") != Some(&json!(true)) {
            Some(text("why"))
        } else {
            None
        };
        out.push(Found { id: text("id"), glyph: (*made).to_string(), letters: joined, feature, origin, why });
    }
    // Stable: of the rules of one feature the first one counts.
    out.sort_by_key(|f| off(&f.feature));
    Ok(out)
}

fn auto(s: &Session, p: &Params) -> Result<(Arc<GlyphData>, AutoContext)> {
    let data = s.glyph_data()?;
    let cx = AutoContext::from_font(s.font()?, &data, None).map_err(|e| p.bad(e.to_string()))?;
    Ok((data, cx))
}

/// `names` with every ligature taken apart into its letters.
fn letters_of(s: &mut Session, cx: &AutoContext, data: &GlyphData, names: Vec<String>, deep: usize) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for name in names {
        if out.len() > MAX_LETTERS {
            break;
        }
        let parts = match ligatures(s, Some(&name), None)?.into_iter().next() {
            Some(found) => Some(found.letters),
            None => rule_of_name(cx, data, &name).map(|(_, letters)| letters),
        };
        let has_marks = |parts: &[String]| s.font().is_ok_and(|font| parts.iter().any(|part| is_mark(font, data, part)));
        match parts {
            Some(parts) if deep < MAX_NESTED && !has_marks(&parts) && !parts.contains(&name) => {
                out.extend(letters_of(s, cx, data, parts, deep.saturating_add(1))?);
            }
            _ => out.push(name),
        }
    }
    Ok(out)
}

/// Whether a ligature can hold `letters`.
fn check(p: &Params, font: &Font, data: &GlyphData, letters: &[String]) -> Result<()> {
    if letters.len() < 2 {
        return Err(p.bad("select letters side by side: a ligature joins two or more"));
    }
    if letters.len() > MAX_LETTERS {
        return Err(p.bad(format!("a ligature joins at most {MAX_LETTERS} letters")));
    }
    for name in letters {
        let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
        if glyph_props(glyph, data, false).category.value.as_deref() == Some("Separator") {
            return Err(p.bad("a space can't be part of a ligature"));
        }
        if is_mark(font, data, name) {
            return Err(p.bad(format!("`{name}` is an accent alone: a ligature takes the letter that has it")));
        }
        if !glyph.export {
            return Err(p.bad(format!("`{name}` does not export, so no feature can use it")));
        }
        if edit::letter(name).is_none() {
            return Err(p.bad(format!("feature code can't write the name `{name}`: rename the glyph first")));
        }
    }
    Ok(())
}

// ── Names ───────────────────────────────────────────────────────────────────────────────────────

/// `f-cy` and `i-cy` give `f_i-cy`; names of two scripts stay whole.
fn joined(stems: &[&str]) -> String {
    let split: Vec<(&str, Option<&str>)> =
        stems.iter().map(|s| s.rsplit_once('-').map_or((*s, None), |(stem, script)| (stem, Some(script)))).collect();
    match split.first() {
        Some((_, Some(script))) if split.iter().all(|(_, other)| *other == Some(*script)) => {
            format!("{}-{script}", split.iter().map(|(stem, _)| *stem).collect::<Vec<_>>().join("_"))
        }
        _ => stems.join("_"),
    }
}

/// The names that may say `letters` in the feature `tag`, the plainest first.
fn candidates(letters: &[String], tag: &str) -> Vec<String> {
    let parts: Vec<(&str, &str)> = letters.iter().map(|l| l.split_once('.').unwrap_or((l.as_str(), ""))).collect();
    let stems: Vec<&str> = parts.iter().map(|(stem, _)| *stem).collect();
    let base = joined(&stems);
    let mut bases = vec![base.clone()];
    if let [first, second] = stems.as_slice()
        && *first == "f"
        && ["i", "l"].contains(second)
    {
        bases.insert(0, format!("{first}{second}"));
    }
    let mut endings = vec![String::new()];
    // An ending all letters have: t_t.ss01.
    if let Some((_, ending)) = parts.first()
        && !ending.is_empty()
        && parts.iter().all(|(_, other)| other == ending)
    {
        endings.push(format!(".{ending}"));
    }
    if parts.iter().any(|(_, ending)| POSITIONAL_SUFFIXES.contains(ending)) {
        endings.extend(POSITIONAL_SUFFIXES.iter().map(|form| format!(".{form}")));
    }
    let mut out = Vec::new();
    for route in [String::new(), format!(".{tag}")] {
        for base in &bases {
            out.extend(endings.iter().map(|ending| format!("{base}{ending}{route}")));
        }
    }
    out
}

fn says(cx: &AutoContext, data: &GlyphData, name: &str, tag: &str, letters: &[String]) -> bool {
    rule_of_name(cx, data, name).is_some_and(|(t, l)| t == tag && l == letters)
}

/// The name of a ligature of `letters` in the feature `tag`; whether generated code reads it so.
fn name_for(cx: &AutoContext, data: &GlyphData, letters: &[String], tag: &str) -> (String, bool) {
    if let Some(name) = candidates(letters, tag).into_iter().find(|name| says(cx, data, name, tag, letters)) {
        return (name, true);
    }
    // Without the dots, so that generated code reads no other letters in it.
    let plain: Vec<String> = letters.iter().map(|l| l.replace('.', "")).collect();
    (format!("{}.{tag}", plain.join("_")), false)
}

/// The glyph of the font whose name says it is the ligature of `letters`, and the feature its name says: `tag` before others.
fn unwritten(cx: &AutoContext, data: &GlyphData, letters: &[String], tag: &str) -> Option<(String, &'static str)> {
    let first = FEATURES.iter().filter(|t| **t == tag);
    first.chain(FEATURES.iter().filter(|t| **t != tag)).find_map(|t| {
        let named = candidates(letters, t).into_iter().find(|name| cx.has(name) && says(cx, data, name, t, letters))?;
        Some((named, *t))
    })
}

// ── The glyph ───────────────────────────────────────────────────────────────────────────────────

fn right_to_left(font: &Font, data: &GlyphData, letters: &[String]) -> bool {
    letters.iter().filter_map(|l| font.glyph(l)).any(|g| data.lookup(&g.name, &g.unicodes).direction.value == Written::Rtl)
}

/// Whether the drawing of `name` has the anchor `anchor` in the first master.
fn has_anchor(font: &Font, name: &str, anchor: &str) -> bool {
    let layer = font.masters.first().and_then(|m| font.glyph(name)?.layer(&m.id));
    layer.is_some_and(|l| l.anchors.iter().any(|a| a.name == anchor))
}

/// The glyph `name` of `letters` as components, in every master at their kerned distance.
fn drawn(font: &Font, data: &GlyphData, name: &str, letters: &[String], rtl: bool) -> std::result::Result<Glyph, String> {
    // From left to right, as shapes stand in a layer.
    let mut row: Vec<String> = letters.to_vec();
    if rtl {
        row.reverse();
    }
    let joins = |pair: &[String]| matches!(pair, [a, b] if has_anchor(font, a, "#exit") && has_anchor(font, b, "#entry"));
    // Letters that join by their anchors are placed by them, from the first one on.
    if rtl && letters.windows(2).all(joins) {
        return composite_glyph(font, data, name, letters).map_err(|e| e.to_string());
    }
    let mut glyph = composite_glyph(font, data, name, &row).map_err(|e| e.to_string())?;
    let index = KernIndex::new(font);
    let direction = if rtl { Direction::Rtl } else { Direction::Ltr };
    let kern = |master: &str, left: &str, right: &str| {
        let (first, second) = if rtl { (right, left) } else { (left, right) };
        let applied = index.lookup(direction, master, first, second).ok().flatten();
        applied.map_or(0.0, |a| a.value).clamp(-MAX_KERN, MAX_KERN)
    };
    let kerns = |master: &str| -> Vec<f64> { row.windows(2).map(|pair| if let [a, b] = pair { kern(master, a, b) } else { 0.0 }).collect() };
    let kerned = font.masters.iter().any(|m| kerns(&m.id).iter().any(|k| *k != 0.0));
    // Set side by side, letters with these anchors would be joined at the wrong ends.
    if !kerned && !(rtl && letters.iter().any(|l| has_anchor(font, l, "#entry"))) {
        return Ok(glyph);
    }
    for master in font.masters.iter() {
        let Some(layer) = glyph.layer_mut(&master.id) else { continue };
        let mut pen = 0.0;
        let mut shapes = Vec::with_capacity(row.len());
        let mut before = kerns(&master.id).into_iter();
        for (i, part) in row.iter().enumerate() {
            if i > 0 {
                pen += before.next().unwrap_or(0.0);
            }
            let mut component = Component::new(part.as_str(), pen, 0.0);
            component.info.alignment = Alignment::Disabled;
            shapes.push(Shape::Component(component));
            pen += font.glyph(part).and_then(|g| g.layer(&master.id)).map_or(0.0, |l| l.width);
        }
        layer.shapes = shapes;
        layer.width = pen.max(0.0);
    }
    Ok(glyph)
}

/// Kerning beyond this is no distance between two letters.
const MAX_KERN: f64 = 10_000.0;

/// Gives `ligature` the kerning of `letter` on `side`: its group, and the pairs it has by itself.
fn kern_as(s: &mut Session, ligature: &str, letter: &str, side: GroupSide) -> Result<()> {
    let font = s.font()?;
    let group = font.glyph(letter).and_then(|g| side.of(&g.kern_groups)).map(str::to_string);
    let mut pairs: Vec<(Direction, String, String, String, f64)> = Vec::new();
    for direction in Direction::ALL {
        for of_master in &direction.table(&font.kerning).0 {
            for first in &of_master.firsts {
                let as_first = first.first == letter && facing(direction, Position::First) == side;
                for (second, value) in &first.seconds {
                    if as_first {
                        pairs.push((direction, of_master.master.clone(), ligature.to_string(), second.clone(), *value));
                    } else if second == letter && facing(direction, Position::Second) == side {
                        pairs.push((direction, of_master.master.clone(), first.first.clone(), ligature.to_string(), *value));
                    }
                }
            }
        }
    }
    if group.is_none() {
        if pairs.is_empty() {
            return Ok(());
        }
        // A group of the two, so that a change of the letter's kerning reaches the ligature. A locked letter stays out of it.
        let asked = json!({"side": side.name(), "glyphs": [letter, ligature], "pairsOfGlyph": letter});
        if s.execute("kerning.newGroup", &asked).is_ok() {
            return Ok(());
        }
    }
    s.edit(LABEL, |font| {
        if let Some(group) = group {
            let mut glyph = font.glyph_mut(ligature)?;
            match side {
                GroupSide::Left => glyph.kern_groups.left = Some(group),
                _ => glyph.kern_groups.right = Some(group),
            }
        }
        if !pairs.is_empty() {
            let kerning = Arc::make_mut(&mut font.kerning);
            for direction in Direction::ALL {
                let of_direction = pairs.iter().filter(|(d, ..)| *d == direction);
                let writes = of_direction.map(|(_, master, first, second, value)| KernWrite { master, first, second, value: Some(*value) });
                direction.table_mut(kerning).apply(writes);
            }
        }
        Ok(())
    })
}

// ── The rule ────────────────────────────────────────────────────────────────────────────────────

/// The last feature behind which a rule of `tag` for `letters` has to stand, because it makes one of them.
fn made_later(s: &mut Session, tag: &str, letters: &[String]) -> Result<Option<String>> {
    let entries = &s.font()?.features.features;
    let at = entries.iter().position(|e| e.name == tag).unwrap_or_else(|| place_of(entries, EntryKind::Feature, tag));
    let mut last: Option<(u64, String)> = None;
    let mut seen = HashSet::new();
    for letter in letters.iter().filter(|l| seen.insert(l.as_str())) {
        // A glyph with a code point is there without a feature.
        if s.font()?.glyph(letter).is_none_or(|g| !g.unicodes.is_empty()) {
            continue;
        }
        for rule in rules_naming(s, letter, &["single", "alternates"])? {
            let makes = items(&rule, "results").iter().any(|set| strings(set.get("glyphs")).any(|g| g == letter));
            let index = rule.pointer("/entry/index").and_then(Value::as_u64).unwrap_or_default();
            let feature = rule.pointer("/entry/kind").and_then(Value::as_str) == Some("feature");
            let Some(name) = rule.pointer("/entry/name").and_then(Value::as_str).filter(|name| feature && *name != tag) else { continue };
            if makes && index >= at as u64 && last.as_ref().is_none_or(|(i, _)| index > *i) {
                last = Some((index, name.to_string()));
            }
        }
    }
    Ok(last.map(|(_, name)| name))
}

fn is_ruled(s: &mut Session, tag: &str, letters: &[String], glyph: &str) -> Result<bool> {
    Ok(ligatures(s, None, Some(letters))?.iter().any(|f| f.feature == tag && f.glyph == glyph))
}

/// A ligature to write a rule for: its letters and its glyph.
type Wanted = (Vec<String>, String);

/// Has the feature `tag` join the letters of each of `wanted`.
fn write_rules(s: &mut Session, cx: &AutoContext, data: &GlyphData, tag: &str, wanted: &[Wanted]) -> Result<()> {
    let mut rest: Vec<(&Wanted, Option<String>)> = Vec::new();
    let mut generated = false;
    let of_tag = |s: &Session, automatic: bool| -> Result<Option<usize>> {
        Ok(s.font()?.features.features.iter().position(|e| e.name == tag && e.automatic == automatic))
    };
    let by_hand = of_tag(s, false)?.is_some() || super::glyph_alternate::written(s, tag)?.in_prefix;
    for one in wanted {
        let behind = made_later(s, tag, &one.0)?;
        if behind.is_none() && says(cx, data, &one.1, tag, &one.0) && (of_tag(s, true)?.is_some() || !by_hand) {
            generated = true;
        } else {
            rest.push((one, behind));
        }
    }
    if generated {
        match of_tag(s, true)? {
            Some(index) => s.execute("font.features.updateEntry", &json!({"kind": "feature", "name": tag, "index": index}))?,
            None => s.execute("font.features.addFeature", &json!({"tag": tag, "automatic": true}))?,
        };
    }
    for ((letters, glyph), behind) in rest {
        if is_ruled(s, tag, letters, glyph)? {
            continue;
        }
        let mut rule = json!({"feature": tag, "input": letters, "results": [glyph], "maker": MAKER});
        // Beside generated code, which is written anew at every Update.
        let behind = behind.or(if of_tag(s, true)?.is_some() { Some(tag.to_string()) } else { None });
        if let (Some(behind), Some(rule)) = (behind, rule.as_object_mut()) {
            rule.insert("behind".into(), json!(behind));
        }
        s.execute("font.features.addRule", &rule)?;
    }
    follow(s, tag)
}

/// Why the feature `tag` takes no rule, if it doesn't.
fn turned_off(font: &Font, tag: &str) -> Option<String> {
    let mut entries = font.features.features.iter().filter(|e| e.name == tag).peekable();
    (entries.peek().is_some() && entries.all(|e| e.disabled)).then(|| format!("the feature `{tag}` is turned off in Features"))
}

/// The rules for the glyphs of `added` whose names say they are ligatures. Returns those that a program shows only when
/// somebody turns their feature on, and a message for each feature that took none: the glyphs are there all the same.
pub(super) fn lead_to(s: &mut Session, p: &Params, added: &[String]) -> Result<(Vec<String>, Vec<String>)> {
    let (data, cx) = auto(s, p)?;
    let (mut hidden, mut refused) = (Vec::new(), Vec::new());
    for tag in FEATURES {
        let of_tag = |name: &String| rule_of_name(&cx, &data, name).filter(|(t, _)| *t == tag).map(|(_, letters)| (letters, name.clone()));
        let wanted: Vec<Wanted> = added.iter().filter_map(of_tag).collect();
        if wanted.is_empty() {
            continue;
        }
        let written = match turned_off(s.font()?, tag) {
            Some(why) => Err(p.bad(why)),
            None => s.one_step(LABEL, |s| write_rules(s, &cx, &data, tag, &wanted)),
        };
        match written {
            Ok(()) if off(tag) => hidden.extend(wanted.into_iter().map(|(_, glyph)| glyph)),
            Ok(()) => {}
            Err(e) => refused.push(format!("the feature `{tag}` does not lead to the new ligatures: {e}")),
        }
    }
    Ok((hidden, refused))
}

// ── The commands ────────────────────────────────────────────────────────────────────────────────

fn feature_param<'a>(p: &Params<'a>) -> Result<Option<&'a str>> {
    let Some(tag) = p.opt_str("feature")? else { return Ok(None) };
    if FEATURES.contains(&tag) { Ok(Some(tag)) } else { Err(p.bad(format!("`feature` must be one of {}, got \"{tag}\"", FEATURES.join(", ")))) }
}

fn names(p: &Params, font: &Font) -> Result<Vec<String>> {
    let names = p.strings("letters")?;
    if names.len() > MAX_LETTERS {
        return Err(p.bad(format!("a ligature joins at most {MAX_LETTERS} letters")));
    }
    if let Some(name) = names.iter().find(|name| font.glyph(name).is_none()) {
        return Err(p.bad(format!("there is no glyph `{name}`")));
    }
    Ok(names.into_iter().map(str::to_string).collect())
}

/// The masters in which one of `letters` has no drawing though it has one in another master.
fn lacking(font: &Font, letters: &[String]) -> Vec<String> {
    let drawn = |name: &String, master: &str| font.glyph(name).and_then(|g| g.layer(master)).is_some_and(|l| !l.shapes.is_empty());
    let anywhere: Vec<&String> = letters.iter().filter(|l| font.masters.iter().any(|m| drawn(l, &m.id))).collect();
    font.masters.iter().filter(|m| anywhere.iter().any(|l| !drawn(l, &m.id))).map(|m| m.id.clone()).collect()
}

fn make(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(MAKE, v)?;
    let asked = feature_param(&p)?;
    let given = names(&p, s.font()?)?;
    let (data, cx) = auto(s, &p)?;
    let letters = letters_of(s, &cx, &data, given, 0)?;
    check(&p, s.font()?, &data, &letters)?;
    let missing = lacking(s.font()?, &letters);
    let reply = |glyph: &str, tag: &str, made: bool, ruled: bool| json!({"glyph": glyph, "letters": letters, "feature": tag, "made": made, "ruled": ruled, "off": off(tag), "missing": missing});
    let there = ligatures(s, None, Some(&letters))?.into_iter().next();
    if let Some(found) = there {
        if s.font()?.glyph(&found.glyph).is_none() {
            return Err(p.bad(format!("the feature `{}` joins these letters into `{}`, which the font does not have", found.feature, found.glyph)));
        }
        return Ok(reply(&found.glyph, &found.feature, false, false));
    }
    // A lam and an alef are one shape wherever they meet.
    let required = candidates(&letters, "rlig").iter().any(|name| !name.ends_with(".rlig") && says(&cx, &data, name, "rlig", &letters));
    let tag = asked.unwrap_or(if required { "rlig" } else { "liga" });
    let (glyph, tag, new) = match unwritten(&cx, &data, &letters, tag) {
        Some((glyph, tag)) => (glyph, tag, false),
        None => (name_for(&cx, &data, &letters, tag).0, tag, true),
    };
    if let Some(why) = turned_off(s.font()?, tag) {
        return Err(p.bad(why));
    }
    if new && s.font()?.glyph(&glyph).is_some() {
        return Err(p.bad(format!("the font already has a glyph `{glyph}`, which is not made of these letters")));
    }
    if glyph.len() > MAX_NAME_LEN {
        return Err(p.bad(format!("the name `{glyph}` is too long")));
    }
    s.one_step(LABEL, |s| {
        if new {
            let rtl = right_to_left(s.font()?, &data, &letters);
            let drawn = drawn(s.font()?, &data, &glyph, &letters, rtl).map_err(|e| p.bad(e))?;
            s.edit(LABEL, |font| Ok(insert_by_sort_key(font, &data, vec![drawn])?))?;
            let (left, right) = if rtl { (letters.last(), letters.first()) } else { (letters.first(), letters.last()) };
            for (side, letter) in [(GroupSide::Left, left), (GroupSide::Right, right)] {
                if let Some(letter) = letter {
                    kern_as(s, &glyph, letter, side)?;
                }
            }
        }
        write_rules(s, &cx, &data, tag, &[(letters.clone(), glyph.clone())])
    })
    .map_err(|e| super::info_edit_row::step_error(&p, e))?;
    Ok(reply(&glyph, tag, new, true))
}

fn set_feature(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(MOVE, v)?;
    let was = p.str("glyph")?.to_string();
    let to = feature_param(&p)?.ok_or_else(|| p.bad("`feature` is required"))?;
    if s.font()?.glyph(&was).is_none() {
        return Err(p.bad(format!("there is no glyph `{was}`")));
    }
    let (data, cx) = auto(s, &p)?;
    let by_name = rule_of_name(&cx, &data, &was);
    let mut found = ligatures(s, Some(&was), None)?;
    let from = found.first().map(|f| f.feature.clone());
    found.retain(|f| Some(&f.feature) == from.as_ref());
    let mut wanted: Vec<Vec<String>> = found.iter().map(|f| f.letters.clone()).collect();
    if let (true, Some((_, letters))) = (wanted.is_empty(), &by_name) {
        wanted.push(letters.clone());
    }
    let letters = wanted.first().cloned().ok_or_else(|| p.bad(format!("`{was}` is no ligature: no rule makes it, and its name joins no letters")))?;
    if from.as_deref() == Some(to) {
        return Ok(json!({"glyph": was, "was": was, "letters": letters, "feature": to, "from": from, "off": off(to)}));
    }
    let refused = turned_off(s.font()?, to);
    if let Some(why) = found.iter().find_map(|f| f.why.clone()).or(refused) {
        return Err(p.bad(why));
    }
    // A name generated code reads as a ligature would put it back where it was.
    let glyph = match &by_name {
        Some((tag, _)) if *tag != to => name_for(&cx, &data, &letters, to).0,
        _ => was.clone(),
    };
    if glyph != was && s.font()?.glyph(&glyph).is_some() {
        return Err(p.bad(format!("in this feature the glyph is called `{glyph}`, and the font has another one of that name")));
    }
    s.one_step("Set Ligature Feature", |s| {
        let ids: Vec<&str> = found.iter().filter(|f| f.origin != "generated").map(|f| f.id.as_str()).collect();
        if !ids.is_empty() {
            s.execute("font.features.removeRules", &json!({"ids": ids}))?;
        }
        if glyph != was {
            s.execute("glyph.rename", &json!({"glyph": was, "newName": glyph, "updateInfo": false, "updateFeatureCode": true}))?;
        }
        for tag in FEATURES.iter().filter(|t| **t != to) {
            refresh(s, tag)?;
        }
        let (data, cx) = auto(s, &p)?;
        let wanted: Vec<Wanted> = wanted.into_iter().map(|letters| (letters, glyph.clone())).collect();
        write_rules(s, &cx, &data, to, &wanted)
    })
    .map_err(|e| super::info_edit_row::step_error(&p, e))?;
    Ok(json!({"glyph": glyph, "was": was, "letters": letters, "feature": to, "from": from, "off": off(to)}))
}

/// Writes the generated entry of `tag` anew, and takes it out when no glyph calls for it.
fn refresh(s: &mut Session, tag: &str) -> Result<()> {
    let Some(index) = s.font()?.features.features.iter().position(|e| e.name == tag && e.automatic) else { return Ok(()) };
    let entry = json!({"kind": "feature", "name": tag, "index": index});
    let now = s.execute("font.features.updateEntry", &entry)?;
    if now.get("code").and_then(Value::as_str).is_some_and(|code| code.trim().is_empty()) {
        s.execute("font.features.remove", &json!({"entries": [entry]}))?;
    }
    Ok(())
}

fn read(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(READ, v)?;
    let (data, cx);
    let (found, by_name) = match (p.opt_str("glyph")?, p.get("letters").is_some()) {
        (Some(glyph), false) => {
            if s.font()?.glyph(glyph).is_none() {
                return Err(p.bad(format!("there is no glyph `{glyph}`")));
            }
            let found = ligatures(s, Some(glyph), None)?.into_iter().next();
            (data, cx) = auto(s, &p)?;
            (found, rule_of_name(&cx, &data, glyph).map(|(tag, letters)| (glyph.to_string(), tag, letters)))
        }
        (None, true) if p.get("at").is_some() => {
            let given: Vec<String> = p.strings("letters")?.into_iter().map(str::to_string).collect();
            let at = p.opt_int("at", 0, i64::from(u32::MAX))?.and_then(|at| usize::try_from(at).ok()).unwrap_or_default();
            data = s.glyph_data()?;
            (around(s, &given, at)?, None)
        }
        (None, true) => {
            let given = names(&p, s.font()?)?;
            (data, cx) = auto(s, &p)?;
            let letters = letters_of(s, &cx, &data, given, 0)?;
            let found = ligatures(s, None, Some(&letters))?.into_iter().next();
            (found, unwritten(&cx, &data, &letters, "liga").map(|(glyph, tag)| (glyph, tag, letters)))
        }
        _ => return Err(p.bad("give `glyph` or `letters`")),
    };
    let font = s.font()?;
    let is_letters = |letters: &[String]| letters.len() > 1 && !letters.iter().any(|l| is_mark(font, &data, l));
    let ligature = match (found, by_name) {
        (Some(f), _) if is_letters(&f.letters) => Some(json!({
            "glyph": f.glyph, "letters": f.letters, "feature": f.feature, "off": off(&f.feature), "written": true, "origin": f.origin, "why": f.why,
        })),
        (None, Some((glyph, tag, letters))) if is_letters(&letters) => {
            Some(json!({"glyph": glyph, "letters": letters, "feature": tag, "off": off(tag), "written": false, "origin": null, "why": null}))
        }
        _ => None,
    };
    Ok(json!({"ligature": ligature}))
}
