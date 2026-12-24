//! Doing a change on a copy of the font: the commands it becomes, in order, and what looks wrong afterwards. The
//! pictures and the change itself go through here, so what one sees is what one gets.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use craft::behavior::kurbo::{BezPath, PathEl, Shape as _};
use glyphcraft_engine::Session;
use glyphcraft_engine::components::align::is_aligned;
use glyphcraft_model::{Font, Glyph, Shape};
use serde_json::{Value, json};

use super::recipe::{Make, Pair, Recipe};
use super::steps::{Command, Stems, commands};
use crate::places::release::work::Desk;
use crate::places::shared::store::Drawn;

/// How many letters a filter takes at once: one can stop between them.
const AT_ONCE: usize = 400;
/// How many letters are measured for the thickness of the stems.
const SAMPLE: usize = 24;
/// A shape that keeps less than this part of its area, against the shape of the letter that keeps most, closed up.
const CLOSED: f64 = 0.04;
/// Most points of an outline whose shapes are compared.
const MAX_POINTS: usize = 20_000;

/// A change with everything it needs, for a thread of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    pub recipe: Recipe,
    /// The drawings that change.
    pub masters: Vec<String>,
    /// Letters of the whole choice whose stems are measured, so that a part of it comes out as all of it does.
    pub sample: Vec<Arc<str>>,
}

/// Some letters of `pairs`, spread over all of them.
pub fn sample(pairs: &[Pair]) -> Vec<Arc<str>> {
    pairs.iter().step_by(pairs.len().div_ceil(SAMPLE).max(1)).map(|p| Arc::clone(&p.from)).collect()
}

/// Runs commands on a copy of the font and keeps what ran.
struct Runner<'a> {
    session: &'a mut Session,
    desk: &'a Desk,
    ran: Vec<Command>,
}

impl Runner<'_> {
    fn run(&mut self, id: &'static str, params: Value) -> Result<Value, String> {
        let out = self.desk.run(self.session, id, &params)?;
        self.ran.push((id, params));
        Ok(out)
    }

    fn font(&self) -> Result<Arc<Font>, String> {
        self.session.doc().map(|d| Arc::clone(&d.font)).map_err(|e| e.to_string())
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
            font.stem_widths(master, false).into_iter().find(|v| v.is_finite() && *v > 0.0)
        };
        found.get(found.len() / 2).copied().or_else(stated)
    };
    masters.iter().map(|id| (id.clone(), one(id))).collect()
}

/// The letters `glyph` is built from, in any drawing.
fn parts(glyph: &Glyph) -> impl Iterator<Item = &str> {
    glyph.layers.iter().flat_map(|l| &l.shapes).filter_map(|s| if let Shape::Component(c) = s { Some(c.glyph.as_str()) } else { None })
}

/// `some` of `all`, with the letters they are built from where these change too: without them a part would be seen as it
/// was.
pub fn with_parts(font: &Font, all: &[Pair], some: Vec<Pair>) -> Vec<Pair> {
    let mut by: HashMap<&str, Vec<&Pair>> = HashMap::new();
    for pair in all {
        by.entry(&*pair.from).or_default().push(pair);
    }
    let mut seen: HashSet<Arc<str>> = some.iter().map(|p| Arc::clone(&p.to)).collect();
    let mut out = some;
    let mut at = 0;
    while let Some(pair) = out.get(at).cloned() {
        at += 1;
        let Some(glyph) = font.glyph(&pair.from) else { continue };
        for part in parts(glyph) {
            for more in by.get(part).into_iter().flatten() {
                if seen.insert(Arc::clone(&more.to)) {
                    out.push((*more).clone());
                }
            }
        }
    }
    out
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
            let change = |font: &mut Font| -> glyphcraft_engine::Result<()> {
                for pair in pairs {
                    if !font.glyph(&pair.to).is_some_and(|g| parts(g).any(|p| copies.contains_key(p))) {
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
        }
        Make::SmallCaps { ending, height, symbols } => {
            let mut params = json!({ "glyphs": sources(pairs.iter()), "suffix": ending, "includeSymbols": symbols });
            if let (Some(height), Some(map)) = (height, params.as_object_mut()) {
                map.insert("height".into(), json!(height));
            }
            runner.run("glyph.addSmallCaps", params)?;
        }
        Make::Small { size, stems, sets } => {
            let em = f64::from(runner.font()?.units_per_em);
            for set in sets.iter().filter(|s| s.on) {
                let from = sources(pairs.iter().filter(|p| p.to.strip_prefix(&*p.from) == Some(set.ending.as_str())));
                if from.is_empty() {
                    continue;
                }
                let params = json!({
                    "glyphs": from, "suffix": set.ending, "feature": set.feature,
                    "scale": size / 100.0, "stemScale": stems / 100.0, "shiftY": (set.up * em / 1000.0).round(),
                });
                runner.run("glyph.addSubSuperscripts", params)?;
            }
        }
    }
    Ok(())
}

/// Does the change to `pairs` in `session` and gives the commands that did it.
pub fn carry_out(session: &mut Session, desk: &Desk, order: &Order, pairs: &[Pair]) -> Result<Vec<Command>, String> {
    let mut runner = Runner { session, desk, ran: Vec::new() };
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
    let to: Vec<String> = pairs.iter().map(|p| p.to.to_string()).collect();
    if steps.iter().any(super::steps::Step::needs_outlines) {
        // Built from letters that stay as they are: it becomes a drawing of its own, or the filters pass it by.
        let changing: HashSet<&str> = to.iter().map(String::as_str).collect();
        let font = runner.font()?;
        let alone = |name: &&String| font.glyph(name).is_some_and(|g| stands_alone(g, &changing));
        let alone: Vec<&String> = to.iter().filter(alone).collect();
        if !alone.is_empty() {
            runner.run("glyph.decomposeGlyph", json!({ "glyphs": alone, "layers": order.masters }))?;
        }
    }
    for (i, step) in steps.iter().enumerate() {
        desk.begin(i + 1, count);
        let font = runner.font()?;
        for (id, params) in commands(step, &font, &to, &mut stems) {
            // A letter made of parts is moved together with its parts, so only the filters go piece by piece.
            if !id.starts_with("filter.") || to.len() <= AT_ONCE {
                runner.run(id, params)?;
                continue;
            }
            for piece in to.chunks(AT_ONCE) {
                let mut params = params.clone();
                if let Some(map) = params.as_object_mut() {
                    map.insert("glyphs".into(), json!(piece));
                }
                runner.run(id, params)?;
            }
        }
    }
    if steps.iter().any(super::steps::Step::scales_widths) {
        whole_numbers(&mut runner, order, &to)?;
    }
    Ok(runner.ran)
}

/// Puts points and widths on whole numbers after a scaling.
fn whole_numbers(runner: &mut Runner<'_>, order: &Order, to: &[String]) -> Result<(), String> {
    runner.run("path.roundCoordinates", json!({ "glyphs": to, "layers": order.masters }))?;
    let font = runner.font()?;
    for master in &order.masters {
        let mut by: BTreeMap<i64, Vec<&String>> = BTreeMap::new();
        for name in to {
            let Some(layer) = font.glyph(name).and_then(|g| g.layer(master)) else { continue };
            if layer.width.is_finite() && layer.width.fract() != 0.0 && !is_aligned(&font, layer) {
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
    use craft::behavior::kurbo::Rect;

    use super::*;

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
}
