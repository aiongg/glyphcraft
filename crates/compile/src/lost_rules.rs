//! The replacements a font loses because its automatic features are written anew (`autoFeature.generalRule`).
//!
//! An export refreshes the automatic features the font has and adds none. A replacement whose glyph belongs to a feature
//! the font has no entry for (`sub c t by c_t;` stored in liga, which Update writes in dlig) is then in no feature of the
//! exported font. [`warn`] says so where Update would bring it back.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_features::EntryKind;
use glyphcraft_features::auto::{AutoContext, update};
use glyphcraft_features::params::apply_instance_params;
use glyphcraft_features::rules::sets::{MAX_NAMES, Sets};
use glyphcraft_features::rules::{Item, Rule, RuleKind, read_all};
use glyphcraft_features::tokens::{TokenValue, evaluate};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Features, Font, Resolved, Snippet};

use crate::export_params::listed;

/// The glyphs a rule takes and those it puts in their place, whatever stands beside them.
type Replacement = (Vec<String>, Vec<String>);

/// Warns of the replacements in the stored automatic features of `font` that `written`, the entries compiled for
/// `resolved`, has nowhere and Update would add for the glyphs of `cx`. Silent when a rule of `written` cannot be read.
pub(crate) fn warn(font: &Font, data: &GlyphData, resolved: &Resolved, written: &Features, cx: &AutoContext, warnings: &mut Vec<String>) {
    // What the instance's parameters remove or replace is no loss.
    let Ok(stored) = apply_instance_params(&font.features, &resolved.params) else { return };
    let kept: HashSet<(&str, &str)> = written.features.iter().map(|e| (e.name.as_str(), e.code.as_str())).collect();
    let changed = |kind: EntryKind, e: &Snippet| kind == EntryKind::Feature && e.automatic && !kept.contains(&(e.name.as_str(), e.code.as_str()));
    if !stored.features.iter().any(|e| !e.disabled && changed(EntryKind::Feature, e)) {
        return;
    }

    let known = |name: &str| cx.has(name);
    let values = OnceCell::new();
    let token = |text: &str| -> Option<Vec<String>> {
        let values = values.get_or_init(|| crate::token_values(font, data, &resolved.master).ok());
        match evaluate(text, values.as_ref()?) {
            Ok(TokenValue::Glyphs(glyphs)) => Some(glyphs),
            _ => None,
        }
    };

    // Each with the features it is stored in, by their places.
    let mut lost: HashMap<Replacement, Vec<usize>> = HashMap::new();
    replacements(&stored, &changed, &known, &token, &mut |feature, one| lost.entry(one).or_default().push(feature));
    if lost.is_empty() {
        return;
    }
    let whole = replacements(written, &|_, _| true, &known, &token, &mut |_, one| {
        lost.remove(&one);
    });
    if !whole || lost.is_empty() {
        return;
    }
    let updated = update(&font.features, cx).and_then(|report| apply_instance_params(&report.features, &resolved.params));
    let Ok(updated) = updated else { return };
    let mut glyphs: BTreeMap<usize, BTreeSet<String>> = BTreeMap::new();
    replacements(&updated, &|_, _| true, &known, &token, &mut |_, one| {
        for feature in lost.remove(&one).unwrap_or_default() {
            glyphs.entry(feature).or_default().extend(one.1.iter().cloned());
        }
    });
    for (feature, glyphs) in &glyphs {
        let Some(entry) = stored.features.get(*feature) else { continue };
        let names: Vec<&str> = glyphs.iter().map(String::as_str).collect();
        let warning = format!(
            "the exported font lacks the replacements by {} that the automatic feature `{}` has in the source; Update in Features adds them",
            listed(&names),
            entry.name
        );
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }
}

/// Gives `found` the replacements of the enabled prefixes and features of `features` that are `asked` for, each with the
/// place of its entry. `false` when it could not read them all.
fn replacements(
    features: &Features,
    asked: &dyn Fn(EntryKind, &Snippet) -> bool,
    known: &dyn Fn(&str) -> bool,
    token: &dyn Fn(&str) -> Option<Vec<String>>,
    found: &mut dyn FnMut(usize, Replacement),
) -> bool {
    let read = read_all(features);
    let mut sets = Sets::new(features, &read, known, token);
    let mut room = MAX_NAMES;
    let mut whole = true;
    for (entry, rules) in &read {
        let group = match entry.kind {
            EntryKind::Prefix => &features.prefixes,
            EntryKind::Class => &features.classes,
            EntryKind::Feature => &features.features,
        };
        let Some(snippet) = group.get(entry.index).filter(|e| !e.disabled && asked(entry.kind, e)) else { continue };
        whole &= !rules.truncated;
        for rule in rules.rules.iter().filter(|r| !r.is_off()) {
            whole &= of_rule(rule, &snippet.code, &mut sets, &mut room, &mut |one| found(entry.index, one)).is_some();
        }
    }
    whole
}

/// Gives `found` the replacements of `rule`, a rule of `code`; none for a rule that replaces nothing. `None` when they
/// cannot be told or hold more names than `room`.
fn of_rule(rule: &Rule, code: &str, sets: &mut Sets<'_>, room: &mut usize, found: &mut dyn FnMut(Replacement)) -> Option<()> {
    // The rules of an included file are not read.
    if rule.kind == RuleKind::Text && code.get(rule.span.clone()).is_some_and(|text| text.starts_with("include")) {
        return None;
    }
    let kind = if rule.kind == RuleKind::Contextual { rule.change } else { Some(rule.kind) };
    if !matches!(kind, Some(RuleKind::Single | RuleKind::Ligature | RuleKind::Multiple | RuleKind::Alternates)) {
        return Some(());
    }
    let mut names = |items: &[Item]| -> Option<Vec<Arc<Vec<String>>>> {
        let set = |item: &Item| Some(sets.item(rule.entry, code, item)).filter(|set| set.complete).map(|set| set.names);
        items.iter().map(set).collect()
    };
    let input = names(&rule.pattern.input)?;
    let results = names(&rule.results)?;
    let mut take = |names: usize| -> Option<()> {
        *room = room.checked_sub(names)?;
        Some(())
    };
    match (input.as_slice(), results.as_slice()) {
        ([from], [choices]) if kind == Some(RuleKind::Alternates) => {
            take(from.len().checked_mul(choices.len())?.checked_mul(2)?)?;
            for from in from.iter() {
                choices.iter().for_each(|to| found((vec![from.clone()], vec![to.clone()])));
            }
        }
        // A class is replaced glyph by glyph, by a class of its length or by one glyph.
        ([from], results) => {
            take(from.len().checked_mul(results.len().checked_add(1)?)?)?;
            for (at, from) in from.iter().enumerate() {
                let to: Option<Vec<String>> = results.iter().map(|set| set.get(if set.len() == 1 { 0 } else { at }).cloned()).collect();
                found((vec![from.clone()], to?));
            }
        }
        (parts, [result]) if result.len() == 1 => {
            let count = parts.iter().try_fold(1usize, |count, set| count.checked_mul(set.len()))?;
            take(count.checked_mul(parts.len())?)?;
            if count == 0 {
                return Some(());
            }
            let mut joined: Vec<Vec<String>> = vec![Vec::new()];
            for set in parts {
                let longer = |start: &Vec<String>| set.iter().map(|next| [start.as_slice(), std::slice::from_ref(next)].concat()).collect::<Vec<_>>();
                joined = joined.iter().flat_map(longer).collect();
            }
            joined.into_iter().for_each(|from| found((from, result.to_vec())));
        }
        _ => return None,
    }
    Some(())
}
