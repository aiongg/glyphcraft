//! Which glyphs the steps are for that find them themselves: Add Shape, Add Accent and Replace Component. Each asks the engine
//! about the glyphs the recipe is for, on a thread of its own ([`ask`]), and [`together`] makes one list of the answers.
//!
//! A glyph is on from the start, off until somebody switches it on, or not possible, with the reason. With several such steps
//! it is in the first group in which it is on, else in the first where it is off.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::attach::used_glyph;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, Hint, Shape};
use serde_json::{Map, Value, json};

use super::BatchWords;
use super::recipe::Pair;
use super::skipped::{Skipped, Stop, Why};
use super::steps::{Kind, Step};
use crate::places::release::work::Desk;
use crate::places::shared::order::Kind as Letter;

/// The groups of the glyphs that can take part, in the order they stand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    #[default]
    On,
    /// The font lacks it, and the step makes it.
    Missing,
    /// It has another shape at each place, which gives way when it takes part.
    OtherShape,
    /// It has another form of the accent.
    OtherAccent,
    /// It is of another kind than the glyph the shape comes from.
    OtherGlyphs,
}

impl Group {
    /// Whether its glyphs take part from the start.
    pub fn on(self) -> bool {
        matches!(self, Group::On | Group::Missing)
    }

    /// What stands over it; `None` for the glyphs that take part from the start.
    pub fn title(self, words: &BatchWords) -> Option<&str> {
        match self {
            Group::On | Group::Missing => None,
            Group::OtherShape => Some(words.other_shape.as_str()),
            Group::OtherAccent => Some(words.other_accent.as_str()),
            Group::OtherGlyphs => Some(words.other_glyphs.as_str()),
        }
    }
}

/// The glyphs of one group, which stand together in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub group: Group,
    /// Whether all of them take part, or none; `None` when only some do.
    pub on: Option<bool>,
    pub range: Range<usize>,
}

/// What one step makes of a glyph.
#[derive(Clone, Debug, PartialEq)]
pub enum Does {
    In(Group),
    No(Why),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub glyph: Arc<str>,
    pub does: Does,
}

/// What a step found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    /// Its place in the recipe.
    pub step: usize,
    pub found: Vec<Found>,
    /// The glyph at which the search was more work than one run may take.
    pub stopped: Option<String>,
}

/// Where the glyphs of a question come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    Kind(Letter),
    /// Somebody chose each of them, so that each is answered.
    Chosen,
}

/// What is asked of the engine: about the font `doc`, its id and revision.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub doc: (u64, u64),
    /// The steps that find their glyphs and have something to do, with their places in the recipe.
    pub steps: Vec<(usize, Step)>,
    pub names: Arc<Vec<Arc<str>>>,
    pub scope: Scope,
    /// The one master a shape is added in.
    pub layer: Option<String>,
}

/// The glyphs a step takes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Take {
    pub glyphs: Vec<Arc<str>>,
    /// Those of them in which another shape gives way.
    pub other: Vec<Arc<str>>,
}

/// Every glyph the steps found, and what is to be done with it.
#[derive(Debug, Default, PartialEq)]
pub struct Planned {
    /// The glyphs that can take part, group by group.
    pub all: Vec<Pair>,
    pub groups: HashMap<Arc<str>, Group>,
    pub sections: Vec<Section>,
    /// Those that take part.
    pub pairs: Vec<Pair>,
    pub takes: BTreeMap<usize, Take>,
    /// Those that cannot take part.
    pub skipped: Vec<Skipped>,
}

/// Whether a drawing of `glyph`, or its background, uses `part` as a component, a corner, a cap, a segment or a brush.
pub fn uses(glyph: &Glyph, part: &str) -> bool {
    let draws = |shapes: &[Shape], hints: &[Hint]| {
        shapes.iter().any(|shape| matches!(shape, Shape::Component(c) if c.glyph == part))
            || hints.iter().any(|hint| used_glyph(hint).is_some_and(|(_, name)| name == part))
    };
    glyph
        .layers
        .iter()
        .any(|layer| draws(&layer.shapes, &layer.info.hints) || layer.info.background.as_ref().is_some_and(|b| draws(&b.shapes, &b.hints)))
}

/// Why a glyph somebody chose is not possible when the answer to `step` does not name it.
pub fn unnamed(step: &Step) -> Why {
    match step.kind {
        Kind::Accent => Why::Told(Stop::NoAccent, String::new()),
        Kind::Replace => Why::Told(Stop::Unused, String::new()),
        _ => Why::Components,
    }
}

/// The answers to `question`, one for each of its steps. Each step is asked about the font as it is now.
pub fn ask(session: &mut Session, desk: &Desk, question: &Question) -> Result<Vec<Answer>, String> {
    let font = session.doc().map(|doc| Arc::clone(&doc.font)).map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(question.steps.len());
    for (nth, (at, step)) in question.steps.iter().enumerate() {
        desk.begin(nth, question.steps.len());
        let mut asked = Asked { session: &mut *session, desk, font: &font, question };
        let (found, stopped) = match step.kind {
            Kind::Shape => asked.shape(step)?,
            Kind::Accent => (asked.accent(step)?, None),
            Kind::Replace => (asked.replace(step)?, None),
            _ => continue,
        };
        out.push(Answer { step: *at, found, stopped });
    }
    Ok(out)
}

/// The string `entry` has under `key`.
fn text<'v>(entry: &'v Value, key: &str) -> Option<&'v str> {
    entry.get(key).and_then(Value::as_str)
}

fn list<'v>(reply: &'v Value, key: &str) -> impl Iterator<Item = &'v Value> {
    reply.get(key).and_then(Value::as_array).into_iter().flatten()
}

struct Asked<'a> {
    session: &'a mut Session,
    desk: &'a Desk,
    font: &'a Font,
    question: &'a Question,
}

impl Asked<'_> {
    fn chosen(&self) -> bool {
        self.question.scope == Scope::Chosen
    }

    fn shape(&mut self, step: &Step) -> Result<(Vec<Found>, Option<String>), String> {
        // The shapes themselves are glyphs of the font too.
        let fits = |name: &&str| self.font.glyph(name).is_some() && (self.chosen() || !name.starts_with('_'));
        let names: Vec<&str> = self.question.names.iter().map(|name| &**name).filter(fits).collect();
        if names.is_empty() {
            return Ok((Vec::new(), None));
        }
        let mut params: Map<String, Value> = step.of_shape(self.font, self.question.layer.as_deref());
        params.insert("glyphs".into(), json!(names));
        let reply = self.desk.run(self.session, "glyph.shapePlaces", &Value::Object(params))?;
        let mut found = Vec::new();
        let mut answered: HashSet<&str> = HashSet::new();
        for entry in list(&reply, "glyphs") {
            let Some(name) = text(entry, "glyph") else { continue };
            answered.insert(name);
            let adds = entry.get("add").and_then(Value::as_u64).is_some_and(|count| count > 0);
            let does = match text(entry, "group") {
                Some("included") if adds => Does::In(Group::On),
                Some("otherGlyphs") if adds => Does::In(Group::OtherGlyphs),
                // It has the shape everywhere already.
                Some("included" | "otherGlyphs") => Does::No(Why::NoChange),
                Some("otherShape") => Does::In(Group::OtherShape),
                Some("ownDrawing") => Does::No(Why::Told(Stop::OwnDrawing, String::new())),
                _ => Does::No(Why::of_shape(text(entry, "why").unwrap_or_default(), text(entry, "reason").unwrap_or_default())),
            };
            // What follows its parts or has nothing to do is of interest only where somebody asked for it.
            let quiet = matches!(does, Does::No(Why::Components | Why::Empty | Why::NoChange));
            if self.chosen() || !quiet {
                found.push(Found { glyph: name.into(), does });
            }
        }
        let stopped = text(&reply, "stopped").map(str::to_string);
        if stopped.is_some() {
            let left = names.iter().filter(|name| !answered.contains(**name));
            found.extend(left.map(|name| Found { glyph: (*name).into(), does: Does::No(Why::Told(Stop::Unsearched, String::new())) }));
        }
        Ok((found, stopped))
    }

    fn accent(&mut self, step: &Step) -> Result<Vec<Found>, String> {
        let reply = self.desk.run(self.session, "glyph.markPlaces", &json!({ "mark": step.part }))?;
        let data = self.session.glyph_data().map_err(|e| e.to_string())?;
        let named: HashSet<&str> = self.question.names.iter().map(|name| &**name).collect();
        let mut found = Vec::new();
        for entry in list(&reply, "letters") {
            let Some(name) = text(entry, "glyph") else { continue };
            let there = self.font.glyph(name).is_some();
            let asked = match self.question.scope {
                Scope::All => true,
                Scope::Kind(kind) if !there => accented(name, &data) == Some(kind),
                Scope::Kind(_) | Scope::Chosen => named.contains(name),
            };
            if !asked {
                continue;
            }
            let reason = || text(entry, "reason").unwrap_or_default().to_string();
            let does = match text(entry, "group") {
                Some("has") if self.chosen() => Does::No(Why::NoChange),
                Some("has") => continue,
                _ if entry.get("locked").and_then(Value::as_bool) == Some(true) => Does::No(Why::Locked),
                Some("missing") if !there => Does::In(Group::Missing),
                Some("lacks" | "missing") => Does::In(Group::On),
                Some("otherAccent") => Does::In(Group::OtherAccent),
                Some("ownDrawing") => Does::No(Why::Told(Stop::OwnDrawing, reason())),
                Some("letterMissing") => Does::No(Why::Told(Stop::NoLetter, reason())),
                _ => Does::No(Why::Said(reason())),
            };
            found.push(Found { glyph: name.into(), does });
        }
        Ok(found)
    }

    /// The command itself says it, on a copy: it has no question of its own.
    fn replace(&mut self, step: &Step) -> Result<Vec<Found>, String> {
        let uses = |name: &&str| self.font.glyph(name).is_some_and(|glyph| uses(glyph, &step.from));
        let users: Vec<&str> = match self.question.scope {
            Scope::All => self.font.glyphs.iter().map(|glyph| glyph.name.as_str()).filter(uses).collect(),
            _ => self.question.names.iter().map(|name| &**name).filter(uses).collect(),
        };
        if users.is_empty() {
            return Ok(Vec::new());
        }
        // The steps after this one are asked about the font as it was.
        let mut copy = self.session.detached().map_err(|e| e.to_string())?.session();
        let reply = self.desk.run(&mut copy, "component.replaceInGlyphs", &json!({ "from": step.from, "to": step.part, "glyphs": users }))?;
        let goes: HashSet<&str> = list(&reply, "glyphs").filter_map(Value::as_str).collect();
        let reasons: HashMap<&str, &str> =
            list(&reply, "skipped").filter_map(|entry| Some((text(entry, "glyph")?, text(entry, "reason").unwrap_or_default()))).collect();
        let does = |name: &str| {
            if goes.contains(name) {
                Does::In(Group::On)
            } else if self.font.glyph(name).is_some_and(|glyph| glyph.info.locked) {
                Does::No(Why::Locked)
            } else {
                Does::No(reasons.get(name).map_or(Why::NoChange, |reason| Why::Said((*reason).to_string())))
            }
        };
        Ok(users.iter().map(|name| Found { glyph: (*name).into(), does: does(name) }).collect())
    }
}

/// The kind a letter with an accent would be of that the font lacks: a list shows it under that once it is made.
fn accented(name: &str, data: &GlyphData) -> Option<Letter> {
    let code = data.lookup(data.split_suffix(name).0, &[]).unicode.map(|unicode| unicode.value)?;
    let c = char::from_u32(code)?;
    if c.is_uppercase() {
        Some(Letter::UpperAccented)
    } else if c.is_lowercase() {
        Some(Letter::LowerAccented)
    } else {
        None
    }
}

/// Puts the `answers` together. `names` are the glyphs that were asked about, in the order they stand; what an answer names
/// beside them comes after. `turned` are the glyphs somebody switched on or off, against what they were at first. `unnamed`
/// says why a glyph no answer names is not possible, or nothing for one that is not worth a word.
pub fn together(answers: &[Answer], names: &[Arc<str>], turned: &BTreeSet<Arc<str>>, unnamed: impl Fn(&Arc<str>) -> Option<Why>) -> Planned {
    let known: Vec<HashMap<&str, &Does>> =
        answers.iter().map(|answer| answer.found.iter().map(|found| (&*found.glyph, &found.does)).collect()).collect();
    let mut out = Planned::default();
    let mut listed: Vec<(Group, Arc<str>)> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let found = answers.iter().flat_map(|answer| &answer.found).map(|found| &found.glyph);
    for name in names.iter().chain(found) {
        if !seen.insert(&**name) {
            continue;
        }
        let says: Vec<&Does> = known.iter().filter_map(|of| of.get(&**name).copied()).collect();
        let groups: Vec<Group> = says.iter().filter_map(|does| if let Does::In(group) = does { Some(*group) } else { None }).collect();
        if let Some(group) = groups.iter().find(|group| group.on()).or(groups.first()) {
            listed.push((*group, Arc::clone(name)));
            continue;
        }
        let why = says.iter().find_map(|does| if let Does::No(why) = does { Some(why.clone()) } else { None });
        out.skipped.extend(why.or_else(|| unnamed(name)).map(|why| Skipped::new(name, why)));
    }
    listed.sort_by_key(|(group, _)| *group);

    let takes_part = |group: Group, name: &Arc<str>| group.on() != turned.contains(name);
    for (nth, (group, name)) in listed.iter().enumerate() {
        let pair = Pair { from: Arc::clone(name), to: Arc::clone(name) };
        let on = takes_part(*group, name);
        match out.sections.last_mut().filter(|section| section.group == *group) {
            Some(section) => {
                section.range.end = nth + 1;
                section.on = section.on.filter(|all| *all == on);
            }
            None => out.sections.push(Section { group: *group, on: Some(on), range: nth..nth + 1 }),
        }
        if on {
            out.pairs.push(pair.clone());
        }
        out.all.push(pair);
    }
    out.groups = listed.into_iter().map(|(group, name)| (name, group)).collect();

    for answer in answers {
        let mut take = Take::default();
        for found in &answer.found {
            let (Does::In(own), Some(group)) = (&found.does, out.groups.get(&found.glyph)) else { continue };
            // A glyph that is on for another step stays out of the one it is off for: nobody switched it on.
            if !takes_part(*group, &found.glyph) || (group.on() && !own.on()) {
                continue;
            }
            take.glyphs.push(Arc::clone(&found.glyph));
            if *own == Group::OtherShape {
                take.other.push(Arc::clone(&found.glyph));
            }
        }
        out.takes.insert(answer.step, take);
    }
    out
}
