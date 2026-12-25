//! Ligatures (`docs/spec/12-feature-code.md` › Ligatures): `glyph.makeLigature`, `glyph.setLigatureFeature`,
//! `glyph.ligature`, and the rules for ligatures that `glyph.addGlyphs` adds.
//!
//! A ligature is a glyph and the rule that joins its letters into it. What counts as one is what the feature code says; a
//! glyph no rule leads to is one by its name (`glyphcraft_features::auto::rule_of_name`).
//!
//! The name of a new ligature is one that generated code reads as these letters in this feature, so that Update writes the
//! same rule again. Where no name does, as for letters of two sets, the rule is written into the feature on its own.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_components::compose::{composite_glyph, is_mark};
use glyphcraft_features::EntryKind;
use glyphcraft_features::auto::{AutoContext, POSITIONAL_SUFFIXES, place_of, rule_of_name};
use glyphcraft_features::registry::default_on;
use glyphcraft_features::rules::edit;
use glyphcraft_model::glyphdata::{Direction as Written, GlyphData};
use glyphcraft_model::{Alignment, Component, Font, Glyph, KernWrite, MAX_NAME_LEN, Shape, glyph_props, insert_by_sort_key};
use glyphcraft_spacing::kerning::{Direction, GroupSide, KernIndex, Position, facing};
use serde_json::{Value, json};

use super::features_rules_edit::{Join, join_all};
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
            "{letters: [names] (2 to 16 glyphs that stand side by side, in reading order, as they show; a ligature among them counts as its letters), feature?: \"liga\"|\"dlig\"|\"hlig\"|\"rlig\" (for a new one; default liga, and rlig for a lam with an alef)} makes one glyph of the letters and the rule that joins them. The glyph holds the letters as components in every master, at their kerned distance; kerned letters are placed by hand. It is kerned as its first letter on one side and its last on the other: their groups and the pairs they have by themselves. A letter with such pairs and no group gets a group together with the ligature. Its name has the feature as its ending where generated code would put it elsewhere (t_t.liga). A ligature the font has is left as it is; one without a rule gets the rule. Generated code is brought up to date, code written by hand gets a rule, and a rule for alternates stands behind the feature that makes them. Where an earlier rule joins some of the letters, a further rule takes what it makes (t_t t), also for longer ligatures the new one comes before. Refused: a space or an accent alone, a glyph that does not export, a feature that is turned off, and alternates whose plain letters an earlier feature joins → {glyph, letters: [names], feature: tag, made: bool (the glyph is new), ruled: bool (the rule is new), off: bool (programs leave this feature off until somebody turns it on), missing: [master ids] (masters in which a letter has nothing to show)}",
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

/// The glyphs a rule takes at each place.
type Sets = Vec<Vec<String>>;

/// A rule of the feature code, in an entry that is on.
struct Read {
    id: String,
    kind: String,
    input: Sets,
    results: Sets,
    /// It changes its letters beside certain others only.
    beside: bool,
    /// It counts wherever its feature is on: for every language, and without a condition.
    everywhere: bool,
    feature: String,
    /// The feature entry it stands in; `None` for shared code.
    entry: Option<usize>,
    origin: String,
    /// Why it can't be moved to another feature.
    why: Option<String>,
    /// Its lookup, counted in the order they apply. Counts in a list of all rules only.
    step: usize,
}

/// The kinds of rules that change letters, each of which ends the lookup before it.
const CHANGES: [&str; 8] = ["single", "ligature", "multiple", "alternates", "delete", "contextual", "exception", "lookup"];

fn strings(v: Option<&Value>) -> impl Iterator<Item = &str> {
    v.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
}

fn items<'v>(rule: &'v Value, key: &str) -> &'v [Value] {
    rule.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

fn off(tag: &str) -> bool {
    !default_on(tag)
}

/// The rules of `kinds`, those that name `glyph` or all, in the order they apply. Those in included files are among them, those
/// of entries that are turned off are not.
fn read_rules(s: &mut Session, glyph: Option<&str>, kinds: &[&str]) -> Result<Vec<Read>> {
    let mut out: Vec<Read> = Vec::new();
    let mut lookup = String::new();
    let mut step = 0usize;
    let mut included = true;
    let mut from = 0;
    loop {
        let mut asked = json!({
            "kinds": kinds, "from": from, "limit": super::features_rules::MAX_PAGE, "glyphs": super::features_rules::MAX_SET_GLYPHS,
            "included": included,
        });
        if let (Some(glyph), Some(asked)) = (glyph, asked.as_object_mut()) {
            asked.insert("glyph".into(), json!(glyph));
        }
        let page = match s.execute("font.features.rules", &asked) {
            // A file that can't be read leaves the code of the font.
            Err(_) if included => {
                included = false;
                from = 0;
                out.clear();
                continue;
            }
            page => page?,
        };
        for rule in items(&page, "rules").iter().filter(|rule| rule.get("disabled") != Some(&json!(true))) {
            let of = |key: &str| rule.get(key).cloned().unwrap_or_default();
            let entry = |key: &str| rule.pointer(key).cloned().unwrap_or_default();
            let kind = of("kind");
            let here =
                json!([entry("/entry/kind"), entry("/entry/index"), kind, of("lookup"), of("flags"), of("script"), of("languages"), of("condition")]);
            let here = here.to_string();
            if here != lookup {
                lookup = here;
                step = step.saturating_add(1);
            }
            out.extend(Read::of(rule, step));
        }
        match page.get("next").and_then(Value::as_u64).filter(|next| *next > from) {
            Some(next) => from = next,
            None => return Ok(out),
        }
    }
}

impl Read {
    /// `None` for a rule no feature runs.
    fn of(rule: &Value, step: usize) -> Option<Read> {
        let text = |key: &str| rule.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        let sets = |key: &str| -> Sets { items(rule, key).iter().map(|set| strings(set.get("glyphs")).map(str::to_string).collect()).collect() };
        let whole = items(rule, "input").iter().all(|set| {
            let count = set.get("count").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok());
            set.get("complete") == Some(&json!(true)) && count == Some(items(set, "glyphs").len())
        });
        let languages = items(rule, "languages");
        // The feature it is written in, else one that runs its lookup, first one that is on by default.
        let used: Vec<&str> = strings(rule.get("usedIn")).collect();
        let feature = rule.get("feature").and_then(Value::as_str).or_else(|| used.iter().find(|t| !off(t)).or_else(|| used.first()).copied())?;
        let index = rule.pointer("/entry/index").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok());
        let entry = index.filter(|_| rule.pointer("/entry/kind").and_then(Value::as_str) == Some("feature"));
        let origin = text("origin");
        let why = if rule.get("included") == Some(&json!(true)) {
            Some("its rule stands in a file the feature code includes".to_string())
        } else if entry.is_none() {
            Some("its rule stands in code that features share: change it in Features".to_string())
        } else if origin == "generated" {
            (!FEATURES.contains(&feature)).then(|| format!("the app writes its rule into `{feature}` because of its name"))
        } else if rule.get("editable") != Some(&json!(true)) {
            Some(text("why"))
        } else if !whole {
            Some("its rule names glyphs the font does not have, or too many: change it in Features".to_string())
        } else {
            None
        };
        Some(Read {
            id: text("id"),
            kind: text("kind"),
            input: sets("input"),
            results: sets("results"),
            beside: !items(rule, "before").is_empty() || !items(rule, "after").is_empty(),
            everywhere: rule.get("condition").is_none_or(Value::is_null) && (languages.is_empty() || languages.iter().any(|l| l == "dflt")),
            feature: feature.to_string(),
            entry,
            origin,
            why,
            step,
        })
    }

    /// The ligature it makes of the letters it takes, wherever they stand side by side.
    fn joins(&self) -> Option<&str> {
        match self.results.as_slice() {
            [set] if self.kind == "ligature" && !self.beside && self.everywhere => match set.as_slice() {
                [made] => Some(made),
                _ => None,
            },
            _ => None,
        }
    }

    /// The glyph that becomes the alternate `made`.
    fn source(&self, made: &str) -> Option<&str> {
        let ([from], [to]) = (self.input.as_slice(), self.results.as_slice()) else { return None };
        if !self.everywhere || !["single", "alternates"].contains(&self.kind.as_str()) {
            return None;
        }
        let at = to.iter().position(|name| name == made)?;
        from.get(at).or_else(|| from.first()).map(String::as_str)
    }

    fn found(&self, letters: Vec<String>) -> Option<Found> {
        Some(Found {
            id: self.id.clone(),
            glyph: self.joins()?.to_string(),
            letters,
            input: self.input.clone(),
            feature: self.feature.clone(),
            origin: self.origin.clone(),
            why: self.why.clone(),
        })
    }
}

/// A rule that joins letters into a glyph.
struct Found {
    id: String,
    glyph: String,
    letters: Vec<String>,
    input: Sets,
    feature: String,
    origin: String,
    /// Why its feature can't be changed.
    why: Option<String>,
}

fn takes(input: &[Vec<String>], letters: &[String]) -> bool {
    input.len() == letters.len() && input.iter().zip(letters).all(|(set, letter)| set.contains(letter))
}

/// Those of features that are on by default first, then those of the most letters; of equals the first one applies.
fn sorted(mut found: Vec<Found>) -> Vec<Found> {
    found.sort_by_key(|f| (off(&f.feature), Reverse(f.letters.len())));
    found
}

/// The rules that join letters into `glyph`.
fn made_of(s: &mut Session, glyph: &str) -> Result<Vec<Found>> {
    let rules = read_rules(s, Some(glyph), &["ligature"])?;
    let first = |r: &Read| -> Vec<String> { r.input.iter().filter_map(|set| set.first().cloned()).collect() };
    Ok(sorted(rules.iter().filter(|r| r.joins() == Some(glyph)).filter_map(|r| r.found(first(r))).collect()))
}

/// The rules of `rules` that join exactly `letters`.
fn joining(rules: &[Read], letters: &[String]) -> Vec<Found> {
    sorted(rules.iter().filter(|r| takes(&r.input, letters)).filter_map(|r| r.found(letters.to_vec())).collect())
}

/// The rules that join exactly `letters`.
fn made_from(s: &mut Session, letters: &[String]) -> Result<Vec<Found>> {
    let Some(first) = letters.first() else { return Ok(Vec::new()) };
    Ok(joining(&read_rules(s, Some(first), &["ligature"])?, letters))
}

/// The longest ligature a rule makes of the letter `at` a place of `letters` and those beside it.
fn around(s: &mut Session, letters: &[String], at: usize) -> Result<Option<Found>> {
    let Some(named) = letters.get(at) else { return Ok(None) };
    let rules = read_rules(s, Some(named), &["ligature"])?;
    let there = |r: &Read| {
        let first = at.saturating_add(1).saturating_sub(r.input.len());
        let some = (first..=at).filter_map(|from| letters.get(from..from.checked_add(r.input.len())?)).find(|some| takes(&r.input, some))?;
        r.found(some.to_vec())
    };
    let found = sorted(rules.iter().filter_map(there).collect());
    // Of those of one length the first counts.
    Ok(found.into_iter().rev().max_by_key(|f| f.letters.len()))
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

/// A ligature to write a rule for: its glyph, and what the rule takes at each place.
struct Wanted {
    input: Sets,
    glyph: String,
}

impl Wanted {
    fn of(letters: &[String], glyph: &str) -> Wanted {
        Wanted { input: letters.iter().map(|letter| vec![letter.clone()]).collect(), glyph: glyph.to_string() }
    }

    /// Its letters, where the rule takes one glyph at each place.
    fn letters(&self) -> Option<Vec<String>> {
        self.input.iter().map(|set| if let [one] = set.as_slice() { Some(one.clone()) } else { None }).collect()
    }
}

/// The last feature entry that makes each glyph. A glyph with a code point is there without a feature, but not where letters
/// become it: `f i` is an `fi` from then on.
fn makers<'r>(rules: &'r [Read], font: &Font) -> HashMap<&'r str, usize> {
    let mut out: HashMap<&str, usize> = HashMap::new();
    for rule in rules.iter().filter(|r| r.everywhere) {
        let Some(entry) = rule.entry else { continue };
        for made in rule.results.iter().flatten() {
            if rule.kind == "ligature" || font.glyph(made).is_some_and(|g| g.unicodes.is_empty()) {
                let last = out.entry(made.as_str()).or_insert(entry);
                *last = (*last).max(entry);
            }
        }
    }
    out
}

/// The entry behind which a rule that takes `input` has to stand, because a letter is made there.
fn made_in(makers: &HashMap<&str, usize>, input: &[Vec<String>]) -> Option<usize> {
    input.iter().flatten().filter_map(|name| makers.get(name.as_str())).max().copied()
}

/// The entry of `tag` that the app writes, and is on.
fn generated_entry(font: &Font, tag: &str) -> Option<usize> {
    font.features.features.iter().position(|e| e.name == tag && e.automatic && !e.disabled)
}

/// Has the feature `tag` join the letters of each of `wanted`. When it fails, some of it may be written: the caller takes it back.
fn write_rules(s: &mut Session, p: &Params, cx: &AutoContext, data: &GlyphData, tag: &str, wanted: &[Wanted]) -> Result<()> {
    let by_hand = super::glyph_alternate::written(s, tag)?.in_prefix;
    let mut rules = read_rules(s, None, &CHANGES)?;
    let own = generated_entry(s.font()?, tag);
    let (generated, rest): (Vec<&Wanted>, Vec<&Wanted>) = {
        let font = s.font()?;
        let entries = &font.features.features;
        let by_hand = by_hand || entries.iter().any(|e| e.name == tag && !e.automatic && !e.disabled);
        let place = own.unwrap_or_else(|| place_of(entries, EntryKind::Feature, tag));
        let made = makers(&rules, font);
        wanted.iter().partition(|one| {
            (own.is_some() || !by_hand)
                && one.letters().is_some_and(|letters| says(cx, data, &one.glyph, tag, &letters))
                && made_in(&made, &one.input).is_none_or(|entry| entry < place)
        })
    };
    if !generated.is_empty() {
        match own {
            Some(index) => s.execute("font.features.updateEntry", &json!({"kind": "feature", "name": tag, "index": index}))?,
            None => s.execute("font.features.addFeature", &json!({"tag": tag, "automatic": true}))?,
        };
        rules = read_rules(s, None, &CHANGES)?;
    }
    let lacks_rule = |one: &&Wanted| !rules.iter().any(|r| r.feature == tag && r.joins() == Some(one.glyph.as_str()) && r.input == one.input);
    let new: Vec<Join> = {
        let font = s.font()?;
        let (made, own) = (makers(&rules, font), generated_entry(font, tag));
        // Beside generated code, which is written anew at every Update.
        let join = |one: &Wanted| Join {
            feature: tag.to_string(),
            behind: made_in(&made, &one.input).max(own),
            input: one.input.clone(),
            glyph: one.glyph.clone(),
        };
        rest.into_iter().filter(lacks_rule).map(join).collect()
    };
    if !new.is_empty() {
        join_all(s, p, LABEL, MAKER, &new)?;
        rules = read_rules(s, None, &CHANGES)?;
    }
    let bridges = bridges(s.font()?, &rules, tag, wanted);
    join_all(s, p, LABEL, MAKER, &bridges)?;
    follow(s, tag)
}

// ── Letters that are joined already ─────────────────────────────────────────────────────────────

/// Most forms of one row of letters that get a rule, and most comparisons of rules that look for them: what is left after them
/// stays as it is written.
const MAX_FORMS: usize = 8;
const MAX_COMPARED: usize = 4_000_000;
/// Rules that take more glyphs than this, all places together, are left out of it.
const MAX_TAKEN: usize = 200;

/// The ligature rules of a font, for the question which of them come before another.
struct Lookups<'r> {
    rules: &'r [Read],
    /// Those that can begin with a glyph, in the order they apply.
    first: HashMap<&'r str, Vec<usize>>,
    /// The rules just written.
    new: HashSet<usize>,
    left: usize,
}

/// A row of letters as it is when a rule comes to it, and whether one of the new rules joined some of them.
type Form = (Sets, bool);

impl<'r> Lookups<'r> {
    fn new(rules: &'r [Read], tag: &str, wanted: &[Wanted]) -> Lookups<'r> {
        let asked: HashSet<(&str, &Sets)> = wanted.iter().map(|one| (one.glyph.as_str(), &one.input)).collect();
        let mut first: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut new = HashSet::new();
        for (i, rule) in rules.iter().enumerate() {
            let Some(glyph) = rule.joins().filter(|_| is_small(&rule.input)) else { continue };
            for name in rule.input.first().into_iter().flatten() {
                first.entry(name.as_str()).or_default().push(i);
            }
            if rule.feature == tag && asked.contains(&(glyph, &rule.input)) {
                new.insert(i);
            }
        }
        Lookups { rules, first, new, left: MAX_COMPARED }
    }

    fn step(&self, i: usize) -> usize {
        self.rules.get(i).map_or(usize::MAX, |r| r.step)
    }

    /// The rules of the lookup `step` that can begin with one of `names`.
    fn at<'a>(&'a self, step: usize, names: &'a [String]) -> impl Iterator<Item = (usize, &'r Read)> + 'a {
        names.iter().filter_map(move |name| self.first.get(name.as_str())).flat_map(move |all| {
            let from = all.partition_point(|i| self.step(*i) < step);
            all.iter().skip(from).take_while(move |i| self.step(**i) == step).filter_map(move |i| Some((*i, self.rules.get(*i)?)))
        })
    }

    /// The first lookup from `step` on that can begin with a letter of `sets`.
    fn next(&self, step: usize, sets: &[Vec<String>]) -> Option<usize> {
        let of = |name: &String| {
            let all = self.first.get(name.as_str())?;
            all.get(all.partition_point(|i| self.step(*i) < step)).map(|i| self.step(*i))
        };
        sets.iter().flatten().filter_map(of).min()
    }

    /// `form` after the lookup `step`, which goes from its first letter to its last and takes the longest row it can.
    /// `None` where it joins none of them.
    fn applied(&mut self, step: usize, (sets, by_new): &Form) -> Option<Form> {
        let (mut out, mut by_new, mut joined, mut at) = (Vec::with_capacity(sets.len()), *by_new, false, 0usize);
        while let Some(rest) = sets.get(at..).filter(|rest| !rest.is_empty()) {
            let here = rest.first()?;
            let mut longest: Option<(usize, &Read)> = None;
            let mut compared = 0usize;
            for (i, rule) in self.at(step, here) {
                compared = compared.saturating_add(1);
                let meets = |(a, b): (&Vec<String>, &Vec<String>)| a.iter().any(|name| b.contains(name));
                let fits = rule.input.len() <= rest.len() && rule.input.iter().zip(rest).all(meets);
                if fits && longest.is_none_or(|(_, l)| rule.input.len() > l.input.len()) {
                    longest = Some((i, rule));
                }
            }
            self.left = self.left.saturating_sub(compared);
            match longest.and_then(|(i, rule)| Some((i, rule.joins()?, rule.input.len()))) {
                Some((i, glyph, many)) => {
                    out.push(vec![glyph.to_string()]);
                    (by_new, joined) = (by_new || self.new.contains(&i), true);
                    at = at.saturating_add(many.max(1));
                }
                None => {
                    out.push(here.clone());
                    at = at.saturating_add(1);
                }
            }
        }
        joined.then_some((out, by_new))
    }

    /// What the lookups before `own` may have made of the letters it takes. A feature can be off, so each lookup leaves the
    /// letters as they were too.
    fn forms(&mut self, own: &Read) -> Vec<Form> {
        let mut out: Vec<Form> = vec![(own.input.clone(), false)];
        let mut from = 0;
        while self.left > 0 {
            let Some(step) = out.iter().filter_map(|(sets, _)| self.next(from, sets)).min().filter(|step| *step < own.step) else { break };
            let more: Vec<Form> = out.iter().filter_map(|form| self.applied(step, form)).collect();
            for form in more {
                if out.len() <= MAX_FORMS && form.0.len() > 1 && !out.iter().any(|(sets, _)| *sets == form.0) {
                    out.push(form);
                }
            }
            from = step.saturating_add(1);
        }
        out.into_iter().skip(1).collect()
    }
}

fn is_small(sets: &[Vec<String>]) -> bool {
    sets.iter().map(Vec::len).fold(0, usize::saturating_add) <= MAX_TAKEN
}

/// The rules a font needs beside those just written into `tag`, because a lookup that comes earlier joins some of the letters:
/// where `t t` is a `t_t` by then, `t t t` needs a rule for `t_t t`. The new rules need them, and the ones the new rules come
/// before.
fn bridges(font: &Font, rules: &[Read], tag: &str, wanted: &[Wanted]) -> Vec<Join> {
    let mut lookups = Lookups::new(rules, tag, wanted);
    let touched: HashSet<&str> = wanted.iter().flat_map(|one| one.input.iter().flatten()).map(String::as_str).collect();
    let mut ruled: HashSet<Sets> = rules.iter().filter(|r| r.joins().is_some()).map(|r| r.input.clone()).collect();
    let made = makers(rules, font);
    let mut out = Vec::new();
    for (i, own) in rules.iter().enumerate() {
        let Some(glyph) = own.joins().filter(|_| own.input.len() > 2 && is_small(&own.input)) else { continue };
        let is_new = lookups.new.contains(&i);
        let ours = own.why.is_none() && FEATURES.contains(&own.feature.as_str());
        if !is_new && !(ours && own.input.iter().flatten().any(|name| touched.contains(name.as_str()))) {
            continue;
        }
        for (input, by_new) in lookups.forms(own) {
            if (is_new || by_new) && ruled.insert(input.clone()) {
                let behind = made_in(&made, &input).max(generated_entry(font, &own.feature));
                out.push(Join { feature: own.feature.clone(), behind, input, glyph: glyph.to_string() });
            }
        }
    }
    out
}

/// Why no rule in `tag` can join `letters`: an earlier feature joins the letters before alternates among them are made.
fn joined_before(rules: &[Read], font: &Font, tag: &str, letters: &[String]) -> Option<String> {
    // aalt makes every alternate, for a list to choose from.
    let making: Vec<&Read> = rules.iter().filter(|r| r.feature != "aalt").collect();
    let typed: Vec<(String, Option<&Read>)> = letters
        .iter()
        .map(|letter| {
            let is_made = font.glyph(letter).is_some_and(|g| g.unicodes.is_empty());
            let maker = making.iter().filter(|_| is_made).find_map(|r| Some((*r, r.source(letter)?)));
            maker.map_or((letter.clone(), None), |(rule, from)| (from.to_string(), Some(rule)))
        })
        .collect();
    let names: Vec<String> = typed.iter().map(|(name, _)| name.clone()).collect();
    rules.iter().filter(|r| r.joins().is_some() && (r.feature == tag || !off(&r.feature))).find_map(|rule| {
        let many = rule.input.len();
        (0..letters.len()).find_map(|at| {
            let here = at..at.checked_add(many)?;
            let maker = typed.get(here.clone())?.iter().filter_map(|(_, maker)| *maker).find(|maker| maker.step > rule.step)?;
            let some = names.get(here)?;
            takes(&rule.input, some).then(|| {
                format!(
                    "the feature `{}` joins `{}` before `{}` makes the alternates, so a rule for them would never apply",
                    rule.feature,
                    some.join(" "),
                    maker.feature
                )
            })
        })
    })
}

/// Why the feature `tag` takes no rule, if it doesn't.
fn turned_off(font: &Font, tag: &str) -> Option<String> {
    let mut entries = font.features.features.iter().filter(|e| e.name == tag).peekable();
    (entries.peek().is_some() && entries.all(|e| e.disabled)).then(|| format!("the feature `{tag}` is turned off in Features"))
}

/// The rules for the glyphs of `added` whose names say they are ligatures. A rule that joins the letters already counts, in
/// whatever feature it stands. Returns those that a program shows only when somebody turns their feature on, and a message for
/// each feature that took none: the glyphs are there all the same.
pub(super) fn lead_to(s: &mut Session, p: &Params, added: &[String]) -> Result<(Vec<String>, Vec<String>)> {
    let (data, cx) = auto(s, p)?;
    let (mut hidden, mut refused) = (Vec::new(), Vec::new());
    for tag in FEATURES {
        let mut wanted: Vec<(Vec<String>, &String)> =
            added.iter().filter_map(|name| Some((rule_of_name(&cx, &data, name).filter(|(t, _)| *t == tag)?.1, name))).collect();
        if wanted.is_empty() {
            continue;
        }
        let rules = read_rules(s, None, &["ligature"])?;
        wanted.retain(|(letters, name)| {
            let there = joining(&rules, letters);
            hidden.extend(there.first().filter(|f| f.glyph == **name && off(&f.feature)).map(|f| f.glyph.clone()));
            there.is_empty()
        });
        if wanted.is_empty() {
            continue;
        }
        let before = Arc::clone(&s.font()?.features);
        let new: Vec<Wanted> = wanted.iter().map(|(letters, name)| Wanted::of(letters, name)).collect();
        let written = match turned_off(s.font()?, tag) {
            Some(why) => Err(p.bad(why)),
            None => write_rules(s, p, &cx, &data, tag, &new),
        };
        match written {
            Ok(()) if off(tag) => hidden.extend(new.into_iter().map(|one| one.glyph)),
            Ok(()) => {}
            Err(e) => {
                s.edit(LABEL, |font| {
                    font.features = before;
                    Ok(())
                })?;
                refused.push(format!("the feature `{tag}` does not lead to the new ligatures: {e}"));
            }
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
    let rules = read_rules(s, None, &CHANGES)?;
    if let Some(why) = joined_before(&rules, s.font()?, tag, &letters) {
        return Err(p.bad(why));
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
    let elsewhere = read_rules(s, Some(&was), &["ligature", "contextual"])?.into_iter().find(|r| {
        // Update writes generated rules by the name.
        let stays = r.origin != "generated" || !FEATURES.contains(&r.feature.as_str());
        stays && r.joins().is_none() && r.results.iter().flatten().any(|name| *name == was) && from.as_ref().is_none_or(|from| r.feature == *from)
    });
    if let Some(rule) = elsewhere {
        return Err(p.bad(format!(
            "a rule in `{}` makes `{was}` for one language, under a condition or beside certain letters: change it in Features",
            rule.feature
        )));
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
