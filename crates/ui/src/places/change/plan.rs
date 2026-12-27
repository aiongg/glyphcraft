//! Which glyphs the steps are for that find them themselves: Add Shape, Add Accent, Replace Component and Auto Space. Each asks
//! about the glyphs the recipe is for, on a thread of its own ([`ask`]), and [`together`] makes one list of the answers.
//!
//! A glyph is on from the start, off until somebody switches it on, or not possible, with the reason. With several such steps
//! it is in the first group in which it is on, else in the first where it is off.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::attach::used_glyph;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, Hint, Shape, glyph_props};
use glyphcraft_spacing::{Field, derives_metrics, effective_key, metrics_source};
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
    /// It is of another kind than the glyph the shape comes from, or no letter and no figure.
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
    /// Glyphs somebody chose that have no answer of their own: a letter the step makes of each is found in their place.
    pub become_letters: HashSet<Arc<str>>,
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
    /// The one master that changes.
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

/// The glyphs the drawings of `glyph` and their backgrounds use as a component, a corner, a cap, a segment or a brush, each as
/// often as it is used.
pub fn parts(glyph: &Glyph) -> impl Iterator<Item = &str> {
    glyph.layers.iter().flat_map(|layer| {
        let behind = layer.info.background.iter().flat_map(|b| drawn_with(&b.shapes, &b.hints));
        drawn_with(&layer.shapes, &layer.info.hints).chain(behind)
    })
}

fn drawn_with<'g>(shapes: &'g [Shape], hints: &'g [Hint]) -> impl Iterator<Item = &'g str> {
    let components = shapes.iter().filter_map(|shape| if let Shape::Component(c) = shape { Some(c.glyph.as_str()) } else { None });
    components.chain(hints.iter().filter_map(|hint| used_glyph(hint).map(|(_, name)| name)))
}

/// Whether a drawing of `glyph`, or its background, uses `part`.
pub fn uses(glyph: &Glyph, part: &str) -> bool {
    parts(glyph).any(|name| name == part)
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
        let answer = match step.kind {
            Kind::Shape => {
                let (found, stopped) = asked.shape(step)?;
                Answer { step: *at, found, stopped, ..Answer::default() }
            }
            Kind::Accent => {
                let (found, become_letters) = asked.accent(step)?;
                Answer { step: *at, found, become_letters, ..Answer::default() }
            }
            Kind::Replace => Answer { step: *at, found: asked.replace(step)?, ..Answer::default() },
            Kind::Space => Answer { step: *at, found: asked.space()?, ..Answer::default() },
            _ => continue,
        };
        out.push(answer);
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

    /// What the accent does to each letter, and which of the chosen glyphs become a letter the font lacks. Such a letter counts
    /// as chosen with the glyph the accent goes onto, since nobody can choose it itself. One that is there has to be chosen.
    fn accent(&mut self, step: &Step) -> Result<(Vec<Found>, HashSet<Arc<str>>), String> {
        let reply = self.desk.run(self.session, "glyph.markPlaces", &json!({ "mark": step.part }))?;
        let data = self.session.glyph_data().map_err(|e| e.to_string())?;
        let named: HashSet<&str> = self.question.names.iter().map(|name| &**name).collect();
        let mut found: Vec<Found> = Vec::new();
        let (mut makes, mut made): (HashSet<&str>, HashSet<&str>) = (HashSet::new(), HashSet::new());
        for entry in list(&reply, "letters") {
            let Some(name) = text(entry, "glyph") else { continue };
            let there = self.font.glyph(name).is_some();
            let onto = list(entry, "onto").filter_map(Value::as_str).filter(|base| self.chosen() && named.contains(base));
            let bases: Vec<&str> = onto.collect();
            let asked = match self.question.scope {
                Scope::All => true,
                Scope::Kind(kind) if !there => accented(name, &data) == Some(kind),
                Scope::Kind(_) | Scope::Chosen => named.contains(name) || (!there && !bases.is_empty()),
            };
            if there {
                made.extend(bases)
            } else {
                makes.extend(bases)
            }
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
        let answered: HashSet<Arc<str>> = found.iter().map(|found| Arc::clone(&found.glyph)).collect();
        let bases = self.question.names.iter().filter(|name| !answered.contains(*name));
        let (new, others): (Vec<&Arc<str>>, Vec<&Arc<str>>) = bases.partition(|name| makes.contains(&***name));
        // The letters of these are in the font.
        let done = others.into_iter().filter(|name| made.contains(&***name));
        found.extend(done.map(|name| Found { glyph: Arc::clone(name), does: Does::No(Why::NoChange) }));
        Ok((found, new.into_iter().map(Arc::clone).collect()))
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
        let mut copy = glyphcraft_engine::Session::from(self.session.detached().map_err(|e| e.to_string())?.session());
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

    /// Letters and figures are on. The height at which the command measures does not fit the others. It has no question of its
    /// own, and what it can't space is read off the font.
    fn space(&mut self) -> Result<Vec<Found>, String> {
        let data = self.session.glyph_data().map_err(|e| e.to_string())?;
        let font = self.font;
        let asked = font.masters.iter().filter(|master| self.question.layer.as_ref().is_none_or(|id| *id == master.id));
        let own = |id: &str| metrics_source(font, id).is_none_or(|source| source.id == id);
        let masters: Vec<&str> = asked.map(|master| master.id.as_str()).filter(|id| own(id)).collect();
        let does = |glyph: &Glyph| {
            if glyph.info.locked {
                return Does::No(Why::Locked);
            }
            if has_no_width(glyph, &data) {
                return Does::No(Why::Told(Stop::NoWidth, String::new()));
            }
            // One master it can be spaced in is enough: the run tells what it left in the others.
            let mut whys = masters.iter().map(|master| unspaced(font, &data, glyph, master));
            match whys.next() {
                None => return Does::No(Why::Told(Stop::OtherWidths, String::new())),
                Some(Some(why)) if whys.all(|why| why.is_some()) => return Does::No(why),
                Some(_) => {}
            }
            let letter = glyph.export && matches!(glyph_props(glyph, &data, false).category.as_deref(), Some("Letter" | "Number"));
            Does::In(if letter { Group::On } else { Group::OtherGlyphs })
        };
        // Corner shapes and the like are no glyphs of a text.
        let names = self.question.names.iter().filter(|name| self.chosen() || !name.starts_with('_'));
        Ok(names.filter_map(|name| Some(Found { glyph: Arc::clone(name), does: does(font.glyph(name)?) })).collect())
    }
}

/// Whether `glyph` is an accent, which takes no room of its own.
pub fn has_no_width(glyph: &Glyph, data: &GlyphData) -> bool {
    let props = glyph_props(glyph, data, false);
    (props.category.as_deref(), props.sub_category.as_deref()) == (Some("Mark"), Some("Nonspacing"))
}

/// Why no sidebearing of `glyph` can be set in `master`; `None` when one of them can, the other one being linked at most.
fn unspaced(font: &Font, data: &GlyphData, glyph: &Glyph, master: &str) -> Option<Why> {
    let Some(layer) = glyph.layer(master) else { return Some(Why::NoDrawing) };
    let linked = |field: Field| effective_key(glyph, layer, field).is_some();
    if derives_metrics(font, data, glyph, layer) {
        Some(Why::Aligned)
    } else if layer.shapes.is_empty() {
        Some(Why::Empty)
    } else if linked(Field::Width) || (linked(Field::Left) && linked(Field::Right)) {
        Some(Why::Told(Stop::Linked, String::new()))
    } else {
        None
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
/// beside them comes after. `turned` are the glyphs somebody switched, and whether they are on. `unnamed`
/// says why a glyph no answer names is not possible, or nothing for one that is not worth a word; it is not asked about one
/// that becomes a letter an answer names.
pub fn together(answers: &[Answer], names: &[Arc<str>], turned: &BTreeMap<Arc<str>, bool>, unnamed: impl Fn(&Arc<str>) -> Option<Why>) -> Planned {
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
        let whys = || says.iter().filter_map(|does| if let Does::No(why) = does { Some(why) } else { None });
        // What another step says of it tells more than that one has nothing to do.
        let why = whys().find(|why| **why != Why::NoChange).or_else(|| whys().next()).cloned();
        let becomes = || answers.iter().any(|answer| answer.become_letters.contains(name));
        let why = why.or_else(|| if becomes() { None } else { unnamed(name) });
        out.skipped.extend(why.map(|why| Skipped::new(name, why)));
    }
    listed.sort_by_key(|(group, _)| *group);

    let takes_part = |group: Group, name: &Arc<str>| turned.get(name).copied().unwrap_or(group.on());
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use glyphcraft_model::plist::Value as Plist;
    use glyphcraft_model::{Param, Path};
    use glyphcraft_spacing::LINK_WITH_FIRST_MASTER;

    use super::super::recipe::Recipe;
    use super::super::run::Order;
    use super::super::{Outcome, work};
    use super::*;
    use crate::places::testing;

    fn names(list: &[&str]) -> Vec<Arc<str>> {
        list.iter().map(|name| Arc::from(*name)).collect()
    }

    /// In which group a glyph stands with one step or with two, which steps take it, and what a press on it changes.
    #[test]
    fn a_glyph_is_in_the_first_group_where_it_is_on() {
        let (on, other, no) = (Some(Does::In(Group::On)), Some(Does::In(Group::OtherShape)), Some(Does::No(Why::Locked)));
        let (accent, made) = (Some(Does::In(Group::OtherAccent)), Some(Does::In(Group::Missing)));
        // What each step says; the group; the steps that take the glyph as it is at first, and those once it is switched.
        type Case<'a> = (&'a [&'a Option<Does>], Option<Group>, &'a [usize], &'a [usize]);
        let cases: [Case<'_>; 13] = [
            (&[&on], Some(Group::On), &[0], &[]),
            (&[&made], Some(Group::Missing), &[0], &[]),
            (&[&other], Some(Group::OtherShape), &[], &[0]),
            (&[&no], None, &[], &[]),
            (&[&None], None, &[], &[]),
            (&[&on, &on], Some(Group::On), &[0, 1], &[]),
            // On for one step: the one it is off for doesn't take it.
            (&[&other, &on], Some(Group::On), &[1], &[]),
            (&[&on, &accent], Some(Group::On), &[0], &[]),
            (&[&None, &made], Some(Group::Missing), &[1], &[]),
            (&[&other, &accent], Some(Group::OtherShape), &[], &[0, 1]),
            (&[&no, &accent], Some(Group::OtherAccent), &[], &[1]),
            (&[&no, &on], Some(Group::On), &[1], &[]),
            (&[&no, &None], None, &[], &[]),
        ];
        for (nth, (says, group, first, then)) in cases.into_iter().enumerate() {
            let answer = |(step, does): (usize, &&Option<Does>)| {
                let found = does.iter().map(|does| Found { glyph: "x".into(), does: does.clone() }).collect();
                Answer { step, found, ..Answer::default() }
            };
            let answers: Vec<Answer> = says.iter().enumerate().map(answer).collect();
            let switched = group.map(|group| (Arc::from("x"), !group.on())).into_iter().collect();
            for (turned, takes) in [(BTreeMap::new(), first), (switched, then)] {
                let out = together(&answers, &names(&["x"]), &turned, |_| None);
                let taken: Vec<usize> = out.takes.iter().filter(|(_, take)| !take.glyphs.is_empty()).map(|(step, _)| *step).collect();
                assert_eq!((out.groups.get("x").copied(), taken.as_slice()), (group, takes), "case {nth}, {turned:?}");
                assert_eq!((out.all.len(), out.pairs.len()), (usize::from(group.is_some()), usize::from(!takes.is_empty())), "case {nth}");
                let gives_way = out.takes.values().any(|take| !take.other.is_empty());
                assert_eq!(gives_way, group == Some(Group::OtherShape) && !takes.is_empty(), "case {nth}");
            }
        }
    }

    /// The groups stand in their order, each in the order of the glyphs, and a check says whether all, some or none take part.
    #[test]
    fn groups_stand_in_order_with_the_state_of_their_check() {
        let of = |glyph: &str, does: Does| Found { glyph: glyph.into(), does };
        let found = vec![
            of("made", Does::In(Group::Missing)),
            of("s", Does::In(Group::OtherShape)),
            of("a", Does::In(Group::On)),
            of("t", Does::In(Group::OtherShape)),
            of("locked", Does::No(Why::Locked)),
            of("b", Does::In(Group::On)),
        ];
        let answers = [Answer { step: 0, found, ..Answer::default() }];
        let turned = names(&["t", "a", "b"]).into_iter().zip([true, false, false]).collect();
        let out = together(&answers, &names(&["b", "a", "s", "t", "none"]), &turned, |_| Some(Why::Components));
        let all: Vec<&str> = out.all.iter().map(|pair| &*pair.to).collect();
        assert_eq!(all, ["b", "a", "made", "s", "t"]);
        let sections: Vec<_> = out.sections.iter().map(|s| (s.group, s.on, s.range.clone())).collect();
        assert_eq!(sections, [(Group::On, Some(false), 0..2), (Group::Missing, Some(true), 2..3), (Group::OtherShape, None, 3..5)]);
        let skipped = [Skipped::new(&"none".into(), Why::Components), Skipped::new(&"locked".into(), Why::Locked)];
        assert_eq!(out.skipped, skipped);
    }

    /// What `step` finds among `list` in `session`, and what comes of the run once `turned` are switched on.
    fn run(session: &mut Session, step: Step, list: &[&str], turned: &[&str]) -> (Planned, Outcome) {
        let question = Question { doc: (0, 0), steps: vec![(0, step.clone())], names: Arc::new(names(list)), scope: Scope::Chosen, layer: None };
        let answers = ask(session, &Desk::alone(), &question).unwrap();
        let why = unnamed(&step);
        let planned = together(&answers, &question.names, &names(turned).into_iter().map(|name| (name, true)).collect(), |_| Some(why.clone()));
        let recipe = Recipe { steps: vec![step], ..Recipe::default() };
        let order = Order { recipe, masters: testing::masters(session), sample: Vec::new(), takes: Arc::new(planned.takes.clone()) };
        let out = work(session, &Desk::alone(), &order, &planned.pairs).unwrap();
        (planned, out)
    }

    fn groups(planned: &Planned, list: &[&str]) -> Vec<Option<Group>> {
        list.iter().map(|name| planned.groups.get(*name).copied()).collect()
    }

    /// The shapes that hang in `glyph`, for each master.
    fn hung(font: &Font, glyph: &str) -> Vec<Vec<String>> {
        let layers = font.glyph(glyph).unwrap().layers.iter();
        layers.map(|layer| layer.info.hints.iter().filter_map(|hint| used_glyph(hint).map(|(_, name)| name.to_string())).collect()).collect()
    }

    #[test]
    fn another_shape_stays_until_its_glyph_is_switched_on() {
        let foot = Step { part: "_corner.foot".into(), source: "n".into(), ..Step::new(Kind::Shape, 0.0) };
        let list = ["n", "h", "H"];
        for (turned, changed, h) in [(&[][..], 1, "_corner.slab"), (&["h"][..], 2, "_corner.foot")] {
            let mut session = testing::parts();
            let (planned, out) = run(&mut session, foot.clone(), &list, turned);
            assert_eq!(groups(&planned, &list), [Some(Group::On), Some(Group::OtherShape), Some(Group::OtherGlyphs)]);
            assert_eq!((planned.pairs.len(), out.changed, out.skipped.as_slice()), (changed, changed, &[][..]));
            assert_eq!(hung(&out.font, "n"), [["_corner.foot"; 2]; 2]);
            assert_eq!(hung(&out.font, "h"), [[h; 2]; 2]);
            assert!(hung(&out.font, "H").iter().all(Vec::is_empty));
        }
    }

    /// The parts of `glyph` with where each stands, for each master.
    fn built(font: &Font, glyph: &str) -> Vec<Vec<(String, f64)>> {
        let part = |shape: &Shape| if let Shape::Component(c) = shape { Some((c.glyph.clone(), c.affine().as_coeffs()[4])) } else { None };
        font.glyph(glyph).unwrap().layers.iter().map(|layer| layer.shapes.iter().filter_map(part).collect()).collect()
    }

    #[test]
    fn an_accent_makes_the_letter_the_font_lacks_and_leaves_a_drawn_one() {
        let mut session = testing::parts();
        let before = session.font().unwrap().clone();
        let acute = Step { part: "acutecomb".into(), ..Step::new(Kind::Accent, 0.0) };
        let list = ["aacute", "cacute", "nacute", "Eacute", "n"];
        let (planned, out) = run(&mut session, acute, &list, &[]);
        assert_eq!(groups(&planned, &list), [Some(Group::Missing), Some(Group::On), None, Some(Group::OtherAccent), None]);
        let words = BatchWords::default();
        let why: Vec<(&str, String)> = planned.skipped.iter().map(|one| (&*one.glyph, one.brief(&words))).collect();
        assert_eq!(why, [("nacute", "Own drawing".to_string()), ("n", "Nothing to change".to_string())]);
        assert_eq!((out.changed, out.skipped.as_slice()), (2, &[][..]));
        for (glyph, letter) in [("aacute", "a"), ("cacute", "c")] {
            let with = |x: f64| vec![(letter.to_string(), 0.0), ("acutecomb".to_string(), x)];
            assert_eq!(built(&out.font, glyph), [with(250.0), with(270.0)], "{glyph}");
        }
        for glyph in ["nacute", "Eacute", "n"] {
            assert_eq!(out.font.glyph(glyph), before.glyph(glyph), "{glyph}");
        }
    }

    /// Of two steps the one that has a reason is heard, whichever comes first.
    #[test]
    fn nothing_to_change_gives_way_to_a_reason() {
        for whys in [[Why::NoChange, Why::Locked], [Why::Locked, Why::NoChange]] {
            let answers = whys.map(|why| Answer { found: vec![Found { glyph: "x".into(), does: Does::No(why) }], ..Answer::default() });
            let out = together(&answers, &names(&["x"]), &BTreeMap::new(), |_| None);
            assert_eq!(out.skipped, [Skipped::new(&"x".into(), Why::Locked)]);
        }
    }

    /// The letter the font lacks comes with the glyph the accent goes onto; one that is there has to be chosen itself.
    #[test]
    fn a_chosen_glyph_gives_the_letter_the_font_lacks() {
        let acute = Step { part: "acutecomb".into(), ..Step::new(Kind::Accent, 0.0) };
        let cases = [
            // There is no aacute; cacute lacks its accent, but nobody chose it; nothing takes an acute on a corner shape.
            ("a", &["aacute"][..], None),
            ("c", &[][..], Some("Nothing to change")),
            ("_corner.foot", &[][..], Some("Not used with this accent")),
        ];
        for (chosen, makes, says) in cases {
            let mut session = testing::parts();
            let before = session.font().unwrap().clone();
            let (planned, out) = run(&mut session, acute.clone(), &[chosen], &[]);
            let all: Vec<&str> = planned.all.iter().map(|pair| &*pair.to).collect();
            assert_eq!(all, makes, "{chosen}");
            assert!(makes.iter().all(|name| planned.groups.get(*name) == Some(&Group::Missing)), "{chosen}");
            let words = BatchWords::default();
            let why: Vec<(&str, String)> = planned.skipped.iter().map(|one| (&*one.glyph, one.brief(&words))).collect();
            assert_eq!(why, says.map(|says| (chosen, says.to_string())).into_iter().collect::<Vec<_>>(), "{chosen}");
            assert_eq!(out.changed, makes.len(), "{chosen}");
            assert_eq!(out.font.glyph(chosen), before.glyph(chosen), "{chosen}");
            assert_eq!(out.font.glyph("cacute"), before.glyph("cacute"), "{chosen}");
        }
    }

    /// Letters and figures are on, what else has a width is off, and every glyph that can't be spaced says why. One master in
    /// which it can be is enough.
    #[test]
    fn auto_space_is_on_for_letters_and_says_why_it_leaves_a_glyph() {
        let mut session = testing::parts();
        for (name, code) in [("one", 0x31), ("period", 0x2E)] {
            session.execute("glyph.newGlyph", &json!({"name": name, "unicodes": [code]})).unwrap();
        }
        let change = |font: &mut Font| -> glyphcraft_engine::Result<()> {
            for name in ["one", "period"] {
                font.glyph_mut(name)?.layers.iter_mut().for_each(|layer| layer.shapes = vec![Shape::Path(Path::rect(50.0, 0.0, 130.0, 100.0))]);
            }
            font.glyph_mut("H")?.info.locked = true;
            font.glyph_mut("c")?.export = false;
            font.glyph_mut("E")?.layer_mut("m01").unwrap().shapes.clear();
            Ok(())
        };
        session.edit("letters", change).unwrap();
        for master in testing::masters(&session) {
            for side in ["spacing.setLeftSidebearing", "spacing.setRightSidebearing"] {
                session.execute(side, &json!({"glyphs": ["nacute"], "layer": master, "value": "=n"})).unwrap();
            }
        }
        let told = |stop| Does::No(Why::Told(stop, String::new()));
        let (on, other, no) = (|| Does::In(Group::On), || Does::In(Group::OtherGlyphs), Does::No);
        // The glyph, what is said of it for all masters, and for the first alone.
        let cases = [
            ("n", on(), on()),
            // Its left side is linked, the right one is not.
            ("h", on(), on()),
            ("one", on(), on()),
            ("E", on(), no(Why::Empty)),
            ("period", other(), other()),
            ("_corner.foot", other(), other()),
            // It is not exported.
            ("c", other(), other()),
            ("H", no(Why::Locked), no(Why::Locked)),
            ("v", no(Why::Empty), no(Why::Empty)),
            ("acutecomb", told(Stop::NoWidth), told(Stop::NoWidth)),
            ("nacute", told(Stop::Linked), told(Stop::Linked)),
            ("cacute", no(Why::Aligned), no(Why::Aligned)),
        ];
        let mut asks = |scope, layer: Option<&str>| -> Vec<(String, Does)> {
            let list = names(&cases.iter().map(|(name, ..)| *name).collect::<Vec<_>>());
            let steps = vec![(0, Step::new(Kind::Space, 0.0))];
            let question = Question { doc: (0, 0), steps, names: Arc::new(list), scope, layer: layer.map(str::to_string) };
            let answers = ask(&mut session, &Desk::alone(), &question).unwrap();
            answers.into_iter().flat_map(|answer| answer.found).map(|found| (found.glyph.to_string(), found.does)).collect()
        };
        let all: Vec<_> = cases.iter().map(|(name, all, _)| (name.to_string(), all.clone())).collect();
        let first: Vec<_> = cases.iter().map(|(name, _, first)| (name.to_string(), first.clone())).collect();
        assert_eq!(asks(Scope::Chosen, None), all);
        assert_eq!(asks(Scope::Chosen, Some("m01")), first);
        let shown: Vec<_> = all.into_iter().filter(|(name, _)| name != "_corner.foot").collect();
        assert_eq!(asks(Scope::All, None), shown, "a shape nobody chose is not spoken of");
    }

    /// A master that takes its widths from another one has nothing to set.
    #[test]
    fn auto_space_leaves_a_master_with_the_widths_of_another() {
        let mut session = testing::font();
        let link = |font: &mut Font| -> glyphcraft_engine::Result<()> {
            Arc::make_mut(&mut font.masters)[1].params.0.push(Param::new(LINK_WITH_FIRST_MASTER, Plist::Bool(true)));
            Ok(())
        };
        session.edit("link", link).unwrap();
        for (layer, does) in [(None, Does::In(Group::On)), (Some("m02"), Does::No(Why::Told(Stop::OtherWidths, String::new())))] {
            let steps = vec![(0, Step::new(Kind::Space, 0.0))];
            let question = Question { doc: (0, 0), steps, names: Arc::new(names(&["n"])), scope: Scope::Chosen, layer: layer.map(str::to_string) };
            let answers = ask(&mut session, &Desk::alone(), &question).unwrap();
            assert_eq!(answers[0].found, [Found { glyph: "n".into(), does }]);
        }
    }
}
