//! Adding, changing, moving and taking out one rule of the feature code
//! (`docs/spec/12-feature-code.md` § 14).
//!
//! Commands: `font.features.addRule`, `setRule`, `duplicateRule`, `moveRule`, `removeRules`,
//! `holdException`. The text is written by `glyphcraft_features::rules::edit`.
//!
//! Each command writes the new code into a copy of the entries and compiles it ([`accept`]) before
//! the font changes, one undo step. Before that [`settle`] writes what the exceptions of the entry need to
//! hold (`glyphcraft_features::rules::holds`): it touches rules the app made, and rules by hand only for
//! `font.features.holdException`. Where the stored code has errors already, only an error in the
//! edited rule refuses the edit, so broken code can be mended rule by rule.

pub use glyphcraft_engine_base::cmd::features_rules_edit::*;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_features::rules::edit::{self, Beside, Change, Edited, Parts, Target};
use glyphcraft_features::rules::holds::Exceptions;
use glyphcraft_features::rules::words::{self, END, Edges, INSIDE, LETTERS, START};
use glyphcraft_features::rules::{self, EntryRules, MAX_MAKER, MAX_RULE_NAME, MAX_RULES, Rule, RuleKind, off};
use glyphcraft_features::{EntryKind, EntryRef, MAX_ENTRIES, MAX_ENTRY_BYTES, auto, tokens_predicate};
use glyphcraft_glyphquery::predicate;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Features, Font, Snippet};
use serde_json::{Value, json};

use super::features::{auto_context, entry_count, feature_error, group, name_problem, snippet_mut};
use super::features_compile::{entry_json, positions, snippet_of};
use super::features_rules::{MAX_PAGE, MAX_SET_GLYPHS, NOT_A_RULE, generated, with_sets};
use super::*;
use crate::params::Params;
use crate::{Result, Session};

/// Most characters of a rule a message quotes.
const MAX_QUOTED: usize = 200;

const MAX_UNHELD: usize = 5;

/// The maker of a rule when none is named.
const MAKER: &str = "Features";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "font.features.addRule",
            "Add Feature Rule",
            [],
            None,
            "{feature: tag (made when the font has none) | above: rule id | below: rule id, input: [letter] (what changes; a letter is a glyph name, \"@Class\", \"$[…]\" (the glyphs a condition fits, such as $[category == \"Number\"]) or a list of them), results?: [letter] (one for several, several for one, or one for one; [] takes the letters away; needed unless exception), choice?: bool (default false: the results are one list to choose from), before?: [letter], after?: [letter] (change it only beside these; \"<start>\" in before is the start of a word and \"<end>\" in after its end, alone or in the list of the one letter there: letters and figures make a word, an apostrophe between two letters does not end it, a hyphen does), name?: string (at most 100 characters), active?: bool (default true; false: written switched off, as a comment), exception?: bool (default false: leave the letters as they are beside before and after), script?: tag, language?: tag (with script; default: every language), maker?: string (default \"Features\": the part of the app the rule belongs to), takeOver?: bool (default false: make a generated feature one written by hand)} write a rule into the feature's code, between comments that name its maker: a rule beside certain letters before the general ones, a longer one before a shorter one; above and below put it beside a rule instead. A rule of the app that changes a letter an exception before it keeps is marked and stands in the lookup of the exception, so that it keeps to it; warnings name the rules on which an exception has no effect. A rule for the start or end of a word is a lookup of its own, and the automatic classes WordLetters and InsideWord are added with it when the font has none. A class or condition that new glyphs can join is refused for the letter that changes beside others, unless all become one glyph. The rest of the code stays as it is. The code is compiled first; when it does not compile, nothing changes and the message says why → {id, entry: {kind, name, index}, range: [from, to], line, column, text, warnings: [string], added: bool (the feature is new), tookOver: bool, disabled: bool (the feature is turned off)}",
            has_doc,
            add_rule
        ).own_text(const { &["text"] }),
        cmd!(
            "font.features.setRule",
            "Change Feature Rule",
            [],
            None,
            "{id: rule id, before?: [letter], input?: [letter], after?: [letter], results?: [letter], choice?: bool, name?: string (\"\" takes the name away), active?: bool (false switches the rule off: it stays where it is, as a comment, and true puts it back as it was), takeOver?: bool (default false)} change parts of one rule (letters as for font.features.addRule, \"<start>\" and \"<end>\" too); a part left out stays as it is written, [] takes it away. Everything else in the code stays as it is. Moving and spacing rules, rules that run named lookups on their letters and statements that are no rules are refused, and so is a rule in generated code without takeOver. The code is compiled first; when it does not compile, nothing changes and the message says why → {id (a changed rule has a new one), entry, range, line, column, text, warnings: [string], tookOver: bool, disabled: bool}",
            has_doc,
            set_rule
        ).own_text(const { &["text"] }),
        cmd!(
            "font.features.duplicateRule",
            "Duplicate Feature Rule",
            [],
            None,
            "{id: rule id, takeOver?: bool (default false)} write the rule once more right below itself, as it is written, with its name and switched off when it is off. The first of the two takes the letters until one of them is changed. The code is compiled first; when it does not compile, nothing changes and the message says why → {id (of the copy), entry, range, line, column, text, warnings: [string], tookOver: bool, disabled: bool}",
            has_doc,
            duplicate_rule
        ).own_text(const { &["text"] }),
        cmd!(
            "font.features.moveRule",
            "Move Feature Rule",
            [],
            None,
            "{id: rule id, above: rule id | below: rule id, takeOver?: bool (default false)} put a rule above or below another one of the same lookup, language, flags and condition: of two rules that could change a letter the first one does. The code is compiled first; when it does not compile, nothing changes and the message says why → {id, entry, range, line, column, text, warnings: [string], tookOver: bool, disabled: bool}",
            has_doc,
            move_rule
        ).own_text(const { &["text"] }),
        cmd!(
            "font.features.removeRules",
            "Remove Feature Rules",
            [],
            None,
            "{ids: [rule id] (at most 1,000), takeOver?: bool (default false)} take rules out of the code. Comments and everything else stay; the comments that name a maker go with the last rule between them, and a feature that held nothing but rules made by the app goes with its last rule. The code is compiled first; when it does not compile, nothing changes and the message says why → {removed: n, removedEntries: [{kind, name}], tookOver: bool}",
            has_doc,
            remove_rules
        ),
        cmd!(
            "font.features.holdException",
            "Make Exception Hold",
            [],
            None,
            "{id: rule id of an exception that has no effect (idle in font.features.rules), takeOver?: bool (default false)} mark the replacements that change its letters for the same language, lookup and flags, those written by hand included, and bring them behind it into its lookup, so that they keep to it. Refused when that would change what another rule does. The code is compiled first; when it does not compile, nothing changes and the message says why → {id, entry, range, line, column, text, warnings: [string], tookOver: bool, disabled: bool}",
            has_doc,
            hold_exception
        ).own_text(const { &["text"] }),
    ]
}

// ── Parameters ──────────────────────────────────────────────────────────────────────────────────

/// One glyph or class of `key`, as the code spells it.
fn letter(p: &Params, key: &str, font: &Font, name: &str) -> Result<String> {
    if let Some(class) = name.strip_prefix('@') {
        if let Some(problem) = name_problem(EntryKind::Class, class) {
            return Err(p.bad(format!("`{key}`: {problem}")));
        }
    } else if name.starts_with("$[") {
        let inner = name.get(2..name.len().saturating_sub(1)).unwrap_or_default();
        if tokens_predicate::token_len(name, 0) != Some(name.len()) || name.chars().any(char::is_control) {
            return Err(p.bad(format!("`{key}`: `{}` is not one condition of the form `$[…]` on one line", quoted(name))));
        }
        predicate::parse(inner).map_err(|e| p.bad(format!("`{key}`: `{}` can't be read: {e}", quoted(name))))?;
        return Ok(name.to_string());
    } else if font.glyph(name).is_none() {
        return Err(p.bad(format!("`{key}`: there is no glyph `{name}`")));
    }
    edit::letter(name).ok_or_else(|| p.bad(format!("`{key}`: feature code can't write the name `{name}`")))
}

/// The letters of one side of a rule, and whether the start or end of a word is among them.
#[derive(Debug, Default)]
struct Side {
    letters: Vec<String>,
    edge: bool,
}

const ONE_PLACE: &str = "the start or end of a word stands for one place: put it into one list with the letters that do as well";

/// What `key` gives for the letters before or after, where `edge` stands for the start or end of a word.
fn side(p: &Params, key: &str, font: &Font, edge: &str) -> Result<Option<Side>> {
    let is_edge = |v: &Value| v.as_str() == Some(edge);
    let has_edge = |v: &Value| is_edge(v) || v.as_array().is_some_and(|list| list.iter().any(is_edge));
    let Some(items) = p.opt_array(key)?.filter(|items| items.iter().any(has_edge)) else {
        return Ok(letters(p, key, font)?.map(|letters| Side { letters, edge: false }));
    };
    let [item] = items.as_slice() else { return Err(p.bad(format!("`{key}`: {ONE_PLACE}"))) };
    let others: Vec<Value> = item.as_array().into_iter().flatten().filter(|v| !is_edge(v)).cloned().collect();
    let letters = if others.is_empty() { Vec::new() } else { read_letters(p, key, font, &[Value::Array(others)])? };
    Ok(Some(Side { letters, edge: true }))
}

/// The letters of `key`: glyph names, `@Class` names, `$[…]` conditions and lists of them.
fn letters(p: &Params, key: &str, font: &Font) -> Result<Option<Vec<String>>> {
    p.opt_array(key)?.map(|items| read_letters(p, key, font, items)).transpose()
}

fn read_letters(p: &Params, key: &str, font: &Font, items: &[Value]) -> Result<Vec<String>> {
    if items.len() > rules::MAX_ITEMS {
        return Err(p.bad(format!("`{key}` holds more than {} glyphs", rules::MAX_ITEMS)));
    }
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::String(name) => {
                let one = letter(p, key, font, name)?;
                // A condition stands for glyphs only inside of brackets.
                out.push(if one.starts_with("$[") { edit::letters(&[one]) } else { one });
            }
            Value::Array(names) => {
                if names.is_empty() || names.len() > MAX_SET_GLYPHS {
                    return Err(p.bad(format!("a list in `{key}` holds 1 to {MAX_SET_GLYPHS} glyphs, got {}", names.len())));
                }
                let mut list = Vec::with_capacity(names.len());
                for name in names {
                    let name = name.as_str().ok_or_else(|| p.bad(format!("a list in `{key}` holds glyph names and \"@Class\" names")))?;
                    list.push(letter(p, key, font, name)?);
                }
                out.push(edit::letters(&list));
            }
            _ => return Err(p.bad(format!("`{key}` holds glyph names, \"@Class\" names and lists of them"))),
        }
    }
    Ok(out)
}

/// A script or language tag.
fn tag<'a>(p: &Params<'a>, key: &str) -> Result<Option<&'a str>> {
    let Some(tag) = p.opt_str(key)? else { return Ok(None) };
    if tag.is_empty() || tag.len() > 4 || !tag.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(p.bad(format!("`{key}` is a tag of one to four letters or digits, got `{tag}`")));
    }
    Ok(Some(tag))
}

fn maker<'a>(p: &Params<'a>) -> Result<&'a str> {
    let name = p.opt_str("maker")?.unwrap_or(MAKER).trim();
    if name.is_empty() || name.chars().count() > MAX_MAKER || name.chars().any(char::is_control) {
        return Err(p.bad(format!("`maker` is a name of 1 to {MAX_MAKER} characters on one line")));
    }
    Ok(name)
}

/// The name of a rule; empty: none.
fn rule_name<'a>(p: &Params<'a>) -> Result<Option<&'a str>> {
    let Some(name) = p.opt_str("name")?.map(str::trim) else { return Ok(None) };
    if name.chars().count() > MAX_RULE_NAME || name.chars().any(char::is_control) {
        return Err(p.bad(format!("`name` is a name of at most {MAX_RULE_NAME} characters on one line")));
    }
    Ok(Some(name))
}

fn no_rule(p: &Params, id: &str) -> crate::EngineError {
    p.bad(format!(
        "there is no rule `{}`: it was changed or taken out since it was read (font.features.rules gives the rules as they are)",
        quoted(id)
    ))
}

/// The rule `id` with the rules of its entry.
fn find(p: &Params, features: &Features, id: &str) -> Result<(EntryRules, usize)> {
    rules::find(features, id).ok_or_else(|| no_rule(p, id))
}

fn rule_at<'r>(p: &Params, read: &'r EntryRules, at: usize) -> Result<&'r Rule> {
    read.rules.get(at).ok_or_else(|| p.bad("the rule is gone"))
}

/// The rule that `above` or `below` names, if one of them is given.
fn beside(p: &Params, features: &Features) -> Result<Option<(EntryRules, Beside)>> {
    match (p.opt_str("above")?, p.opt_str("below")?) {
        (None, None) => Ok(None),
        (Some(_), Some(_)) => Err(p.bad("give `above` or `below`, not both")),
        (Some(id), None) => find(p, features, id).map(|(read, at)| Some((read, Beside::Above(at)))),
        (None, Some(id)) => find(p, features, id).map(|(read, at)| Some((read, Beside::Below(at)))),
    }
}

fn quoted(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(MAX_QUOTED) {
        Some((at, _)) => format!("{}…", line.get(..at).unwrap_or_default()),
        None => line,
    }
}

/// Refuses a generated entry unless `take_over`; whether it is taken over.
fn own(p: &Params, entry: &Snippet, kind: EntryKind, take_over: bool) -> Result<bool> {
    if entry.automatic && !take_over {
        return Err(p.bad(generated(entry, kind)));
    }
    Ok(entry.automatic)
}

/// What the edited rule at `at` and the exceptions of its entry do not do for each other, one sentence each.
fn unheld(s: &Session, next: &Features, entry: EntryRef, at: usize) -> Result<Vec<String>> {
    let (font, data) = (s.font()?, s.glyph_data()?);
    let Some(code) = snippet_of(next, entry).map(|e| e.code.as_str()).filter(|code| code.contains("ignore")) else { return Ok(Vec::new()) };
    let read = rules::read_all(next);
    let Some((_, rules)) = read.iter().find(|(e, _)| *e == entry) else { return Ok(Vec::new()) };
    let others = with_sets(font, &data, next, &read, |sets| Exceptions::new(entry, code, rules, sets).unheld(at));
    let text = |i: usize| rules.rules.get(i).map(|r| called(code, r)).unwrap_or_default();
    let is_exception = rules.rules.get(at).is_some_and(|r| r.kind == RuleKind::Exception);
    let says = |other: usize| {
        let (exception, rule) = if is_exception { (at, other) } else { (other, at) };
        format!("the exception {} has no effect on {}", text(exception), text(rule))
    };
    let mut out: Vec<String> = others.into_iter().take(MAX_UNHELD).map(says).collect();
    // A lookup of its own between an exception and the rules it is for parts them.
    if rules.rules.get(at).is_some_and(|r| r.edges.any() && !r.is_off()) {
        out.extend(parted(font, &data, next, &read, entry, code, rules, at));
        out.truncate(MAX_UNHELD);
    }
    Ok(out)
}

/// A rule as a message names it: its text, or what it is for when that is a whole lookup.
fn called(code: &str, rule: &Rule) -> String {
    if rule.edges.any() {
        let input = rule.pattern.input.first().and_then(|i| code.get(i.span.clone())).unwrap_or_default();
        return format!("the rule that changes `{}` at the start or end of a word", quoted(input));
    }
    format!("`{}`", quoted(code.get(rule.span.clone()).unwrap_or_default()))
}

/// The rules below the one at `at` that an exception above it no longer reaches, one sentence each.
#[allow(clippy::too_many_arguments)]
fn parted(
    font: &Font,
    data: &GlyphData,
    next: &Features,
    read: &[(EntryRef, EntryRules)],
    entry: EntryRef,
    code: &str,
    rules: &EntryRules,
    at: usize,
) -> Vec<String> {
    let above = rules.rules.iter().enumerate().take(at).filter(|(_, r)| r.kind == RuleKind::Exception && !r.is_off());
    let above: Vec<usize> = above.map(|(n, _)| n).collect();
    let text = |i: usize| rules.rules.get(i).map(|r| called(code, r)).unwrap_or_default();
    with_sets(font, data, next, read, |sets| {
        let mut look = Exceptions::new(entry, code, rules, sets);
        let mut out = Vec::new();
        for exception in above {
            for other in look.unheld(exception).into_iter().filter(|other| *other > at) {
                if out.len() >= MAX_UNHELD {
                    return out;
                }
                out.push(format!(
                    "the exception {} has no effect on {}, below this rule for the start or end of a word",
                    text(exception),
                    text(other)
                ));
            }
        }
        out
    })
}

// ── The start and end of a word, live classes ───────────────────────────────────────────────────

/// Adds the classes of what a word is made of to `next` when the font has none.
fn word_classes(s: &Session, p: &Params, next: &mut Features) -> Result<()> {
    let read = rules::read_all(next);
    let in_code = |name: &str| read.iter().any(|(_, r)| r.classes.iter().any(|c| c.name == name));
    let missing: Vec<&str> = [LETTERS, INSIDE].into_iter().filter(|name| !in_code(name)).collect();
    let mut cx = None;
    for name in missing {
        match next.classes.iter().find(|c| c.name.trim_start_matches('@') == name) {
            Some(class) if class.disabled => {
                return Err(
                    p.bad(format!("the class `{name}` says what a word is made of, and it is turned off: turn it on (font.features.setDisabled)"))
                );
            }
            Some(_) => continue,
            None => {}
        }
        if entry_count(next) >= MAX_ENTRIES {
            return Err(p.bad(format!("the font already has {MAX_ENTRIES} prefixes, classes and features")));
        }
        if cx.is_none() {
            cx = Some(auto_context(s, p)?);
        }
        let Some(cx) = &cx else { continue };
        let code = auto::generated_code(cx, EntryKind::Class, name).map_err(|e| feature_error(p, e))?;
        let code = code.ok_or_else(|| p.bad("the font has no letters and no figures, so no word starts or ends in it"))?;
        next.classes.push(Snippet { name: name.to_string(), code, automatic: true, ..Snippet::default() });
    }
    Ok(())
}

/// Whether marks can be passed over: the rule names none itself.
fn skips_marks(s: &Session, next: &Features, parts: &Parts) -> Result<bool> {
    let (font, data) = (s.font()?, s.glyph_data()?);
    let read = rules::read_all(next);
    Ok(with_sets(font, &data, next, &read, |sets| {
        let marks: HashSet<String> = sets.of_token("$[category == \"Mark\"]").into_iter().flatten().collect();
        let mut letters = parts.before.iter().chain(&parts.input).chain(&parts.after);
        !letters.any(|text| sets.of_text(text).names.iter().any(|name| marks.contains(name)))
    }))
}

/// Refuses a class or condition that new glyphs can join where glyphs are paired with others by their place.
fn no_live_pairs(s: &Session, p: &Params, next: &Features, parts: &Parts) -> Result<()> {
    let around = parts.edges.any() || !parts.before.is_empty() || !parts.after.is_empty();
    let [result] = parts.results.as_slice() else { return Ok(()) };
    if !around || parts.exception || parts.choice || !result.starts_with(['@', '[', '$']) {
        return Ok(());
    }
    let (font, data) = (s.font()?, s.glyph_data()?);
    let read = rules::read_all(next);
    let live = with_sets(font, &data, next, &read, |sets| parts.input.iter().chain([result]).find_map(|text| sets.live_part(text)));
    match live {
        Some(live) => Err(p.bad(format!(
            "glyphs that are added to the font can join `{}`, and then the glyphs that change and those they become would no longer be equally many: name the glyphs one by one, or let all of them become one glyph",
            quoted(&live)
        ))),
        None => Ok(()),
    }
}

fn hold_exception(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.holdException", raw)?;
    let (font, data) = (s.font()?, s.glyph_data()?);
    let take_over = p.bool_or("takeOver", false)?;
    let id = p.str("id")?;
    let (read, at) = find(&p, &font.features, id)?;
    let rule = rule_at(&p, &read, at)?;
    if rule.kind != RuleKind::Exception {
        return Err(p.bad("this rule is no exception"));
    }
    if rule.is_off() {
        return Err(p.bad("this exception is switched off: switch it on first (font.features.setRule with `active`)"));
    }
    let entry = rule.entry;
    let all = rules::read_all(&font.features);
    let mut next = font.features.as_ref().clone();
    let snippet = snippet_of(&font.features, entry).ok_or_else(|| p.bad("the entry is gone"))?;
    let took_over = own(&p, snippet, entry.kind, take_over)?;
    let keeps = with_sets(font, &data, &font.features, &all, |sets| Exceptions::new(entry, &snippet.code, &read, sets).could_keep(at));
    let Some(first) = keeps.first().copied() else {
        return Err(p.bad("no replacement for the same language, lookup and flags changes the letters this exception keeps"));
    };
    // Behind the replacements an exception comes too late: it goes above the first of them.
    let mut edited = Edited { code: snippet.code.clone(), rule: rule.span.clone() };
    if keeps.iter().all(|other| *other < at) {
        edited = edit::move_rule(entry, snippet, &read, at, Beside::Above(first)).map_err(|e| p.bad(e))?;
    }
    snippet_mut(&mut next, entry, p.command())?.code = edited.code.clone();
    let (place, statement) = (Arc::clone(&rule.place), edited.code.get(edited.rule.clone()).unwrap_or_default().to_string());
    let by_hand = |r: &Rule| r.place == place;
    // Asked of a copy first: an exception that would still do nothing is refused.
    let mut tried = next.clone();
    let start = index_at(&tried, entry, edited.rule.start);
    let now = settle(s, &mut tried, entry, start, &by_hand)?;
    let all = rules::read_all(&tried);
    let code = snippet_of(&tried, entry).map(|e| e.code.as_str()).unwrap_or_default();
    let idle = all
        .iter()
        .find(|(e, _)| *e == entry)
        .and_then(|(_, rules)| with_sets(font, &data, &tried, &all, |sets| Exceptions::new(entry, code, rules, sets).idle(now)));
    if idle.is_some() {
        return Err(p.bad(format!(
            "`{}` can't hold here: other rules that take or make the same letters stand between it and the replacements. Change their order in the code (font.features.setCode). Nothing was changed",
            quoted(&statement)
        )));
    }
    finish(s, &p, "Make Exception Hold", next, entry, edited, took_over, Check::Compile(&by_hand))
}

/// The index of the rule of `entry` that starts at the byte `start`.
fn index_at(features: &Features, entry: EntryRef, start: usize) -> usize {
    let read = snippet_of(features, entry).map(|e| rules::read(entry, e, "", MAX_RULES)).unwrap_or_default();
    read.rules.iter().position(|r| r.span.start == start).unwrap_or(usize::MAX)
}

// ── The commands ────────────────────────────────────────────────────────────────────────────────

/// What is done with edited code before the font takes it.
#[derive(Clone, Copy)]
enum Check<'f> {
    /// The exceptions are made to hold, and it has to compile. Says which rules by hand may be written anew for that.
    Compile(&'f dyn Fn(&Rule) -> bool),
    /// Nothing: only a comment changed.
    Comment,
}

/// No rule by hand is written anew.
const COMPILE: Check<'static> = Check::Compile(&|_| false);

/// Checks the edited code of `entry` in `next`, makes it the font's, and gives the rule as it stands.
#[allow(clippy::too_many_arguments)]
fn finish(
    s: &mut Session,
    p: &Params,
    label: &str,
    mut next: Features,
    entry: EntryRef,
    edited: Edited,
    took_over: bool,
    check: Check<'_>,
) -> Result<Value> {
    let snippet = snippet_mut(&mut next, entry, p.command())?;
    snippet.code = edited.code;
    snippet.automatic = false;
    let disabled = snippet.disabled;
    let index = index_at(&next, entry, edited.rule.start);
    let index = match check {
        Check::Compile(by_hand) => settle(s, &mut next, entry, index, by_hand)?,
        Check::Comment => index,
    };
    let prefix = rules::id_prefixes(entry.kind, group(&next, entry.kind)).into_iter().nth(entry.index).unwrap_or_default();
    let snippet = snippet_of(&next, entry).ok_or_else(|| p.bad("the entry is gone"))?;
    let code = snippet.code.as_str();
    if code.len() > MAX_ENTRY_BYTES {
        return Err(p.bad(format!("the code would be longer than the {MAX_ENTRY_BYTES} bytes one entry may hold")));
    }
    let found = rules::read(entry, snippet, &prefix, MAX_RULES).rules.into_iter().nth(index);
    // A rule past the most that are read stays where it was written.
    let (id, rule) = found.map_or((None, edited.rule), |r| (Some(r.id), r.span));
    let text = off::bare(code.get(rule.clone()).unwrap_or_default());
    let (line, column) = positions(code, &[rule.start]).first().copied().unwrap_or((1, 1));
    let says = format!("the rule `{}` does not compile", quoted(&text));
    let mut warnings = Vec::new();
    if matches!(check, Check::Compile(_)) {
        warnings = accept(s, p, &next, &[(entry, Some(rule.clone()))], &says)?;
        warnings.extend(unheld(s, &next, entry, index)?);
    }
    let at = entry_json(&next, entry);
    store(s, label, next)?;
    Ok(json!({
        "id": id,
        "entry": at,
        "range": [rule.start, rule.end],
        "line": line,
        "column": column,
        "text": text,
        "warnings": warnings,
        "tookOver": took_over,
        "disabled": disabled,
    }))
}

fn add_rule(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.addRule", raw)?;
    let font = s.font()?;
    let (before, after) = (side(&p, "before", font, START)?.unwrap_or_default(), side(&p, "after", font, END)?.unwrap_or_default());
    let mut parts = Parts {
        edges: Edges { start: before.edge, end: after.edge, skips_marks: false },
        before: before.letters,
        input: letters(&p, "input", font)?.ok_or_else(|| p.bad("`input` is required: the glyphs that change"))?,
        after: after.letters,
        results: letters(&p, "results", font)?.unwrap_or_default(),
        choice: p.bool_or("choice", false)?,
        exception: p.bool_or("exception", false)?,
        name: rule_name(&p)?.filter(|name| !name.is_empty()).map(str::to_string),
        off: !p.bool_or("active", true)?,
        ..Parts::default()
    };
    if !parts.exception && p.get("results").is_none() {
        return Err(p.bad("`results` is required: what the glyphs become ([] takes them away)"));
    }
    let (script, language) = (tag(&p, "script")?, tag(&p, "language")?);
    if language.is_some() && script.is_none() {
        return Err(p.bad("`language` needs `script`"));
    }
    // The rules of a script for every language.
    let language = language.filter(|l| *l != "dflt");
    let maker = maker(&p)?;
    let take_over = p.bool_or("takeOver", false)?;
    let mut next = font.features.as_ref().clone();
    let feature = p.opt_str("feature")?;
    let mut added = false;
    let (entry, read, target) = match (beside(&p, &font.features)?, feature) {
        (Some(_), Some(_)) => return Err(p.bad("give `feature`, or `above` or `below`, not both")),
        (Some(_), None) if script.is_some() => {
            return Err(p.bad("`above` and `below` say for which language the rule is: leave out `script` and `language`"));
        }
        (Some((read, beside)), None) => {
            let at = match beside {
                Beside::Above(at) | Beside::Below(at) => at,
            };
            (rule_at(&p, &read, at)?.entry, read, Target::Beside(beside))
        }
        (None, None) => return Err(p.bad("say where the rule goes: `feature`, `above` or `below`")),
        (None, Some(name)) => {
            if let Some(problem) = name_problem(EntryKind::Feature, name) {
                return Err(p.bad(problem));
            }
            // Of several entries of one name, one that is written by hand.
            let of_name = |automatic: bool| next.features.iter().position(|e| e.name == name && (automatic || !e.automatic));
            let index = match of_name(false).or_else(|| of_name(true)) {
                Some(index) => index,
                None => {
                    if entry_count(&next) >= MAX_ENTRIES {
                        return Err(p.bad(format!("the font already has {MAX_ENTRIES} prefixes, classes and features")));
                    }
                    added = true;
                    next.features.push(Snippet { name: name.to_string(), ..Snippet::default() });
                    next.features.len().saturating_sub(1)
                }
            };
            let entry = EntryRef { kind: EntryKind::Feature, index };
            let read = snippet_of(&next, entry).map(|e| rules::read(entry, e, "", MAX_RULES)).unwrap_or_default();
            (entry, read, Target::Language { script, language })
        }
    };
    let snippet = snippet_of(&next, entry).ok_or_else(|| p.bad("the entry is gone"))?;
    let took_over = own(&p, snippet, entry.kind, take_over)?;
    let code = snippet.code.clone();
    let mut maker = maker;
    if parts.edges.any() {
        word_classes(s, &p, &mut next)?;
        parts.edges.skips_marks = skips_marks(s, &next, &parts)?;
        parts.lookup = words::free_name(&next);
        if let Target::Beside(Beside::Above(at) | Beside::Below(at)) = target
            && let Some(other) = read.rules.get(at)
        {
            // It puts the lookup flags around it back, and those are known where the other rule stands, not outside of
            // the comments around that.
            parts.flags.clone_from(&other.place.flags);
            maker = other.maker.as_deref().unwrap_or(maker);
        }
    }
    no_live_pairs(s, &p, &next, &parts)?;
    let edited = edit::add(&code, &read, &parts, &target, maker).map_err(|e| p.bad(e))?;
    let mut out = finish(s, &p, "Add Feature Rule", next, entry, edited, took_over, COMPILE)?;
    if let Some(object) = out.as_object_mut() {
        object.insert("added".into(), json!(added));
    }
    Ok(out)
}

fn set_rule(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.setRule", raw)?;
    let font = s.font()?;
    let (before, after) = (side(&p, "before", font, START)?, side(&p, "after", font, END)?);
    let mut change = Change {
        start: before.as_ref().is_some_and(|b| b.edge),
        end: after.as_ref().is_some_and(|a| a.edge),
        before: before.map(|b| b.letters),
        input: letters(&p, "input", font)?,
        after: after.map(|a| a.letters),
        results: letters(&p, "results", font)?,
        choice: match p.get("choice") {
            Some(_) => Some(p.bool_or("choice", false)?),
            None => None,
        },
        ..Change::default()
    };
    let name = rule_name(&p)?;
    let active = p.get("active").map(|_| p.bool_or("active", true)).transpose()?;
    let rewrites = change != Change::default();
    if !rewrites && name.is_none() && active.is_none() {
        return Err(p.bad("nothing to change: give `before`, `input`, `after`, `results`, `choice`, `name` or `active`"));
    }
    let take_over = p.bool_or("takeOver", false)?;
    let (read, at) = find(&p, &font.features, p.str("id")?)?;
    let rule = rule_at(&p, &read, at)?;
    let mut next = font.features.as_ref().clone();
    let entry = rule.entry;
    let snippet = snippet_of(&next, entry).ok_or_else(|| p.bad("the entry is gone"))?;
    let took_over = own(&p, snippet, entry.kind, take_over)?;
    let mut edited = Edited { code: snippet.code.clone(), rule: rule.span.clone() };
    let mut now = rule.clone();
    if rewrites {
        let shown = read.code(&edited.code).to_string();
        let parts = edit::changed(&shown, rule, &change);
        if parts.edges.any() {
            word_classes(s, &p, &mut next)?;
            change.skips_marks = skips_marks(s, &next, &parts)?;
            change.lookup = words::free_name(&next);
        }
        if change.input.is_some() || change.results.is_some() {
            no_live_pairs(s, &p, &next, &parts)?;
        }
        edited = edit::change(&edited.code, &now, &change).map_err(|e| p.bad(e))?;
        now = edit::found(&edited, entry).map_err(|e| p.bad(e))?;
    }
    if let Some(name) = name {
        edited = edit::set_name(&edited.code, &now, Some(name).filter(|n| !n.is_empty())).map_err(|e| p.bad(e))?;
        now = edit::found(&edited, entry).map_err(|e| p.bad(e))?;
    }
    if let Some(active) = active {
        edited = edit::switch(&edited.code, &now, !active).map_err(|e| p.bad(e))?;
    }
    let check = if rewrites || active.is_some_and(|on| on == rule.is_off()) { COMPILE } else { Check::Comment };
    let label = match (rewrites, active) {
        (false, Some(true)) => "Turn On Feature Rule",
        (false, Some(false)) => "Turn Off Feature Rule",
        (false, None) => "Name Feature Rule",
        (true, _) => "Change Feature Rule",
    };
    finish(s, &p, label, next, entry, edited, took_over, check)
}

fn duplicate_rule(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.duplicateRule", raw)?;
    let font = s.font()?;
    let take_over = p.bool_or("takeOver", false)?;
    let (read, at) = find(&p, &font.features, p.str("id")?)?;
    let entry = rule_at(&p, &read, at)?.entry;
    let next = font.features.as_ref().clone();
    let snippet = snippet_of(&next, entry).ok_or_else(|| p.bad("the entry is gone"))?;
    let took_over = own(&p, snippet, entry.kind, take_over)?;
    let edited = edit::duplicate(&snippet.code, &read, at, &words::free_name(&next)).map_err(|e| p.bad(e))?;
    finish(s, &p, "Duplicate Feature Rule", next, entry, edited, took_over, COMPILE)
}

fn move_rule(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.moveRule", raw)?;
    let font = s.font()?;
    let take_over = p.bool_or("takeOver", false)?;
    let (read, at) = find(&p, &font.features, p.str("id")?)?;
    let rule = rule_at(&p, &read, at)?;
    if rule.kind == RuleKind::Text {
        return Err(p.bad(NOT_A_RULE));
    }
    let entry = rule.entry;
    let (other, beside) = beside(&p, &font.features)?.ok_or_else(|| p.bad("say where the rule goes: `above` or `below` another rule"))?;
    let to = match beside {
        Beside::Above(to) | Beside::Below(to) => to,
    };
    if rule_at(&p, &other, to)?.entry != entry {
        return Err(p.bad("the two rules stand in different entries: take the rule out and add it there"));
    }
    let next = font.features.as_ref().clone();
    let snippet = snippet_of(&next, entry).ok_or_else(|| p.bad("the entry is gone"))?;
    let took_over = own(&p, snippet, entry.kind, take_over)?;
    let edited = edit::move_rule(entry, snippet, &read, at, beside).map_err(|e| p.bad(e))?;
    finish(s, &p, "Move Feature Rule", next, entry, edited, took_over, COMPILE)
}

fn remove_rules(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.removeRules", raw)?;
    let ids = p.strings("ids")?;
    if ids.is_empty() || ids.len() > MAX_PAGE {
        return Err(p.bad(format!("`ids` holds 1 to {MAX_PAGE} rule ids, got {}", ids.len())));
    }
    let take_over = p.bool_or("takeOver", false)?;
    let font = s.font()?;
    let mut next = font.features.as_ref().clone();
    let read = rules::read_all(&font.features);
    let mut places: HashMap<&str, (usize, usize)> = HashMap::new();
    for (n, (_, rules)) in read.iter().enumerate() {
        places.extend(rules.rules.iter().enumerate().map(|(at, r)| (r.id.as_str(), (n, at))));
    }
    let mut picked: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for id in &ids {
        let (n, at) = places.get(id).copied().ok_or_else(|| no_rule(&p, id))?;
        picked.entry(n).or_default().insert(at);
    }
    let mut took_over = false;
    let mut removed = 0usize;
    let mut quote = String::new();
    let mut edits: Vec<EditedEntry> = Vec::new();
    let mut emptied: Vec<EntryRef> = Vec::new();
    for (n, indexes) in &picked {
        let Some((entry, rules)) = read.get(*n) else { continue };
        let entry = *entry;
        let snippet = snippet_mut(&mut next, entry, p.command())?;
        took_over |= own(&p, snippet, entry.kind, take_over)?;
        snippet.automatic = false;
        let code = edit::remove(&snippet.code, rules, indexes).map_err(|e| p.bad(e))?;
        let mut all_made = true;
        for rule in indexes.iter().filter_map(|i| rules.rules.get(*i)) {
            if rule.kind == RuleKind::Text {
                return Err(p.bad(NOT_A_RULE));
            }
            all_made &= rule.maker.is_some();
            if quote.is_empty() {
                quote = quoted(&off::bare(snippet.code.get(rule.span.clone()).unwrap_or_default()));
            }
        }
        removed = removed.saturating_add(indexes.len());
        snippet.code = code;
        // Replacements that kept to an exception which is gone lose their marks.
        settle(s, &mut next, entry, 0, &|_| false)?;
        let snippet = snippet_mut(&mut next, entry, p.command())?;
        let bare = snippet.code.trim().is_empty() && snippet.notes.is_empty() && snippet.labels.is_empty();
        if all_made && bare && entry.kind == EntryKind::Feature {
            // Left out of the check, as it will be out of the font.
            snippet.disabled = true;
            emptied.push(entry);
        } else {
            edits.push((entry, None));
        }
    }
    let names: Vec<Value> = emptied.iter().filter_map(|e| snippet_of(&next, *e)).map(|e| json!({ "kind": "feature", "name": e.name })).collect();
    let says = if removed == 1 {
        format!("without the rule `{quote}` the code does not compile")
    } else {
        "without these rules the code does not compile".to_string()
    };
    accept(s, &p, &next, &edits, &says)?;
    for entry in emptied.iter().rev() {
        if entry.index < next.features.len() {
            next.features.remove(entry.index);
        }
    }
    store(s, if removed == 1 { "Remove Feature Rule" } else { "Remove Feature Rules" }, next)?;
    Ok(json!({ "removed": removed, "removedEntries": names, "tookOver": took_over }))
}
