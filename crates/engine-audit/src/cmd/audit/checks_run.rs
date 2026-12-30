//! What the checks of a run did, for the `checks` list of a result document and the counts beside it.
//!
//! What a check found is not part of it: `audit.run` counts the results it lists, and `audit.results` those of the kept
//! run that are not on the ignore list as it is now, so a check goes from `fail` to `pass` with its last ignored result.

use std::collections::HashMap;

use glyphcraft_audit::Severity;
use serde_json::{Map, Value, json};

use super::{Examined, NOTHING_TO_READ, Run};
use crate::extensions::ModuleRun;

/// By check id: how many results count, and the most serious severity among them.
pub(super) type Found<'a> = HashMap<&'a str, (usize, Severity)>;

/// Counts one more result of `check`.
pub(super) fn count<'a>(found: &mut Found<'a>, check: &'a str, severity: Severity) {
    let e = found.entry(check).or_insert((0, Severity::Info));
    e.0 = e.0.saturating_add(1);
    e.1 = e.1.min(severity);
}

/// A registered check of the run.
#[derive(Clone, Debug)]
pub struct Checked {
    id: &'static str,
    /// Whether it had anything to read.
    ran: bool,
    /// On how many targets it was skipped, and why.
    skipped: Option<(usize, String)>,
}

/// The checks of one run.
#[derive(Clone, Debug, Default)]
pub struct ChecksRun {
    checks: Vec<Checked>,
    modules: ModuleRun,
    /// The modules that had nothing to read, and why.
    left_out: Vec<(String, &'static str)>,
    /// Whether the run asked for the checks that found nothing.
    include_passed: bool,
}

/// The `checks` of a result document and the counts of its summary.
pub(super) struct Listed {
    pub checks: Vec<Value>,
    pub passed: usize,
    pub skipped: usize,
    pub errors: usize,
}

impl ChecksRun {
    pub(super) fn new(run: &Run, ex: &Examined) -> ChecksRun {
        let of = |id: &'static str| Checked { id, ran: ex.tally.ran.get(id).is_some_and(|&n| n > 0), skipped: ex.tally.skipped.get(id).cloned() };
        ChecksRun {
            checks: run.checks.iter().map(|c| of(c.id)).collect(),
            modules: ex.modules.clone(),
            left_out: ex.modules.left_out(&run.modules),
            include_passed: run.include_passed,
        }
    }

    /// The list where `found` is what counts.
    pub(super) fn list(&self, found: &Found<'_>) -> Listed {
        let (mut passed, mut skipped) = (0usize, 0usize);
        let mut checks = Vec::new();
        for c in &self.checks {
            let mut m = Map::new();
            m.insert("id".into(), json!(c.id));
            let status = match found.get(c.id) {
                Some((n, worst)) => {
                    m.insert("results".into(), json!(n));
                    worst.as_str()
                }
                None if !c.ran => {
                    m.insert("results".into(), json!(0));
                    m.insert("reason".into(), json!(c.skipped.as_ref().map_or(NOTHING_TO_READ, |(_, reason)| reason.as_str())));
                    skipped += 1;
                    if c.skipped.as_ref().is_none_or(|(_, reason)| does_not_apply(reason)) {
                        m.insert("notApplicable".into(), json!(true));
                    }
                    "skipped"
                }
                None => {
                    m.insert("results".into(), json!(0));
                    passed += 1;
                    "pass"
                }
            };
            if let Some((n, reason)) = &c.skipped
                && c.ran
            {
                m.insert("skippedLayers".into(), json!(n));
                m.insert("reason".into(), json!(reason));
            }
            m.insert("status".into(), json!(status));
            if status != "pass" || self.include_passed {
                checks.push(Value::Object(m));
            }
        }
        let (of_modules, passed_modules, errors) = self.modules.entries(found, self.include_passed);
        checks.extend(of_modules);
        let entry = |(id, reason): &(String, &'static str)| json!({"id": id, "status": "skipped", "results": 0, "reason": reason});
        checks.extend(self.left_out.iter().map(entry));
        Listed { checks, passed: passed + passed_modules, skipped: skipped + self.left_out.len(), errors }
    }
}

/// Whether a skip reason says that the check has nothing to look at in this font, as against that it could not be done.
/// A reason not recognised here counts as not done, so that it is shown.
fn does_not_apply(reason: &str) -> bool {
    const STARTS: [&str; 8] = [
        "the font has no ",
        "the font is ",
        "the font does not ",
        "the font lacks ",
        "the font maps neither ",
        "the font supports no ",
        "the source is not ",
        "the project does not set ",
    ];
    const HOLDS: [&str; 11] = [
        "network checks are not allowed",
        "only a source keeps",
        "at least two fonts",
        "more than one master",
        "the glyph is italic",
        "keeps its overlaps",
        "not read from",
        "is not set",
        "does not reach 700",
        // What this app cannot do for any font.
        "round trip is not available here",
        "cannot be read again here",
    ];
    !reason.contains("readable") && (STARTS.iter().any(|start| reason.starts_with(start)) || HOLDS.iter().any(|words| reason.contains(words)))
}
