//! Part of `cmd::features_rules_edit`: what more than one area uses of it.

use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use glyphcraft_compile::automatic::AutomaticCode;
use glyphcraft_features::rules::edit::{self, Parts, Target};
use glyphcraft_features::rules::holds::Exceptions;
use glyphcraft_features::rules::{self, MAX_RULES, Rule};
use glyphcraft_features::{EntryDiagnostic, EntryKind, EntryRef, MAX_ENTRIES, MAX_ENTRY_BYTES};
use glyphcraft_model::{Features, Font, Snippet};

use super::features::{entry_count, group_mut, kind_name, snippet_mut};
use super::features_check::{CheckContext, check_context};
use super::features_compile::{positions, snippet_of};
use super::features_rules::with_sets;
use super::features_targets::{CheckTarget, Cuts, TargetCheck, check_edit, check_targets, writes_anew};
use super::*;
use crate::params::Params;
use crate::{Result, Session};

/// Most rules one edit brings to an exception, one after the other, and most warnings of what an exception does not do.
const MAX_STEPS: usize = 200;

/// Most rules [`join_all`] writes at once: each reads its entry anew.
const MAX_JOINS: usize = 1_000;

// ── The check ───────────────────────────────────────────────────────────────────────────────────

/// An entry whose code was edited, and where the edited rule stands in it, unless it was taken out.
pub type EditedEntry = (EntryRef, Option<Range<usize>>);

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
pub fn accept(s: &Session, p: &Params, next: &Features, edits: &[EditedEntry], says: &str) -> Result<Vec<String>> {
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
pub fn settle(s: &Session, next: &mut Features, entry: EntryRef, mut at: usize, by_hand: &dyn Fn(&Rule) -> bool) -> Result<usize> {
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

pub fn store(s: &mut Session, label: &str, next: Features) -> Result<()> {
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
