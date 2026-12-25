//! Adding, changing, moving and taking out one rule of the feature code
//! (`docs/spec/12-feature-code.md` § 14).
//!
//! Commands: `font.features.addRule`, `setRule`, `moveRule`, `removeRules`,
//! `holdException`. Rows:
//! `spec/inventory/23-feature-rules.toml`. The text is written by `glyphcraft_features::rules::edit`.
//!
//! Each command writes the new code into a copy of the entries and compiles it ([`accept`]) before
//! the font changes, one undo step. Before that [`settle`] writes what the exceptions of the entry need to
//! hold (`glyphcraft_features::rules::holds`): it touches rules the app made, and rules by hand only for
//! `font.features.holdException`. Where the stored code has errors already, only an error in the
//! edited rule refuses the edit, so broken code can be mended rule by rule.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use glyphcraft_compile::automatic::AutomaticCode;
use glyphcraft_features::rules::edit::{self, Beside, Change, Edited, Parts, Target};
use glyphcraft_features::rules::holds::Exceptions;
use glyphcraft_features::rules::{self, EntryRules, MAX_MAKER, MAX_RULES, Rule, RuleKind};
use glyphcraft_features::{EntryDiagnostic, EntryKind, EntryRef, MAX_ENTRIES, MAX_ENTRY_BYTES};
use glyphcraft_model::{Features, Font, Snippet};
use serde_json::{Value, json};

use super::features::{entry_count, group, group_mut, kind_name, name_problem, snippet_mut};
use super::features_check::{CheckContext, check_context};
use super::features_compile::{entry_json, positions, snippet_of};
use super::features_rules::{MAX_PAGE, MAX_SET_GLYPHS, NOT_A_RULE, generated, with_sets};
use super::features_targets::{CheckTarget, Cuts, TargetCheck, check_edit, check_targets, writes_anew};
use super::*;
use crate::params::Params;
use crate::{Result, Session};

/// Most characters of a rule a message quotes.
const MAX_QUOTED: usize = 200;
/// Most rules one edit brings to an exception, one after the other, and most warnings of what an exception does not do.
const MAX_STEPS: usize = 200;
const MAX_UNHELD: usize = 5;
/// Most rules [`join_all`] writes at once: each reads its entry anew.
const MAX_JOINS: usize = 1_000;
/// The maker of a rule when none is named.
const MAKER: &str = "Features";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "font.features.addRule",
            "Add Feature Rule",
            [],
            None,
            "{feature: tag (made when the font has none) | above: rule id | below: rule id, input: [letter] (what changes; a letter is a glyph name, \"@Class\" or a list of them), results?: [letter] (one for several, several for one, or one for one; [] takes the letters away; needed unless exception), choice?: bool (default false: the results are one list to choose from), before?: [letter], after?: [letter] (change it only beside these), exception?: bool (default false: leave the letters as they are beside before and after), script?: tag, language?: tag (with script; default: every language), maker?: string (default \"Features\": the part of the app the rule belongs to), takeOver?: bool (default false: make a generated feature one written by hand)} write a rule into the feature's code, between comments that name its maker: a rule beside certain letters before the general ones, a longer one before a shorter one; above and below put it beside a rule instead. A rule of the app that changes a letter an exception before it keeps is marked and stands in the lookup of the exception, so that it keeps to it; warnings name the rules on which an exception has no effect. The rest of the code stays as it is. The code is compiled first; when it does not compile, nothing changes and the message says why → {id, entry: {kind, name, index}, range: [from, to], line, column, text, warnings: [string], added: bool (the feature is new), tookOver: bool, disabled: bool (the feature is turned off)}",
            has_doc,
            add_rule
        ).own_text(const { &["text"] }),
        cmd!(
            "font.features.setRule",
            "Change Feature Rule",
            [],
            None,
            "{id: rule id, before?: [letter], input?: [letter], after?: [letter], results?: [letter], choice?: bool, takeOver?: bool (default false)} change parts of one rule (letters as for font.features.addRule); a part left out stays as it is written, [] takes it away. Everything else in the code stays as it is. Moving and spacing rules, rules that run named lookups on their letters and statements that are no rules are refused, and so is a rule in generated code without takeOver. The code is compiled first; when it does not compile, nothing changes and the message says why → {id (a changed rule has a new one), entry, range, line, column, text, warnings: [string], tookOver: bool, disabled: bool}",
            has_doc,
            set_rule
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
    } else if font.glyph(name).is_none() {
        return Err(p.bad(format!("`{key}`: there is no glyph `{name}`")));
    }
    edit::letter(name).ok_or_else(|| p.bad(format!("`{key}`: feature code can't write the name `{name}`")))
}

/// The letters of `key`: glyph names, `@Class` names and lists of them.
fn letters(p: &Params, key: &str, font: &Font) -> Result<Option<Vec<String>>> {
    let Some(items) = p.opt_array(key)? else { return Ok(None) };
    if items.len() > rules::MAX_ITEMS {
        return Err(p.bad(format!("`{key}` holds more than {} glyphs", rules::MAX_ITEMS)));
    }
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::String(name) => out.push(letter(p, key, font, name)?),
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
    Ok(Some(out))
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

// ── The check ───────────────────────────────────────────────────────────────────────────────────

/// An entry whose code was edited, and where the edited rule stands in it, unless it was taken out.
pub(super) type EditedEntry = (EntryRef, Option<Range<usize>>);

/// The builds whose compile decides: the first master, and the variable font when an entry holds
/// code that only it reads.
fn builds(font: &Font, features: &Features, entries: &[EntryRef]) -> Result<Vec<CheckTarget>> {
    let mut out = vec![CheckTarget::Master(font.default_master()?.id.clone())];
    let varies =
        |e: &EntryRef| snippet_of(features, *e).is_some_and(|s| ["#ifdef", "#ifndef", "condition", "variation"].iter().any(|w| s.code.contains(w)));
    if !font.axes.is_empty() && font.masters.len() > 1 && entries.iter().any(varies) {
        out.push(CheckTarget::Variable);
    }
    Ok(out)
}

/// `features` with `entries` turned on, so that the code of a disabled one is compiled too.
fn turned_on(features: &Features, entries: &[EntryRef]) -> Features {
    let mut out = features.clone();
    for entry in entries {
        if let Some(e) = group_mut(&mut out, entry.kind).get_mut(entry.index) {
            e.disabled = false;
        }
    }
    out
}

/// Whether `d` is in a rule that `edits` names.
fn in_rule(edits: &[EditedEntry], d: &EntryDiagnostic) -> bool {
    edits.iter().any(|(entry, rule)| match (&d.place, rule) {
        (Some(place), Some(rule)) => place.entry == *entry && place.range.start < rule.end && place.range.end >= rule.start,
        _ => false,
    })
}

/// What `check` finds in `next`, an edit of the entries `stored`, and why that refuses it, if it does.
fn judge(
    stored: &Features,
    next: &Features,
    edits: &[EditedEntry],
    says: &str,
    mut check: impl FnMut(&Features) -> Result<TargetCheck>,
) -> Result<(TargetCheck, Option<String>)> {
    let found = check(next)?;
    let errors = || found.found.iter().map(|f| &f.found).filter(|d| d.diagnostic.is_error());
    let mut why = errors().find(|d| in_rule(edits, d)).map(|d| refusal(next, says, d, true));
    if why.is_none()
        && let Some(d) = errors().next()
    {
        // One error can hide others, so what else is wrong with broken code says nothing of the edit.
        let broken = check(stored)?.found.iter().any(|f| f.found.diagnostic.is_error());
        why = (!broken).then(|| refusal(next, says, d, false));
    }
    Ok((found, why))
}

/// Compiles `next` and refuses it when the edited rule has an error, or anything else has and the
/// stored code compiles; `says` is what the message starts with. The warnings about the edited rule come back.
///
/// An edit that compiles beside the automatic code as it is kept or stored is taken ([`check_edit`]), and nothing writes
/// that code. What would refuse one may come from automatic code of an earlier state of the font, so the code as an export
/// builds it, its automatic entries written anew, has the last word ([`check_targets`]).
pub(super) fn accept(s: &Session, p: &Params, next: &Features, edits: &[EditedEntry], says: &str) -> Result<Vec<String>> {
    let font = s.font()?;
    let cx = check_context(s)?;
    let mut entries: Vec<EntryRef> = edits.iter().map(|(entry, _)| *entry).collect();
    entries.dedup();
    let builds = builds(font, next, &entries)?;
    let (stored, compiled) = (turned_on(&font.features, &entries), turned_on(next, &entries));
    let mut cuts = Cuts::new();
    let (mut found, mut why) = judge(&stored, &compiled, edits, says, |features| check_edit(font, features, &cx, &builds, &mut cuts))?;
    if why.is_some() && writes_anew(font, &compiled, &builds) {
        // A store of its own: the code written here is of an edit the font may not take.
        let anew = CheckContext { automatic: AutomaticCode::default(), ..cx.clone() };
        (found, why) = judge(&stored, &compiled, edits, says, |features| check_targets(font, features, &anew, builds.clone()))?;
    }
    if let Some(why) = why {
        return Err(p.bad(why));
    }
    let mut warnings: Vec<String> = Vec::new();
    for d in found.found.iter().map(|f| &f.found).filter(|d| !d.diagnostic.is_error() && in_rule(edits, d)) {
        if !warnings.iter().any(|w| w == d.message()) {
            warnings.push(d.message().to_string());
        }
    }
    Ok(warnings)
}

/// Why an edit is refused: `says`, what the compiler says, and where when it is not in the rule.
fn refusal(features: &Features, says: &str, d: &EntryDiagnostic, in_rule: bool) -> String {
    let place = match &d.place {
        Some(place) if !in_rule => snippet_of(features, place.entry).map(|e| {
            let line = positions(&e.code, &[place.range.start]).first().map_or(1, |(line, _)| *line);
            format!(" ({} `{}`, line {line})", kind_name(place.entry.kind), e.name)
        }),
        _ => None,
    };
    format!("{says}: {}{}. Nothing was changed", d.message().trim_end_matches('.'), place.unwrap_or_default())
}

// ── Exceptions ──────────────────────────────────────────────────────────────────────────────────

/// Writes what the exceptions of `entry` in `next` need to hold; the index now of the rule that was at `at`.
/// `by_hand` says which rules by hand may be written anew.
fn settle(s: &Session, next: &mut Features, entry: EntryRef, mut at: usize, by_hand: &dyn Fn(&Rule) -> bool) -> Result<usize> {
    let (font, data) = (s.font()?, s.glyph_data()?);
    for _ in 0..MAX_STEPS {
        // Without an exception and without a mark there is nothing to do.
        if snippet_of(next, entry).is_none_or(|e| !e.code.contains("ignore") && !e.code.contains('\'')) {
            break;
        }
        let read = rules::read_all(next);
        let step = with_sets(font, &data, next, &read, |sets| {
            let (_, rules) = read.iter().find(|(e, _)| *e == entry)?;
            Exceptions::new(entry, &snippet_of(next, entry)?.code, rules, sets).settle(by_hand)
        });
        let Some(step) = step else { break };
        at = step.index(at);
        if let Some(e) = group_mut(next, entry.kind).get_mut(entry.index) {
            e.code = step.code;
        }
    }
    Ok(at)
}

/// What the edited rule at `at` and the exceptions of its entry do not do for each other, one sentence each.
fn unheld(s: &Session, next: &Features, entry: EntryRef, at: usize) -> Result<Vec<String>> {
    let (font, data) = (s.font()?, s.glyph_data()?);
    let Some(code) = snippet_of(next, entry).map(|e| e.code.as_str()).filter(|code| code.contains("ignore")) else { return Ok(Vec::new()) };
    let read = rules::read_all(next);
    let Some((_, rules)) = read.iter().find(|(e, _)| *e == entry) else { return Ok(Vec::new()) };
    let others = with_sets(font, &data, next, &read, |sets| Exceptions::new(entry, code, rules, sets).unheld(at));
    let text = |i: usize| rules.rules.get(i).map(|r| quoted(code.get(r.span.clone()).unwrap_or_default())).unwrap_or_default();
    let is_exception = rules.rules.get(at).is_some_and(|r| r.kind == RuleKind::Exception);
    let says = |other: usize| {
        let (exception, rule) = if is_exception { (at, other) } else { (other, at) };
        format!("the exception `{}` has no effect on `{}`", text(exception), text(rule))
    };
    Ok(others.into_iter().take(MAX_UNHELD).map(says).collect())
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
    finish(s, &p, "Make Exception Hold", next, entry, edited, took_over, &by_hand)
}

/// The index of the rule of `entry` that starts at the byte `start`.
fn index_at(features: &Features, entry: EntryRef, start: usize) -> usize {
    let read = snippet_of(features, entry).map(|e| rules::read(entry, e, "", MAX_RULES)).unwrap_or_default();
    read.rules.iter().position(|r| r.span.start == start).unwrap_or(usize::MAX)
}

// ── The commands ────────────────────────────────────────────────────────────────────────────────

/// Checks the edited code of `entry` in `next`, makes it the font's, and gives the rule as it stands. `by_hand` says which
/// rules by hand may be written anew so that the exceptions hold.
#[allow(clippy::too_many_arguments)]
fn finish(
    s: &mut Session,
    p: &Params,
    label: &str,
    mut next: Features,
    entry: EntryRef,
    edited: Edited,
    took_over: bool,
    by_hand: &dyn Fn(&Rule) -> bool,
) -> Result<Value> {
    let snippet = snippet_mut(&mut next, entry, p.command())?;
    snippet.code = edited.code;
    snippet.automatic = false;
    let disabled = snippet.disabled;
    let index = index_at(&next, entry, edited.rule.start);
    let index = settle(s, &mut next, entry, index, by_hand)?;
    let prefix = rules::id_prefixes(entry.kind, group(&next, entry.kind)).into_iter().nth(entry.index).unwrap_or_default();
    let snippet = snippet_of(&next, entry).ok_or_else(|| p.bad("the entry is gone"))?;
    let code = snippet.code.as_str();
    if code.len() > MAX_ENTRY_BYTES {
        return Err(p.bad(format!("the code would be longer than the {MAX_ENTRY_BYTES} bytes one entry may hold")));
    }
    let found = rules::read(entry, snippet, &prefix, MAX_RULES).rules.into_iter().nth(index);
    // A rule past the most that are read stays where it was written.
    let (id, rule) = found.map_or((None, edited.rule), |r| (Some(r.id), r.span));
    let text = code.get(rule.clone()).unwrap_or_default().to_string();
    let (line, column) = positions(code, &[rule.start]).first().copied().unwrap_or((1, 1));
    let says = format!("the rule `{}` does not compile", quoted(&text));
    let mut warnings = accept(s, p, &next, &[(entry, Some(rule.clone()))], &says)?;
    warnings.extend(unheld(s, &next, entry, index)?);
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

pub(super) fn store(s: &mut Session, label: &str, next: Features) -> Result<()> {
    s.edit(label, |font| {
        font.features = Arc::new(next);
        Ok(())
    })
}

/// A rule that joins letters into a glyph, to be written into the code.
#[derive(Clone, Debug)]
pub(super) struct Join {
    pub feature: String,
    /// The feature entry it has to come after, or stand at the end of.
    pub behind: Option<usize>,
    /// The glyphs it takes at each place.
    pub input: Vec<Arc<Vec<String>>>,
    pub glyph: String,
}

/// Where the rules of `now`, an entry, stand that `was`, its code before, does not have.
fn new_rules(entry: EntryRef, was: String, now: &Snippet) -> Vec<Range<usize>> {
    let was = Snippet { name: now.name.clone(), code: was, ..Snippet::default() };
    let before = rules::read(entry, &was, "", MAX_RULES);
    let had: HashSet<&str> = before.rules.iter().filter_map(|r| was.code.get(r.span.clone())).collect();
    let is_new = |span: &Range<usize>| now.code.get(span.clone()).is_some_and(|text| !had.contains(text));
    rules::read(entry, now, "", MAX_RULES).rules.into_iter().map(|r| r.span).filter(is_new).collect()
}

/// Writes the rules `new`, made by `maker`, into code written by hand: each into the first entry of its feature that comes late
/// enough and is on, else into a new one behind all others. The code is compiled once, and all of them are written or none.
pub(super) fn join_all(s: &mut Session, p: &Params, label: &str, maker: &str, new: &[Join]) -> Result<()> {
    if new.is_empty() {
        return Ok(());
    }
    if new.len() > MAX_JOINS {
        return Err(p.bad(format!("{} rules are more than the {MAX_JOINS} that are written into code at once", new.len())));
    }
    let mut next = s.font()?.features.as_ref().clone();
    // The entries that change, each with its code before.
    let mut touched: BTreeMap<usize, String> = BTreeMap::new();
    for join in new {
        let late = |i: usize| join.behind.is_none_or(|behind| i >= behind);
        let fits = next.features.iter().enumerate().position(|(i, e)| e.name == join.feature && !e.automatic && !e.disabled && late(i));
        let index = match fits {
            Some(index) => index,
            None => {
                if entry_count(&next) >= MAX_ENTRIES {
                    return Err(p.bad(format!("the font already has {MAX_ENTRIES} prefixes, classes and features")));
                }
                next.features.push(Snippet { name: join.feature.clone(), ..Snippet::default() });
                next.features.len().saturating_sub(1)
            }
        };
        let entry = EntryRef { kind: EntryKind::Feature, index };
        let snippet = snippet_mut(&mut next, entry, p.command())?;
        let spelled = |set: &Arc<Vec<String>>| match set.as_slice() {
            [one] => edit::letter(one),
            many => Some(edit::letters(&many.iter().map(|name| edit::letter(name)).collect::<Option<Vec<_>>>()?)),
        };
        let (Some(input), Some(result)) = (join.input.iter().map(spelled).collect::<Option<Vec<_>>>(), edit::letter(&join.glyph)) else {
            return Err(p.bad(format!("feature code can't write the names of `{}` and its letters", join.glyph)));
        };
        let parts = Parts { before: Vec::new(), input, after: Vec::new(), results: vec![result], choice: false, exception: false };
        let read = rules::read(entry, snippet, "", MAX_RULES);
        let everywhere = Target::Language { script: None, language: None };
        let edited = edit::add(&snippet.code, &read, &parts, &everywhere, maker).map_err(|e| p.bad(e))?;
        if edited.code.len() > MAX_ENTRY_BYTES {
            return Err(p.bad(format!("the code would be longer than the {MAX_ENTRY_BYTES} bytes one entry may hold")));
        }
        let was = std::mem::replace(&mut snippet.code, edited.code);
        touched.entry(index).or_insert(was);
    }
    let mut edits: Vec<EditedEntry> = Vec::with_capacity(new.len());
    for (index, was) in touched {
        let entry = EntryRef { kind: EntryKind::Feature, index };
        settle(s, &mut next, entry, 0, &|_| false)?;
        let now = snippet_of(&next, entry).ok_or_else(|| p.bad("the entry is gone"))?;
        if now.code.len() > MAX_ENTRY_BYTES {
            return Err(p.bad(format!("the code would be longer than the {MAX_ENTRY_BYTES} bytes one entry may hold")));
        }
        edits.extend(new_rules(entry, was, now).into_iter().map(|rule| (entry, Some(rule))));
    }
    let says = match new {
        [one] => format!("the rule for `{}` does not compile", one.glyph),
        _ => "the new rules do not compile".to_string(),
    };
    accept(s, p, &next, &edits, &says)?;
    store(s, label, next)
}

fn add_rule(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.addRule", raw)?;
    let font = s.font()?;
    let parts = Parts {
        before: letters(&p, "before", font)?.unwrap_or_default(),
        input: letters(&p, "input", font)?.ok_or_else(|| p.bad("`input` is required: the glyphs that change"))?,
        after: letters(&p, "after", font)?.unwrap_or_default(),
        results: letters(&p, "results", font)?.unwrap_or_default(),
        choice: p.bool_or("choice", false)?,
        exception: p.bool_or("exception", false)?,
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
    let edited = edit::add(&snippet.code, &read, &parts, &target, maker).map_err(|e| p.bad(e))?;
    let mut out = finish(s, &p, "Add Feature Rule", next, entry, edited, took_over, &|_| false)?;
    if let Some(object) = out.as_object_mut() {
        object.insert("added".into(), json!(added));
    }
    Ok(out)
}

fn set_rule(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.setRule", raw)?;
    let font = s.font()?;
    let change = Change {
        before: letters(&p, "before", font)?,
        input: letters(&p, "input", font)?,
        after: letters(&p, "after", font)?,
        results: letters(&p, "results", font)?,
        choice: match p.get("choice") {
            Some(_) => Some(p.bool_or("choice", false)?),
            None => None,
        },
    };
    if change == Change::default() {
        return Err(p.bad("nothing to change: give `before`, `input`, `after`, `results` or `choice`"));
    }
    let take_over = p.bool_or("takeOver", false)?;
    let (read, at) = find(&p, &font.features, p.str("id")?)?;
    let rule = rule_at(&p, &read, at)?;
    let next = font.features.as_ref().clone();
    let entry = rule.entry;
    let snippet = snippet_of(&next, entry).ok_or_else(|| p.bad("the entry is gone"))?;
    let took_over = own(&p, snippet, entry.kind, take_over)?;
    let edited = edit::change(&snippet.code, rule, &change).map_err(|e| p.bad(e))?;
    finish(s, &p, "Change Feature Rule", next, entry, edited, took_over, &|_| false)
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
    finish(s, &p, "Move Feature Rule", next, entry, edited, took_over, &|_| false)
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
                quote = quoted(snippet.code.get(rule.span.clone()).unwrap_or_default());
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
