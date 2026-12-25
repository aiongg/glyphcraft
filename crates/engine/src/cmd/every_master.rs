//! How a glyph is built, kept the same in all its masters: `everyMaster` of `command.batch`.
//!
//! The weights between two masters are calculated from them, which works only while both have the same paths, nodes and
//! components in the same order. So a step that changes how a glyph is built ([`goes`]) is made on the other masters too, in
//! the same undo step, when the batch asks for it. Without `everyMaster` a command changes the layers it names, as it always
//! did.
//!
//! | [`Goes`] | What the other masters get | Example |
//! |---|---|---|
//! | `Settled` | what was worked out on the layer in hand, at the same nodes | Add Node, Delete |
//! | `Repeated` | the same command, worked out on their own drawing | Decompose, Flip, Union |
//! | `Twin` | what the command for all masters makes, which keeps them alike | Expand Outline |
//! | `Free` | the same, whatever is drawn there | Set Default Anchors |
//! | `Replaced` | a drawing made anew, whatever was there | Create Composite |
//!
//! - The others are the layers that blend with the one in hand ([`blends_with`]): masters and intermediate layers are one set,
//!   the alternates of one range another. An alternate is built differently on purpose, so a change of it stays in its set.
//! - A layer that is built differently before the step is left alone and listed in `skipped`, with the reason. A step that
//!   names nodes, paths or components needs the same lists; one on the whole drawing may meet a path whose list begins
//!   at another node.
//! - A layer that cannot take the step is left alone too, and the others get it.
//! - Deleting all there is empties the layer in hand only: whoever does that draws this one weight anew.
//! - `apart` lists the layers that were built the same before the batch and are not after it, `replaced` those that were
//!   built differently and whose drawing was made anew.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_interp::labels::layer_title;
use glyphcraft_model::{Font, Glyph, Layer, Shape};
use serde_json::{Map, Value, json};

use super::node::{Differs, TOGETHER, differs};
use super::widths::new_layer_width;
use crate::{EngineError, Result, Session};

/// The angle of a half and a quarter turn is a multiple of this.
const QUARTER: f64 = 90.0;

/// How a step that changes how a glyph is built goes to the other masters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goes {
    /// By this command, which takes `matchLayers` or ends in "InAllMasters".
    Settled(&'static str),
    Repeated,
    /// By this command, when every master takes part; else as `Repeated`.
    Twin(&'static str),
    Free,
    Replaced,
}

/// The commands that find the matching layers themselves: the id, and the one to run for them.
const SETTLED: &[(&str, &str)] = &[
    ("brush.add", "brush.add"),
    ("capComponent.add", "capComponent.add"),
    ("cornerComponent.add", "cornerComponent.add"),
    ("path.addNodesAtLine", "path.addNodesAtLine"),
    ("path.closeOpenPaths", "path.closeOpenPathsInAllMasters"),
    ("path.connectNodes", "path.connectNodesInAllMasters"),
    ("path.convertNodes", "path.convertNodes"),
    ("path.convertSegmentToCurve", "path.convertSegmentToCurveInAllMasters"),
    ("path.cutWithLine", "path.cutWithLineInAllMasters"),
    ("path.deleteAndBreak", "path.deleteAndBreakInAllMasters"),
    ("path.erase", "path.erase"),
    ("path.insertNode", "path.insertNode"),
    ("path.makeNodeFirst", "path.makeNodeFirst"),
    ("path.openAtLine", "path.openAtLine"),
    ("path.openCorner", "path.openCornerInAllMasters"),
    ("path.reconnectNodes", "path.reconnectNodesInAllMasters"),
    ("path.reverseContours", "path.reverseContours"),
    ("segmentComponent.add", "segmentComponent.add"),
];

/// The commands that mean the same on each master built the same way, by the same indices and values.
const REPEATED: &[&str] = &[
    "anchor.add",
    "anchor.remove",
    "anchor.rename",
    "brush.decompose",
    "capComponent.decompose",
    "component.decompose",
    "component.flatten",
    "component.setBaseGlyph",
    "cornerComponent.decompose",
    "filter.extrude",
    "filter.hatchOutline",
    "filter.offsetCurve",
    "filter.roughen",
    "filter.roundCorners",
    "filter.roundedFont",
    "filter.shapeOrder",
    "glyph.addComponent",
    "glyph.decomposeGlyph",
    "glyph.setComponents",
    "glyph.setShapeOrder",
    "glyph.swapShapes",
    "path.addExtremes",
    "path.addInflections",
    "path.collapsePoints",
    "path.convertToCubic",
    "path.convertToQuadratic",
    "path.correctPathDirection",
    "path.detectComponent",
    "path.eraseOpenCorners",
    "path.findIntersections",
    "path.forceExtremes",
    "path.insertNodeAt",
    "path.loopCorner",
    "path.makeArc",
    "path.makeInkTrap",
    "path.removeOverlap",
    "path.replaceWithCorner",
    "path.setNodes",
    "path.simplify",
    "path.tidyUpPaths",
    "segmentComponent.decompose",
    "transform.booleanExclude",
    "transform.booleanIntersect",
    "transform.booleanSubtract",
    "transform.booleanUnion",
    "transform.mirrorHorizontal",
    "transform.mirrorVertical",
];

/// Repeat Last Filter.
pub const REPEAT: &str = "filter.repeatLastFilter";

/// The commands that work whatever is drawn.
const FREE: &[&str] = &["glyph.resetAnchors", "glyph.setAnchors"];

/// The keys that name a part of the drawing by its place in a list.
const LISTS: &[&str] = &[
    "points",
    "point",
    "segments",
    "segment",
    "shapes",
    "component",
    "components",
    "corners",
    "caps",
    "segmentComponents",
    "brushes",
    "order",
    "a",
    "b",
];

/// What belongs to the layer in hand alone.
const OWN: &[&str] = &["annotations", "guides", "hints", "image", "matchLayers"];

/// How the command `id`, run with `params`, goes to the other masters; `None` when it does not change how a glyph is built,
/// or when it reaches every master without being asked.
pub fn goes(id: &str, params: &Map<String, Value>) -> Option<Goes> {
    let filled = |key: &str| params.get(key).and_then(Value::as_array).is_some_and(|list| !list.is_empty());
    let number = |key: &str| params.get(key).and_then(Value::as_f64);
    match id {
        "edit.delete" if filled("points") || filled("shapes") => Some(Goes::Settled("edit.delete")),
        "edit.delete" => filled("anchors").then_some(Goes::Repeated),
        "glyph.createComposite" => Some(Goes::Replaced),
        "path.expandOutline" => Some(Goes::Twin("path.expandOutlineForAllMasters")),
        // A negative scale flips.
        "transform.scale" | "transform.reverseScale" => {
            let x = number("x")?;
            (x < 0.0 || number("y").unwrap_or(x) < 0.0).then_some(Goes::Repeated)
        }
        "path.transformations" => {
            let scale = params.get("scale")?;
            let x = scale.get("x").and_then(Value::as_f64)?;
            (x < 0.0 || scale.get("y").and_then(Value::as_f64).unwrap_or(x) < 0.0).then_some(Goes::Repeated)
        }
        // The nodes change places with each other: a weight that is not turned as well folds.
        "transform.rotateClockwise" | "transform.rotateCounterclockwise" => {
            let angle = number("angle")?;
            (angle % QUARTER == 0.0 && angle % 360.0 != 0.0).then_some(Goes::Repeated)
        }
        _ if REPEATED.contains(&id) => Some(Goes::Repeated),
        _ if FREE.contains(&id) => Some(Goes::Free),
        _ => SETTLED.iter().find(|(own, _)| *own == id).map(|(_, all)| Goes::Settled(*all)),
    }
}

/// [`goes`], with Repeat Last Filter as the filter it repeats.
pub fn goes_now(s: &Session, id: &str, params: &Map<String, Value>) -> Option<Goes> {
    if id != REPEAT {
        return goes(id, params);
    }
    let (last, given) = super::filter::last_filter(s)?;
    // A filter that is run by its name says neither that it builds nor that it doesn't: the check afterwards does.
    goes(&last, given.as_object()?).filter(|goes| *goes == Goes::Repeated)
}

/// The other layers of `glyph` that blend with `layer`; none for one that is no source of the glyph, such as a kept
/// version or a color layer.
pub fn blends_with<'g>(glyph: &'g Glyph, layer: &'g Layer) -> impl Iterator<Item = &'g Layer> {
    let rules = &layer.info.attrs.axis_rules;
    let source = layer.is_source_layer();
    glyph.layers.iter().filter(move |l| source && l.id != layer.id && l.is_source_layer() && l.info.attrs.axis_rules == *rules)
}

/// The masters of `glyph` that are built differently from its layer `layer`, each by its id, its name and why: a command that
/// takes the same parts in every master leaves them alone.
pub fn unlike(font: &Font, glyph: &str, layer: &str) -> Vec<(String, String, &'static str)> {
    let Some(glyph) = font.glyph(glyph) else { return Vec::new() };
    let Some(own) = layer_of(glyph, layer) else { return Vec::new() };
    let why = |id: &str| match layer_of(glyph, id) {
        Some(other) => differs(other, own, true),
        None => Some(Differs::Empty),
    };
    let others = font.masters.iter().filter(|m| m.id != own.id);
    others.filter_map(|m| Some((m.id.clone(), font.master_label(m).to_string(), why(&m.id)?.reason()))).collect()
}

/// Where a step works: a layer, by its id, of one or several glyphs.
struct Place {
    layer: String,
    glyphs: Vec<String>,
}

impl Place {
    /// `None` for a step on a background, on several layers, or that says it stays on the layers it names.
    fn of(font: &Font, params: &Map<String, Value>) -> Option<Place> {
        let text = |key: &str| params.get(key).and_then(Value::as_str);
        if text("side") == Some("background") || params.get("matchLayers") == Some(&Value::Bool(false)) {
            return None;
        }
        let layer = match (text("layer"), params.get("layers").and_then(Value::as_array).map(Vec::as_slice)) {
            (Some(id), None) => id.to_string(),
            (None, Some([one])) => one.as_str()?.to_string(),
            (None, None) => font.masters.first()?.id.clone(),
            _ => return None,
        };
        let listed = params.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
        let named = text("glyph").into_iter().chain(listed);
        let glyphs = named.filter(|name| font.glyph(name).is_some_and(|g| layer_of(g, &layer).is_some_and(Layer::is_source_layer)));
        let glyphs: Vec<String> = glyphs.map(str::to_string).collect();
        (!glyphs.is_empty()).then_some(Place { layer, glyphs })
    }
}

fn layer_of<'g>(glyph: &'g Glyph, id: &str) -> Option<&'g Layer> {
    glyph.layers.iter().find(|l| l.id == id)
}

/// Whether `params` name parts of the drawing by their place in a list.
fn names_parts(params: &Map<String, Value>) -> bool {
    LISTS.iter().any(|key| params.contains_key(*key))
}

/// Whether deleting what `params` name leaves nothing drawn on `layer`.
fn empties(layer: &Layer, params: &Map<String, Value>) -> bool {
    let list = |key: &str| params.get(key).and_then(Value::as_array).into_iter().flatten();
    let index = |v: &Value| v.as_u64().and_then(|n| usize::try_from(n).ok());
    let shapes: HashSet<usize> = list("shapes").filter_map(index).collect();
    let points: HashSet<(usize, usize)> = list("points").filter_map(|v| Some((index(v.get(0)?)?, index(v.get(1)?)?))).collect();
    // A path that keeps fewer than two nodes goes as well.
    let gone = |(i, shape): (usize, &Shape)| {
        shapes.contains(&i)
            || matches!(shape, Shape::Path(path) if path.nodes.iter().enumerate().filter(|(n, node)| node.on_curve() && !points.contains(&(i, *n))).count() < 2)
    };
    !layer.shapes.is_empty() && layer.shapes.iter().enumerate().all(gone)
}

/// The layers of `glyph` that were built as its layer `layer` is in `before`, and are not in `after`.
pub fn parted<'f>(before: &Font, after: &'f Font, glyph: &str, layer: &str) -> Vec<&'f Layer> {
    let (Some(was), Some(now)) = (before.glyph(glyph), after.glyph(glyph)) else { return Vec::new() };
    let (Some(own_was), Some(own)) = (layer_of(was, layer), layer_of(now, layer)) else { return Vec::new() };
    let matched = |other: &Layer| layer_of(was, &other.id).is_some_and(|l| differs(l, own_was, false).is_none());
    blends_with(now, own).filter(|other| matched(other) && differs(other, own, false).is_some()).collect()
}

/// Runs the steps of a batch on every master, and keeps what came of it.
pub(super) struct EveryMaster {
    before: Arc<Font>,
    /// The glyph and the layer in hand of each step that builds.
    touched: Vec<(String, String)>,
    seen: HashSet<(String, String)>,
    matched: Vec<(String, String)>,
    /// The matched ones, to list each once.
    taken: HashSet<(String, String)>,
    skipped: Vec<Value>,
    named: HashSet<(String, String)>,
    /// The layers that were built differently and whose drawing a step replaced.
    replaced: Vec<Value>,
}

impl EveryMaster {
    pub fn new(s: &Session) -> Result<Self> {
        Ok(Self {
            before: Arc::clone(&s.doc()?.font),
            touched: Vec::new(),
            seen: HashSet::new(),
            matched: Vec::new(),
            taken: HashSet::new(),
            skipped: Vec::new(),
            named: HashSet::new(),
            replaced: Vec::new(),
        })
    }

    /// Runs the step `id` and, when it builds, the same on the other masters. The result is that of the layer in hand.
    pub fn run(&mut self, s: &mut Session, id: &str, params: &Value) -> Result<Value> {
        let Some(map) = params.as_object() else { return s.execute(id, params) };
        let Some((goes, place)) = goes_now(s, id, map).and_then(|goes| Some((goes, Place::of(s.font().ok()?, map)?))) else {
            return s.execute(id, params);
        };
        for glyph in &place.glyphs {
            let at = (glyph.clone(), place.layer.clone());
            if self.seen.insert(at.clone()) {
                self.touched.push(at);
            }
        }
        let mut alone = map.clone();
        alone.remove("matchLayers");
        let font = Arc::clone(&s.doc()?.font);
        if id == "edit.delete" && place.glyphs.iter().filter_map(|g| layer_of(font.glyph(g)?, &place.layer)).any(|l| empties(l, map)) {
            return s.execute(id, &Value::Object(alone));
        }
        match goes {
            Goes::Settled(all) => self.settled(s, &font, (id, all), alone, &place),
            Goes::Repeated => self.repeated(s, &font, id, alone, &place, Some(names_parts(map))),
            Goes::Twin(all) => self.twin(s, &font, (id, all), alone, &place),
            Goes::Free => self.repeated(s, &font, id, alone, &place, None),
            Goes::Replaced => self.replaced(s, &font, id, alone, &place),
        }
    }

    /// What the batch says of the other masters.
    pub fn report(self, s: &Session, reply: &mut Map<String, Value>) -> Result<()> {
        let after = s.font()?;
        let mut apart = Vec::new();
        for (name, id) in &self.touched {
            let layers = parted(&self.before, after, name, id);
            apart.extend(layers.into_iter().map(|other| json!({"glyph": name, "layer": other.id, "name": layer_title(after, other)})));
        }
        let pair = |(glyph, layer): (String, String)| json!({"glyph": glyph, "layer": layer});
        reply.insert("matched".into(), Value::Array(self.matched.into_iter().map(pair).collect()));
        reply.insert("skipped".into(), Value::Array(self.skipped));
        reply.insert("apart".into(), Value::Array(apart));
        reply.insert("replaced".into(), Value::Array(self.replaced));
        Ok(())
    }

    fn took(&mut self, glyph: &str, layer: &str) {
        let at = (glyph.to_string(), layer.to_string());
        if self.taken.insert(at.clone()) {
            self.matched.push(at);
        }
    }

    /// Lists a layer that is left alone, once.
    fn skip(&mut self, glyph: &str, layer: &str, name: &str, why: &str, reason: &str) {
        if self.named.insert((glyph.to_string(), layer.to_string())) {
            self.skipped.push(json!({"glyph": glyph, "layer": layer, "name": name, "why": why, "reason": reason}));
        }
    }

    /// The layers of the glyph `name` that take the step made on `layer`, and those that do not get listed. `lists`:
    /// whether the step names parts by their place; `None` when it works whatever is drawn.
    fn others(&mut self, font: &Font, name: &str, layer: &str, lists: Option<bool>) -> Vec<String> {
        let Some(glyph) = font.glyph(name) else { return Vec::new() };
        let Some(own) = layer_of(glyph, layer) else { return Vec::new() };
        let mut out = Vec::new();
        for other in blends_with(glyph, own) {
            match lists.and_then(|lists| differs(other, own, lists)) {
                None => out.push(other.id.clone()),
                Some(why) => self.skip(name, &other.id, &layer_title(font, other), why.word(), why.reason()),
            }
        }
        if own.info.attrs.axis_rules.is_empty() {
            for master in font.masters.iter().filter(|m| layer_of(glyph, &m.id).is_none()) {
                if own.shapes.is_empty() || lists.is_none() {
                    out.push(master.id.clone());
                } else {
                    self.skip(name, &master.id, font.master_label(master), Differs::Empty.word(), Differs::Empty.reason());
                }
            }
        }
        out
    }

    /// Notes that the layers `ids` of `glyphs` did not take a step, because of `e`. A cancel ends the batch.
    fn refused(&mut self, font: &Font, glyphs: &[String], ids: &[String], e: EngineError) -> Result<()> {
        let reason = match e {
            EngineError::Cancelled => return Err(e),
            EngineError::BadParams { message, .. } => message,
            other => other.to_string(),
        };
        for name in glyphs {
            for id in ids {
                let layer = font.glyph(name).and_then(|g| layer_of(g, id));
                let title = layer.map_or_else(|| id.clone(), |l| layer_title(font, l));
                self.skip(name, id, &title, "refused", &reason);
            }
        }
        Ok(())
    }

    fn settled(&mut self, s: &mut Session, font: &Font, (id, all): (&str, &str), alone: Map<String, Value>, place: &Place) -> Result<Value> {
        let mut any = false;
        for glyph in &place.glyphs {
            // A layer the glyph lacks has nothing these commands could change.
            any |= self.others(font, glyph, &place.layer, Some(true)).iter().any(|id| font.glyph(glyph).is_some_and(|g| layer_of(g, id).is_some()));
        }
        if !any {
            return s.execute(id, &Value::Object(alone));
        }
        let mut every = alone.clone();
        every.insert("matchLayers".into(), json!(TOGETHER));
        match s.execute(all, &Value::Object(every)) {
            Ok(reply) => {
                for took in reply.get("matched").and_then(Value::as_array).into_iter().flatten() {
                    if let (Some(glyph), Some(layer)) = (took.get("glyph").and_then(Value::as_str), took.get("layer").and_then(Value::as_str)) {
                        self.took(glyph, layer);
                    }
                }
                Ok(reply)
            }
            Err(e) => {
                // One master cannot take it, or the command cannot be done at all: then this fails as well.
                let reply = s.execute(id, &Value::Object(alone))?;
                let ids: Vec<String> = place
                    .glyphs
                    .iter()
                    .filter_map(|name| font.glyph(name))
                    .flat_map(|g| layer_of(g, &place.layer).into_iter().flat_map(move |own| blends_with(g, own)))
                    .map(|l| l.id.clone())
                    .collect::<HashSet<_>>()
                    .into_iter()
                    .collect();
                self.refused(font, &place.glyphs, &ids, e)?;
                Ok(reply)
            }
        }
    }

    fn repeated(&mut self, s: &mut Session, font: &Font, id: &str, alone: Map<String, Value>, place: &Place, lists: Option<bool>) -> Result<Value> {
        // Glyphs that go to the same layers go together, so that a selection of thousands makes a few steps.
        let mut runs: Vec<(Vec<String>, Vec<String>)> = Vec::new();
        let mut at: HashMap<Vec<String>, usize> = HashMap::new();
        for glyph in &place.glyphs {
            let to = self.others(font, glyph, &place.layer, lists);
            if to.is_empty() {
                continue;
            }
            let run = *at.entry(to.clone()).or_insert_with(|| {
                runs.push((to, Vec::new()));
                runs.len().saturating_sub(1)
            });
            if let Some((_, glyphs)) = runs.get_mut(run) {
                glyphs.push(glyph.clone());
            }
        }
        let reply = s.execute(id, &Value::Object(alone.clone()))?;
        let mut other = alone;
        let named = |map: &Map<String, Value>| ["points", "segments", "shapes", "anchors"].iter().any(|key| map.contains_key(*key));
        let had = named(&other) || OWN.iter().any(|key| other.contains_key(*key));
        for key in OWN {
            other.remove(*key);
        }
        if had && !named(&other) {
            // Only guides, notes or the picture were named, and they belong to one layer.
            return Ok(reply);
        }
        for (layers, glyphs) in runs {
            self.add_layers(s, &glyphs, &layers)?;
            if other.contains_key("glyphs") {
                other.insert("glyphs".into(), json!(glyphs));
            }
            let sets: Vec<Vec<String>> = if other.contains_key("layers") { vec![layers] } else { layers.into_iter().map(|l| vec![l]).collect() };
            for ids in sets {
                if other.contains_key("layers") {
                    other.insert("layers".into(), json!(ids));
                } else {
                    other.insert("layer".into(), json!(ids.first()));
                }
                match s.execute(id, &Value::Object(other.clone())) {
                    Ok(_) => glyphs.iter().for_each(|glyph| ids.iter().for_each(|id| self.took(glyph, id))),
                    Err(e) => self.refused(font, &glyphs, &ids, e)?,
                }
            }
        }
        Ok(reply)
    }

    fn twin(&mut self, s: &mut Session, font: &Font, (id, all): (&str, &str), alone: Map<String, Value>, place: &Place) -> Result<Value> {
        // The command for all masters asks neither whether they match nor for layers between them.
        let whole = |name: &String| {
            let Some(glyph) = font.glyph(name) else { return false };
            let Some(own) = layer_of(glyph, &place.layer).filter(|l| l.is_master_layer()) else { return false };
            own.info.attrs.axis_rules.is_empty()
                && font.masters.iter().all(|m| layer_of(glyph, &m.id).is_some())
                && blends_with(glyph, own).all(|l| l.is_master_layer() && differs(l, own, true).is_none())
        };
        if place.glyphs.iter().all(whole) {
            let mut every = alone.clone();
            for key in ["layer", "layers"] {
                every.remove(key);
            }
            if let Ok(mut reply) = s.execute(all, &Value::Object(every)) {
                for name in &place.glyphs {
                    for master in font.masters.iter().filter(|m| m.id != place.layer) {
                        self.took(name, &master.id);
                    }
                }
                // The paths that were selected are gone.
                if let (Some(out), [name]) = (reply.as_object_mut(), place.glyphs.as_slice()) {
                    out.insert("selection".into(), json!({"glyph": name, "layer": place.layer}));
                }
                return Ok(reply);
            }
        }
        let lists = names_parts(&alone);
        self.repeated(s, font, id, alone, place, Some(lists))
    }

    /// Gives each of `glyphs` an empty layer for the masters among `layers` it has none for.
    fn add_layers(&mut self, s: &mut Session, glyphs: &[String], layers: &[String]) -> Result<()> {
        let font = s.font()?;
        let data = s.glyph_data().ok();
        let mut missing: Vec<(String, String, f64)> = Vec::new();
        for name in glyphs {
            let Some(glyph) = font.glyph(name) else { continue };
            for id in layers.iter().filter(|id| layer_of(glyph, id).is_none()) {
                missing.push((name.clone(), id.clone(), new_layer_width(font, data.as_deref(), name, id)));
            }
        }
        if missing.is_empty() {
            return Ok(());
        }
        s.edit("Add Layers", |font| {
            for (name, id, width) in missing {
                font.glyph_mut(&name)?.layers.push(Layer::new(id, width));
            }
            Ok(())
        })
    }

    fn replaced(&mut self, s: &mut Session, font: &Font, id: &str, alone: Map<String, Value>, place: &Place) -> Result<Value> {
        let normal = |name: &String| font.glyph(name).and_then(|g| layer_of(g, &place.layer)).is_some_and(|l| l.info.attrs.axis_rules.is_empty());
        if !place.glyphs.iter().all(normal) {
            return s.execute(id, &Value::Object(alone));
        }
        let mut every = alone.clone();
        for key in ["layer", "layers"] {
            every.remove(key);
        }
        every.insert("allMasters".into(), json!(true));
        let reply = s.execute(id, &Value::Object(every))?;
        let locked: HashSet<&str> = skipped_names(&reply);
        for name in place.glyphs.iter().filter(|name| !locked.contains(name.as_str())) {
            for master in font.masters.iter().filter(|m| m.id != place.layer) {
                self.took(name, &master.id);
            }
            let Some(glyph) = font.glyph(name) else { continue };
            let Some(own) = layer_of(glyph, &place.layer) else { continue };
            for other in blends_with(glyph, own).filter(|other| differs(other, own, false).is_some_and(|why| why != Differs::Empty)) {
                self.replaced.push(json!({"glyph": name, "layer": other.id, "name": layer_title(font, other)}));
            }
            // The layer in hand may itself be one between the masters.
            for layer in std::iter::once(own).chain(blends_with(glyph, own)).filter(|l| !l.is_master_layer()) {
                match s.execute(id, &json!({"glyph": name, "layer": layer.id})) {
                    Ok(_) if layer.id == own.id => {}
                    Ok(_) => self.took(name, &layer.id),
                    Err(e) => self.refused(font, std::slice::from_ref(name), std::slice::from_ref(&layer.id), e)?,
                }
            }
        }
        Ok(reply)
    }
}

/// The glyphs a reply lists as skipped: names, or entries with `glyph`.
fn skipped_names(reply: &Value) -> HashSet<&str> {
    let list = reply.get("skipped").and_then(Value::as_array).into_iter().flatten();
    list.filter_map(|v| v.as_str().or_else(|| v.get("glyph")?.as_str())).collect()
}

#[cfg(test)]
#[path = "every_master_tests.rs"]
mod tests;
