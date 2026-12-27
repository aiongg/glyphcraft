//! Part of `cmd::ligature`: what more than one area uses of it.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_features::auto::{AutoContext, rule_of_name};
use glyphcraft_features::registry::default_on;
use glyphcraft_features::rules::sets::Sets as Classes;
use glyphcraft_features::rules::{self, Build, Item, Place, Rule, RuleKind, edit};
use glyphcraft_features::{EntryKind, EntryRef};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Features, Font, Shape, Snippet};
use serde_json::json;

use super::features_compile::snippet_of;
use super::features_rules::{lookup_users, with_sets};
use super::features_rules_edit::{Join, join_all};
use super::glyph_alternate::follow;
use super::*;
use crate::params::Params;
use crate::{Result, Session};

pub const LABEL: &str = "Make Ligature";

/// The features a ligature can be put in.
pub const FEATURES: [&str; 4] = ["liga", "dlig", "hlig", "rlig"];

/// The maker of the rules, in the comments of the code.
const MAKER: &str = "Ligatures";

/// Glyphs any of which can stand at a place. Rules that name one class share it.
pub type Set = Arc<Vec<String>>;
/// The glyphs a rule takes at each place.
pub type Sets = Vec<Set>;

/// A rule of the feature code, in an entry that is on.
pub struct Read {
    id: String,
    pub kind: RuleKind,
    /// Empty for a rule that is neither a ligature nor one glyph for another.
    pub input: Sets,
    pub results: Sets,
    /// It changes its letters beside certain others only.
    pub beside: bool,
    /// It counts wherever its feature is on: for every language, and without a condition.
    pub everywhere: bool,
    /// It is for one script, or for one kind of build.
    pub narrow: bool,
    pub feature: String,
    /// The feature entry it stands in; `None` for shared code.
    entry: Option<usize>,
    pub origin: &'static str,
    /// Why it can't be moved to another feature.
    why: Option<String>,
    /// Its lookup, counted in the order they apply. Counts in a list of all [`CHANGES`] only.
    pub step: usize,
}

/// The kinds of rules that change letters, each of which ends the lookup before it.
pub const CHANGES: [RuleKind; 8] = [
    RuleKind::Single,
    RuleKind::Ligature,
    RuleKind::Multiple,
    RuleKind::Alternates,
    RuleKind::Delete,
    RuleKind::Contextual,
    RuleKind::Exception,
    RuleKind::Lookup,
];

pub fn off(tag: &str) -> bool {
    !default_on(tag)
}

/// The rules of `kinds` in the order they apply. Those in included files are among them, those of entries that are turned off
/// are not.
pub fn read_rules(s: &Session, kinds: &[RuleKind]) -> Result<Vec<Read>> {
    let data = s.glyph_data()?;
    let font = s.font()?;
    let doc = s.doc()?;
    let dir = doc.path.as_deref().and_then(super::shared::source_feature_dir);
    let from = super::features_compile::Includes { dir: dir.as_deref(), texts: doc.changed_includes() };
    // A file that can't be read leaves the code of the font.
    let placed = super::features_io::with_files(&font.features, &from).ok();
    let features: &Features = placed.as_ref().map_or(&font.features, |placed| &placed.features);
    let read = rules::read_all(features);
    let users = lookup_users(&read, features);
    Ok(with_sets(font, &data, features, &read, |classes| {
        let mut out = Vec::new();
        let mut last: Option<(EntryRef, RuleKind, Arc<Place>)> = None;
        let mut step = 0usize;
        for (entry, rules) in &read {
            let Some(snippet) = snippet_of(features, *entry).filter(|e| !e.disabled) else { continue };
            let included = placed.as_ref().is_some_and(|placed| placed.entries.contains(entry));
            for rule in rules.rules.iter().filter(|r| kinds.contains(&r.kind)) {
                let same = last.as_ref().is_some_and(|(e, kind, place)| e == entry && *kind == rule.kind && *place == rule.place);
                if !same {
                    last = Some((*entry, rule.kind, Arc::clone(&rule.place)));
                    step = step.saturating_add(1);
                }
                let used = rule.place.lookup.as_ref().and_then(|lookup| users.get(lookup));
                out.extend(Read::of(rule, snippet, included, used, classes, step));
            }
        }
        out
    }))
}

impl Read {
    /// `None` for a rule no feature runs.
    fn of(rule: &Rule, snippet: &Snippet, included: bool, used: Option<&BTreeSet<String>>, classes: &mut Classes<'_>, step: usize) -> Option<Read> {
        let place = &rule.place;
        // The feature it is written in, else one that runs its lookup, first one that is on by default.
        let used = || used.into_iter().flatten().map(String::as_str);
        let feature = place.feature.as_deref().or_else(|| used().find(|tag| !off(tag))).or_else(|| used().next())?;
        let mut whole = true;
        let mut sets = |items: &[Item]| -> Sets {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let set = classes.item(rule.entry, &snippet.code, item);
                whole &= set.complete;
                out.push(set.names);
            }
            out
        };
        let results = sets(&rule.results);
        let simple = [RuleKind::Single, RuleKind::Ligature, RuleKind::Alternates].contains(&rule.kind);
        let input = if simple { sets(&rule.pattern.input) } else { Vec::new() };
        let entry = (rule.entry.kind == EntryKind::Feature).then_some(rule.entry.index);
        let narrow = place.script.is_some() || place.build != Build::Every;
        let origin = match (snippet.automatic, &rule.maker) {
            (true, _) => "generated",
            (false, Some(_)) => "app",
            (false, None) => "hand",
        };
        let why = if included {
            Some("its rule stands in a file the feature code includes".to_string())
        } else if entry.is_none() {
            Some("its rule stands in code that features share: change it in Features".to_string())
        } else if snippet.automatic {
            (!FEATURES.contains(&feature)).then(|| format!("the app writes its rule into `{feature}` because of its name"))
        } else if narrow {
            Some("its rule is for one script or one kind of build: change it in Features".to_string())
        } else if !whole {
            Some("its rule names glyphs the font does not have, or too many: change it in Features".to_string())
        } else {
            None
        };
        Some(Read {
            id: rule.id.clone(),
            kind: rule.kind,
            input,
            results,
            beside: !rule.pattern.before.is_empty() || !rule.pattern.after.is_empty(),
            everywhere: place.condition.is_none() && (place.languages.is_empty() || place.languages.iter().any(|l| l == "dflt")),
            narrow,
            feature: feature.to_string(),
            entry,
            origin,
            why,
            step,
        })
    }

    /// The ligature it makes of the letters it takes, wherever they stand side by side.
    pub fn joins(&self) -> Option<&str> {
        match self.results.as_slice() {
            [set] if self.kind == RuleKind::Ligature && !self.beside && self.everywhere => match set.as_slice() {
                [made] => Some(made),
                _ => None,
            },
            _ => None,
        }
    }

    /// The glyph that becomes the alternate `made`.
    fn source(&self, made: &str) -> Option<&str> {
        let ([from], [to]) = (self.input.as_slice(), self.results.as_slice()) else { return None };
        if !self.everywhere || ![RuleKind::Single, RuleKind::Alternates].contains(&self.kind) {
            return None;
        }
        let at = to.iter().position(|name| name == made)?;
        from.get(at).or_else(|| from.first()).map(String::as_str)
    }

    pub fn found(&self, letters: Vec<String>) -> Option<Found> {
        Some(Found {
            id: self.id.clone(),
            glyph: self.joins()?.to_string(),
            letters,
            input: self.input.clone(),
            feature: self.feature.clone(),
            origin: self.origin,
            why: self.why.clone(),
        })
    }
}

/// A rule that joins letters into a glyph.
pub struct Found {
    pub id: String,
    pub glyph: String,
    pub letters: Vec<String>,
    pub input: Sets,
    pub feature: String,
    pub origin: &'static str,
    /// Why its feature can't be changed.
    pub why: Option<String>,
}

pub fn takes(input: &[Set], letters: &[String]) -> bool {
    input.len() == letters.len() && input.iter().zip(letters).all(|(set, letter)| set.contains(letter))
}

/// Those of features that are on by default first, then those of the most letters; of equals the first one applies.
pub fn sorted(mut found: Vec<Found>) -> Vec<Found> {
    found.sort_by_key(|f| (off(&f.feature), Reverse(f.letters.len())));
    found
}

/// The rules of `rules` that join exactly `letters`.
pub fn joining(rules: &[Read], letters: &[String]) -> Vec<Found> {
    sorted(rules.iter().filter(|r| takes(&r.input, letters)).filter_map(|r| r.found(letters.to_vec())).collect())
}

pub fn auto(s: &Session, p: &Params) -> Result<(Arc<GlyphData>, AutoContext)> {
    let data = s.glyph_data()?;
    let cx = AutoContext::from_font(s.font()?, &data, None).map_err(|e| p.bad(e.to_string()))?;
    Ok((data, cx))
}

pub fn says(cx: &AutoContext, data: &GlyphData, name: &str, tag: &str, letters: &[String]) -> bool {
    rule_of_name(cx, data, name).is_some_and(|(t, l)| t == tag && l == letters)
}

// ── The rule ────────────────────────────────────────────────────────────────────────────────────

/// A ligature to write a rule for: its glyph, and what the rule takes at each place.
pub struct Wanted {
    pub input: Sets,
    pub glyph: String,
}

impl Wanted {
    pub fn of(letters: &[String], glyph: &str) -> Wanted {
        Wanted { input: letters.iter().map(|letter| Arc::new(vec![letter.clone()])).collect(), glyph: glyph.to_string() }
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
    // A class many rules name is gone through once for an entry.
    let mut seen = HashSet::new();
    for rule in rules.iter().filter(|r| r.everywhere) {
        let Some(entry) = rule.entry else { continue };
        let joins = rule.kind == RuleKind::Ligature;
        for set in &rule.results {
            if !seen.insert((Arc::as_ptr(set), entry, joins)) {
                continue;
            }
            for made in set.iter().filter(|made| joins || font.glyph(made).is_some_and(|g| g.unicodes.is_empty())) {
                let last = out.entry(made.as_str()).or_insert(entry);
                *last = (*last).max(entry);
            }
        }
    }
    out
}

/// The entry behind which a rule that takes `input` has to stand, because a letter is made there.
fn made_in(makers: &HashMap<&str, usize>, input: &[Set]) -> Option<usize> {
    input.iter().flat_map(|set| set.iter()).filter_map(|name| makers.get(name.as_str())).max().copied()
}

/// The entry of `tag` that the app writes, and is on.
fn generated_entry(font: &Font, tag: &str) -> Option<usize> {
    font.features.features.iter().position(|e| e.name == tag && e.automatic && !e.disabled)
}

/// Has the feature `tag` join the letters of each of `wanted`. When it fails, some of it may be written: the caller takes it back.
pub fn write_rules(s: &mut Session, p: &Params, cx: &AutoContext, data: &GlyphData, tag: &str, wanted: &[Wanted]) -> Result<()> {
    let mut rules = read_rules(s, &CHANGES)?;
    let own = generated_entry(s.font()?, tag);
    let (generated, rest): (Vec<&Wanted>, Vec<&Wanted>) = {
        let font = s.font()?;
        let entries = &font.features.features;
        // Shared code can hold a block of the feature.
        let by_hand =
            rules.iter().any(|r| r.entry.is_none() && r.feature == tag) || entries.iter().any(|e| e.name == tag && !e.automatic && !e.disabled);
        // A new entry comes last.
        let place = own.unwrap_or(entries.len());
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
        rules = read_rules(s, &CHANGES)?;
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
        rules = read_rules(s, &CHANGES)?;
    }
    let bridges = bridges(s.font()?, &rules, tag, wanted);
    join_all(s, p, LABEL, MAKER, &bridges)?;
    follow(s, tag)
}

// ── Letters that are joined already ─────────────────────────────────────────────────────────────

/// Most forms of one row of letters that get a rule, and most glyphs that are looked at to find them: what is left after them stays
/// as it is written.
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
type Row = (Sets, bool);

impl<'r> Lookups<'r> {
    fn new(rules: &'r [Read], tag: &str, wanted: &[Wanted]) -> Lookups<'r> {
        let asked: HashSet<(&str, &Sets)> = wanted.iter().map(|one| (one.glyph.as_str(), &one.input)).collect();
        let mut first: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut new = HashSet::new();
        for (i, rule) in rules.iter().enumerate() {
            let Some(glyph) = rule.joins().filter(|_| is_small(&rule.input)) else { continue };
            for name in rule.input.first().into_iter().flat_map(|set| set.iter()) {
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

    /// The rules of the lookup `step` that can join letters of `row` from its first one on, when that is `name`: the longest ones.
    fn longest(&mut self, step: usize, name: &str, row: &[Set]) -> Vec<(usize, &'r Read)> {
        let rules = self.rules;
        let all = self.first.get(name).map(Vec::as_slice).unwrap_or_default();
        let from = all.partition_point(|i| self.step(*i) < step);
        let here = all.iter().skip(from).filter_map(|i| Some((*i, rules.get(*i)?))).take_while(|(_, rule)| rule.step == step);
        let mut out: Vec<(usize, &'r Read)> = Vec::new();
        let mut looked = 0usize;
        for (i, rule) in here {
            looked = looked.saturating_add(size(&rule.input));
            let many = out.first().map_or(0, |(_, longest)| longest.input.len());
            let meets = |(a, b): (&Set, &Set)| Arc::ptr_eq(a, b) || a.iter().any(|name| b.contains(name));
            let fits = rule.input.len() >= many && rule.input.len() <= row.len() && rule.input.iter().zip(row).skip(1).all(meets);
            if fits {
                if rule.input.len() > many {
                    out.clear();
                }
                out.push((i, rule));
            }
        }
        self.left = self.left.saturating_sub(looked);
        out
    }

    /// The first lookup from `step` on that can begin with a letter of `sets`.
    fn next(&self, step: usize, sets: &[Set]) -> Option<usize> {
        let of = |name: &String| {
            let all = self.first.get(name.as_str())?;
            all.get(all.partition_point(|i| self.step(*i) < step)).map(|i| self.step(*i))
        };
        sets.iter().flat_map(|set| set.iter()).filter_map(of).min()
    }

    /// What the lookup `step` makes of `form`. It goes from the first letter to the last and takes the longest row it can; letters
    /// of one place that become different glyphs stay together where their rows are equally long. None where it joins no letters.
    fn applied(&mut self, step: usize, (sets, by_new): &Row) -> Vec<Row> {
        let mut out: Vec<Row> = Vec::new();
        // Each with how far into `sets` it is, and whether something was joined.
        let mut open: Vec<(Row, usize, bool)> = vec![((Sets::new(), *by_new), 0, false)];
        while let Some(((row, by_new), at, joined)) = open.pop() {
            let rest = sets.get(at..).unwrap_or_default();
            let Some(here) = rest.first() else {
                if joined {
                    out.push((row, by_new));
                }
                continue;
            };
            let mut made: BTreeMap<usize, (Vec<String>, bool)> = BTreeMap::new();
            let mut stays = false;
            for name in here.iter() {
                let longest = self.longest(step, name, rest);
                stays |= longest.is_empty();
                for (i, rule) in longest {
                    let (glyphs, is_new) = made.entry(rule.input.len()).or_default();
                    *is_new |= self.new.contains(&i);
                    glyphs.extend(rule.joins().filter(|glyph| !glyphs.iter().any(|name| name == glyph)).map(str::to_string));
                }
            }
            let with = |set: Set| -> Sets { row.iter().cloned().chain([set]).collect() };
            for (many, (glyphs, is_new)) in made {
                if out.len().saturating_add(open.len()) < MAX_FORMS {
                    open.push(((with(Arc::new(glyphs)), by_new || is_new), at.saturating_add(many.max(1)), true));
                }
            }
            if stays {
                open.push(((with(Arc::clone(here)), by_new), at.saturating_add(1), joined));
            }
        }
        out
    }

    /// What the lookups before `own` may have made of the letters it takes. A feature can be off, so each lookup leaves the
    /// letters as they were too.
    fn forms(&mut self, own: &Read) -> Vec<Row> {
        let mut out: Vec<Row> = vec![(own.input.clone(), false)];
        let mut from = 0;
        while self.left > 0 {
            self.left = self.left.saturating_sub(out.iter().map(|(sets, _)| size(sets)).fold(0, usize::saturating_add));
            let Some(step) = out.iter().filter_map(|(sets, _)| self.next(from, sets)).min().filter(|step| *step < own.step) else { break };
            let more: Vec<Row> = out.iter().flat_map(|form| self.applied(step, form)).collect();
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

fn size(sets: &[Set]) -> usize {
    sets.iter().map(|set| set.len()).fold(0, usize::saturating_add)
}

pub fn is_small(sets: &[Set]) -> bool {
    size(sets) <= MAX_TAKEN
}

/// The rules a font needs beside those just written into `tag`, because a lookup that comes earlier joins some of the letters:
/// where `t t` is a `t_t` by then, `t t t` needs a rule for `t_t t`. The new rules need them, and the ones the new rules come
/// before.
fn bridges(font: &Font, rules: &[Read], tag: &str, wanted: &[Wanted]) -> Vec<Join> {
    let mut lookups = Lookups::new(rules, tag, wanted);
    let touched: HashSet<&str> = wanted.iter().flat_map(|one| &one.input).flat_map(|set| set.iter()).map(String::as_str).collect();
    let mut ruled: HashSet<Sets> = rules.iter().filter(|r| r.joins().is_some()).map(|r| r.input.clone()).collect();
    let made = makers(rules, font);
    let mut out = Vec::new();
    for (i, own) in rules.iter().enumerate() {
        let Some(glyph) = own.joins().filter(|_| own.input.len() > 2 && is_small(&own.input)) else { continue };
        let is_new = lookups.new.contains(&i);
        let ours = !own.narrow && FEATURES.contains(&own.feature.as_str());
        if !is_new && !(ours && own.input.iter().flat_map(|set| set.iter()).any(|name| touched.contains(name.as_str()))) {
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
pub fn joined_before(rules: &[Read], font: &Font, tag: &str, letters: &[String]) -> Option<String> {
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
pub fn turned_off(font: &Font, tag: &str) -> Option<String> {
    let mut entries = font.features.features.iter().filter(|e| e.name == tag).peekable();
    (entries.peek().is_some() && entries.all(|e| e.disabled)).then(|| format!("the feature `{tag}` is turned off in Features"))
}

/// The rules for the glyphs of `added` whose names say they are ligatures. A rule that joins the letters already counts, in
/// whatever feature it stands. Returns those that a program shows only when somebody turns their feature on, and a message for
/// each feature that took none: the glyphs are there all the same.
pub fn lead_to(s: &mut Session, p: &Params, added: &[String]) -> Result<(Vec<String>, Vec<String>)> {
    let (data, cx) = auto(s, p)?;
    let (mut hidden, mut refused) = (Vec::new(), Vec::new());
    for tag in FEATURES {
        let mut wanted: Vec<(Vec<String>, &String)> =
            added.iter().filter_map(|name| Some((rule_of_name(&cx, &data, name).filter(|(t, _)| *t == tag)?.1, name))).collect();
        if wanted.is_empty() {
            continue;
        }
        let rules = read_rules(s, &CHANGES)?;
        let font = s.font()?;
        wanted.retain(|(letters, name)| {
            let there = joining(&rules, letters);
            hidden.extend(there.first().filter(|f| f.glyph == **name && off(&f.feature)).map(|f| f.glyph.clone()));
            let why = joined_before(&rules, font, tag, letters).filter(|_| there.is_empty());
            let takes_rule = there.is_empty() && why.is_none();
            refused.extend(why.map(|why| format!("no rule makes `{name}`: {why}")));
            takes_rule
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
