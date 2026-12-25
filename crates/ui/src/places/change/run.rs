//! Carrying a recipe out on a copy of the font: the commands it becomes, in order, and what looks wrong afterwards.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use craft::behavior::kurbo::{BezPath, PathEl, Shape as _};
use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::every_master::goes;
use glyphcraft_engine::cmd::find_command;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, Shape};
use glyphcraft_spacing::{derives_metrics_with, metrics_source};
use serde_json::{Value, json};

use super::linked::behind;
use super::plan::{Take, has_no_width};
use super::recipe::{Make, Pair, Recipe, turned_on};
use super::skipped::{Made, Notes, Stop, Why, on_outlines};
use super::steps::{Command, Kind, Stems, Step, commands, giving};
use crate::app::targets::BATCH;
use crate::places::release::work::Desk;
use crate::places::shared::doc::Doc;
use crate::places::shared::store::Drawn;
use crate::places::weights::again::{self, Again};
use crate::shell::every_master::LISTED;

/// How many letters a filter takes at once: one can stop between them.
const AT_ONCE: usize = 400;
/// How many letters are measured for the thickness of the stems.
const SAMPLE: usize = 24;
/// A shape that keeps less than this part of its area, against the shape of the letter that keeps most, closed up.
const CLOSED: f64 = 0.04;
/// Most points of an outline whose shapes are compared.
const MAX_POINTS: usize = 20_000;
/// Most rounds in which glyphs are redrawn, each after the ones it is made of.
const MAX_ROUNDS: usize = 16;

/// A change with everything it needs, for a thread of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    pub recipe: Recipe,
    /// The drawings that change.
    pub masters: Vec<String>,
    /// The glyphs whose stems are measured.
    pub sample: Vec<Arc<str>>,
    /// The glyphs for each step that finds them, by its place in the recipe. A step that is not here gets every glyph, as when
    /// copies are made.
    pub takes: Arc<BTreeMap<usize, Take>>,
}

impl Order {
    /// The command of the step at `nth`, which finds its glyphs, in `font`; `to` are the glyphs the recipe is for.
    fn given(&self, nth: usize, step: &Step, font: &Font, to: &[String]) -> Option<Command> {
        let other: Vec<&str> = self.takes.get(&nth).into_iter().flat_map(|take| &take.other).map(|name| &**name).collect();
        giving(step, font, &self.taken(nth, to), &other, &self.masters)
    }

    /// The glyphs of that step.
    fn taken<'a>(&'a self, nth: usize, to: &'a [String]) -> Vec<&'a str> {
        match self.takes.get(&nth) {
            Some(take) => take.glyphs.iter().map(|name| &**name).collect(),
            None => to.iter().map(String::as_str).collect(),
        }
    }
}

/// Some letters of `pairs`, spread over all of them.
pub fn sample(pairs: &[Pair]) -> Vec<Arc<str>> {
    pairs.iter().step_by(pairs.len().div_ceil(SAMPLE).max(1)).map(|p| Arc::clone(&p.from)).collect()
}

/// Runs commands on a copy of the font and keeps what ran and what was skipped.
struct Runner<'a> {
    session: &'a mut Session,
    desk: &'a Desk,
    masters: &'a [String],
    ran: Vec<Command>,
    notes: Notes,
}

impl Runner<'_> {
    fn run(&mut self, id: &'static str, params: Value) -> Result<(), String> {
        self.make(id, params, None)
    }

    /// [`Runner::run`] for a command that makes the glyphs `made`.
    fn make(&mut self, id: &'static str, params: Value, made: Option<&Made<'_>>) -> Result<(), String> {
        // One for several masters goes to them as it will in the font (`Batch::land`), so that those that match stay alike.
        let several = params.get("layers").and_then(Value::as_array).is_some_and(|layers| layers.len() > 1);
        let out = if several && params.as_object().is_some_and(|params| goes(id, params).is_some()) {
            let steps = json!([{ "command": id, "params": params }]);
            self.desk.run(self.session, BATCH, &json!({ "label": id, "steps": steps, "everyMaster": LISTED }))?
        } else {
            self.desk.run(self.session, id, &params)?
        };
        // Of a batch both count: what the command left alone, and the masters that did not take it.
        for reply in out.pointer("/results/0").into_iter().chain([&out]) {
            if reply.get("skipped").and_then(Value::as_array).is_some_and(|list| !list.is_empty()) {
                let font = self.font()?;
                let data = self.data();
                self.notes.take(id, reply, (&font, data.as_deref()), self.masters, made);
            }
        }
        self.notes.take_twisted(&out);
        self.ran.push((id, params));
        Ok(())
    }

    /// Runs the commands that change one drawing, all of them or none; a refusal is the reason the glyph is left.
    fn together(&mut self, glyph: &str, master: &str, steps: &[Value]) {
        let mut commands: Vec<Command> = Vec::with_capacity(steps.len());
        for step in steps {
            let id = step.get("command").and_then(Value::as_str).and_then(find_command).map(|spec| spec.id);
            let (Some(id), Some(params)) = (id, step.get("params")) else { return self.notes.add(glyph, master, Why::NotMade) };
            commands.push((id, params.clone()));
        }
        // Not through the desk: the bar counts the glyphs.
        match self.session.execute(BATCH, &json!({ "label": BATCH, "steps": steps, "everyMaster": false })) {
            Ok(_) => self.ran.append(&mut commands),
            Err(why) => self.notes.add(glyph, master, Why::Said(why.to_string())),
        }
    }

    fn font(&self) -> Result<Arc<Font>, String> {
        self.session.doc().map(|d| Arc::clone(&d.font)).map_err(|e| e.to_string())
    }

    /// The document's glyph data.
    fn data(&self) -> Option<Arc<GlyphData>> {
        self.session.glyph_data().ok()
    }
}

/// The thickness of the stems in each drawing: the middle one of the letters in `sample`, else what the drawing states.
fn stems_of(font: &Font, masters: &[String], sample: &[Arc<str>]) -> Stems {
    let stems = crate::places::weights::stem::Stems::default();
    let em = f64::from(font.units_per_em.max(1));
    let one = |id: &String| {
        let mut found: Vec<f64> = sample.iter().filter_map(|n| stems.of(&Drawn::of(font, font.glyph(n)?, id), em)).collect();
        found.sort_by(f64::total_cmp);
        let stated = || {
            let master = font.masters.iter().find(|m| m.id == *id)?;
            font.first_stem(master, false)
        };
        found.get(found.len() / 2).copied().or_else(stated)
    };
    masters.iter().map(|id| (id.clone(), one(id))).collect()
}

/// The letters `glyph` is built from, in any drawing.
fn parts(glyph: &Glyph) -> impl Iterator<Item = &str> {
    glyph.layers.iter().flat_map(|l| &l.shapes).filter_map(|s| if let Shape::Component(c) = s { Some(c.glyph.as_str()) } else { None })
}

/// Whether `glyph` is built from parts and none of them is among `changing`.
fn stands_alone(glyph: &Glyph, changing: &HashSet<&str>) -> bool {
    let mut parts = parts(glyph).peekable();
    parts.peek().is_some() && !parts.any(|p| changing.contains(p))
}

/// How many letters of `pairs` become drawings of their own when a step works on outlines.
pub fn alone(font: &Font, pairs: &[Pair]) -> usize {
    let changing: HashSet<&str> = pairs.iter().map(|p| &*p.from).collect();
    pairs.iter().filter(|p| font.glyph(&p.from).is_some_and(|g| stands_alone(g, &changing))).count()
}

/// The names of the letters `pairs` begin from.
fn sources<'p>(pairs: impl Iterator<Item = &'p Pair>) -> Vec<String> {
    pairs.map(|p| p.from.to_string()).collect()
}

/// The letters `pairs` make, by the ones they begin from.
fn made<'p>(pairs: impl Iterator<Item = &'p Pair>) -> Made<'p> {
    let mut out = Made::new();
    for pair in pairs {
        out.entry(&*pair.from).or_default().push(&*pair.to);
    }
    out
}

/// The strings `params` has under `key`.
fn strings(params: &Value, key: &str) -> Vec<String> {
    let list = params.get(key).and_then(Value::as_array).into_iter().flatten();
    list.filter_map(|v| v.as_str().map(str::to_string)).collect()
}

/// `command` for the glyphs that have the drawings it is about, a command for each set of drawings where they differ: a glyph
/// without one would have it refused for all of them, and the drawings of a glyph go together so that they stay alike.
fn drawn(font: &Font, (id, params): Command) -> Vec<Command> {
    let glyphs = strings(&params, "glyphs");
    let mut layers = strings(&params, "layers");
    layers.extend(params.get("layer").and_then(Value::as_str).map(str::to_string));
    let has = |glyph: &str, layer: &str| font.glyph(glyph).is_some_and(|g| g.layer(layer).is_some());
    if layers.iter().all(|layer| glyphs.iter().all(|glyph| has(glyph, layer))) {
        return vec![(id, params)];
    }
    let mut sets: Vec<(Vec<&String>, Vec<&String>)> = Vec::new();
    for glyph in &glyphs {
        let own: Vec<&String> = layers.iter().filter(|layer| has(glyph, layer)).collect();
        if own.is_empty() {
            continue;
        }
        match sets.iter_mut().find(|(set, _)| *set == own) {
            Some((_, there)) => there.push(glyph),
            None => sets.push((own, vec![glyph])),
        }
    }
    let one = |(own, there): (Vec<&String>, Vec<&String>)| {
        let mut params = params.clone();
        if let Some(map) = params.as_object_mut() {
            map.insert("glyphs".into(), json!(there));
            if map.contains_key("layers") {
                map.insert("layers".into(), json!(own));
            }
        }
        (id, params)
    };
    sets.into_iter().map(one).collect()
}

/// Makes the letters a change makes, before its steps.
fn make(runner: &mut Runner<'_>, order: &Order, pairs: &[Pair]) -> Result<(), String> {
    match &order.recipe.make {
        Make::Same => {}
        Make::New { ending } => {
            let from = sources(pairs.iter());
            runner.run("glyph.duplicateGlyph", json!({ "glyphs": from, "suffix": ending }))?;
            // A copy that is built from letters that are copied too is built from their copies.
            // The command reads the whole font for every part, so here they change together, and the commands are kept.
            let copies: HashMap<&str, &str> = pairs.iter().map(|p| (&*p.from, &*p.to)).collect();
            let mut ran: Vec<Command> = Vec::new();
            let mut locked: Vec<&str> = Vec::new();
            let change = |font: &mut Font| -> glyphcraft_engine::Result<()> {
                for pair in pairs {
                    let Some(copy) = font.glyph(&pair.to).filter(|g| parts(g).any(|p| copies.contains_key(p))) else { continue };
                    // The copy of a locked letter is locked.
                    if copy.info.locked {
                        locked.push(&pair.to);
                        continue;
                    }
                    let mut glyph = font.glyph_mut(&pair.to)?;
                    for layer in &mut glyph.layers {
                        for (i, shape) in layer.shapes.iter_mut().enumerate() {
                            if let Shape::Component(c) = shape
                                && let Some(base) = copies.get(c.glyph.as_str())
                            {
                                c.glyph = (*base).to_string();
                                let params = json!({ "glyph": &*pair.to, "layer": layer.id, "component": i, "base": base });
                                ran.push(("component.setBaseGlyph", params));
                            }
                        }
                    }
                }
                Ok(())
            };
            runner.session.edit("Change Component Glyph", change).map_err(|e| e.to_string())?;
            runner.ran.append(&mut ran);
            for name in locked {
                for master in runner.masters {
                    runner.notes.add(name, master, Why::Locked);
                }
            }
        }
        Make::SmallCaps { ending, height, symbols } => {
            let mut params = json!({ "glyphs": sources(pairs.iter()), "suffix": ending, "includeSymbols": symbols });
            if let (Some(height), Some(map)) = (height, params.as_object_mut()) {
                map.insert("height".into(), json!(height));
            }
            runner.make("glyph.addSmallCaps", params, Some(&made(pairs.iter())))?;
        }
        Make::Small { size, stems, sets } => {
            let em = f64::from(runner.font()?.units_per_em);
            for set in turned_on(sets) {
                let own: Vec<&Pair> = pairs.iter().filter(|p| p.to.strip_prefix(&*p.from) == Some(set.ending.as_str())).collect();
                let from = sources(own.iter().copied());
                if from.is_empty() {
                    continue;
                }
                let mut params = json!({
                    "glyphs": from, "suffix": set.ending, "feature": set.feature,
                    "scale": size / 100.0, "stemScale": stems / 100.0,
                });
                if let (Some(up), Some(map)) = (set.up, params.as_object_mut()) {
                    map.insert("shiftY".into(), json!((up * em / 1000.0).round()));
                }
                runner.make("glyph.addSubSuperscripts", params, Some(&made(own.iter().copied())))?;
            }
        }
    }
    Ok(())
}

/// Does the change to `pairs` in `session` and gives the commands that did it, and what they skipped.
pub fn carry_out(session: &mut Session, desk: &Desk, order: &Order, pairs: &[Pair]) -> Result<(Vec<Command>, Notes), String> {
    let mut runner = Runner { session, desk, masters: &order.masters, ran: Vec::new(), notes: Notes::default() };
    let before = runner.font()?;
    let steps = &order.recipe.steps;
    let count = steps.len() + 1;
    desk.begin(0, count);
    make(&mut runner, order, pairs)?;
    let mut stems = stems_of(&before, &order.masters, &order.sample);
    if order.recipe.makes_new() {
        // The new letters may have other stems than the ones they come from.
        let made: Vec<Arc<str>> = pairs.iter().filter(|p| order.sample.contains(&p.from)).map(|p| Arc::clone(&p.to)).collect();
        if !matches!(order.recipe.make, Make::New { .. }) && !made.is_empty() {
            let font = runner.font()?;
            stems = stems_of(&font, &order.masters, &made);
        }
    }
    if there(&*runner.font()?, pairs).is_empty() && !steps.iter().any(|step| step.kind == Kind::Accent) {
        return Ok((runner.ran, runner.notes));
    }
    let data = runner.data();
    let drawn_at = drawn_before(steps);
    // A redraw brings parts back, which the next step that works on outlines has to meet as drawings again.
    let mut redrawn = false;
    for (i, step) in steps.iter().enumerate() {
        desk.begin(i + 1, count);
        // What could not be made has no steps; an accent makes letters the font lacked.
        let to = there(&*runner.font()?, pairs);
        if drawn_at == Some(i) || (redrawn && step.needs_outlines()) {
            decompose(&mut runner, order, &to)?;
            redrawn = false;
        }
        if step.kind == Kind::Redraw {
            redraw(&mut runner, order, &to)?;
            redrawn = true;
            // The steps after it go by the stems that are drawn now.
            stems = stems_of(&*runner.font()?, &order.masters, &order.sample);
            continue;
        }
        let font = runner.font()?;
        if step.kind.finds() {
            // Every copy gets every step, but an accent has no width.
            let marks = |name: &String| font.glyph(name).zip(data.as_deref()).is_some_and(|(glyph, data)| has_no_width(glyph, data));
            let spares = step.kind == Kind::Space && order.recipe.makes_new();
            let (bare, to): (Vec<String>, Vec<String>) = to.into_iter().partition(|name| spares && marks(name));
            for (name, master) in bare.iter().flat_map(|name| order.masters.iter().map(move |master| (name, master))) {
                runner.notes.add(name, master, Why::Told(Stop::NoWidth, String::new()));
            }
            if let Some((id, params)) = order.given(i, step, &font, &to) {
                runner.run(id, params)?;
                if step.kind == Kind::Space {
                    follow_links(&mut runner, &font)?;
                }
            }
            for (master, why) in step.leaves_masters(&font, &order.masters) {
                order.taken(i, &to).into_iter().for_each(|name| runner.notes.add(name, master, why.clone()));
            }
            if step.kind == Kind::Accent && stems.iter().any(|(_, stem)| stem.is_none()) {
                // Letters it made may be the first of the sample that are there.
                let now = stems_of(&*runner.font()?, &order.masters, &order.sample);
                stems.iter_mut().zip(now).for_each(|((_, stem), (_, made))| *stem = stem.or(made));
            }
            continue;
        }
        for (master, stem) in &stems {
            for name in &to {
                let Some(glyph) = font.glyph(name).filter(|g| !g.info.locked) else { continue };
                if let Some(why) = glyph.layer(master).and_then(|layer| step.leaves(&font, data.as_deref(), glyph, layer, *stem)) {
                    runner.notes.add(name, master, why);
                }
            }
        }
        for (id, params) in commands(step, &font, data.as_deref(), &to, &mut stems).into_iter().flat_map(|command| drawn(&font, command)) {
            // A letter made of parts is moved together with its parts, so only what works on outlines goes piece by piece.
            let glyphs = if on_outlines(id) { strings(&params, "glyphs") } else { Vec::new() };
            if glyphs.len() <= AT_ONCE {
                runner.run(id, params)?;
                continue;
            }
            for piece in glyphs.chunks(AT_ONCE) {
                let mut params = params.clone();
                if let Some(map) = params.as_object_mut() {
                    map.insert("glyphs".into(), json!(piece));
                }
                runner.run(id, params)?;
            }
        }
    }
    if steps.iter().any(Step::scales_widths) {
        let to = there(&*runner.font()?, pairs);
        whole_numbers(&mut runner, order, &to)?;
    }
    Ok((runner.ran, runner.notes))
}

/// The glyphs `to` in rounds: a glyph comes after those among them that it is made of, as far as the rounds go.
fn rounds<'t>(font: &Font, to: &'t [String]) -> Vec<Vec<&'t str>> {
    let mut left: Vec<&str> = to.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    while !left.is_empty() && out.len() < MAX_ROUNDS {
        let waiting: HashSet<&str> = left.iter().copied().collect();
        let (later, now): (Vec<&str>, Vec<&str>) =
            left.iter().partition(|name| font.glyph(name).is_some_and(|g| parts(g).any(|p| p != **name && waiting.contains(p))));
        if now.is_empty() {
            break;
        }
        out.push(now);
        left = later;
    }
    // Glyphs that are made of each other, or deeper than the rounds go.
    if !left.is_empty() {
        out.push(left);
    }
    out
}

/// Begins the drawing of each of the glyphs `to` again from the other masters, as the screen Masters does for one.
fn redraw(runner: &mut Runner<'_>, order: &Order, to: &[String]) -> Result<(), String> {
    // A recipe with this step has one master ([`Recipe::takes_one_master`]).
    let [master] = order.masters.as_slice() else { return Ok(()) };
    let font = runner.font()?;
    let mut doc = None;
    let mut done = 0;
    for round in rounds(&font, to) {
        // A glyph is made from its parts as the rounds before left them.
        doc = Doc::read(runner.session, doc.as_ref());
        let Some(doc) = &doc else { return Ok(()) };
        for name in round {
            if runner.desk.stopped() {
                return Err(String::new());
            }
            runner.desk.begin(done, to.len());
            done += 1;
            let Some(glyph) = doc.font.glyph(name) else { continue };
            if glyph.info.locked {
                runner.notes.add(name, master, Why::Locked);
                continue;
            }
            if glyph.layer(master).is_none() {
                runner.notes.add(name, master, Why::NoDrawing);
                continue;
            }
            let why = match again::of(doc, glyph, master) {
                Again::Follows(steps) | Again::Copy { steps, asks: false, .. } => {
                    runner.together(name, master, &steps);
                    continue;
                }
                Again::Copy { of, .. } => again::Why::CopyOnly { of },
                Again::Not(why) => why,
            };
            let named = |id: &str| doc.font.master(id).map_or_else(|_| id.to_string(), |m| doc.font.master_name(m).to_string());
            runner.notes.add(name, master, Why::redraw(why.with_names(named)));
        }
    }
    Ok(())
}

/// Brings the glyphs in line that are linked to what Auto Space changed since `before`, also those the recipe is not for. Such a
/// glyph gets the value of every key it has in that master, not only of the one that reads the change.
fn follow_links(runner: &mut Runner<'_>, before: &Font) -> Result<(), String> {
    for master in runner.masters {
        let (font, data) = (runner.font()?, runner.data());
        if metrics_source(&font, master).is_some_and(|source| source.id != *master) {
            continue;
        }
        let glyphs = behind(before, &font, data.as_deref(), master);
        if !glyphs.is_empty() {
            runner.run("glyph.updateMetrics", json!({ "glyphs": glyphs, "layer": master, "keepComposites": true }))?;
        }
    }
    Ok(())
}

/// The letters `pairs` make that `font` has.
fn there(font: &Font, pairs: &[Pair]) -> Vec<String> {
    pairs.iter().filter(|p| font.glyph(&p.to).is_some()).map(|p| p.to.to_string()).collect()
}

/// Before which step letters become drawings of their own; `None` when no step works on outlines. That is the first one, so
/// that each step meets the same drawing. A step that finds its glyphs has to meet the parts: it goes first where it stands
/// before those that work on outlines.
fn drawn_before(steps: &[Step]) -> Option<usize> {
    let first = steps.iter().position(Step::needs_outlines)?;
    let waits = steps.iter().take(first).any(|step| step.kind.finds() || step.kind == Kind::Redraw);
    Some(if waits { first } else { 0 })
}

/// Makes drawings of the letters `to` that are built from letters which stay as they are, or the filters pass them by.
fn decompose(runner: &mut Runner<'_>, order: &Order, to: &[String]) -> Result<(), String> {
    let changing: HashSet<&str> = to.iter().map(String::as_str).collect();
    let font = runner.font()?;
    let alone: Vec<&String> = to.iter().filter(|name| font.glyph(name).is_some_and(|g| stands_alone(g, &changing))).collect();
    if alone.is_empty() {
        return Ok(());
    }
    runner.run("glyph.decomposeGlyph", json!({ "glyphs": alone, "layers": order.masters }))
}

/// Puts points and widths on whole numbers after a scaling.
fn whole_numbers(runner: &mut Runner<'_>, order: &Order, to: &[String]) -> Result<(), String> {
    runner.run("path.roundCoordinates", json!({ "glyphs": to, "layers": order.masters }))?;
    let (font, data) = (runner.font()?, runner.data());
    for master in &order.masters {
        let mut by: BTreeMap<i64, Vec<&String>> = BTreeMap::new();
        for name in to {
            let Some(glyph) = font.glyph(name) else { continue };
            let Some(layer) = glyph.layer(master) else { continue };
            if layer.width.is_finite() && layer.width.fract() != 0.0 && !derives_metrics_with(&font, data.as_deref(), glyph, layer) {
                by.entry(layer.width.round() as i64).or_default().push(name);
            }
        }
        for (width, names) in by {
            runner.run("spacing.setWidth", json!({ "glyphs": names, "layer": master, "value": width.max(0) }))?;
        }
    }
    Ok(())
}

/// What looks wrong in a letter after the change. The text is the name of the drawing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Its weights no longer fit each other.
    Blend,
    /// A shape or the white in it closed up.
    Closed(String),
    /// An outline is open.
    Open(String),
}

/// The letters among `names` whose weights do not blend.
pub fn mixed(session: &mut Session, names: &[&str]) -> Vec<String> {
    let apart = session.font().map_or(true, |f| f.axes.is_empty() || f.masters.len() < 2);
    if apart || names.is_empty() {
        return Vec::new();
    }
    let Ok(reply) = session.execute("interpolation.checkCompatibility", &json!({ "glyphs": names })) else { return Vec::new() };
    let list = reply.get("incompatible").and_then(Value::as_array);
    list.into_iter().flatten().filter_map(|n| n.as_str().map(str::to_string)).collect()
}

/// The areas of the shapes of `outline`, with their sign. `None` when it has too many points.
fn areas(outline: &BezPath) -> Option<Vec<f64>> {
    let elements = outline.elements();
    if elements.len() > MAX_POINTS {
        return None;
    }
    let mut out = Vec::new();
    let mut one: Vec<PathEl> = Vec::new();
    for el in elements {
        if matches!(el, PathEl::MoveTo(_)) && !one.is_empty() {
            out.push(BezPath::from_vec(std::mem::take(&mut one)).area());
        }
        one.push(*el);
    }
    if !one.is_empty() {
        out.push(BezPath::from_vec(one).area());
    }
    Some(out)
}

/// Whether a shape of `after` turned over or nearly went away, against what became of the others.
fn closed_up(before: &BezPath, after: &BezPath) -> bool {
    let (Some(a), Some(b)) = (areas(before), areas(after)) else { return false };
    if a.len() != b.len() {
        return false;
    }
    let left = |(a, b): (&f64, &f64)| (a.abs() > 1.0).then(|| b / a);
    let parts: Vec<f64> = a.iter().zip(&b).filter_map(left).filter(|p| p.is_finite()).collect();
    let most = parts.iter().copied().fold(0.0, f64::max);
    parts.iter().any(|p| *p < most * CLOSED)
}

fn open_paths(glyph: &Glyph, master: &str) -> usize {
    let shapes = glyph.layer(master).map(|l| l.shapes.as_slice()).unwrap_or_default();
    shapes.iter().filter(|s| matches!(s, Shape::Path(p) if !p.closed && p.nodes.len() > 1)).count()
}

/// What is wrong with the letter `pair` makes in `after` that was not wrong in `before`.
pub fn fault(before: &Font, after: &Font, pair: &Pair, masters: &[String]) -> Option<Fault> {
    let (old, new) = (before.glyph(&pair.from)?, after.glyph(&pair.to)?);
    for master in masters {
        let name = || {
            let found = after.masters.iter().find(|m| m.id == *master);
            found.map_or_else(|| master.clone(), |m| after.master_name(m).to_string())
        };
        if open_paths(new, master) > open_paths(old, master) {
            return Some(Fault::Open(name()));
        }
        let (Ok(a), Ok(b)) = (before.outline_of(old, master), after.outline_of(new, master)) else { continue };
        if closed_up(&a, &b) {
            return Some(Fault::Closed(name()));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use craft::behavior::kurbo::Rect;
    use glyphcraft_model::{Node, NodeKind, Path};

    use super::super::recipe::pairs;
    use super::super::steps::Way;
    use super::*;
    use crate::places::testing;

    fn ring(outer: Rect, inner: Rect) -> BezPath {
        let mut path = outer.to_path(0.1);
        path.extend(inner.to_path(0.1).reverse_subpaths());
        path
    }

    #[test]
    fn a_white_that_closes_is_told_from_a_letter_that_gets_small() {
        let before = ring(Rect::new(0.0, 0.0, 500.0, 500.0), Rect::new(100.0, 100.0, 400.0, 400.0));
        let small = ring(Rect::new(0.0, 0.0, 50.0, 50.0), Rect::new(10.0, 10.0, 40.0, 40.0));
        let shut = ring(Rect::new(0.0, 0.0, 500.0, 500.0), Rect::new(248.0, 248.0, 252.0, 252.0));
        // The inner shape turned over: its sides passed each other.
        let mut over = Rect::new(0.0, 0.0, 500.0, 500.0).to_path(0.1);
        over.extend(Rect::new(240.0, 240.0, 260.0, 260.0).to_path(0.1));
        assert_eq!([&small, &shut, &over].map(|after| closed_up(&before, after)), [false, true, true]);
    }

    /// The drawings of a glyph go in one command, so that they stay alike, also when another glyph lacks one of them.
    #[test]
    fn glyphs_with_the_same_drawings_go_together() {
        let mut session = testing::font();
        let without = |font: &mut Font| -> glyphcraft_engine::Result<()> {
            font.glyph_mut("o")?.layers.retain(|layer| layer.id != "m02");
            Ok(())
        };
        session.edit("one drawing less", without).unwrap();
        let params = json!({ "glyphs": ["n", "o", "h"], "layers": ["m01", "m02"], "radius": 5 });
        let out = drawn(session.font().unwrap(), ("filter.roundCorners", params));
        let sets: Vec<(Vec<String>, Vec<String>)> = out.iter().map(|(_, p)| (strings(p, "glyphs"), strings(p, "layers"))).collect();
        let names = |list: &[&str]| list.iter().map(|name| (*name).to_string()).collect::<Vec<_>>();
        assert_eq!(sets, [(names(&["n", "h"]), names(&["m01", "m02"])), (names(&["o"]), names(&["m01"]))]);
    }

    /// Runs `step` over `names` in the masters `masters`; gives the commands and what each glyph is left out for.
    fn space(session: &mut Session, make: Make, step: Step, names: &[&str], masters: &[&str]) -> (Vec<&'static str>, Notes) {
        let recipe = Recipe { make, steps: vec![step], ..Recipe::default() };
        let names: Vec<Arc<str>> = names.iter().map(|name| Arc::from(*name)).collect();
        let list = pairs(session.font().unwrap(), None, &recipe, &names).list;
        let masters = masters.iter().map(|id| (*id).to_string()).collect();
        let order = Order { recipe, masters, sample: Vec::new(), takes: Arc::default() };
        let (ran, notes) = carry_out(session, &Desk::alone(), &order, &list).unwrap();
        (ran.into_iter().map(|(id, _)| id).collect(), notes)
    }

    /// A side that is linked to one Auto Space moves goes along, through other glyphs too, also in a glyph the run is not for
    /// and on the other side of the same glyph; not in another master and not in a locked glyph.
    #[test]
    fn what_is_linked_follows_auto_space() {
        let mut session = testing::font();
        for (name, key) in [("m", "=|"), ("x", "=h"), ("z", "=n")] {
            for layer in testing::masters(&session) {
                session.execute("path.addRectangle", &json!({"glyph": name, "layer": layer, "x": 50, "y": 0, "width": 300, "height": 500})).unwrap();
                session.execute("spacing.setWidth", &json!({"glyphs": [name], "layer": layer, "value": 380})).unwrap();
                session.execute("spacing.setLeftSidebearing", &json!({"glyphs": [name], "layer": layer, "value": key})).unwrap();
            }
        }
        let lock = |font: &mut Font| -> glyphcraft_engine::Result<()> {
            font.glyph_mut("z")?.info.locked = true;
            Ok(())
        };
        session.edit("lock", lock).unwrap();
        let before = session.font().unwrap().clone();
        let (ran, _) = space(&mut session, Make::Same, Step::new(Kind::Space, 10.0), &["n", "m"], &["m01"]);
        assert_eq!(ran, ["spacing.autoSpace", "glyph.updateMetrics"]);
        let font = session.font().unwrap();
        let sides = ["n", "h", "x", "m", "z"].map(|name| testing::sides_of(font, name, 0));
        assert_eq!(sides, [(60.0, 500.0), (60.0, 480.0), (60.0, 390.0), (40.0, 380.0), testing::sides_of(&before, "z", 0)]);
        for name in ["n", "h", "x", "m", "z"] {
            assert_eq!(testing::sides_of(font, name, 1), testing::sides_of(&before, name, 1), "{name}");
        }
        // Nothing is linked to H.
        let (ran, _) = space(&mut session, Make::Same, Step::new(Kind::Space, 10.0), &["H"], &["m01"]);
        assert_eq!(ran, ["spacing.autoSpace"]);
    }

    /// Of the copies an accent has no width either, and says so.
    #[test]
    fn a_copied_accent_gets_no_sidebearings() {
        let mut session = testing::parts();
        let tight = Step { way: Way::Tight, ..Step::new(Kind::Space, 0.0) };
        let before = testing::sides_of(session.font().unwrap(), "acutecomb", 0);
        let make = Make::New { ending: ".alt".into() };
        let (_, notes) = space(&mut session, make, tight, &["n", "acutecomb"], &["m01", "m02"]);
        let font = session.font().unwrap();
        assert_eq!((testing::sides_of(font, "acutecomb.alt", 0), testing::sides_of(font, "n.alt", 0)), (before, (0.0, 80.0)));
        let left = |name: &str| {
            let pair = Pair { from: name.into(), to: format!("{name}.alt").into() };
            notes.outcome(font, font, &pair, &testing::masters(&session), &HashSet::new()).1
        };
        assert_eq!(left("acutecomb").unwrap().why, [(Why::Told(Stop::NoWidth, String::new()), Vec::<String>::new())]);
        assert!(left("n").is_none_or(|left| left.why == [(Why::NoChange, Vec::<String>::new())]));
    }

    /// A component that is locked in Bold stays in both masters: decomposed in one alone, they would no longer match.
    #[test]
    fn a_run_for_all_masters_keeps_them_alike() {
        let mut session = testing::font();
        session.execute("glyph.newGlyph", &json!({"name": "nn"})).unwrap();
        session.execute("glyph.addComponentAllMasters", &json!({"glyph": "nn", "component": "n"})).unwrap();
        let lock = |font: &mut Font| -> glyphcraft_engine::Result<()> {
            if let Some(Shape::Component(n)) = font.glyph_mut("nn")?.layers.last_mut().and_then(|layer| layer.shapes.first_mut()) {
                n.info.locked = true;
            }
            Ok(())
        };
        session.edit("lock", lock).unwrap();
        let recipe = Recipe { steps: vec![Step::new(Kind::Corners, 20.0)], ..Recipe::default() };
        let list = pairs(session.font().unwrap(), None, &recipe, &[Arc::from("nn")]).list;
        let order = Order { recipe, masters: testing::masters(&session), sample: Vec::new(), takes: Arc::default() };
        carry_out(&mut session, &Desk::alone(), &order, &list).unwrap();
        let glyph = session.font().unwrap().glyph("nn").unwrap();
        assert_eq!(glyph.layers.len(), 2);
        assert!(glyph.layers.iter().all(|layer| matches!(layer.shapes.as_slice(), [Shape::Component(_)])));
    }

    /// Drawings that are empty in Bold are drawn again from Light, many in one run. One that nothing draws is left, and so
    /// is one whose drawing would be lost for a plain copy: both with the reason.
    #[test]
    fn a_redraw_fills_a_master_and_says_of_each_glyph_what_it_cannot() {
        let mut session = testing::font();
        session.execute("glyph.newGlyph", &json!({"name": "blank"})).unwrap();
        let empty = |names: &'static [&'static str]| {
            move |font: &mut Font| -> glyphcraft_engine::Result<()> {
                for name in names {
                    font.glyph_mut(name)?.layers.iter_mut().filter(|l| l.id == "m02").for_each(|l| l.shapes.clear());
                }
                Ok(())
            }
        };
        let redraw = |session: &mut Session, names: &[&str]| {
            let recipe = Recipe { steps: vec![Step::new(Kind::Redraw, 0.0)], one_weight: true, ..Recipe::default() };
            let names: Vec<Arc<str>> = names.iter().map(|name| Arc::from(*name)).collect();
            let list = pairs(session.font().unwrap(), None, &recipe, &names).list;
            let order = Order { recipe, masters: vec!["m02".into()], sample: Vec::new(), takes: Arc::default() };
            carry_out(session, &Desk::alone(), &order, &list).unwrap().1
        };
        let shapes = |session: &Session, name: &str, master: &str| session.font().unwrap().glyph(name).unwrap().layer(master).unwrap().shapes.clone();
        let why = |session: &Session, notes: &Notes, name: &str| {
            let font = session.font().unwrap();
            let pair = Pair { from: name.into(), to: name.into() };
            let (_, left) = notes.outcome(font, font, &pair, &["m02".to_string()], &HashSet::new());
            left.map(|left| left.why.into_iter().map(|(why, _)| why).collect::<Vec<_>>()).unwrap_or_default()
        };

        session.edit("empty Bold", empty(&["n", "o", "h", "H"])).unwrap();
        let notes = redraw(&mut session, &["n", "o", "blank"]);
        for name in ["n", "o"] {
            assert_eq!(shapes(&session, name, "m02"), shapes(&session, name, "m01"), "{name}");
        }
        assert!(shapes(&session, "h", "m02").is_empty(), "it was not asked for");
        assert!(matches!(why(&session, &notes, "blank").as_slice(), [Why::Redraw(again::Why::Alone, _)]));

        // H is drawn, and no letter says how the font gets bolder.
        session.edit("Bold H", empty(&["n", "o", "h"])).unwrap();
        session.execute("path.addRectangle", &json!({"glyph": "H", "layer": "m02", "x": 0, "y": 0, "width": 90, "height": 90})).unwrap();
        let before = shapes(&session, "H", "m02");
        let notes = redraw(&mut session, &["H"]);
        assert_eq!(shapes(&session, "H", "m02"), before);
        let said = why(&session, &notes, "H");
        assert!(said.iter().any(|why| matches!(why, Why::Redraw(again::Why::CopyOnly { .. }, _))), "{said:?}");
    }

    /// A letter whose masters have as many nodes as each other afterwards, but not the same ones, is among those to look at.
    #[test]
    fn a_letter_whose_nodes_no_longer_pair_up_is_to_be_looked_at() {
        for (width, height, wrong) in [(120.0, 240.0, false), (240.0, 120.0, true)] {
            let mut session = testing::font();
            let bars = |font: &mut Font| -> glyphcraft_engine::Result<()> {
                for (layer, (w, h)) in font.glyph_mut("n")?.layers.iter_mut().zip([(120.0, 240.0), (width, height)]) {
                    let nodes = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| Node::new(x, y, NodeKind::Line));
                    (layer.shapes, layer.anchors) = (vec![Shape::Path(Path::new(true, nodes.into()))], Vec::new());
                }
                Ok(())
            };
            session.edit("bars", bars).unwrap();
            let recipe = Recipe { steps: vec![Step { b: 60.0, ..Step::new(Kind::Roughen, 5.0) }], ..Recipe::default() };
            let list = pairs(session.font().unwrap(), None, &recipe, &[Arc::from("n")]).list;
            let order = Order { recipe, masters: testing::masters(&session), sample: Vec::new(), takes: Arc::default() };
            let out = super::super::work(&mut session, &Desk::alone(), &order, &list).unwrap();
            assert_eq!(out.wrong.contains("n"), wrong, "{width} {height}");
        }
    }
}
