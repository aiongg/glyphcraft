//! The rules of the feature code as data (`docs/spec/12-feature-code.md` § 14).
//!
//! Commands: `font.features.rules`, and, in `features_rules_edit`, `font.features.addRule`, `setRule`,
//! `moveRule` and `removeRules`. Rows: `spec/inventory/23-feature-rules.toml`. The reading is
//! `glyphcraft_features::rules`.
//!
//! The query reads the stored code each time it is asked and keeps nothing. A page holds at most
//! [`MAX_PAGE`] rules; only the sets of its rules are read, unless `glyph` asks for the rules of one
//! glyph.

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use glyphcraft_features::rules::holds::{Exceptions, Idle};
use glyphcraft_features::rules::sets::{GlyphSet, Sets};
use glyphcraft_features::rules::{self, Build, EntryRules, Item, Pattern, Rule, RuleKind};
use glyphcraft_features::tokens::{self, TokenValue};
use glyphcraft_features::{EntryKind, EntryRef};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Features, Font, Snippet};
use serde_json::{Map, Value, json};

use super::features::kind_name;
use super::features_compile::{entry_json, entry_param, positions, snippet_of};
use super::*;
use crate::params::Params;
use crate::{Result, Session};

/// Most rules one page holds.
pub const MAX_PAGE: usize = 1_000;
/// Rules on a page when `limit` is left out.
const DEFAULT_PAGE: i64 = 200;
/// Most glyphs of one set a rule lists.
pub const MAX_SET_GLYPHS: usize = 5_000;
/// Glyphs of one set a rule lists when `glyphs` is left out.
const DEFAULT_SET_GLYPHS: i64 = 24;
/// Most characters of a rule's text.
const MAX_RULE_TEXT: usize = 2_000;
/// Most characters of the text of one letter or set of a rule.
const MAX_ITEM_TEXT: usize = 300;

const RULES: &str = "font.features.rules";

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "font.features.rules",
        "List Feature Rules",
        [],
        None,
        "{kind?: \"prefix\"|\"feature\", name?: string, index?: integer (the rules of one entry; default: every prefix, then every feature), feature?: string (a tag: the rules in its code and those of the lookups it runs), glyph?: string (the rules that name this glyph, itself or in a set), kinds?: [\"single\"|\"ligature\"|\"multiple\"|\"alternates\"|\"delete\"|\"contextual\"|\"exception\"|\"position\"|\"lookup\"|\"text\"], ids?: [id] (at most 1,000), from?: integer (default 0), limit?: 1–1,000 (default 200), glyphs?: 0–5,000 (default 24: the most glyphs listed for one set), included?: bool (default false: files the code includes are not read; true: read the rules in them too, in the place of the include. Refused when a file can't be read)} the rules of the feature code as it is stored, in the order they stand in, one page at a time → {total, from, next: integer|null, truncated: bool (the code holds more than 300,000 rules), rules: [{id (stays the same until the rule itself changes), entry: {kind, name, index}, feature: tag|null, usedIn: [tags whose code runs the rule's lookup], lookup: name|null, script|null, languages: [tags] (empty: all), flags: string (the lookup flags), condition: string|null, build: \"variable\"|\"static\"|null, disabled: bool, kind (contextual: only beside certain letters; exception: not beside them; text: not understood), change: kind|null (what a contextual rule does; null when it runs lookups), position: \"single\"|\"pair\"|\"cursive\"|\"markToBase\"|\"markToLigature\"|\"markToMark\"|\"contextual\"|null, reverse: bool, each: bool, before, input, after, results: [{text, class: name|null, glyphs: [names], count, complete: bool (false: part of the set could not be read), lookups: [names]}], also: [{before, input, after}], amounts: [{text, letter: index over before, input and after, mark: class|null, numbers: [n]|null}], runs: lookup name|null, origin: \"hand\"|\"app\"|\"generated\", maker: string|null, included: bool (its entry was read with files in it: the rule can't be changed here, and range, line and column count in that longer text), editable: bool, why: string|null (why it can't be changed and what to do), idle: {repair: bool (font.features.holdException can make it hold), why: string}|null (an exception that keeps no letter from any rule), range: [from, to] (bytes of the entry's code), line, column, text}], files?: [names of the files read, from the font's folder] (with included), file?: name|null (with included and feature: the file that holds the feature), code?: string (with included and feature: its blocks as written in the shared code and the files, then its entries; the names and generated code the compiler adds are left out)}",
        has_doc,
        list
    ).own_text(const { &["code", "text"] })]
}

/// What the rules of a font say about each other: which features run a named lookup.
pub(super) fn lookup_users(read: &[(EntryRef, EntryRules)], features: &Features) -> HashMap<String, BTreeSet<String>> {
    let mut inner: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut work: Vec<(&str, &str)> = Vec::new();
    for (entry, rules) in read {
        if snippet_of(features, *entry).is_none_or(|e| e.disabled) {
            continue;
        }
        for rule in &rules.rules {
            let letters = rule.pattern.before.iter().chain(&rule.pattern.input).chain(&rule.pattern.after);
            for name in letters.flat_map(|i| &i.lookups).chain(&rule.runs) {
                match (&rule.place.feature, &rule.place.lookup) {
                    (Some(feature), _) => work.push((feature.as_str(), name.as_str())),
                    (None, Some(lookup)) => inner.entry(lookup.as_str()).or_default().push(name.as_str()),
                    (None, None) => {}
                }
            }
        }
    }
    let mut out: HashMap<String, BTreeSet<String>> = HashMap::new();
    while let Some((feature, name)) = work.pop() {
        if out.entry(name.to_string()).or_default().insert(feature.to_string()) {
            work.extend(inner.get(name).into_iter().flatten().map(|next| (feature, *next)));
        }
    }
    out
}

/// At most `max` characters of `text`, with `…` for what is left out.
fn short(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", text.get(..at).unwrap_or_default()),
        None => text.to_string(),
    }
}

/// Why a statement that is no rule cannot be changed by a command.
pub(super) const NOT_A_RULE: &str = "this part of the code can't be read as a rule: change it in the code (font.features.setCode)";

/// Why a rule of a generated entry cannot be changed, and what to do.
pub(super) fn generated(entry: &Snippet, kind: EntryKind) -> String {
    format!(
        "the {} `{}` is written by the app from the names of the glyphs, and the next Update would undo a change: pass `takeOver: true`, or turn off Generate Feature Automatically (font.features.setAutomatic). Its code is then yours, and Update leaves it alone",
        kind_name(kind),
        entry.name
    )
}

/// Why the rule cannot be changed by a command and what to do instead; `None` when it can.
fn why_not(entry: &Snippet, kind: EntryKind, rule: &Rule, placed: bool) -> Option<String> {
    if placed {
        return Some("it is read with the included files in its place. A rule of a file is changed in that file; one of the font can be changed when the rules are read without `included`".to_string());
    }
    if entry.automatic {
        return Some(generated(entry, kind));
    }
    (rule.kind == RuleKind::Text).then(|| NOT_A_RULE.to_string())
}

/// The numbers of an amount written as plain numbers: `-20`, `<0 0 -20 0>`.
fn numbers(text: &str) -> Option<Vec<i32>> {
    let inner = text.strip_prefix('<').and_then(|t| t.strip_suffix('>')).unwrap_or(text);
    inner.split_whitespace().map(|n| n.parse::<i32>().ok()).collect()
}

/// What one page's rules are written with.
struct Writer<'a, 's> {
    features: &'s Features,
    sets: &'s mut Sets<'a>,
    users: &'s HashMap<String, BTreeSet<String>>,
    /// Most glyphs listed for one set.
    glyphs: usize,
    /// The exceptions without effect, by id.
    idle: HashMap<&'s str, Idle>,
    /// The entries that hold text of included files.
    placed: Option<&'s HashSet<EntryRef>>,
}

/// Why an exception is without effect, and what to do.
pub(super) fn says_idle(idle: Idle) -> &'static str {
    if idle.repair {
        "this exception has no effect: it only keeps letters from the contextual rules behind it in its own lookup, and the rules that change its letters stand in others. font.features.holdException makes them keep to it"
    } else {
        "this exception has no effect: no contextual rule behind it in its lookup changes its letters"
    }
}

impl Writer<'_, '_> {
    fn item(&mut self, entry: EntryRef, code: &str, item: &Item) -> Value {
        let GlyphSet { names, complete } = self.sets.item(entry, code, item);
        json!({
            "text": short(code.get(item.span.clone()).unwrap_or_default(), MAX_ITEM_TEXT),
            "class": item.class,
            "glyphs": names.iter().take(self.glyphs).collect::<Vec<_>>(),
            "count": names.len(),
            "complete": complete,
            "lookups": item.lookups,
        })
    }

    fn items(&mut self, entry: EntryRef, code: &str, items: &[Item]) -> Vec<Value> {
        items.iter().map(|i| self.item(entry, code, i)).collect()
    }

    fn pattern(&mut self, entry: EntryRef, code: &str, pattern: &Pattern) -> Map<String, Value> {
        let mut out = Map::new();
        for (key, items) in [("before", &pattern.before), ("input", &pattern.input), ("after", &pattern.after)] {
            out.insert(key.to_string(), Value::Array(self.items(entry, code, items)));
        }
        out
    }

    fn rule(&mut self, rule: &Rule, (line, column): (usize, usize)) -> Option<Value> {
        let snippet = snippet_of(self.features, rule.entry)?;
        let code = snippet.code.as_str();
        let place = &rule.place;
        let at = |range: &std::ops::Range<usize>| code.get(range.clone()).unwrap_or_default();
        let amounts: Vec<Value> = rule
            .amounts
            .iter()
            .map(|a| json!({ "text": short(at(&a.span), MAX_ITEM_TEXT), "letter": a.item, "mark": a.mark, "numbers": numbers(at(&a.span)) }))
            .collect();
        let origin = if snippet.automatic {
            "generated"
        } else if rule.maker.is_some() {
            "app"
        } else {
            "hand"
        };
        let build = match place.build {
            Build::Every => None,
            Build::Variable => Some("variable"),
            Build::Static => Some("static"),
        };
        let placed = self.placed.is_some_and(|entries| entries.contains(&rule.entry));
        let why = why_not(snippet, rule.entry.kind, rule, placed);
        let users = place.lookup.as_ref().and_then(|l| self.users.get(l));
        let mut out = json!({
            "id": rule.id,
            "entry": entry_json(self.features, rule.entry),
            "feature": place.feature,
            "usedIn": users.into_iter().flatten().collect::<Vec<_>>(),
            "lookup": place.lookup,
            "script": place.script,
            "languages": place.languages,
            "flags": place.flags,
            "condition": place.condition,
            "build": build,
            "disabled": snippet.disabled,
            "kind": rule.kind.label(),
            "change": rule.change.map(RuleKind::label),
            "position": rule.position.map(rules::Position::label),
            "reverse": rule.reverse,
            "each": rule.each,
            "amounts": amounts,
            "runs": rule.runs,
            "origin": origin,
            "maker": rule.maker,
            "included": placed,
            "editable": why.is_none(),
            "why": why,
            "idle": self.idle.get(rule.id.as_str()).map(|i| {
                let idle = Idle { repair: i.repair && !placed };
                json!({ "repair": idle.repair, "why": says_idle(idle) })
            }),
            "range": [rule.span.start, rule.span.end],
            "line": line,
            "column": column,
            "text": short(at(&rule.span), MAX_RULE_TEXT),
        });
        let letters = self.pattern(rule.entry, code, &rule.pattern);
        let also: Vec<Value> = rule.also.iter().map(|p| Value::Object(self.pattern(rule.entry, code, p))).collect();
        let results = self.items(rule.entry, code, &rule.results);
        let object = out.as_object_mut()?;
        object.extend(letters);
        object.insert("also".into(), Value::Array(also));
        object.insert("results".into(), Value::Array(results));
        Some(out)
    }
}

fn list(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new(RULES, raw)?;
    let data = s.glyph_data()?;
    let font = s.font()?;
    let placed = if p.bool_or("included", false)? {
        let doc = s.doc()?;
        let dir = doc.path.as_deref().and_then(super::shared::source_feature_dir);
        let from = super::features_compile::Includes { dir: dir.as_deref(), texts: doc.changed_includes() };
        Some(super::features_io::with_files(&font.features, &from).map_err(|e| p.bad(e))?)
    } else {
        None
    };
    let features: &Features = placed.as_ref().map_or(&font.features, |placed| &placed.features);
    let entry = entry_param(&p, features, false)?;
    if entry.is_some_and(|e| e.kind == EntryKind::Class) {
        return Err(p.bad("a class holds no rules: `kind` is \"prefix\" or \"feature\""));
    }
    let feature = p.opt_str("feature")?;
    let glyph = p.opt_str("glyph")?;
    let kinds = match p.opt_strings("kinds")? {
        None => None,
        Some(names) => {
            let find = |name: &str| RuleKind::ALL.into_iter().find(|k| k.label() == name);
            let mut kinds = HashSet::new();
            for name in names {
                kinds.insert(find(name).ok_or_else(|| p.bad(format!("`kinds`: there is no kind of rule `{name}`")))?);
            }
            Some(kinds)
        }
    };
    let ids: Option<HashSet<&str>> = p.opt_strings("ids")?.map(|ids| ids.into_iter().collect());
    if ids.as_ref().is_some_and(|ids| ids.len() > MAX_PAGE) {
        return Err(p.bad(format!("`ids` holds more than {MAX_PAGE} ids")));
    }
    let from = p.opt_int("from", 0, rules::MAX_RULES as i64)?.unwrap_or(0) as usize;
    let limit = p.opt_int("limit", 1, MAX_PAGE as i64)?.unwrap_or(DEFAULT_PAGE) as usize;
    let glyphs = p.opt_int("glyphs", 0, MAX_SET_GLYPHS as i64)?.unwrap_or(DEFAULT_SET_GLYPHS) as usize;

    let read = rules::read_all(features);
    let asks = Asks { entry, feature, glyph, kinds, ids, from, limit, glyphs, placed: placed.as_ref().map(|p| &p.entries) };
    let mut page = with_sets(font, &data, features, &read, |sets| page_of(features, &read, sets, &asks));
    if let (Some(placed), Some(page)) = (&placed, page.as_object_mut()) {
        page.insert("files".into(), json!(placed.files()));
        if let Some(tag) = feature {
            page.insert("file".into(), json!(placed.file_of(tag)));
            page.insert("code".into(), json!(placed.code_of(tag)));
        }
    }
    Ok(page)
}

/// What a query asks for.
struct Asks<'p> {
    entry: Option<EntryRef>,
    feature: Option<&'p str>,
    glyph: Option<&'p str>,
    kinds: Option<HashSet<RuleKind>>,
    ids: Option<HashSet<&'p str>>,
    from: usize,
    limit: usize,
    /// Most glyphs listed for one set.
    glyphs: usize,
    placed: Option<&'p HashSet<EntryRef>>,
}

/// `f` with the glyphs behind the letters of `read`, the rules of `features`: the code of `font`, or code to replace it.
pub(super) fn with_sets<R>(
    font: &Font,
    data: &GlyphData,
    features: &Features,
    read: &[(EntryRef, EntryRules)],
    f: impl FnOnce(&mut Sets<'_>) -> R,
) -> R {
    let names: HashSet<&str> = font.glyphs.as_arcs().iter().map(|g| g.name.as_str()).collect();
    let known = |name: &str| names.contains(name);
    // The values of the first master, read when a `$[…]` token asks for them.
    let values = OnceCell::new();
    let tokens_read: RefCell<HashMap<String, Option<Vec<String>>>> = RefCell::new(HashMap::new());
    let token = |text: &str| -> Option<Vec<String>> {
        if let Some(done) = tokens_read.borrow().get(text) {
            return done.clone();
        }
        let values = values.get_or_init(|| {
            let master = font.default_master().ok()?.id.clone();
            glyphcraft_compile::token_values(font, data, &master).ok()
        });
        let found = values.as_ref().and_then(|v| match tokens::evaluate(text, v) {
            Ok(TokenValue::Glyphs(glyphs)) => Some(glyphs),
            _ => None,
        });
        tokens_read.borrow_mut().insert(text.to_string(), found.clone());
        found
    };
    f(&mut Sets::new(features, read, &known, &token))
}

/// The page of `read` that is asked for.
fn page_of(features: &Features, read: &[(EntryRef, EntryRules)], sets: &mut Sets<'_>, asks: &Asks<'_>) -> Value {
    let Asks { entry, feature, glyph, kinds, ids, from, limit, glyphs, placed } = asks;
    let users = lookup_users(read, features);
    let mut picked: Vec<&Rule> = Vec::new();
    for rule in read.iter().filter(|(e, _)| entry.is_none_or(|only| only == *e)).flat_map(|(_, r)| &r.rules) {
        let place = &rule.place;
        let in_feature = |tag: &str| {
            place.feature.as_deref() == Some(tag) || place.lookup.as_ref().and_then(|l| users.get(l)).is_some_and(|tags| tags.contains(tag))
        };
        if feature.is_some_and(|tag| !in_feature(tag))
            || kinds.as_ref().is_some_and(|k| !k.contains(&rule.kind))
            || ids.as_ref().is_some_and(|ids| !ids.contains(rule.id.as_str()))
        {
            continue;
        }
        if let Some(name) = *glyph {
            let code = snippet_of(features, rule.entry).map_or("", |e| e.code.as_str());
            let patterns = std::iter::once(&rule.pattern).chain(&rule.also);
            let mut letters = patterns.flat_map(|l| l.before.iter().chain(&l.input).chain(&l.after)).chain(&rule.results);
            if !letters.any(|i| sets.item(rule.entry, code, i).names.iter().any(|n| n == name)) {
                continue;
            }
        }
        picked.push(rule);
    }

    let page: Vec<&Rule> = picked.iter().skip(*from).take(*limit).copied().collect();
    let mut starts: BTreeMap<EntryRef, Vec<usize>> = BTreeMap::new();
    for rule in &page {
        starts.entry(rule.entry).or_default().push(rule.span.start);
    }
    // The rules of a page stand in the order of their entries and of their places in them.
    let mut lines: HashMap<(EntryRef, usize), (usize, usize)> = HashMap::new();
    for (entry, starts) in &starts {
        let code = snippet_of(features, *entry).map_or("", |e| e.code.as_str());
        lines.extend(starts.iter().zip(positions(code, starts)).map(|(at, line)| ((*entry, *at), line)));
    }
    let mut idle: HashMap<&str, Idle> = HashMap::new();
    for (entry, rules) in read {
        let shown: HashSet<&str> = page.iter().filter(|r| r.entry == *entry && r.kind == RuleKind::Exception).map(|r| r.id.as_str()).collect();
        if let Some(e) = snippet_of(features, *entry).filter(|_| !shown.is_empty()) {
            let mut look = Exceptions::new(*entry, &e.code, rules, sets);
            for (at, rule) in rules.rules.iter().enumerate().filter(|(_, r)| shown.contains(r.id.as_str())) {
                idle.extend(look.idle(at).map(|i| (rule.id.as_str(), i)));
            }
        }
    }
    let mut writer = Writer { features, sets, users: &users, glyphs: *glyphs, idle, placed: *placed };
    let rules: Vec<Value> = page.iter().filter_map(|r| writer.rule(r, lines.get(&(r.entry, r.span.start)).copied().unwrap_or((1, 1)))).collect();
    let next = from.saturating_add(page.len());
    json!({
        "total": picked.len(),
        "from": from,
        "next": (next < picked.len()).then_some(next),
        "truncated": read.iter().any(|(_, r)| r.truncated),
        "rules": rules,
    })
}
