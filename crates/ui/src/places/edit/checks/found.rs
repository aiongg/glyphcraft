//! What a run of the checks found, sorted by the place that repairs it. It is made on the thread the run is on.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use glyphcraft_engine::{AUDIT_NOT_COMPILED, AuditMemory, Session};
use serde_json::{Value, json};

use crate::places::release::work::Desk;
use crate::shell::font_audit::run::{Item, MAX_CHECKS, Severity};

/// Most letters one kind of fault keeps; [`Kind::count`] counts them all.
const MAX_LETTERS: usize = 20_000;
/// Most messages a fault of the whole font keeps.
const MAX_SAID: usize = 8;
/// Most points a letter keeps of its fault, to select them.
const MAX_POINTS: usize = 200;
/// Most profiles in the list.
const MAX_PROFILES: usize = 256;

/// The groups of checks whose faults one sees while drawing.
const OF_A_LETTER: [&str; 6] = ["outlines", "components", "anchors", "metrics", "color", "variations"];

/// Where a fault is repaired, in the order of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repair {
    Drawing,
    Spacing,
    Kerning,
    Marks,
    Features,
    Weights,
    Letters,
    Files,
}

impl Repair {
    pub const ALL: [Repair; 8] =
        [Repair::Drawing, Repair::Spacing, Repair::Kerning, Repair::Marks, Repair::Features, Repair::Weights, Repair::Letters, Repair::Files];

    /// The name of its section, for what is folded.
    pub fn id(self) -> &'static str {
        match self {
            Repair::Drawing => "checks.drawing",
            Repair::Spacing => "checks.spacing",
            Repair::Kerning => "checks.kerning",
            Repair::Marks => "checks.marks",
            Repair::Features => "checks.features",
            Repair::Weights => "checks.weights",
            Repair::Letters => "checks.letters",
            Repair::Files => "checks.files",
        }
    }

    /// By the group of the check. `glyph`: the fault is in a letter, not in the font.
    pub fn of(group: &str, glyph: bool) -> Repair {
        match group {
            "metrics" if glyph => Repair::Spacing,
            "kerning" => Repair::Kerning,
            "anchors" => Repair::Marks,
            "layout" => Repair::Features,
            "variations" => Repair::Weights,
            "glyphset" => Repair::Letters,
            _ if glyph => Repair::Drawing,
            _ => Repair::Files,
        }
    }

    /// Whether a fault of a letter repaired there counts in the sign at the held letter.
    pub fn while_drawing(self) -> bool {
        matches!(self, Repair::Drawing | Repair::Spacing | Repair::Marks | Repair::Weights)
    }
}

/// What a result means for the files that are written, by the check that made it. Only [`Grade::Detail`] is left out of
/// the sign, the number of faults and Fix all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Grade {
    /// The files are right all the same: overlaps the export removes, points off the grid, near misses, hints, taste.
    Detail,
    /// Something in a file is wrong.
    Fault,
    /// Some file can't be written.
    Stop,
}

impl Grade {
    /// `overlaps_stay`: the single styles are written with their overlaps. A check that isn't named here counts as a
    /// fault when its result is a failure.
    pub fn of(check: &str, severity: Severity, overlaps_stay: bool) -> Grade {
        match check.strip_prefix("check.").unwrap_or(check) {
            "variations.pathCount" | "variations.nodeCount" | "variations.nodeTypeMismatch" | "variations.componentMismatch" => Grade::Stop,
            "metrics.negativeAdvance" | "layout.undefinedGlyphInFeatures" | "sources.designspaceLoads" => Grade::Stop,
            // A counter that fills in, and a part that draws nothing.
            "outlines.pathDirection" | "components.emptyBase" => Grade::Fault,
            "outlines.overlap" | "outlines.duplicateContour" | "components.overlap" | "components.duplicate" => {
                if overlaps_stay {
                    Grade::Fault
                } else {
                    Grade::Detail
                }
            }
            // The export takes these apart.
            "components.nested" | "components.transformed" => Grade::Detail,
            _ if severity == Severity::Fail => Grade::Fault,
            _ => Grade::Detail,
        }
    }
}

/// What a kind of fault is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum About {
    Letters,
    Pairs,
    Font,
}

/// A letter with a fault, or a pair.
#[derive(Clone, Debug)]
pub struct Letter {
    pub name: Arc<str>,
    /// The second letter of a pair. Either can also be the name of a kerning group.
    pub second: Option<Arc<str>>,
    pub count: usize,
    /// How many of them the engine can repair, and how many without changing how the letter looks.
    pub fixable: usize,
    pub safe: usize,
    /// Somebody said it is fine as it is.
    pub ignored: bool,
    pub worst: Severity,
    /// Where the first of them is.
    pub master: Option<String>,
    pub layer: Option<String>,
    pub points: Vec<[usize; 2]>,
    /// The first message.
    pub said: String,
}

/// What tells one kind from another: its check, what it is about and what it means.
pub type KindKey = (String, About, Grade);

/// One kind of fault: what one check found.
#[derive(Clone, Debug)]
pub struct Kind {
    pub check: String,
    pub grade: Grade,
    /// What it is called, and what the check looks for.
    pub label: String,
    pub description: String,
    pub repair: Repair,
    pub about: About,
    pub worst: Severity,
    /// The letters or pairs in the order of the font, the ignored ones among them. Empty for a fault of the font.
    pub letters: Vec<Letter>,
    /// The field of Font Info the first one names.
    pub field: Option<String>,
    /// For a fault of the font: what was found, how often, and what can be repaired.
    pub said: Vec<String>,
    pub count: usize,
    pub fixable: usize,
    pub safe: usize,
    pub ignored: usize,
}

impl Kind {
    pub fn key(&self) -> KindKey {
        (self.check.clone(), self.about, self.grade)
    }

    /// Something in the files is wrong, or can't be written.
    pub fn fault(&self) -> bool {
        self.grade > Grade::Detail
    }
}

/// The answer of a run.
#[derive(Clone)]
pub struct Found {
    /// The worst kinds first.
    pub kinds: Vec<Arc<Kind>>,
    /// Why files could not be made to be checked, a few of the reasons.
    pub unmade: Vec<String>,
    /// What the next run need not examine again.
    pub memory: Option<AuditMemory>,
}

/// What to look at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The font as it is drawn.
    Source,
    /// One letter, with the checks one wants to see while drawing.
    Letter(Arc<str>),
    /// The files that would be made of it, compiled in memory.
    Files,
}

/// Runs the checks of the font's profile. `memory` is that of the last run on this font.
pub fn look(session: &mut Session, desk: &Desk, scope: &Scope, memory: Option<AuditMemory>) -> Result<Found, String> {
    if let Some(memory) = memory {
        memory.give(session).map_err(|e| e.to_string())?;
    }
    let mut params = json!({ "includeIgnored": true, "scope": ["source"] });
    if let Some(o) = params.as_object_mut() {
        match scope {
            Scope::Source => {}
            Scope::Letter(name) => {
                o.insert("glyphs".into(), json!([&**name]));
                o.insert("groups".into(), json!(OF_A_LETTER));
            }
            Scope::Files => {
                o.insert("scope".into(), json!(["binary", "family"]));
            }
        }
    }
    let report = desk.run(session, "audit.run", &params)?;
    let memory = (*scope == Scope::Source).then(|| AuditMemory::of(session)).flatten();
    let listed = session.execute("audit.list", &json!({})).map_err(|e| e.to_string())?;
    // What the last export with today's dialog left on; the page Files always removes overlaps.
    let kept = session.execute("file.exportSettings", &json!({ "tab": "otf" })).unwrap_or_default();
    let overlaps_stay = kept.pointer("/settings/removeOverlap").and_then(Value::as_bool) == Some(false);
    Ok(Found { kinds: kinds(report.get("results"), &checks(&listed), overlaps_stay), unmade: unmade(&report), memory })
}

fn unmade(report: &Value) -> Vec<String> {
    let notes = report.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    notes.filter(|note| note.contains(AUDIT_NOT_COMPILED)).take(MAX_SAID).map(str::to_string).collect()
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// The sets of checks one can choose from, by id and the name somebody gave them, and the one the font uses.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profiles {
    pub all: Vec<(String, Option<String>)>,
    pub chosen: String,
}

impl Profiles {
    /// From the reply of `audit.profile.list`.
    pub fn read(list: &Value) -> Profiles {
        let list = list.get("profiles").and_then(Value::as_array).into_iter().flatten().take(MAX_PROFILES);
        let mut out = Profiles::default();
        for profile in list {
            let id = text(profile, "id");
            if id.is_empty() || out.all.iter().any(|(there, _)| *there == id) {
                continue;
            }
            let is = |key: &str| profile.get(key).and_then(Value::as_bool) == Some(true);
            if is("default") {
                out.chosen = id.clone();
            }
            let label = Some(text(profile, "label")).filter(|label| !is("builtIn") && !label.is_empty());
            out.all.push((id, label));
        }
        out
    }
}

/// What the engine says of a check.
#[derive(Clone, Debug, Default)]
pub struct Check {
    pub label: String,
    pub description: String,
    pub group: String,
}

fn checks(listed: &Value) -> HashMap<String, Check> {
    let list = listed.get("checks").and_then(Value::as_array).into_iter().flatten().take(MAX_CHECKS);
    list.map(|c| (text(c, "id"), Check { label: text(c, "label"), description: text(c, "description"), group: text(c, "group") })).collect()
}

/// The pair a result is about.
fn pair(item: &Item) -> Option<[Arc<str>; 2]> {
    let pair = item.raw.pointer("/location/pair")?.as_array()?;
    let side = |i: usize| pair.get(i).and_then(Value::as_str).map(Arc::<str>::from);
    Some([side(0)?, side(1)?])
}

/// How many faults a result stands for: a check that found too many says only their number.
fn stands_for(item: &Item) -> usize {
    let many = item.raw.get("code").and_then(Value::as_str) == Some("too-many-results");
    let count = item.raw.pointer("/data/count").and_then(Value::as_f64).filter(|n| many && n.is_finite() && *n >= 1.0);
    count.map_or(1, |n| n.min(1e9) as usize)
}

/// The results of a run by the check that made them, the worst first. A letter whose drawings don't match from weight to
/// weight counts once in its kind, not once for each point.
pub fn kinds(results: Option<&Value>, checks: &HashMap<String, Check>, overlaps_stay: bool) -> Vec<Arc<Kind>> {
    let mut out: BTreeMap<KindKey, Kind> = BTreeMap::new();
    // Where a letter stands in its kind.
    let mut at: HashMap<(KindKey, Arc<str>, Option<Arc<str>>, bool), usize> = HashMap::new();
    for item in results.and_then(Value::as_array).into_iter().flatten().filter_map(|raw| Item::from_result(raw.clone())) {
        let pair = pair(&item);
        // A fault of the font has an empty name there.
        let glyph = item.glyph.as_deref().filter(|name| !name.is_empty()).map(Arc::<str>::from);
        let about = match (&glyph, &pair) {
            (Some(_), _) => About::Letters,
            (None, Some(_)) => About::Pairs,
            (None, None) => About::Font,
        };
        let known = checks.get(&item.check);
        let grade = Grade::of(&item.check, item.severity, overlaps_stay);
        let of: KindKey = (item.check.clone(), about, grade);
        let kind = out.entry(of.clone()).or_insert_with(|| {
            let group = known.map_or("", |c| c.group.as_str());
            Kind {
                check: item.check.clone(),
                grade,
                label: known.map(|c| c.label.clone()).filter(|l| !l.is_empty()).unwrap_or_else(|| item.check.clone()),
                description: known.map(|c| c.description.clone()).unwrap_or_default(),
                repair: Repair::of(group, about == About::Letters),
                about,
                worst: Severity::Info,
                letters: Vec::new(),
                field: None,
                said: Vec::new(),
                count: 0,
                fixable: 0,
                safe: 0,
                ignored: 0,
            }
        });
        let key = match (&glyph, &pair) {
            (Some(name), _) => Some((of, Arc::clone(name), None, item.ignored)),
            (None, Some([first, second])) => Some((of, Arc::clone(first), Some(Arc::clone(second)), item.ignored)),
            (None, None) => None,
        };
        let there = key.as_ref().and_then(|key| at.get(key)).copied();
        if kind.repair == Repair::Weights
            && about == About::Letters
            && let Some(letter) = there.and_then(|i| kind.letters.get_mut(i))
        {
            letter.worst = letter.worst.max(item.severity);
            continue;
        }
        let count = stands_for(&item);
        if item.ignored {
            kind.ignored += count;
        } else {
            kind.count += count;
            kind.fixable += usize::from(item.fixable);
            kind.safe += usize::from(item.fixable && item.safe);
            kind.worst = kind.worst.max(item.severity);
        }
        if kind.field.is_none() {
            kind.field = item.source_field.clone();
        }
        let Some(key) = key else {
            if kind.said.len() < MAX_SAID && !kind.said.contains(&item.message) {
                kind.said.push(item.message);
            }
            continue;
        };
        if let Some(letter) = there.and_then(|i| kind.letters.get_mut(i)) {
            letter.count += 1;
            letter.fixable += usize::from(item.fixable);
            letter.safe += usize::from(item.fixable && item.safe);
            letter.worst = letter.worst.max(item.severity);
        } else if kind.letters.len() < MAX_LETTERS {
            let (name, second) = (Arc::clone(&key.1), key.2.clone());
            at.insert(key, kind.letters.len());
            let mut points = item.addresses("points");
            points.extend(item.addresses("segments"));
            points.truncate(MAX_POINTS);
            kind.letters.push(Letter {
                name,
                second,
                count: 1,
                fixable: usize::from(item.fixable),
                safe: usize::from(item.fixable && item.safe),
                ignored: item.ignored,
                worst: item.severity,
                master: item.master,
                layer: item.layer.filter(|id| !id.is_empty()),
                points,
                said: item.message,
            });
        }
    }
    let mut out: Vec<Kind> = out.into_values().collect();
    out.sort_by(|a, b| {
        let worse = b.grade.cmp(&a.grade).then(b.worst.cmp(&a.worst));
        worse.then(b.count.cmp(&a.count)).then_with(|| a.check.cmp(&b.check))
    });
    out.into_iter().map(Arc::new).collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    fn check(group: &str) -> Check {
        Check { label: group.to_uppercase(), description: String::new(), group: group.into() }
    }

    #[test]
    fn results_go_to_the_place_that_repairs_them_and_the_worst_stand_first() {
        let checks = HashMap::from([
            ("a".to_string(), check("outlines")),
            ("b".to_string(), check("kerning")),
            ("c".to_string(), check("metrics")),
            ("d".to_string(), check("names")),
        ]);
        let fix = json!({"available": true, "safe": false});
        let results = json!([
            {"id": "r1", "check": "a", "severity": "warn", "message": "one", "location": {"glyph": "n", "points": [[0, 1]]}, "fix": fix, "ignored": false},
            {"id": "r2", "check": "a", "severity": "info", "message": "two", "location": {"glyph": "n"}, "ignored": false},
            {"id": "r3", "check": "a", "severity": "warn", "message": "fine", "location": {"glyph": "o"}, "ignored": true},
            {"id": "r4", "check": "b", "severity": "info", "message": "pair", "location": {"glyph": "", "pair": ["n", "o"]}, "ignored": false},
            {"id": "r5", "check": "c", "severity": "info", "message": "width", "location": {"glyph": "n"}, "ignored": false},
            {"id": "r6", "check": "c", "severity": "fail", "message": "line", "location": {"glyph": "", "layer": ""}, "ignored": false},
            {"id": "r7", "check": "d", "severity": "info", "code": "too-many-results", "message": "many", "location": {}, "data": {"count": 340.0}},
        ]);
        let kinds = kinds(Some(&results), &checks, false);
        let of = |repair: Repair| kinds.iter().find(|k| k.repair == repair).unwrap();
        assert_eq!(kinds[0].worst, Severity::Fail);
        let drawing = of(Repair::Drawing);
        assert_eq!((drawing.count, drawing.fixable, drawing.safe, drawing.ignored), (2, 1, 0, 1));
        assert_eq!(drawing.letters.iter().map(|l| (&*l.name, l.count, l.ignored)).collect::<Vec<_>>(), [("n", 2, false), ("o", 1, true)]);
        assert_eq!(of(Repair::Kerning).letters[0].second.as_deref(), Some("o"));
        assert_eq!(of(Repair::Spacing).count, 1, "a width is repaired where one spaces");
        assert_eq!(kinds.iter().filter(|k| k.repair == Repair::Files).map(|k| k.count).collect::<Vec<_>>(), [1, 340]);
    }

    #[test]
    fn a_fault_is_what_makes_the_files_wrong() {
        use Severity::{Fail, Info, Warn};
        let of = |check: &str, severity| Grade::of(check, severity, false);
        for check in ["outlines.overlap", "outlines.coincidentPoints", "outlines.nodesOffGrid", "outlines.nearAlignmentZone", "anchors.missing"] {
            assert_eq!(of(&format!("check.{check}"), Warn), Grade::Detail, "{check}");
        }
        assert_eq!(of("check.components.transformed", Fail), Grade::Detail, "the export takes it apart");
        assert_eq!(of("check.outlines.pathDirection", Warn), Grade::Fault);
        assert_eq!(of("check.outlines.openPath", Fail), Grade::Fault);
        assert_eq!(of("check.variations.nodeCount", Fail), Grade::Stop);
        assert_eq!((of("somebody.elses", Fail), of("somebody.elses", Info)), (Grade::Fault, Grade::Detail));
        assert_eq!(Grade::of("check.outlines.overlap", Warn, true), Grade::Fault, "a style written with its overlaps");
    }

    #[test]
    fn a_letter_that_does_not_blend_counts_once() {
        let checks = HashMap::from([("check.variations.nodeTypeMismatch".to_string(), check("variations"))]);
        let result = |id: usize, glyph: &str| json!({"id": format!("r{id}"), "check": "check.variations.nodeTypeMismatch", "severity": "fail", "message": "a point", "location": {"glyph": glyph}});
        let results = json!([result(1, "j"), result(2, "j"), result(3, "j"), result(4, "thorn")]);
        let kinds = kinds(Some(&results), &checks, false);
        assert_eq!((kinds.len(), kinds[0].count, kinds[0].grade), (1, 2, Grade::Stop));
        assert_eq!(kinds[0].letters.iter().map(|l| (&*l.name, l.count)).collect::<Vec<_>>(), [("j", 1), ("thorn", 1)]);
    }

    #[test]
    fn the_set_of_checks_of_a_font_is_known_without_a_run() {
        let list = json!({"profiles": [
            {"id": "outlines", "label": "outlines", "builtIn": true, "default": false},
            {"id": "ours", "label": "Our house", "builtIn": false, "default": true},
        ]});
        let read = Profiles::read(&list);
        assert_eq!(read.chosen, "ours");
        assert_eq!(read.all, [("outlines".to_string(), None), ("ours".to_string(), Some("Our house".to_string()))]);
    }
}
