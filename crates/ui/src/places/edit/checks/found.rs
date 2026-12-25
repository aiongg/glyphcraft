//! What a run of the checks found, sorted by the place that repairs it. It is made on the thread the run is on.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// What a result means for the files; only [`Grade::Detail`] is left out of the number of faults and Fix All.
pub use glyphcraft_engine::audit_grade::{AuditGrade as Grade, Writing};
use glyphcraft_engine::{AUDIT_NOT_COMPILED, AuditMemory, Session};
use glyphcraft_model::{Features, Font};
use serde_json::{Value, json};

use super::dents::{self, Dent};
use super::digest::{self, Digest};
use super::{blending, unattached};
use crate::app::timing;
use crate::places::put;
use crate::places::release::letters;
use crate::places::release::work::Desk;
use crate::shell::font_audit::run::{Item, MAX_CHECKS, Severity};
use crate::shell::font_info_tabs::{EntryKey, EntryKind};

/// Most letters one kind of fault keeps; [`Kind::count`] counts them all.
const MAX_LETTERS: usize = 20_000;
/// Most reasons one keeps why files could not be made, and most characters a fault names.
const MAX_SAID: usize = 8;
/// Most points a letter keeps of its fault, to select them.
const MAX_POINTS: usize = 200;
/// Most profiles in the list.
const MAX_PROFILES: usize = 256;
/// How long the buttons of single kinds are tried after a change of the font, in seconds. The kinds that were not reached
/// keep theirs.
const TRIAL: f64 = 8.0;
/// Most letters a single kind is tried with, and most letters of a font whose faults of the whole font are tried: a call
/// of the engine is not cut short by [`TRIAL`], and one for ten thousands of letters takes minutes.
const TRIED_LETTERS: usize = 300;
const TRIED_FONT: usize = 5_000;
/// Most drawings, letters times weights, of a font that is checked without being asked. A look takes up to 84 KB for each
/// (measured with 131,070), so that it stays under 2 GB.
const UNASKED: usize = 20_000;
/// Most times Fix All repairs and looks again: a repair can bring up what another check has to say.
const ROUNDS: usize = 6;

/// The checks that say of many letters at once that they have no drawing.
const EMPTY_LETTERS: [&str; 2] = ["check.glyphset.emptyLetters", "check.outlines.noContours"];

/// The groups of checks whose faults one sees while drawing.
const OF_A_LETTER: [&str; 6] = ["outlines", "components", "anchors", "metrics", "color", "variations"];

/// Where a fault is repaired.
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
}

/// What a kind of fault is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum About {
    Letters,
    Pairs,
    Font,
}

/// Where in the feature code a fault is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spot {
    entry: EntryKey,
    /// Start and end in bytes of its code.
    bytes: Option<(usize, usize)>,
}

impl Spot {
    /// What a result says of it. One that only names a feature means the entry of that name.
    fn of(raw: &Value) -> Option<Spot> {
        let name = raw.pointer("/location/feature")?.as_str()?.to_string();
        let number = |key: &str| {
            let number = raw.get("data")?.get(key)?.as_f64().filter(|n| n.is_finite() && *n >= 0.0)?;
            Some(number as usize)
        };
        let kind = number("group").and_then(|group| EntryKind::ALL.get(group).copied()).unwrap_or(EntryKind::Feature);
        let bytes = number("start").zip(number("end"));
        Some(Spot { entry: EntryKey { kind, name, index: number("entry").unwrap_or_default() }, bytes })
    }

    /// The entry in the code as it is now, and the bytes if they are still those of a name. `None` when no entry has that
    /// name any more.
    pub fn now(&self, code: &Features) -> Option<(EntryKey, Option<(usize, usize)>)> {
        let group = self.entry.kind.group(code);
        let same = group.get(self.entry.index).is_some_and(|entry| entry.name == self.entry.name);
        let index = if same { self.entry.index } else { group.iter().position(|entry| entry.name == self.entry.name)? };
        let text = &group.get(index)?.code;
        let bytes = self.bytes.filter(|(start, end)| start < end && text.get(*start..*end).is_some());
        Some((EntryKey { index, ..self.entry.clone() }, bytes))
    }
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
    safe: usize,
    /// Somebody said it is fine as it is.
    pub ignored: bool,
    pub worst: Severity,
    /// Where the first of them is.
    pub master: Option<String>,
    pub layer: Option<String>,
    pub points: Vec<[usize; 2]>,
    pub spot: Option<Spot>,
    /// Its kinks between two drawings, for the kind that is about those.
    pub dents: Vec<Dent>,
}

impl Letter {
    /// Whether Fix All may repair something of it.
    pub fn is_safe(&self) -> bool {
        self.safe > 0 && !self.ignored
    }
}

/// What tells one kind from another: its check, what it is about and what it means.
pub type KindKey = (String, About, Grade);

/// One kind of fault: what one check found.
#[derive(Clone, Debug)]
pub struct Kind {
    /// The check of the engine that found it, or the cause it goes by; [`Kind::checks`] gives the checks behind that.
    pub check: String,
    pub grade: Grade,
    /// What the engine calls it.
    pub label: String,
    pub repair: Repair,
    pub about: About,
    pub worst: Severity,
    /// The letters or pairs in the order of the font, the ignored ones among them. Empty for a fault of the font.
    pub letters: Vec<Letter>,
    /// The field of Font Info the first one names.
    pub field: Option<String>,
    /// The place in the feature code the first one names.
    pub spot: Option<Spot>,
    /// The characters it is about, by the checks that name some.
    pub characters: BTreeSet<u32>,
    pub count: usize,
    pub fixable: usize,
    safe: usize,
    pub ignored: usize,
    /// What its grade was told by: how many letters are drawn, and how the files are written.
    by: (usize, Writing),
}

/// The faults of a kind that is about the font or about pairs, to be counted again after a repair.
#[derive(Clone, Debug, PartialEq)]
pub struct Whole {
    check: String,
    about: About,
    grade: Grade,
    by: (usize, Writing),
    count: usize,
}

impl Whole {
    /// How many there were.
    pub fn count(&self) -> usize {
        self.count
    }

    /// How many are still there, by the `reply` of the call that was to repair them.
    pub fn left(&self, reply: &Value) -> usize {
        let (drawn, writing) = self.by;
        let same = |raw: &&Value| text(raw, "check") == self.check && Grade::of_result(raw, drawn, writing) == Some(self.grade);
        let items = digest::left(reply).filter(same).filter_map(|raw| Item::from_result(raw.clone()));
        items.filter(|item| about_of(item) == self.about).map(|item| stands_for(&item)).sum()
    }
}

impl Kind {
    /// The kind of the pairs [`unattached`] found; `None` without any.
    fn unattached(pairs: Vec<(Arc<str>, Arc<str>)>) -> Option<Kind> {
        let letters: Vec<Letter> = pairs
            .into_iter()
            .take(MAX_LETTERS)
            .map(|(base, mark)| Letter {
                name: base,
                second: Some(mark),
                count: 1,
                fixable: 0,
                safe: 0,
                ignored: false,
                worst: Severity::Warn,
                master: None,
                layer: None,
                points: Vec::new(),
                spot: None,
                dents: Vec::new(),
            })
            .collect();
        (!letters.is_empty()).then(|| Kind {
            check: unattached::CHECK.to_string(),
            grade: Grade::Fault,
            label: "Not in the features".to_string(),
            repair: Repair::Features,
            about: About::Pairs,
            worst: Severity::Warn,
            count: letters.len(),
            letters,
            field: None,
            spot: None,
            characters: BTreeSet::new(),
            fixable: 0,
            safe: 0,
            ignored: 0,
            by: (0, Writing::default()),
        })
    }

    pub fn key(&self) -> KindKey {
        (self.check.clone(), self.about, self.grade)
    }

    /// The checks of the engine that find it.
    pub fn checks(&self) -> Vec<&str> {
        blending::checks(&self.check)
    }

    /// Something in the files is wrong, or can't be written.
    pub fn fault(&self) -> bool {
        self.grade > Grade::Detail
    }

    /// How many of its faults Fix All may repair that are in no letter.
    pub fn loose(&self) -> usize {
        if self.fault() && self.about != About::Letters { self.safe } else { 0 }
    }
}

/// The answer of a run.
#[derive(Clone)]
pub struct Found {
    /// The worst kinds first.
    pub kinds: Vec<Arc<Kind>>,
    /// The letters without a drawing. No kind counts them, unless they stop a file.
    pub empty: Arc<[Arc<str>]>,
    /// Why files could not be made to be checked, a few of the reasons.
    pub unmade: Vec<String>,
    /// What the next run need not examine again.
    pub memory: Option<AuditMemory>,
    /// The answer of the engine, for the report one saves.
    pub report: Arc<Value>,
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

/// Whether a look at the whole `font` takes minutes and much memory, so that it begins only when somebody asks.
pub fn large(font: &Font) -> bool {
    font.glyphs.len().saturating_mul(font.masters.len().max(1)) > UNASKED
}

/// The parameters of the `audit.run` for `scope`. With fewer results some checks would give only the number of what they find
/// ([`too_many`]), and the row could not lead to the glyphs.
fn asked(scope: &Scope) -> Value {
    let mut params = match scope {
        Scope::Source => json!({ "includeIgnored": true, "scope": ["source"] }),
        Scope::Letter(name) => json!({ "includeIgnored": true, "scope": ["source"], "glyphs": [&**name], "groups": OF_A_LETTER }),
        Scope::Files => json!({ "includeIgnored": true, "scope": ["binary", "family"] }),
    };
    put(&mut params, "maxResults", blending::ALL_RESULTS);
    params
}

/// How the files are written: as the last export with today's dialog left it; the page Files always removes overlaps.
fn written(session: &mut Session) -> Result<Writing, String> {
    let kept = session.execute("file.exportSettings", &json!({ "tab": "otf" })).unwrap_or_default();
    let overlaps_stay = kept.pointer("/settings/removeOverlap").and_then(Value::as_bool) == Some(false);
    session.font().map(|font| Writing::of(font, overlaps_stay)).map_err(|e| e.to_string())
}

/// How many faults of its own the letter `name` has. It runs the checks of a letter and nothing that goes through the marks
/// or the features of the font, so that it can run after each edit of a large one.
pub fn troubled(session: &mut Session, desk: &Desk, name: &Arc<str>) -> Result<usize, String> {
    let report = desk.run(session, "audit.run", &asked(&Scope::Letter(Arc::clone(name))))?;
    let listed = session.execute("audit.list", &json!({})).map_err(|e| e.to_string())?;
    let writing = written(session)?;
    let empty: HashSet<Arc<str>> = letters::empty(session).into_iter().collect();
    // Counted as the list counts them.
    let results = blending::told(report.get("results"), session, desk)?;
    Ok(troubles(&kinds(Some(&results), &checks(&listed), writing, &empty, letters::drawn(session)), name))
}

/// How many faults among `kinds` are of the letter `name`, alone or in a pair, and not ignored: the sum of the rows of the
/// list when it is about this letter, but for what makes no file wrong.
pub fn troubles<'a>(kinds: impl IntoIterator<Item = &'a Arc<Kind>>, name: &Arc<str>) -> usize {
    let of = |letter: &&Letter| !letter.ignored && (letter.name == *name || letter.second.as_ref() == Some(name));
    kinds.into_iter().filter(|kind| kind.fault()).flat_map(|kind| kind.letters.iter().filter(of)).map(|letter| letter.count).sum()
}

/// Runs the checks of the font's profile. `memory` is that of the last run on this font.
pub fn look(session: &mut Session, desk: &Desk, scope: &Scope, memory: Option<AuditMemory>) -> Result<Found, String> {
    if let Some(memory) = memory {
        memory.give(session).map_err(|e| e.to_string())?;
    }
    let report = desk.run(session, "audit.run", &asked(scope))?;
    let memory = (*scope == Scope::Source).then(|| AuditMemory::of(session)).flatten();
    let listed = session.execute("audit.list", &json!({})).map_err(|e| e.to_string())?;
    let writing = written(session)?;
    let empty: Arc<[Arc<str>]> = letters::empty(session).into();
    let none = empty.iter().cloned().collect();
    let results = blending::told(report.get("results"), session, desk)?;
    let mut kinds = kinds(Some(&results), &checks(&listed), writing, &none, letters::drawn(session));
    let apart = match scope {
        Scope::Source => unattached::unattached(session),
        Scope::Letter(name) => unattached::unattached(session).into_iter().filter(|(base, mark)| base == name || mark == name).collect(),
        Scope::Files => Vec::new(),
    };
    kinds.extend(Kind::unattached(apart).map(Arc::new));
    Ok(Found { kinds, empty, unmade: unmade(&report), memory, report: Arc::new(report) })
}

/// How many faults there are in all, without the details.
pub fn faults<'a>(kinds: impl IntoIterator<Item = &'a Arc<Kind>>) -> usize {
    kinds.into_iter().filter(|kind| kind.fault()).map(|kind| kind.count).sum()
}

/// [`faults`] without those `apart` is true of: it gets the check and, for a fault in a letter, the letter.
pub fn faults_but<'a>(kinds: impl IntoIterator<Item = &'a Arc<Kind>>, apart: &impl Fn(&str, Option<&str>) -> bool) -> usize {
    let left = |kind: &Arc<Kind>| {
        if kind.letters.is_empty() {
            return if apart(&kind.check, None) { 0 } else { kind.count };
        }
        let gone = kind.letters.iter().filter(|letter| !letter.ignored && apart(&kind.check, Some(&letter.name)));
        kind.count.saturating_sub(gone.map(|letter| letter.count).sum())
    };
    kinds.into_iter().filter(|kind| kind.fault()).map(left).sum()
}

/// How many errors there are: the sum of the rows of the list that have the sign of one.
pub fn errors<'a>(kinds: impl IntoIterator<Item = &'a Arc<Kind>>) -> usize {
    kinds.into_iter().filter(|kind| kind.worst == Severity::Fail).map(|kind| kind.count).sum()
}

/// What Fix All does, tried on a copy of the font.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tried {
    /// The parameters of the calls of `audit.fix`, one after the other.
    pub calls: Vec<Value>,
    /// What was looked at after each.
    pub scopes: Vec<Scope>,
    /// How many faults fewer there are after them.
    pub fewer: usize,
    /// The font after them, which shares with the one before what they left alone.
    pub font: Option<Arc<Font>>,
    pub told: Digest,
}

/// What [`try_all`] begins with.
pub struct Start {
    /// What to look at after each repair.
    pub scopes: Vec<Scope>,
    /// What is found there now, when it is known.
    pub kinds: Option<Vec<Arc<Kind>>>,
    pub memory: Option<AuditMemory>,
}

/// Repairs every fault of the font `session` holds that can be repaired without changing how a letter looks, looks again,
/// and goes on until that brings nothing more. A repair can bring up a fault that the next one settles, so what counts is
/// the font with the fewest faults.
pub fn try_all(session: &mut Session, desk: &Desk, start: Start) -> Result<Tried, String> {
    let Start { scopes, kinds, mut memory } = start;
    let mut see = |session: &mut Session| -> Result<Vec<Arc<Kind>>, String> {
        let mut out = Vec::new();
        for scope in &scopes {
            let memory = if *scope == Scope::Source { memory.take() } else { None };
            out.extend(look(session, desk, scope, memory)?.kinds);
        }
        Ok(out)
    };
    let mut kinds = match kinds {
        Some(kinds) => kinds,
        None => see(session)?,
    };
    let (before, start) = (faults(&kinds), kinds.clone());
    let mut told = Digest::default();
    let (mut calls, mut least, mut best) = (Vec::new(), before, Tried::default());
    while calls.len() < ROUNDS {
        let Some(mut call) = repair(&kinds) else { break };
        // The copy of a drawing as it was is made before its first repair.
        if !calls.is_empty()
            && let Some(o) = call.as_object_mut()
        {
            o.insert("keepOriginal".into(), json!("none"));
        }
        let reply = desk.run(session, "audit.fix", &call)?;
        told.add(&call, &reply);
        if reply.get("applied").and_then(Value::as_array).is_none_or(Vec::is_empty) {
            // It says why the faults the best round left are still there.
            if best.font.is_some() && best.calls.len() == calls.len() {
                told.settle(&start, &kinds);
                best.told = told;
            }
            break;
        }
        calls.push(call);
        kinds = see(session)?;
        let left = faults(&kinds);
        if left < least {
            least = left;
            let font = Arc::clone(&session.doc().map_err(|e| e.to_string())?.font);
            let mut told = told.clone();
            told.settle(&start, &kinds);
            best = Tried { calls: calls.clone(), fewer: before.saturating_sub(left), font: Some(font), told, scopes: scopes.clone() };
        }
    }
    Ok(best)
}

/// The parameters of the `audit.fix` behind the button of a kind, for all of it or for the `letters` (places in
/// [`Kind::letters`]), and the names of those it repairs.
pub fn fix(kind: &Kind, letters: Option<&[usize]>) -> (Value, Vec<Arc<str>>) {
    let mut params = json!({ "checks": kind.checks(), "safeOnly": false, "maxResults": blending::ALL_RESULTS });
    let Some(letters) = letters.filter(|_| kind.about == About::Letters) else { return (params, Vec::new()) };
    let there = letters.iter().filter_map(|i| kind.letters.get(*i)).filter(|letter| letter.fixable > 0 && !letter.ignored);
    let names: Vec<Arc<str>> = there.map(|letter| Arc::clone(&letter.name)).collect();
    if kind.checks().iter().any(|check| blending::UNMATCHED.contains(check)) {
        params = blending::call(&names);
    } else if let Some(o) = params.as_object_mut() {
        o.insert("glyphs".into(), json!(names.iter().map(|name| &**name).collect::<Vec<&str>>()));
    }
    (params, names)
}

/// What is known before the call of [`fix`] runs: those of the same `letters` that have no repair, so that it does not name
/// them, and the faults when they are in no letter.
pub fn before(kind: &Kind, letters: Option<&[usize]>) -> Digest {
    let there = letters.filter(|_| kind.about == About::Letters).into_iter().flatten().filter_map(|i| kind.letters.get(*i));
    let whole = kind.about != About::Letters && !EMPTY_LETTERS.contains(&kind.check.as_str());
    Digest::before(
        there.filter(|letter| letter.fixable == 0 && !letter.ignored).map(|letter| &letter.name),
        whole.then(|| Whole { check: kind.check.clone(), about: kind.about, grade: kind.grade, by: kind.by, count: kind.count }),
    )
}

/// What a press of Fix is about, to be found again when another repair came before it.
#[derive(Clone, Debug)]
pub struct Chosen {
    key: KindKey,
    /// The names of its letters, when it is about letters.
    names: Option<BTreeSet<Arc<str>>>,
    scopes: Vec<Scope>,
}

impl Chosen {
    /// `letters` of `kind`, as [`fix`] takes them, which a look at `scopes` finds.
    pub fn of(kind: &Kind, letters: Option<&[usize]>, scopes: Vec<Scope>) -> Chosen {
        let letters = letters.filter(|_| kind.about == About::Letters);
        let names = letters.map(|letters| letters.iter().filter_map(|i| Some(Arc::clone(&kind.letters.get(*i)?.name))).collect());
        Chosen { key: kind.key(), names, scopes }
    }

    /// The call that repairs what is there of it in the font `session` holds, and what is known before that call; `None` when
    /// nothing of it can be repaired there.
    pub fn look(&self, session: &mut Session, desk: &Desk) -> Result<Option<(Value, Digest)>, String> {
        let mut kinds = Vec::new();
        for scope in &self.scopes {
            kinds.extend(look(session, desk, scope, None)?.kinds);
        }
        Ok(self.among(&kinds))
    }

    /// As [`Chosen::look`], for what a look found. Masters that don't match can do so for another reason by then.
    pub fn among(&self, kinds: &[Arc<Kind>]) -> Option<(Value, Digest)> {
        let (check, about, grade) = &self.key;
        let same = |kind: &&Arc<Kind>| (kind.about, kind.grade) == (*about, *grade) && digest::fault(&kind.check) == digest::fault(check);
        let mut found = kinds.iter().filter(same);
        let mut kind = Kind::clone(found.next()?);
        for other in found {
            kind.letters.extend(other.letters.iter().cloned());
            kind.count += other.count;
        }
        let chosen = |names: &BTreeSet<Arc<str>>| -> Vec<usize> {
            let there = kind.letters.iter().enumerate().filter(|(_, letter)| names.contains(&letter.name));
            there.map(|(i, _)| i).collect()
        };
        let letters = self.names.as_ref().map(chosen);
        let (call, names) = fix(&kind, letters.as_deref());
        (letters.is_none() || !names.is_empty()).then(|| (call, before(&kind, letters.as_deref())))
    }
}

/// What the button of one kind does, tried on a copy of the font.
pub struct Alone {
    pub kind: KindKey,
    /// The parameters of its `audit.fix`.
    pub call: Value,
    /// The font after it; `None` when it repairs nothing.
    pub font: Option<Arc<Font>>,
    /// The letters it repairs, when the engine names them.
    pub letters: Option<BTreeSet<String>>,
    pub told: Digest,
}

/// Tries the button of each of `rows`, a kind with the letters that show, on the font `session` holds. The first ones
/// matter most: it ends after [`TRIAL`]. Those that would take long are left out, see [`quick`].
pub fn try_alone(session: &mut Session, desk: &Desk, rows: &[(Arc<Kind>, Vec<usize>)]) -> Result<Vec<Alone>, String> {
    let font = |session: &Session| session.doc().map(|doc| Arc::clone(&doc.font)).map_err(|e| e.to_string());
    let start = font(session)?;
    let began = timing::clock();
    let mut out = Vec::new();
    let glyphs = start.glyphs.len();
    for (kind, letters) in rows.iter().filter(|(kind, letters)| quick(kind, letters.len(), glyphs)) {
        if timing::clock().zip(began).is_some_and(|(now, began)| now - began > TRIAL) {
            break;
        }
        let (call, _) = fix(kind, Some(letters));
        let reply = desk.run(session, "audit.fix", &call);
        if desk.stopped() {
            return Err(String::new());
        }
        let reply = reply.unwrap_or_default();
        let mut told = before(kind, Some(letters));
        told.add(&call, &reply);
        let made = if told.changed() { Some(font(session)?) } else { None };
        out.push(Alone { kind: kind.key(), call, font: made, letters: repaired(&reply), told });
        session
            .edit("as it was", |f| {
                *f = Font::clone(&start);
                Ok(())
            })
            .map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// Whether a trial of `kind` with so many of its `letters` in a font of so many `glyphs` is soon over.
fn quick(kind: &Kind, letters: usize, glyphs: usize) -> bool {
    if kind.about == About::Letters { letters <= TRIED_LETTERS } else { glyphs <= TRIED_FONT }
}

fn applied(reply: &Value) -> impl Iterator<Item = &Value> {
    reply.get("applied").and_then(Value::as_array).into_iter().flatten()
}

/// The letters `reply` says it changed; `None` when a call was about the whole font.
fn repaired(reply: &Value) -> Option<BTreeSet<String>> {
    applied(reply).map(|entry| Some(entry.get("glyph")?.as_str()?.to_string())).collect()
}

/// The parameters of the `audit.fix` that repairs the faults among `kinds` that are safe to repair; `None` without any.
fn repair(kinds: &[Arc<Kind>]) -> Option<Value> {
    let safe: Vec<&Arc<Kind>> = kinds.iter().filter(|kind| kind.fault() && kind.safe > 0).collect();
    let checks: BTreeSet<&str> = safe.iter().flat_map(|kind| kind.checks()).collect();
    if checks.is_empty() {
        return None;
    }
    let mut params = json!({ "checks": checks, "safeOnly": true, "maxResults": blending::ALL_RESULTS });
    // A fault of the font is found only when every letter is looked at.
    if safe.iter().all(|kind| kind.about == About::Letters)
        && let Some(o) = params.as_object_mut()
    {
        let letters = safe.iter().flat_map(|kind| &kind.letters).filter(|letter| letter.is_safe());
        o.insert("glyphs".into(), json!(letters.map(|letter| &*letter.name).collect::<BTreeSet<&str>>()));
    }
    Some(params)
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
    pub group: String,
}

fn checks(listed: &Value) -> HashMap<String, Check> {
    let list = listed.get("checks").and_then(Value::as_array).into_iter().flatten().take(MAX_CHECKS);
    list.map(|c| (text(c, "id"), Check { label: text(c, "label"), group: text(c, "group") })).collect()
}

/// The pair a result is about.
fn pair(item: &Item) -> Option<[Arc<str>; 2]> {
    let pair = item.raw.pointer("/location/pair")?.as_array()?;
    let side = |i: usize| pair.get(i).and_then(Value::as_str).map(Arc::<str>::from);
    Some([side(0)?, side(1)?])
}

fn about_of(item: &Item) -> About {
    match (item.glyph.as_deref().filter(|name| !name.is_empty()), pair(item)) {
        (Some(_), _) => About::Letters,
        (None, Some(_)) => About::Pairs,
        (None, None) => About::Font,
    }
}

/// Whether a check found so much that it says only the number.
fn too_many(item: &Item) -> bool {
    item.raw.get("code").and_then(Value::as_str) == Some("too-many-results")
}

/// How many faults a result stands for.
fn stands_for(item: &Item) -> usize {
    let count = item.raw.pointer("/data/count").and_then(Value::as_f64).filter(|n| too_many(item) && n.is_finite() && *n >= 1.0);
    count.map_or(1, |n| n.min(1e9) as usize)
}

/// Checks that say the same of a letter as another one does, each with that one.
const SAID_BEFORE: [(&str, &str); 2] =
    [("check.variations.openPathInMaster", "check.outlines.openPath"), ("check.variations.nodeTypeMismatch", "check.variations.nodeCount")];

/// Leaves out what [`SAID_BEFORE`] says again of a letter, also when somebody ignores it there.
fn once(items: Vec<Item>) -> impl Iterator<Item = Item> {
    let mut named: HashSet<(&'static str, String)> = HashSet::new();
    for item in &items {
        let first = SAID_BEFORE.iter().find(|(_, first)| *first == item.check);
        named.extend(first.zip(item.glyph.clone()).map(|((_, first), glyph)| (*first, glyph)));
    }
    items.into_iter().filter(move |item| {
        let first = SAID_BEFORE.iter().find(|(again, _)| *again == item.check);
        !first.zip(item.glyph.clone()).is_some_and(|((_, first), glyph)| named.contains(&(*first, glyph)))
    })
}

/// A letter in its kind: the kind, the letter, the other letter of a pair, and whether the fault is ignored.
type KindSpot = (KindKey, Arc<str>, Option<Arc<str>>, bool);

/// The results of a run by the check that made them, the worst first. A letter whose drawings don't match from weight to
/// weight counts once in its kind, not once for each point. Of the letters `empty`, which have no drawing, only what stops
/// a file counts: the rest says the same again. `drawn`: how many letters have one.
pub fn kinds(results: Option<&Value>, checks: &HashMap<String, Check>, writing: Writing, empty: &HashSet<Arc<str>>, drawn: usize) -> Vec<Arc<Kind>> {
    let mut out: BTreeMap<KindKey, Kind> = BTreeMap::new();
    // Where a letter stands in its kind.
    let mut at: HashMap<KindSpot, usize> = HashMap::new();
    let items = results.and_then(Value::as_array).into_iter().flatten().filter_map(|raw| Item::from_result(raw.clone())).collect();
    for item in once(items) {
        let pair = pair(&item);
        // A fault of the font has an empty name there.
        let glyph = item.glyph.as_deref().filter(|name| !name.is_empty()).map(Arc::<str>::from);
        let about = about_of(&item);
        let known = checks.get(&item.check);
        let Some(grade) = Grade::of_result(&item.raw, drawn, writing) else { continue };
        let blank = match &glyph {
            Some(name) => empty.contains(name),
            None => !empty.is_empty() && too_many(&item) && EMPTY_LETTERS.contains(&item.check.as_str()),
        };
        if blank && grade != Grade::Stop {
            continue;
        }
        let check = item.raw.get(blending::CAUSE).and_then(Value::as_str).unwrap_or(&item.check).to_string();
        let of: KindKey = (check.clone(), about, grade);
        let kind = out.entry(of.clone()).or_insert_with(|| {
            let group = known.map_or("", |c| c.group.as_str());
            Kind {
                check,
                grade,
                label: known.map(|c| c.label.clone()).filter(|l| !l.is_empty()).unwrap_or_else(|| item.check.clone()),
                repair: Repair::of(group, about == About::Letters),
                about,
                worst: Severity::Info,
                letters: Vec::new(),
                field: None,
                spot: None,
                characters: BTreeSet::new(),
                count: 0,
                fixable: 0,
                safe: 0,
                ignored: 0,
                by: (drawn, writing),
            }
        });
        let key = match (&glyph, &pair) {
            (Some(name), _) => Some((of, Arc::clone(name), None, item.ignored)),
            (None, Some([first, second])) => Some((of, Arc::clone(first), Some(Arc::clone(second)), item.ignored)),
            (None, None) => None,
        };
        let there = key.as_ref().and_then(|key| at.get(key)).copied();
        let dent = (item.check == dents::CHECK).then_some(&item.raw).and_then(Dent::of);
        if kind.repair == Repair::Weights
            && about == About::Letters
            && let Some(letter) = there.and_then(|i| kind.letters.get_mut(i))
        {
            letter.worst = letter.worst.max(item.severity);
            if letter.dents.len() < dents::MOST {
                letter.dents.extend(dent);
            }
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
        if kind.characters.len() < MAX_SAID
            && let Some(code) = item.raw.pointer("/data/codepoint").and_then(Value::as_f64).filter(|code| (0.0..=1_114_111.0).contains(code))
        {
            kind.characters.insert(code as u32);
        }
        if kind.field.is_none() {
            kind.field = item.source_field.clone();
        }
        let spot = Spot::of(&item.raw);
        if kind.spot.is_none() {
            kind.spot = spot.clone();
        }
        let Some(key) = key else { continue };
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
                spot,
                dents: dent.into_iter().collect(),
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
        Check { label: group.to_uppercase(), group: group.into() }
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
        let kinds = kinds(Some(&results), &checks, Writing::default(), &HashSet::new(), 90);
        let of = |repair: Repair| kinds.iter().find(|k| k.repair == repair).unwrap();
        assert_eq!(kinds[0].worst, Severity::Fail);
        let drawing = of(Repair::Drawing);
        assert_eq!((drawing.count, drawing.fixable, drawing.safe, drawing.ignored), (2, 1, 0, 1));
        assert_eq!(drawing.letters.iter().map(|l| (&*l.name, l.count, l.ignored)).collect::<Vec<_>>(), [("n", 2, false), ("o", 1, true)]);
        assert_eq!(of(Repair::Kerning).letters[0].second.as_deref(), Some("o"));
        assert_eq!(of(Repair::Spacing).count, 1, "a width is repaired where one spaces");
        assert_eq!(kinds.iter().filter(|k| k.repair == Repair::Files).map(|k| k.count).collect::<Vec<_>>(), [1, 340]);
        assert_eq!(errors(&kinds), 1, "warnings and notes are no errors");
    }

    #[test]
    fn a_letter_that_does_not_blend_counts_once() {
        let checks = HashMap::from([("check.variations.nodeTypeMismatch".to_string(), check("variations"))]);
        let result = |id: usize, glyph: &str| json!({"id": format!("r{id}"), "check": "check.variations.nodeTypeMismatch", "severity": "fail", "message": "a point", "location": {"glyph": glyph}});
        let results = json!([result(1, "j"), result(2, "j"), result(3, "j"), result(4, "thorn")]);
        let kinds = kinds(Some(&results), &checks, Writing::default(), &HashSet::new(), 90);
        assert_eq!((kinds.len(), kinds[0].count, kinds[0].grade), (1, 2, Grade::Stop));
        assert_eq!(kinds[0].letters.iter().map(|l| (&*l.name, l.count)).collect::<Vec<_>>(), [("j", 1), ("thorn", 1)]);
        assert!(quick(&kinds[0], 2, 65_000), "two letters of a Chinese font");
        assert!(!quick(&kinds[0], 9_000, 65_000));
    }

    /// Three checks name a letter without a drawing, one of them all such letters at once. What stops the files stays.
    #[test]
    fn a_letter_without_a_drawing_is_no_fault_of_any_check() {
        let result = |check: &str, glyph: &str| json!({"id": "r", "check": check, "severity": "fail", "message": "m", "location": {"glyph": glyph}});
        let mut many = result("check.glyphset.emptyLetters", "");
        many["code"] = json!("too-many-results");
        many["data"] = json!({"count": 140.0});
        let results = json!([
            result("check.outlines.contourCount", "p"),
            result("check.outlines.contourCount", "n"),
            result("check.outlines.noContours", "p"),
            result("check.metrics.negativeAdvance", "p"),
            many,
        ]);
        let empty = HashSet::from([Arc::from("p")]);
        let kinds = kinds(Some(&results), &HashMap::new(), Writing::default(), &empty, 90);
        let left: Vec<(&str, &str)> = kinds.iter().map(|k| (k.check.as_str(), &*k.letters[0].name)).collect();
        assert_eq!(left, [("check.metrics.negativeAdvance", "p"), ("check.outlines.contourCount", "n")]);
        assert_eq!(faults(&kinds), 2);
    }

    fn all(session: &mut Session, scopes: &[Scope]) -> Vec<Arc<Kind>> {
        scopes.iter().flat_map(|scope| look(session, &Desk::alone(), scope, None).unwrap().kinds).collect()
    }

    /// Tries it on a copy, then takes the font from there: there are as many faults fewer as was said, it is one step, the
    /// calls give the same drawings, and nothing is left that could be repaired as well.
    fn promise_kept(s: &mut Session, scopes: &[Scope]) -> Tried {
        let kinds = all(s, scopes);
        let before = faults(&kinds);
        let mut copy = s.detached().unwrap().session();
        let start = Start { scopes: scopes.to_vec(), kinds: Some(kinds), memory: None };
        let tried = try_all(&mut copy, &Desk::alone(), start).unwrap();
        let steps = s.doc().unwrap().history.undo.len();
        let calls: Vec<Value> = tried.calls.iter().map(|call| json!({"command": "audit.fix", "params": call})).collect();
        let mut called = s.detached().unwrap().session();
        called.execute("command.batch", &json!({"label": "Fix all", "steps": calls})).unwrap();
        let font = Arc::clone(tried.font.as_ref().unwrap());
        s.edit("Fix all", |f| {
            *f = Font::clone(&font);
            Ok(())
        })
        .unwrap();
        let drawings = |s: &Session| -> Vec<_> {
            let glyphs = &s.font().unwrap().glyphs;
            glyphs
                .iter()
                .map(|g| (g.name.clone(), g.unicodes.clone(), g.layers.iter().map(|l| (l.width, l.shapes.clone())).collect::<Vec<_>>()))
                .collect()
        };
        assert_eq!(drawings(s), drawings(&called));
        assert_eq!(faults(&all(s, scopes)), before - tried.fewer);
        assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1);
        let mut copy = s.detached().unwrap().session();
        let again = try_all(&mut copy, &Desk::alone(), Start { scopes: scopes.to_vec(), kinds: None, memory: None }).unwrap();
        assert_eq!(again, Tried::default(), "a second press would do nothing");
        tried
    }

    /// An o of two shapes drawn the same way round, in both weights.
    #[test]
    fn fix_all_opens_a_hole_and_says_how_many_faults_it_repairs() {
        let mut s = crate::places::testing::font();
        s.edit("a hole", |font| {
            for layer in &mut font.glyph_mut("o")?.layers {
                let mut inner = layer.shapes[0].clone();
                if let glyphcraft_model::Shape::Path(path) = &mut inner {
                    for node in &mut path.nodes {
                        (node.x, node.y) = (node.x * 0.5 + 125.0, node.y * 0.5 + 125.0);
                    }
                }
                layer.shapes.push(inner);
            }
            Ok(())
        })
        .unwrap();
        let tried = promise_kept(&mut s, &[Scope::Source]);
        assert_eq!((tried.fewer, tried.calls.len()), (2, 1));
        assert!(s.font().unwrap().glyph("o").unwrap().layers.iter().filter(|l| l.is_master_layer()).all(|l| l.shapes.len() == 2));
    }

    /// The space that is added has a width of its own, which is the next fault.
    #[test]
    fn fix_all_goes_on_with_what_its_repairs_bring_up() {
        let mut s = crate::places::testing::font();
        s.edit("no such space", |font| {
            let names: Vec<String> = font.glyphs.iter().filter(|g| g.unicodes.contains(&0xA0)).map(|g| g.name.clone()).collect();
            for name in names {
                font.glyph_mut(&name)?.unicodes.clear();
            }
            Ok(())
        })
        .unwrap();
        s.execute("spacing.setWidth", &json!({"glyphs": ["space"], "value": 231})).unwrap();
        let scopes = [Scope::Source, Scope::Files];
        let missing = |s: &mut Session| all(s, &scopes).iter().any(|kind| kind.check == "check.glyphset.whitespaceGlyphs");
        assert!(missing(&mut s));
        assert!(promise_kept(&mut s, &scopes).fewer > 0);
        assert!(!missing(&mut s));
        assert!(all(&mut s, &scopes).iter().all(|kind| kind.check != "check.metrics.whitespaceWidths" || !kind.fault()));
    }

    /// A path that runs the other way, one that begins elsewhere, two that changed places and one with a node more: each has
    /// a row of its own, with all of the letters, and the repair of its row brings the masters together.
    #[test]
    fn letters_that_do_not_match_are_sorted_by_the_cause() {
        use glyphcraft_model::{Node, NodeKind, Path, Shape};
        let d = |x: f64, size: f64| {
            use NodeKind::{Curve, Line, OffCurve};
            let at = [(0.0, 0.0, Line), (1.0, 0.0, Line), (1.5, 0.0, OffCurve), (1.5, 1.0, OffCurve), (1.0, 1.0, Curve), (0.0, 1.0, Line)];
            Path::new(true, at.map(|(dx, dy, kind)| Node::new(x + dx * size, dy * size, kind)).to_vec())
        };
        let square = |x: f64| {
            Path::new(true, [(0.0, 0.0), (90.0, 0.0), (90.0, 90.0), (0.0, 90.0)].map(|(dx, dy)| Node::new(x + dx, dy, NodeKind::Line)).to_vec())
        };
        let begun = |mut path: Path| {
            path.nodes.rotate_left(1);
            path
        };
        let back = |mut path: Path| {
            path.nodes.reverse();
            let kinds: Vec<NodeKind> = d(0.0, 1.0).nodes.iter().map(|n| n.kind).collect();
            path.nodes.iter_mut().zip(kinds).for_each(|(node, kind)| node.kind = kind);
            path.nodes.rotate_left(1);
            path
        };
        let more = |mut path: Path| {
            path.nodes.insert(1, Node::new(200.0, 0.0, NodeKind::Line));
            path
        };
        let letters = [
            ("n", vec![d(0.0, 400.0)], vec![begun(d(0.0, 420.0))]),
            ("o", vec![d(0.0, 400.0)], vec![back(d(0.0, 420.0))]),
            ("h", vec![d(0.0, 400.0), square(700.0)], vec![square(700.0), d(0.0, 420.0)]),
            ("H", vec![d(0.0, 400.0)], vec![more(d(0.0, 420.0))]),
        ];
        let mut s = crate::places::testing::font();
        s.edit("drawings that do not match", |font| {
            for (name, light, bold) in &letters {
                let mut glyph = font.glyph_mut(name)?;
                for (layer, paths) in glyph.layers.iter_mut().zip([light, bold]) {
                    layer.shapes = paths.iter().cloned().map(Shape::Path).collect();
                }
            }
            Ok(())
        })
        .unwrap();
        let stops = |s: &mut Session| -> Vec<Arc<Kind>> { all(s, &[Scope::Source]).into_iter().filter(|kind| kind.grade == Grade::Stop).collect() };
        let kinds = stops(&mut s);
        let rows: BTreeMap<&str, Vec<&str>> = kinds.iter().map(|k| (k.check.as_str(), k.letters.iter().map(|l| &*l.name).collect())).collect();
        let wanted =
            [(blending::START, vec!["n"]), (blending::DIRECTION, vec!["o"]), (blending::ORDER, vec!["h"]), ("check.variations.nodeCount", vec!["H"])];
        assert_eq!(rows, BTreeMap::from(wanted));
        for kind in kinds.iter().filter(|kind| blending::by_cause(&kind.check)) {
            let (call, _) = fix(kind, Some(&[0]));
            s.execute("audit.fix", &call).unwrap();
        }
        assert_eq!(stops(&mut s).iter().map(|k| k.check.as_str()).collect::<Vec<_>>(), ["check.variations.nodeCount"]);
    }

    /// The first letter of a color font may not have a drawing, which no repair can change; the other two can be repaired.
    #[test]
    fn a_kind_has_a_button_only_when_a_trial_repaired_something() {
        use glyphcraft_model::{Layer, PaletteEntry, Shape};
        let checks = ["check.outlines.openPath", "check.glyphset.whitespaceGlyphs", "check.color.emptyGlyphOneForColrV0"];
        let mut s = Session::new();
        s.execute("file.newFromGlyphSets", &json!({"text": "A B n"})).unwrap();
        for name in ["A", "B", "n"] {
            s.execute("path.addRectangle", &json!({"glyph": name, "x": 60, "y": 0, "width": 400, "height": 500})).unwrap();
        }
        s.execute("colorPalette.addColor", &json!({"color": "#FF0000"})).unwrap();
        s.edit("a color and an open line", |font| {
            let mut b = font.glyph_mut("B")?;
            let mut color: Layer = b.layers[0].clone();
            color.id = "red".into();
            color.info.attrs.color_palette = Some(PaletteEntry::Index(0));
            b.layers.push(color);
            drop(b);
            if let Some(Shape::Path(path)) = font.glyph_mut("n")?.layers[0].shapes.first_mut() {
                path.closed = false;
            }
            Ok(())
        })
        .unwrap();
        let scopes = [Scope::Source, Scope::Files];
        let count =
            |kinds: &[Arc<Kind>], check: &str| kinds.iter().filter(|kind| kind.check == check && kind.fault()).map(|kind| kind.count).sum::<usize>();
        let kinds = all(&mut s, &scopes);
        let rows = kinds.iter().filter(|kind| checks.contains(&kind.check.as_str()) && kind.fixable > 0);
        let rows: Vec<(Arc<Kind>, Vec<usize>)> = rows.map(|kind| (Arc::clone(kind), (0..kind.letters.len()).collect())).collect();
        let mut copy = s.detached().unwrap().session();
        let alone = try_alone(&mut copy, &Desk::alone(), &rows).unwrap();
        for (check, works) in checks.into_iter().zip([true, true, false]) {
            let before = count(&kinds, check);
            assert!(before > 0, "{check} is not there");
            let tried = alone.iter().find(|alone| alone.kind.0 == check).unwrap();
            assert_eq!(tried.font.is_some(), works, "{check}: {}", tried.call);
            // The font of the trial is what a press gives.
            let Some(font) = &tried.font else { continue };
            let mut after = s.detached().unwrap().session();
            after
                .edit("the trial", |f| {
                    *f = Font::clone(font);
                    Ok(())
                })
                .unwrap();
            assert!(count(&all(&mut after, &scopes), check) < before, "{check}");
        }
    }

    /// Whoever draws the first letters of a new font did nothing wrong yet.
    #[test]
    fn a_new_font_has_no_faults_of_its_own() {
        let figures = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];
        let new = json!({"command": "file.new", "params": {}});
        let sets = json!({"command": "file.newFromGlyphSets", "params": {"scripts": [{"script": "latin"}]}});
        for (from, drawn) in [(&new, &["o"][..]), (&new, &["n", "o", "h", "H"][..]), (&new, &figures[..]), (&sets, &["n", "o", "y"][..])] {
            let mut s = Session::new();
            s.execute(from["command"].as_str().unwrap(), &from["params"]).unwrap();
            if drawn.len() == figures.len() {
                s.execute("glyph.addGlyphs", &json!({"text": figures.join(" ")})).unwrap();
            }
            for name in drawn {
                let low = if *name == "y" { -190 } else { 0 };
                s.execute("path.addRectangle", &json!({"glyph": name, "x": 60, "y": low, "width": 400, "height": 500})).unwrap();
            }
            let kinds = all(&mut s, &[Scope::Source, Scope::Files]);
            let faults: Vec<_> = kinds.iter().filter(|kind| kind.fault()).map(|kind| (&kind.check, kind.count, &kind.letters)).collect();
            assert!(faults.is_empty(), "{from} with {drawn:?}: {faults:?}");
        }
    }

    /// An open line is one fault, though the check of the weights stumbles over it too, and also when it is ignored.
    #[test]
    fn what_two_checks_say_of_a_letter_stands_once() {
        let result = |check: &str, glyph: &str, ignored: bool| json!({"id": format!("{check} {glyph}"), "check": check, "severity": "fail", "message": "open", "location": {"glyph": glyph}, "ignored": ignored});
        let (one, again) = ("check.outlines.openPath", "check.variations.openPathInMaster");
        let results = json!([result(again, "n", false), result(one, "n", true), result(again, "o", false)]);
        let kinds = kinds(Some(&results), &HashMap::new(), Writing::default(), &HashSet::new(), 90);
        let of = |check: &str| kinds.iter().find(|kind| kind.check == check).map(|kind| (kind.count, kind.ignored));
        assert_eq!((of(one), of(again)), (Some((0, 1)), Some((1, 0))));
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
