//! Ligatures (`docs/spec/12-feature-code.md` › Ligatures): `glyph.makeLigature`, `glyph.setLigatureFeature`,
//! `glyph.ligature`, and the rules for ligatures that `glyph.addGlyphs` adds.
//!
//! A ligature is a glyph and the rule that joins its letters into it. What counts as one is what the feature code says; a
//! glyph no rule leads to is one by its name (`glyphcraft_features::auto::rule_of_name`).
//!
//! The name of a new ligature is one that generated code reads as these letters in this feature, so that Update writes the
//! same rule again. Where no name does, as for letters of two sets, the rule is written into the feature on its own.

pub use glyphcraft_engine_base::cmd::ligature::*;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_components::compose::{composite_glyph, is_mark};
use glyphcraft_features::auto::{AutoContext, POSITIONAL_SUFFIXES, rule_of_name};
use glyphcraft_features::registry::optional;
use glyphcraft_features::rules::{RuleKind, edit};
use glyphcraft_model::glyphdata::{Direction as Written, GlyphData, SubCategory};
use glyphcraft_model::{Alignment, Component, Font, Glyph, KernWrite, MAX_NAME_LEN, Shape, glyph_props, insert_by_sort_key};
use glyphcraft_spacing::kerning::{Direction, GroupSide, KernIndex, Position, facing};
use serde_json::{Value, json};

use super::*;
use crate::params::Params;
use crate::{Result, Session};

const MAKE: &str = "glyph.makeLigature";

const MOVE: &str = "glyph.setLigatureFeature";
const READ: &str = "glyph.ligature";

/// Most letters one ligature joins.
pub const MAX_LETTERS: usize = 16;
/// How deep ligatures of ligatures are taken apart.
const MAX_NESTED: usize = 8;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "glyph.makeLigature",
            "Make Ligature",
            [],
            None,
            "{letters: [names] (2 to 16 glyphs that stand side by side, in reading order, as they show; a ligature among them counts as its letters in the rule and in the name), feature?: \"liga\"|\"dlig\"|\"hlig\"|\"rlig\" (for a new one; default liga, and rlig for a lam with an alef)} makes one glyph of the letters and the rule that joins them. The glyph holds the given glyphs as components in every master, at their kerned distance; kerned ones are placed by hand. A ligature among them is one component, so what was drawn in it shows; its letters stand for it where it has nothing to show in a master, and where all letters join by their anchors and it has none. It is kerned as its first letter on one side and its last on the other: their groups and the pairs they have by themselves. A letter with such pairs and no group gets a group together with the ligature. Its name has the feature as its ending where generated code would put it elsewhere (t_t.liga). A ligature the font has is left as it is; one without a rule gets the rule. Generated code is brought up to date, code written by hand gets a rule, and a rule for alternates stands behind the feature that makes them. Where an earlier rule joins some of the letters, a further rule takes what it makes (t_t t), also for longer ligatures the new one comes before. Refused: a space or an accent alone, a glyph that does not export, a feature that is turned off, and alternates whose plain letters an earlier feature joins → {glyph, letters: [names], feature: tag, made: bool (the glyph is new), ruled: bool (the rule is new), off: bool (programs leave this feature off until somebody turns it on), missing: [master ids] (masters in which a letter has nothing to show)}",
            has_doc,
            make
        ),
        cmd!(
            "glyph.setLigatureFeature",
            "Set Ligature Feature",
            [],
            None,
            "{glyph: name, feature: \"liga\"|\"dlig\"|\"hlig\"|\"rlig\"} moves a ligature to another feature: its rules go from the code of the one to the code of the other, and the glyph is renamed where its name decides the feature (t_t.liga is t_t in dlig). A ligature without a rule gets one, and further rules are written as by glyph.makeLigature. Refused: a rule in shared or included code, one of the same feature for one language, under a condition or beside certain letters, and a new name that is taken → {glyph: the name it has now, was: the name it had, letters: [names], feature: tag, from: tag|null, off: bool}",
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

/// A glyph that stands in the place of another while a feature is on.
pub(super) struct Form {
    pub glyph: String,
    pub of: String,
    pub feature: String,
    /// The features that apply earlier and change `of` into something else: this form shows only where they are off.
    pub over: Vec<String>,
}

/// Most forms of a glyph that are named, and most features that hide one.
const MAX_NAMED: usize = 64;

/// A glyph that is looked for in many sets. Rules that name one class share its set, so each set is read once.
struct Seek<'r> {
    name: &'r str,
    at: HashMap<*const Vec<String>, Option<usize>>,
}

impl<'r> Seek<'r> {
    fn new(name: &'r str) -> Seek<'r> {
        Seek { name, at: HashMap::new() }
    }

    fn place(&mut self, set: &Set) -> Option<usize> {
        *self.at.entry(Arc::as_ptr(set)).or_insert_with(|| set.iter().position(|name| name == self.name))
    }

    /// What `rule` makes of the glyph.
    fn becomes<'a>(&mut self, rule: &'a Read) -> Option<&'a str> {
        let ([takes], [gives]) = (rule.input.as_slice(), rule.results.as_slice()) else { return None };
        let at = self.place(takes)?;
        gives.get(at).or_else(|| gives.first()).map(String::as_str)
    }

    /// What `rule` makes the glyph of.
    fn comes_from<'a>(&mut self, rule: &'a Read) -> Option<&'a str> {
        let ([takes], [gives]) = (rule.input.as_slice(), rule.results.as_slice()) else { return None };
        let at = self.place(gives)?;
        takes.get(at).or_else(|| takes.first()).map(String::as_str)
    }
}

/// What shows for `of` while `feature` is on: its lookups apply one after the other, each to what the one before it made.
fn shown<'r>(rules: &[&'r Read], font: &Font, feature: &str, of: &'r str) -> &'r str {
    let (mut now, mut done) = (Seek::new(of), 0);
    for rule in rules.iter().copied().filter(|rule| rule.feature == feature) {
        if rule.step > done
            && let Some(made) = now.becomes(rule)
        {
            done = rule.step;
            if made != now.name && font.glyph(made).is_some() {
                now = Seek::new(made);
            }
        }
    }
    now.name
}

/// The glyph a text has where `rule` makes something of `of`: an earlier lookup of its feature may have made `of`.
fn typed<'r>(rules: &[&'r Read], rule: &Read, of: &'r str) -> &'r str {
    let (mut now, mut done) = (Seek::new(of), rule.step);
    for earlier in rules.iter().copied().rev().filter(|earlier| earlier.feature == rule.feature) {
        if earlier.step < done
            && let Some(from) = now.comes_from(earlier).filter(|from| *from != now.name)
        {
            done = earlier.step;
            now = Seek::new(from);
        }
    }
    now.name
}

/// The features that change `of`, each by its first rule for it, with what shows then, in the order they apply.
fn changing<'r>(rules: &[&'r Read], font: &Font, of: &'r str) -> Vec<(&'r Read, &'r str)> {
    let (mut seek, mut seen, mut out) = (Seek::new(of), HashSet::new(), Vec::new());
    for rule in rules.iter().copied() {
        if seek.becomes(rule).is_some_and(|made| made != of) && seen.insert(rule.feature.as_str()) {
            let made = shown(rules, font, &rule.feature, of);
            if made != of {
                out.push((rule, made));
            }
        }
    }
    out
}

/// The form `made` that `rule` makes of `of`, which the rules `all` change.
fn form_by(rule: &Read, of: &str, made: &str, all: &[(&Read, &str)]) -> Form {
    let mut over: Vec<String> = Vec::new();
    for (first, other) in all {
        if first.step >= rule.step || over.len() >= MAX_NAMED {
            break;
        }
        if *other != made && first.feature != rule.feature && !over.contains(&first.feature) {
            over.push(first.feature.clone());
        }
    }
    Form { glyph: made.to_string(), of: of.to_string(), feature: rule.feature.clone(), over }
}

/// What `glyph` is a form of, and the forms it has itself, one for each feature. Only rules a reader switches on count, that
/// apply to every script and language and wherever the letter stands. Of an alternates rule it is the first glyph, which is the one
/// that shows when the feature is on.
pub(super) fn forms(s: &Session, glyph: &str) -> Result<(Option<Form>, Vec<Form>)> {
    // Lookups are counted among all that change letters.
    let read = read_rules(s, &CHANGES)?;
    let font = s.font()?;
    let kinds = [RuleKind::Single, RuleKind::Alternates];
    let switched =
        |rule: &&Read| kinds.contains(&rule.kind) && rule.everywhere && !rule.narrow && !rule.beside && optional(&rule.feature) && off(&rule.feature);
    let rules: Vec<&Read> = read.iter().filter(switched).collect();
    // Of several features the one the glyph is named for, and salt last, which repeats a set.
    let ending = glyph.rsplit_once('.').map(|(_, ending)| ending);
    let mut maker: Option<((bool, bool), &Read, &str)> = None;
    let (mut seek, mut tried) = (Seek::new(glyph), 0);
    for rule in rules.iter().copied() {
        let rank = (ending != Some(rule.feature.as_str()), rule.feature == "salt");
        if maker.is_some_and(|(best, ..)| rank >= best) {
            continue;
        }
        let Some(of) = seek.comes_from(rule) else { continue };
        tried += 1;
        if tried > MAX_NAMED {
            break;
        }
        let of = typed(&rules, rule, of);
        if of != glyph && font.glyph(of).is_some() && shown(&rules, font, &rule.feature, of) == glyph {
            maker = Some((rank, rule, of));
        }
    }
    let is = maker.map(|(_, rule, of)| form_by(rule, of, glyph, &changing(&rules, font, of)));
    let all = changing(&rules, font, glyph);
    let mut has: Vec<Form> = all.iter().take(MAX_NAMED).map(|(rule, made)| form_by(rule, glyph, made, &all)).collect();
    let salt = has.iter().find(|one| one.feature == "salt").map(|one| one.glyph.clone());
    if salt.is_some_and(|salt| has.iter().any(|one| one.feature != "salt" && one.glyph == salt)) {
        has.retain(|one| one.feature != "salt");
    }
    Ok((is, has))
}

/// The rules that join letters into `glyph`.
fn made_of(s: &Session, glyph: &str) -> Result<Vec<Found>> {
    let rules = read_rules(s, &[RuleKind::Ligature])?;
    let first = |r: &Read| -> Vec<String> { r.input.iter().filter_map(|set| set.first().cloned()).collect() };
    Ok(sorted(rules.iter().filter(|r| r.joins() == Some(glyph)).filter_map(|r| r.found(first(r))).collect()))
}

/// The rules that join exactly `letters`.
fn made_from(s: &Session, letters: &[String]) -> Result<Vec<Found>> {
    Ok(joining(&read_rules(s, &[RuleKind::Ligature])?, letters))
}

/// The longest ligature a rule makes of the letter `at` a place of `letters` and those beside it.
fn around(s: &Session, letters: &[String], at: usize) -> Result<Option<Found>> {
    if letters.get(at).is_none() {
        return Ok(None);
    }
    let rules = read_rules(s, &[RuleKind::Ligature])?;
    let there = |r: &Read| {
        let first = at.saturating_add(1).saturating_sub(r.input.len());
        let some = (first..=at).filter_map(|from| letters.get(from..from.checked_add(r.input.len())?)).find(|some| takes(&r.input, some))?;
        r.found(some.to_vec())
    };
    let found = sorted(rules.iter().filter_map(there).collect());
    // Of those of one length the first counts.
    Ok(found.into_iter().rev().max_by_key(|f| f.letters.len()))
}

/// `names` with every ligature taken apart into its letters.
fn letters_of(s: &Session, cx: &AutoContext, data: &GlyphData, names: Vec<String>, deep: usize) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for name in names {
        if out.len() > MAX_LETTERS {
            break;
        }
        let parts = match made_of(s, &name)?.into_iter().next() {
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

/// Whether `name` has something to show in a master.
fn shows(font: &Font, name: &str, master: &str) -> bool {
    font.glyph(name).and_then(|g| g.layer(master)).is_some_and(|l| !l.shapes.is_empty())
}

/// The glyphs a ligature of `given` is built from: a ligature among them as it is drawn, or as its letters where it lacks a
/// drawing that they have.
fn parts_of(s: &Session, cx: &AutoContext, data: &GlyphData, given: &[String]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for name in given {
        let letters = letters_of(s, cx, data, vec![name.clone()], 0)?;
        let font = s.font()?;
        let lacks = |master: &str| !shows(font, name, master) && letters.iter().any(|l| shows(font, l, master));
        if font.masters.iter().any(|m| lacks(&m.id)) {
            out.extend(letters);
        } else {
            out.push(name.clone());
        }
    }
    Ok(out)
}

/// Whether each of `letters` joins the next one by its anchors.
fn joins_by_anchors(font: &Font, letters: &[String]) -> bool {
    letters.windows(2).all(|pair| matches!(pair, [a, b] if has_anchor(font, a, "#exit") && has_anchor(font, b, "#entry")))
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

/// Where the name of `glyph` says nothing, its category and script are those of its first part. It is a ligature all the
/// same, and has a case only when all `letters` have the same.
fn as_ligature(font: &Font, data: &GlyphData, glyph: &mut Glyph, letters: &[String]) {
    if data.lookup(&glyph.name, &glyph.unicodes).category.is_some() || glyph.info.category.is_none() {
        return;
    }
    glyph.info.sub_category = Some(SubCategory::Ligature.as_str().to_string());
    let mut cases = letters.iter().filter_map(|l| font.glyph(l)).map(|g| glyph_props(g, data, false).case.value);
    let first = cases.next().flatten();
    if !cases.all(|case| case == first) {
        glyph.info.case = None;
    }
}

/// The glyph `name` of `letters`, or of ligatures of them, as components, in every master at their kerned distance.
fn drawn(font: &Font, data: &GlyphData, name: &str, letters: &[String], rtl: bool) -> std::result::Result<Glyph, String> {
    // From left to right, as shapes stand in a layer.
    let mut row: Vec<String> = letters.to_vec();
    if rtl {
        row.reverse();
    }
    // Letters that join by their anchors are placed by them, from the first one on.
    if rtl && joins_by_anchors(font, letters) {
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

/// Rows of letters with every glyph of `input` in one of them.
fn rows_of(input: &[Set]) -> Vec<Vec<String>> {
    let first: Vec<String> = input.iter().filter_map(|set| set.first().cloned()).collect();
    let mut out = vec![first.clone()];
    if first.len() == input.len() && is_small(input) {
        for (at, set) in input.iter().enumerate() {
            for name in set.iter().skip(1) {
                out.push(first.iter().enumerate().map(|(i, one)| if i == at { name.clone() } else { one.clone() }).collect());
            }
        }
    }
    out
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
    let anywhere: Vec<&String> = letters.iter().filter(|l| font.masters.iter().any(|m| shows(font, l, &m.id))).collect();
    font.masters.iter().filter(|m| anywhere.iter().any(|l| !shows(font, l, &m.id))).map(|m| m.id.clone()).collect()
}

fn make(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(MAKE, v)?;
    let asked = feature_param(&p)?;
    let given = names(&p, s.font()?)?;
    let (data, cx) = auto(s, &p)?;
    let letters = letters_of(s, &cx, &data, given.clone(), 0)?;
    check(&p, s.font()?, &data, &letters)?;
    let missing = lacking(s.font()?, &letters);
    let reply = |glyph: &str, tag: &str, made: bool, ruled: bool| json!({"glyph": glyph, "letters": letters, "feature": tag, "made": made, "ruled": ruled, "off": off(tag), "missing": missing});
    let there = made_from(s, &letters)?.into_iter().next();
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
    let rules = read_rules(s, &CHANGES)?;
    if let Some(why) = joined_before(&rules, s.font()?, tag, &letters) {
        return Err(p.bad(why));
    }
    s.one_step(LABEL, |s| {
        if new {
            let rtl = right_to_left(s.font()?, &data, &letters);
            let mut parts = parts_of(s, &cx, &data, &given)?;
            if rtl && joins_by_anchors(s.font()?, &letters) && !joins_by_anchors(s.font()?, &parts) {
                parts.clone_from(&letters);
            }
            let mut drawn = drawn(s.font()?, &data, &glyph, &parts, rtl).map_err(|e| p.bad(e))?;
            as_ligature(s.font()?, &data, &mut drawn, &letters);
            s.edit(LABEL, |font| Ok(insert_by_sort_key(font, &data, vec![drawn])?))?;
            let (left, right) = if rtl { (letters.last(), letters.first()) } else { (letters.first(), letters.last()) };
            for (side, letter) in [(GroupSide::Left, left), (GroupSide::Right, right)] {
                if let Some(letter) = letter {
                    kern_as(s, &glyph, letter, side)?;
                }
            }
        }
        write_rules(s, &p, &cx, &data, tag, &[Wanted::of(&letters, &glyph)])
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
    let mut found = made_of(s, &was)?;
    let from = found.first().map(|f| f.feature.clone());
    found.retain(|f| Some(&f.feature) == from.as_ref());
    let named = by_name.as_ref().map(|(_, letters)| letters);
    let letters = found.first().map(|f| &f.letters).or(named).cloned();
    let letters = letters.ok_or_else(|| p.bad(format!("`{was}` is no ligature: no rule makes it, and its name joins no letters")))?;
    let mut inputs: Vec<Sets> = found.iter().map(|f| f.input.clone()).collect();
    if inputs.is_empty() {
        inputs.push(Wanted::of(&letters, &was).input);
    }
    if from.as_deref() == Some(to) {
        return Ok(json!({"glyph": was, "was": was, "letters": letters, "feature": to, "from": from, "off": off(to)}));
    }
    let refused = turned_off(s.font()?, to);
    if let Some(why) = found.iter().find_map(|f| f.why.clone()).or(refused) {
        return Err(p.bad(why));
    }
    // One for certain places only would stay behind and go on making the glyph there.
    let elsewhere = read_rules(s, &[RuleKind::Ligature, RuleKind::Contextual])?.into_iter().find(|r| {
        // Update writes generated rules by the name.
        let stays = r.origin != "generated" || !FEATURES.contains(&r.feature.as_str());
        stays && r.joins().is_none() && r.results.iter().any(|set| set.contains(&was)) && from.as_ref().is_none_or(|from| r.feature == *from)
    });
    if let Some(rule) = elsewhere {
        return Err(p.bad(format!(
            "a rule in `{}` makes `{was}` for one language, under a condition or beside certain letters: change it in Features",
            rule.feature
        )));
    }
    let others: Vec<Read> = read_rules(s, &CHANGES)?.into_iter().filter(|r| r.joins() != Some(was.as_str())).collect();
    let font = s.font()?;
    if let Some(why) = inputs.iter().flat_map(|input| rows_of(input)).find_map(|row| joined_before(&others, font, to, &row)) {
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
        let wanted: Vec<Wanted> = inputs.into_iter().map(|input| Wanted { input, glyph: glyph.clone() }).collect();
        write_rules(s, &p, &cx, &data, to, &wanted)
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
            let found = made_of(s, glyph)?.into_iter().next();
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
            let found = made_from(s, &letters)?.into_iter().next();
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
