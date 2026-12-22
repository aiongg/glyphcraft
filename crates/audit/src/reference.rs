//! The reference checker's check ids, so selections and configuration files written for it work
//! here (`docs/spec/21-qa.md` § 3).
//!
//! `data/reference_ids.txt` lists `reference id<TAB>check id`, taken from the `ref` fields of the
//! check rows in `spec/inventory/21-qa-checks.toml`; a reference id ending in `*` stands for every
//! id that starts with what comes before it. `data/reference_old_ids.txt` lists
//! `old id<TAB>reference id` for the ids used up to the reference checker 0.12, taken from
//! FontBakery's `Lib/fontbakery/legacy_checkids.py` (https://github.com/fonttools/fontbakery,
//! Apache License 2.0).

use std::collections::BTreeSet;

use crate::profile::names_module_checks;
use crate::{CHECKS, matches_pattern};

const IDS: &str = include_str!("data/reference_ids.txt");
const OLD_IDS: &str = include_str!("data/reference_old_ids.txt");

fn pairs(table: &str) -> impl Iterator<Item = (&str, &str)> {
    table.lines().filter_map(|l| l.split_once('\t'))
}

/// `text` in the form ids are compared in: lower case, and for a current id `-` read as `_`.
fn normal(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("com.") || lower.contains("/check/") { lower } else { lower.replace('-', "_") }
}

/// Adds to `found` the check ids of the id-table entries that `keep` accepts, given each entry's id in
/// compared form and whether it stands for a family of ids.
fn collect<'a>(found: &mut BTreeSet<&'a str>, keep: impl Fn(&str, bool) -> bool) {
    for (reference, check) in pairs(IDS) {
        let (id, family) = reference.strip_suffix('*').map_or((reference, false), |stem| (stem, true));
        if keep(&normal(id), family) {
            found.insert(check);
        }
    }
}

/// Registry order, leaving out ids the registry does not hold.
fn registered(found: &BTreeSet<&str>) -> Vec<&'static str> {
    CHECKS.iter().map(|c| c.id).filter(|id| found.contains(id)).collect()
}

/// Adds the checks of the current reference id `id`, given in compared form.
fn add_current<'a>(found: &mut BTreeSet<&'a str>, id: &str) {
    collect(found, |entry, family| if family { id.starts_with(entry) } else { id == entry });
}

/// The checks a selection by reference id takes, as the reference checker matches one: every id,
/// current or old, that contains `part`. Empty when none does.
pub fn checks_matching(part: &str) -> Vec<&'static str> {
    let part = normal(part.strip_suffix('*').unwrap_or(part));
    let mut found = BTreeSet::new();
    if part.is_empty() {
        return Vec::new();
    }
    collect(&mut found, |entry, family| entry.contains(&part) || (family && part.starts_with(entry)));
    for (old, current) in pairs(OLD_IDS) {
        if normal(old).contains(&part) {
            add_current(&mut found, &normal(current));
        }
    }
    registered(&found)
}

/// The checks the one id `id` names, ours or the reference's, current or old: what a severity
/// override or a settings table of a configuration file applies to.
pub fn checks_named(id: &str) -> Vec<&'static str> {
    if let Some(c) = CHECKS.iter().find(|c| c.id == id) {
        return vec![c.id];
    }
    let id = normal(id);
    let mut found = BTreeSet::new();
    add_current(&mut found, &id);
    for (old, current) in pairs(OLD_IDS) {
        if normal(old) == id {
            add_current(&mut found, &normal(current));
        }
    }
    registered(&found)
}

/// The check ids and `prefix*` patterns the selection `pattern` stands for: itself when it matches
/// a check or can match a module check, else the checks of the reference ids that contain it.
/// Empty when it names nothing. A `check.` id is never read as a reference id.
pub fn expand(pattern: &str) -> Vec<String> {
    if CHECKS.iter().any(|c| matches_pattern(c.id, pattern)) || names_module_checks(pattern) {
        return vec![pattern.to_string()];
    }
    if pattern.starts_with("check.") {
        return Vec::new();
    }
    checks_matching(pattern).into_iter().map(str::to_string).collect()
}
