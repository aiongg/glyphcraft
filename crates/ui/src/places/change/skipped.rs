//! What a run leaves as it is, a glyph or one drawing of it, and why. The commands say which ones they skip; what they leave
//! without a word is told by [`super::steps::Step::leaves`], and in the end every glyph is held against what it was.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, Layer, Shape};
use glyphcraft_spacing::derives_metrics_with;
use serde_json::Value;

use super::BatchWords;
use super::recipe::Pair;
use crate::app::plain_text;
use crate::app::tongue::Tongue;

/// Most characters of a reason in the row of a glyph; its tooltip has all of it.
const BRIEF: usize = 24;

/// Why something stays as it is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    /// The font has no such glyph; a set still names it.
    Missing,
    /// There is a glyph with the new name.
    Existing,
    Locked,
    /// Its name ends with the suffix.
    Suffix,
    /// There is no capital to make a small one from.
    NoCapital,
    /// The glyph has no drawing in the master.
    NoDrawing,
    /// Nothing is drawn in it.
    Empty,
    /// It has components alone, and the step works on outlines.
    Components,
    /// Automatic alignment gives it its width.
    Aligned,
    /// No stem to measure in the master.
    NoStem,
    /// It was put back, since its nodes might not pair up with those of the other masters after the step.
    Unsure,
    /// The steps leave it as it was.
    NoChange,
    NotMade,
    /// What the command said, in English until [`Report::drawn`].
    Said(String),
}

impl Why {
    pub fn words<'a>(&'a self, words: &'a BatchWords) -> &'a str {
        match self {
            Why::Missing => words.missing.as_str(),
            Why::Existing => words.existing.as_str(),
            Why::Locked => words.locked.as_str(),
            Why::Suffix => words.has_suffix.as_str(),
            Why::NoCapital => words.no_capital.as_str(),
            Why::NoDrawing => words.no_drawing.as_str(),
            Why::Empty => words.no_outline.as_str(),
            Why::Components => words.components.as_str(),
            Why::Aligned => words.aligned.as_str(),
            Why::NoStem => words.no_stem.as_str(),
            Why::Unsure => words.unsure.as_str(),
            Why::NoChange => words.no_change.as_str(),
            Why::NotMade => words.not_made.as_str(),
            Why::Said(text) => text,
        }
    }

    /// As the window shows it: what a command said in the language of `t`, with a capital.
    fn drawn(&self, t: &Tongue) -> Why {
        let Why::Said(text) = self else { return self.clone() };
        let text = plain_text::refusal(t, text, None);
        let mut rest = text.chars();
        let first = rest.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
        Why::Said(first + rest.as_str())
    }
}

/// A glyph that was skipped, or one of its drawings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    pub glyph: Arc<str>,
    /// The reasons, each with the names of the masters it is about; none when it is about all of them.
    pub why: Vec<(Why, Vec<String>)>,
}

impl Skipped {
    pub fn new(glyph: &Arc<str>, why: Why) -> Skipped {
        Skipped { glyph: Arc::clone(glyph), why: vec![(why, Vec::new())] }
    }

    /// The reasons, a line each.
    pub fn lines(&self, words: &BatchWords) -> Vec<String> {
        let line = |(why, masters): &(Why, Vec<String>)| {
            let why = why.words(words);
            if masters.is_empty() { why.to_string() } else { words.of_masters.fill(&[("names", masters.join(", ").as_str()), ("why", why)]) }
        };
        self.why.iter().map(line).collect()
    }

    /// The first reason in the room a row has.
    pub fn brief(&self, words: &BatchWords) -> String {
        let fits = |text: &str| text.chars().count() <= BRIEF;
        let line = self.lines(words).into_iter().next().unwrap_or_default();
        if fits(&line) {
            return line;
        }
        let why = self.why.first().map_or("", |(why, _)| why.words(words));
        if fits(why) { why.to_string() } else { words.failed.as_str().to_string() }
    }
}

/// The glyphs that are made of each glyph.
pub type Made<'a> = HashMap<&'a str, Vec<&'a str>>;

/// The commands that work on outlines alone.
pub fn on_outlines(command: &str) -> bool {
    command.starts_with("filter.") || matches!(command, "path.removeOverlap" | "path.addExtremes")
}

fn has_paths(layer: &Layer) -> bool {
    layer.shapes.iter().any(|shape| matches!(shape, Shape::Path(_)))
}

/// What a command that works on outlines has nothing to do with in `layer`.
pub fn without_paths(layer: &Layer) -> Option<Why> {
    if has_paths(layer) { None } else { Some(if layer.shapes.is_empty() { Why::Empty } else { Why::Components }) }
}

/// Why `command` left the drawing `layer` of `glyph`: what the font shows, else what the command said.
fn reason(command: &str, glyph: &Glyph, (font, data): (&Font, Option<&GlyphData>), layer: &str, (said, making): (Option<&str>, bool)) -> Why {
    // A copy of a locked glyph can be made.
    if glyph.info.locked && !making {
        return Why::Locked;
    }
    let Some(layer) = glyph.layer(layer) else { return Why::NoDrawing };
    if command.starts_with("spacing.") && derives_metrics_with(font, data, glyph, layer) {
        return Why::Aligned;
    }
    let outlines = if on_outlines(command) { without_paths(layer) } else { None };
    outlines.or_else(|| layer.shapes.is_empty().then_some(Why::Empty)).unwrap_or_else(|| said.map_or(Why::Empty, |text| Why::Said(text.to_string())))
}

/// What the steps left out, and what they did to the letters beside their own work.
#[derive(Debug, Default)]
pub struct Notes {
    /// For each glyph the ids of the masters and why.
    left: HashMap<String, Vec<(String, Why)>>,
    /// The glyphs whose masters have as many nodes as each other, but not the same ones any more.
    twisted: HashSet<String>,
}

impl Notes {
    pub fn add(&mut self, glyph: &str, master: &str, why: Why) {
        let list = self.left.entry(glyph.to_string()).or_default();
        if !list.iter().any(|(at, known)| at == master && *known == why) {
            list.push((master.to_string(), why));
        }
    }

    /// Takes in the glyphs that `reply`, the answer of a batch, says no longer pair up between the masters.
    pub fn take_twisted(&mut self, reply: &Value) {
        let apart = reply.get("apart").and_then(Value::as_array).into_iter().flatten();
        let twisted = apart.filter(|entry| entry.get("why").and_then(Value::as_str) == Some("twisted"));
        self.twisted.extend(twisted.filter_map(|entry| Some(entry.get("glyph")?.as_str()?.to_string())));
    }

    pub fn is_twisted(&self, glyph: &str) -> bool {
        self.twisted.contains(glyph)
    }

    /// Takes in what `reply`, the answer of `command`, lists as skipped. `font` is the font after it, with the document's glyph data, `made` what the
    /// command was to make of each glyph.
    pub fn take(&mut self, command: &str, reply: &Value, (font, data): (&Font, Option<&GlyphData>), masters: &[String], made: Option<&Made<'_>>) {
        for entry in reply.get("skipped").and_then(Value::as_array).into_iter().flatten() {
            let text = |key: &str| entry.get(key).and_then(Value::as_str);
            // The commands of spacing list names, and say once which layer they are about.
            let named = entry.as_str();
            let Some(name) = named.or_else(|| text("glyph")) else { continue };
            let layer = if named.is_some() { reply.get("layer").and_then(Value::as_str) } else { text("layer") };
            let Some(glyph) = font.glyph(name) else { continue };
            for master in masters.iter().filter(|id| layer.is_none_or(|layer| layer == id.as_str())) {
                let why = match text("why") {
                    Some("unsure") => Why::Unsure,
                    _ => reason(command, glyph, (font, data), master, (text("reason"), made.is_some())),
                };
                // The width of a glyph without an outline is set all the same.
                if command == "spacing.centerInWidth" && why == Why::Empty {
                    continue;
                }
                match made {
                    None => self.add(name, master, why),
                    Some(made) => made.get(name).into_iter().flatten().for_each(|to| self.add(to, master, why.clone())),
                }
            }
        }
    }

    /// Whether the run changed or made the glyph of `pair`, and what it left out of it. `changing` are the glyphs the steps
    /// were for.
    pub fn outcome(&self, before: &Font, after: &Font, pair: &Pair, masters: &[String], changing: &HashSet<&str>) -> (bool, Option<Skipped>) {
        let notes = self.left.get(&*pair.to).map(Vec::as_slice).unwrap_or_default();
        let Some(new) = after.glyph(&pair.to).map(|glyph| &**glyph) else {
            let why = notes.first().map_or(Why::NotMade, |(_, why)| why.clone());
            return (false, Some(Skipped::new(&pair.from, why)));
        };
        let old = before.glyph(&pair.to).map(|glyph| &**glyph);
        let mut changed = old.is_none();
        let mut whys: Vec<(Why, Vec<String>)> = Vec::new();
        let mut put = |why: Why, master: &str| match whys.iter_mut().find(|(known, _)| *known == why) {
            Some((_, at)) => at.push(master.to_string()),
            None => whys.push((why, vec![master.to_string()])),
        };
        for master in masters {
            let moved = old.is_none_or(|old| differs((before, old), (after, new), master));
            changed |= moved;
            let layer = new.layer(master);
            let follows = layer.is_some_and(|layer| follows(layer, changing));
            let mut told = false;
            for (_, why) in notes.iter().filter(|(at, _)| at == master) {
                let counts = match why {
                    Why::Locked | Why::NoDrawing => true,
                    Why::Empty => !moved,
                    _ => !follows,
                };
                if counts {
                    told |= matches!(why, Why::Locked | Why::NoDrawing);
                    put(why.clone(), master);
                }
            }
            if layer.is_none() && !told {
                put(Why::NoDrawing, master);
            }
        }
        if whys.is_empty() {
            return (changed, (!changed).then(|| Skipped::new(&pair.to, Why::NoChange)));
        }
        let name = |id: &String| after.masters.iter().find(|m| m.id == *id).map_or_else(|| id.clone(), |m| after.master_name(m).to_string());
        let why = whys.into_iter().map(|(why, at)| (why, if at.len() == masters.len() { Vec::new() } else { at.iter().map(name).collect() }));
        (changed, Some(Skipped { glyph: Arc::clone(&pair.to), why: why.collect() }))
    }
}

/// Whether `layer` is built from glyphs alone, one of `changing` among them: it changes with that one.
fn follows(layer: &Layer, changing: &HashSet<&str>) -> bool {
    !has_paths(layer) && layer.shapes.iter().any(|shape| matches!(shape, Shape::Component(c) if changing.contains(c.glyph.as_str())))
}

/// Whether a glyph is drawn in `master` otherwise than before, by itself or by its components.
fn differs((before, old): (&Font, &Glyph), (after, new): (&Font, &Glyph), master: &str) -> bool {
    let (was, is) = (old.layer(master), new.layer(master));
    if was != is {
        return true;
    }
    let built = is.is_some_and(|layer| layer.shapes.iter().any(|shape| matches!(shape, Shape::Component(_))));
    built && matches!((before.outline_of(old, master), after.outline_of(new, master)), (Ok(was), Ok(is)) if was != is)
}

/// How a run ended.
#[derive(Debug, PartialEq)]
pub struct Report {
    /// It made glyphs instead of changing the ones there are.
    pub new: bool,
    /// How many glyphs changed or were made.
    pub changed: usize,
    pub skipped: Vec<Skipped>,
}

impl Report {
    /// The report as the window shows it in the language of `t`.
    pub fn drawn(&self, t: &Tongue) -> Report {
        let one = |s: &Skipped| Skipped { glyph: Arc::clone(&s.glyph), why: s.why.iter().map(|(why, at)| (why.drawn(t), at.clone())).collect() };
        Report { new: self.new, changed: self.changed, skipped: self.skipped.iter().map(one).collect() }
    }

    pub fn words(&self, words: &BatchWords, t: &Tongue) -> String {
        let changed = t.count(self.changed);
        if self.skipped.is_empty() {
            let template = if self.new { &words.made } else { &words.changed };
            return template.fill(&[("n", changed.as_str())]);
        }
        let template = if self.new { &words.made_skipped } else { &words.changed_skipped };
        template.fill(&[("n", changed.as_str()), ("skipped", t.count(self.skipped.len()).as_str())])
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use glyphcraft_engine::Session;
    use serde_json::json;

    use super::super::recipe::{Recipe, pairs};
    use super::super::run::{Order, carry_out};
    use super::super::steps::{Kind, Step, Way};
    use super::*;
    use crate::places::release::work::Desk;
    use crate::places::testing;

    /// What a run of `steps` over `names` in `session` changed and skipped.
    fn run(session: &mut Session, steps: Vec<Step>, names: &[&str]) -> (usize, Vec<Skipped>) {
        let masters = testing::masters(session);
        let before = session.font().unwrap().clone();
        let recipe = Recipe { steps, ..Recipe::default() };
        let names: Vec<Arc<str>> = names.iter().map(|name| Arc::from(*name)).collect();
        let list = pairs(&before, None, &recipe, &names).list;
        let order = Order { recipe, masters, sample: Vec::new() };
        let (_, notes) = carry_out(session, &Desk::alone(), &order, &list).unwrap();
        let after = session.font().unwrap().clone();
        let changing: HashSet<&str> = list.iter().map(|pair| &*pair.to).collect();
        let all: Vec<_> = list.iter().map(|pair| notes.outcome(&before, &after, pair, &order.masters, &changing)).collect();
        (all.iter().filter(|(changed, _)| *changed).count(), all.into_iter().filter_map(|(_, skipped)| skipped).collect())
    }

    fn without(session: &mut Session, glyph: &str, master: &str) {
        session
            .edit("one drawing less", |font| {
                font.glyph_mut(glyph)?.layers.retain(|layer| layer.id != master);
                Ok(())
            })
            .unwrap();
    }

    /// One glyph without a drawing in a master stops neither the others nor its own other drawings.
    #[test]
    fn a_master_without_the_drawing_is_told_by_its_name() {
        for kind in [Kind::Move, Kind::Sides, Kind::Corners, Kind::Size] {
            let mut session = testing::font();
            without(&mut session, "o", "m02");
            let step = Step { way: Way::Along, ..Step::new(kind, if kind == Kind::Size { 50.0 } else { 20.0 }) };
            let (changed, skipped) = run(&mut session, vec![step], &["n", "o"]);
            let why = vec![(Why::NoDrawing, vec!["Bold".to_string()])];
            assert_eq!((changed, skipped), (2, vec![Skipped { glyph: "o".into(), why }]), "{kind:?}");
        }
    }

    /// A glyph built from one that changes goes along with it and is not skipped; one without an outline is.
    #[test]
    fn a_composite_follows_its_base_and_an_empty_glyph_is_told() {
        let mut session = testing::font();
        session.execute("glyph.newGlyph", &json!({"name": "blank"})).unwrap();
        session.execute("glyph.newGlyph", &json!({"name": "nn"})).unwrap();
        session.execute("glyph.addComponentAllMasters", &json!({"glyph": "nn", "component": "n"})).unwrap();
        let (changed, skipped) = run(&mut session, vec![Step::new(Kind::Corners, 20.0)], &["n", "nn", "blank"]);
        assert_eq!((changed, skipped), (2, vec![Skipped::new(&"blank".into(), Why::Empty)]));
    }

    /// A master that a step put back has a reason that fits the row.
    #[test]
    fn a_master_whose_nodes_might_not_pair_up_is_told_in_the_row() {
        let session = testing::font();
        let font = session.font().unwrap();
        let mut notes = Notes::default();
        let reply = json!({"skipped": [{"glyph": "n", "layer": "m02", "name": "Bold", "why": "unsure", "reason": "it is a long story of nodes"}]});
        notes.take("path.removeOverlap", &reply, (font, None), &testing::masters(&session), None);
        let (_, why) = notes.left["n"].first().unwrap();
        assert_eq!(*why, Why::Unsure);
        assert_eq!(Skipped::new(&"n".into(), why.clone()).brief(&BatchWords::default()), "Nodes might not match");
    }

    #[test]
    fn a_glyph_the_steps_do_not_change_is_told() {
        let mut session = testing::font();
        // Less than a filter does.
        let (changed, skipped) = run(&mut session, vec![Step::new(Kind::Thickness, 0.3)], &["n"]);
        assert_eq!((changed, skipped), (0, vec![Skipped::new(&"n".into(), Why::NoChange)]));
    }
}
