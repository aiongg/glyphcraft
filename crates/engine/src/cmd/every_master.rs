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
//! | `Together` | one result, worked out for all of them at once | Convert to Quadratic, Correct Path Direction |
//! | `Twin` | what the command for all masters makes, which keeps them alike | Expand Outline |
//! | `Free` | the same, whatever is drawn there | Set Default Anchors |
//! | `Replaced` | a drawing made anew, whatever was there | Create Composite |
//!
//! - The others are the layers that blend with the one in hand ([`blends_with`]): masters and intermediate layers are one set,
//!   the alternates of one range another. An alternate is built differently on purpose, so a change of it stays in its set.
//! - A layer that is built differently before the step is left alone and listed in `skipped`, with the reason. A step that
//!   names nodes, paths or components needs the same lists; one on the whole drawing may meet a path whose list begins
//!   at another node.
//! - A layer that cannot take the step is left alone too, listed with `why: "refused"`, and the others get it.
//! - Nodes, paths and components are the same by their place in the list. An anchor is found by its name, a corner, cap or
//!   segment component or brush by its kind and the nodes it sits on ([`super::attachment_match`]). A layer that has
//!   the anchor already which a step adds, or lacks the one it removes, is as it should be and is not listed.
//! - A glyph the step leaves alone on the layer in hand, such as a locked one, is left alone everywhere. So is a path or a
//!   component that is locked there: it counts as locked in the others during the step, as far as they have no locks of
//!   their own.
//! - What a command lists as skipped may be a glyph, a layer or a part of one. A layer counts as left alone only when it is
//!   listed and the same as before the step ([`Left`]).
//! - Deleting all there is empties the layer in hand only: whoever does that draws this one weight anew.
//! - `apart` lists the layers that were built the same before the batch and are not after it, `replaced` those that were
//!   built differently and whose drawing was made anew.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_interp::labels::layer_title;
use glyphcraft_model::{Font, Glyph, Layer, Shape};
use serde_json::{Map, Value, json};

use super::attachment_match::{attached, names_attached, on_other};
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
    /// By this command on all of them at once, the layer in hand first in `layers`.
    Together,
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
    "path.setCorner",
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

/// The commands whose result depends on all the drawings: worked out on each by itself it could differ.
const AT_ONCE: &[&str] = &["path.convertToQuadratic", "path.correctPathDirection"];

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
    let filled = |key: &str| names(params, key);
    let number = |key: &str| params.get(key).and_then(Value::as_f64);
    match id {
        "edit.delete" if filled("points") || filled("shapes") || filled("hints") => Some(Goes::Settled("edit.delete")),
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
        _ if AT_ONCE.contains(&id) => Some(Goes::Together),
        _ if FREE.contains(&id) => Some(Goes::Free),
        _ => SETTLED.iter().find(|(own, _)| *own == id).map(|(_, all)| Goes::Settled(*all)),
    }
}

/// [`goes`] in the font as it is: Repeat Last Filter goes where the filter it repeats went, and deleting PostScript or
/// TrueType hints, which belong to one layer, stays.
pub fn goes_now(s: &Session, id: &str, params: &Map<String, Value>) -> Option<Goes> {
    if id != REPEAT {
        let on_hints = || {
            let font = s.font().ok()?;
            let place = Place::of(font, params)?;
            let layer = layer_of(font.glyph(place.glyphs.first()?)?, &place.layer)?;
            let hints = params.get("hints")?.as_array()?.iter().filter_map(|i| usize::try_from(i.as_u64()?).ok()).collect();
            Some(!attached(&layer.info.hints, &hints).is_empty())
        };
        let only_hints = id == "edit.delete" && !["points", "shapes", "anchors"].iter().any(|key| names(params, key));
        return goes(id, params).filter(|_| !only_hints || on_hints() == Some(true));
    }
    let (last, given) = super::filter::last_filter(s)?;
    let given = given.as_object()?;
    if given.get("matchLayers") == Some(&Value::Bool(false)) {
        return None;
    }
    // A filter that is run by its name says neither that it builds nor that it doesn't: the check afterwards does.
    goes(&last, given).filter(|goes| *goes == Goes::Repeated)
}

/// Whether the list `key` of `params` names something.
fn names(params: &Map<String, Value>, key: &str) -> bool {
    params.get(key).and_then(Value::as_array).is_some_and(|list| !list.is_empty())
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
    /// `None` for a step on a background, on several layers, or that says itself which layers it is for.
    fn of(font: &Font, params: &Map<String, Value>) -> Option<Place> {
        let text = |key: &str| params.get(key).and_then(Value::as_str);
        if text("side") == Some("background") || params.get("matchLayers").is_some_and(|own| *own == Value::Bool(false) || own.is_array()) {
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
    !(shapes.is_empty() && points.is_empty()) && !layer.shapes.is_empty() && layer.shapes.iter().enumerate().all(gone)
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
            Goes::Together => self.together(s, &font, id, alone, &place),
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
                if own.shapes.is_empty() {
                    // Nothing is drawn yet: what is built is built in every master. Anchors alone make no drawing.
                    out.extend(lists.map(|_| master.id.clone()));
                } else {
                    self.skip(name, &master.id, font.master_label(master), Differs::Empty.word(), Differs::Empty.reason());
                }
            }
        }
        out
    }

    /// Notes that the layers `ids` of `glyphs` did not take a step, because of `e`. A cancel ends the batch.
    fn refused(&mut self, font: &Font, glyphs: &[String], ids: &[String], e: EngineError) -> Result<()> {
        let reason = said(e)?;
        for name in glyphs {
            for id in ids {
                self.refused_one(font, name, id, &reason);
            }
        }
        Ok(())
    }

    fn refused_one(&mut self, font: &Font, glyph: &str, id: &str, reason: &str) {
        let layer = font.glyph(glyph).and_then(|g| layer_of(g, id));
        let title = layer.map_or_else(|| id.to_string(), |l| layer_title(font, l));
        self.skip(glyph, id, &title, "refused", reason);
    }

    /// Notes which of the layers `ids` of `glyphs` took a step, and which it left alone.
    fn answered(&mut self, font: &Font, glyphs: &[String], ids: &[String], left: &Left<'_>) {
        for glyph in glyphs {
            for id in ids {
                match left.why(glyph, id) {
                    Some(reason) => self.refused_one(font, glyph, id, reason),
                    None => self.took(glyph, id),
                }
            }
        }
    }

    /// The glyphs of `place` that the step did not leave alone on its layer, by the other layers that take the step too.
    /// Glyphs that go to the same layers go together, so that a selection of thousands makes a few steps.
    fn runs(&mut self, font: &Font, place: &Place, lists: Option<bool>, left: &Left<'_>) -> Vec<(Vec<String>, Vec<String>)> {
        let changed = |glyph: &str| left.why(glyph, &place.layer).is_none();
        let mut runs: Vec<(Vec<String>, Vec<String>)> = Vec::new();
        let mut at: HashMap<Vec<String>, usize> = HashMap::new();
        for glyph in place.glyphs.iter().filter(|glyph| changed(glyph.as_str())) {
            let to = self.others(font, glyph, &place.layer, lists);
            let run = *at.entry(to.clone()).or_insert_with(|| {
                runs.push((to, Vec::new()));
                runs.len().saturating_sub(1)
            });
            if let Some((_, glyphs)) = runs.get_mut(run) {
                glyphs.push(glyph.clone());
            }
        }
        runs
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
                let list = |key: &str| reply.get(key).and_then(Value::as_array).into_iter().flatten();
                let at = |entry: &Value| Some((entry.get("glyph")?.as_str()?.to_string(), entry.get("layer")?.as_str()?.to_string()));
                for (glyph, layer) in list("matched").filter_map(at) {
                    self.took(&glyph, &layer);
                }
                // Those that are built differently are listed by now.
                for entry in list("skipped").filter(|entry| entry.get("why").is_some()) {
                    let Some((glyph, layer)) = at(entry) else { continue };
                    let reason = entry.get("reason").and_then(Value::as_str).unwrap_or_default();
                    self.refused_one(font, &glyph, &layer, reason);
                }
                Ok(reply)
            }
            Err(e) => {
                // The command cannot be done with the others in view, or not at all: then this fails as well.
                let reply = s.execute(id, &Value::Object(alone))?;
                let reason = said(e)?;
                for name in &place.glyphs {
                    let Some(glyph) = font.glyph(name) else { continue };
                    let Some(own) = layer_of(glyph, &place.layer) else { continue };
                    for other in blends_with(glyph, own) {
                        self.refused_one(font, name, &other.id, &reason);
                    }
                }
                Ok(reply)
            }
        }
    }

    fn repeated(&mut self, s: &mut Session, font: &Font, id: &str, alone: Map<String, Value>, place: &Place, lists: Option<bool>) -> Result<Value> {
        let reply = s.execute(id, &Value::Object(alone.clone()))?;
        let runs = self.runs(font, place, lists, &Left::new(&reply, font, s.font()?));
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
        let lent = if lists.is_some() { lend_locks(s, font, &place.layer, &runs)? } else { Vec::new() };
        for (layers, glyphs) in runs.into_iter().filter(|(layers, _)| !layers.is_empty()) {
            self.add_layers(s, &glyphs, &layers)?;
            if other.contains_key("glyphs") {
                other.insert("glyphs".into(), json!(glyphs));
            }
            // One that cannot take the step fails the command for all the layers it names, so only many glyphs go together.
            if other.contains_key("layers") && glyphs.len() > 1 {
                other.insert("layers".into(), json!(layers));
                if let Ok(reply) = s.execute(id, &Value::Object(other.clone())) {
                    self.answered(font, &glyphs, &layers, &Left::new(&reply, font, s.font()?));
                    continue;
                }
            }
            for layer in layers {
                let mut params = other.clone();
                if let Some(name) = glyphs.first() {
                    match on_layer(font, name, (place.layer.as_str(), layer.as_str()), id, params, &reply) {
                        Ok(Some(own)) => params = own,
                        Ok(None) => continue,
                        Err(why) => {
                            self.refused_one(font, name, &layer, &why);
                            continue;
                        }
                    }
                }
                if params.contains_key("layers") {
                    params.insert("layers".into(), json!([layer]));
                } else {
                    params.insert("layer".into(), json!(layer));
                }
                let ids = [layer];
                match s.execute(id, &Value::Object(params)) {
                    Ok(reply) => self.answered(font, &glyphs, &ids, &Left::new(&reply, font, s.font()?)),
                    Err(e) => self.refused(font, &glyphs, &ids, e)?,
                }
            }
        }
        take_locks_back(s, lent)?;
        Ok(reply)
    }

    fn together(&mut self, s: &mut Session, font: &Font, id: &str, mut alone: Map<String, Value>, place: &Place) -> Result<Value> {
        for key in ["layer", "side"] {
            alone.remove(key);
        }
        alone.insert("matchLayers".into(), json!(TOGETHER));
        let mut out: Option<Map<String, Value>> = None;
        for (others, glyphs) in self.runs(font, place, Some(names_parts(&alone)), &Left::new(&Value::Null, font, font)) {
            let there = |id: &String| glyphs.iter().filter_map(|name| font.glyph(name)).all(|g| layer_of(g, id).is_some());
            let others: Vec<String> = others.into_iter().filter(there).collect();
            let layers: Vec<&String> = std::iter::once(&place.layer).chain(&others).collect();
            alone.insert("layers".into(), json!(layers));
            if alone.contains_key("glyphs") {
                alone.insert("glyphs".into(), json!(glyphs));
            }
            let reply = s.execute(id, &Value::Object(alone.clone()))?;
            {
                let left = Left::new(&reply, font, s.font()?);
                let glyphs: Vec<String> = glyphs.into_iter().filter(|name| !left.whole(name, &place.layer)).collect();
                self.answered(font, &glyphs, &others, &left);
            }
            match (&mut out, reply) {
                (Some(out), Value::Object(reply)) => add_up(out, reply),
                (out, Value::Object(reply)) => *out = Some(reply),
                _ => {}
            }
        }
        let mut out = out.unwrap_or_default();
        // The nodes have other numbers now.
        if let [name] = place.glyphs.as_slice() {
            out.insert("selection".into(), json!({"glyph": name, "layer": place.layer}));
        }
        Ok(Value::Object(out))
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
        let masters: Vec<String> = font.masters.iter().map(|m| m.id.clone()).filter(|id| *id != place.layer).collect();
        let glyphs: Vec<String> = {
            let left = Left::new(&reply, font, s.font()?);
            let glyphs = place.glyphs.iter().filter(|name| !left.whole(name, &place.layer)).cloned().collect::<Vec<_>>();
            self.answered(font, &glyphs, &masters, &left);
            glyphs
        };
        for name in &glyphs {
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

/// What a step left alone. Its reply lists under `skipped` whole glyphs, layers and parts of a layer, such as a locked component
/// of one that is decomposed all the same; so the font says whether a layer was left alone, and the reply says why.
pub struct Left<'a> {
    /// The reasons, by glyph and, where one is given, layer.
    said: HashMap<(&'a str, Option<&'a str>), &'a str>,
    before: &'a Font,
    after: &'a Font,
}

impl<'a> Left<'a> {
    /// For a step that made `after` of `before` and answered `reply`.
    pub fn new(reply: &'a Value, before: &'a Font, after: &'a Font) -> Self {
        let entry = |v: &'a Value| {
            let text = |key: &str| v.get(key).and_then(Value::as_str);
            Some(((v.as_str().or_else(|| text("glyph"))?, text("layer")), text("reason").unwrap_or_default()))
        };
        let said = reply.get("skipped").and_then(Value::as_array).into_iter().flatten().filter_map(entry).collect();
        Self { said, before, after }
    }

    /// Why the step left the layer `layer` of `glyph` alone; `None` when it did not.
    pub fn why(&self, glyph: &str, layer: &str) -> Option<&'a str> {
        let reason = self.said.get(&(glyph, None)).or_else(|| self.said.get(&(glyph, Some(layer)))).copied()?;
        let there = |font: &'a Font| font.glyph(glyph).and_then(|g| layer_of(g, layer));
        let same = match (there(self.before), there(self.after)) {
            // The lent locks are no change.
            (Some(was), Some(now)) => was == now || unlocked(was) == unlocked(now),
            (None, Some(made)) => made.shapes.is_empty(),
            (None, None) => true,
            (Some(_), None) => false,
        };
        same.then_some(reason)
    }

    /// Whether the step left all of `glyph` alone, the layer `layer` in hand with it, such as a locked glyph.
    fn whole(&self, glyph: &str, layer: &str) -> bool {
        self.said.contains_key(&(glyph, None)) && self.why(glyph, layer).is_some()
    }
}

fn is_locked(shape: &Shape) -> bool {
    match shape {
        Shape::Path(path) => path.info.locked,
        Shape::Component(component) => component.info.locked,
        _ => false,
    }
}

fn set_lock(shape: &mut Shape, on: bool) {
    match shape {
        Shape::Path(path) => path.info.locked = on,
        Shape::Component(component) => component.info.locked = on,
        _ => {}
    }
}

/// `layer` with no path or component locked.
fn unlocked(layer: &Layer) -> Layer {
    let mut layer = layer.clone();
    layer.shapes.iter_mut().for_each(|shape| set_lock(shape, false));
    layer
}

/// Locks on the layers that `runs` lists the paths and components that are locked on the layer `own` of `font`, so that a step
/// leaves the same ones alone everywhere. A layer with a lock of its own keeps to that. Returns the layers it locked something
/// on, by glyph and id.
fn lend_locks(s: &mut Session, font: &Font, own: &str, runs: &[(Vec<String>, Vec<String>)]) -> Result<Vec<(String, String)>> {
    let mut lent: Vec<(String, String)> = Vec::new();
    let mut locks: Vec<Vec<usize>> = Vec::new();
    for (layers, glyphs) in runs {
        for name in glyphs {
            let Some(glyph) = font.glyph(name) else { continue };
            let Some(hand) = layer_of(glyph, own) else { continue };
            let held: Vec<usize> = hand.shapes.iter().enumerate().filter(|(_, shape)| is_locked(shape)).map(|(i, _)| i).collect();
            if held.is_empty() {
                continue;
            }
            for id in layers.iter().filter(|id| layer_of(glyph, id).is_some_and(|l| !l.shapes.iter().any(is_locked))) {
                lent.push((name.clone(), id.clone()));
                locks.push(held.clone());
            }
        }
    }
    if !lent.is_empty() {
        s.edit("Lock", |font| {
            for ((name, id), held) in lent.iter().zip(&locks) {
                let mut glyph = font.glyph_mut(name)?;
                let Some(layer) = glyph.layers.iter_mut().find(|l| l.id == *id) else { continue };
                held.iter().for_each(|&i| {
                    if let Some(shape) = layer.shapes.get_mut(i) {
                        set_lock(shape, true);
                    }
                });
            }
            Ok(())
        })?;
    }
    Ok(lent)
}

/// Takes the locks of [`lend_locks`] off again. Nothing was locked on these layers before.
fn take_locks_back(s: &mut Session, lent: Vec<(String, String)>) -> Result<()> {
    if lent.is_empty() {
        return Ok(());
    }
    s.edit("Unlock", |font| {
        for (name, id) in &lent {
            let mut glyph = font.glyph_mut(name)?;
            if let Some(layer) = glyph.layers.iter_mut().find(|l| l.id == *id) {
                layer.shapes.iter_mut().for_each(|shape| set_lock(shape, false));
            }
        }
        Ok(())
    })
}

/// Adds the reply `more` of a step for other glyphs to `out`: lists go on, numbers add up.
fn add_up(out: &mut Map<String, Value>, more: Map<String, Value>) {
    for (key, value) in more {
        match (out.get_mut(&key), value) {
            (Some(Value::Array(list)), Value::Array(more)) => list.extend(more),
            (Some(had), Value::Number(more)) => {
                if let (Some(a), Some(b)) = (had.as_u64(), more.as_u64()) {
                    *had = json!(a.saturating_add(b));
                }
            }
            _ => {}
        }
    }
}

/// What `e` says of a master that is left alone. A cancel ends the batch.
fn said(e: EngineError) -> Result<String> {
    match e {
        EngineError::Cancelled => Err(e),
        EngineError::BadParams { message, .. } => Ok(message),
        other => Ok(other.to_string()),
    }
}

/// `params` of the step `id`, which was made on the layer `own` of the glyph `name` and answered `reply`, for its layer
/// `other`: with the anchors that one has, and its own numbers of corners, caps, segment components and brushes. `None` when
/// it is as the step would make it already; the reason when it lacks what the step names.
fn on_layer(
    font: &Font,
    name: &str,
    (own, other): (&str, &str),
    id: &str,
    mut params: Map<String, Value>,
    reply: &Value,
) -> std::result::Result<Option<Map<String, Value>>, String> {
    let layer = |id: &str| font.glyph(name).and_then(|g| layer_of(g, id));
    let (Some(own), Some(other)) = (layer(own), layer(other)) else { return Ok(Some(params)) };
    let has = |anchor: &str| other.anchors.iter().any(|a| a.name == anchor);
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    match id {
        "anchor.add" => {
            // The name it got there, which is another one when the name was taken.
            let made = reply.get("anchor").and_then(Value::as_str).or_else(|| text("name")).unwrap_or_default().to_string();
            if has(&made) {
                return Ok(None);
            }
            params.insert("name".into(), json!(made));
        }
        "anchor.rename" if text("name").is_some_and(has) && !text("anchor").is_some_and(has) => return Ok(None),
        _ => {}
    }
    if let Some(list) = params.get("anchors").and_then(Value::as_array).filter(|list| !list.is_empty()) {
        let there: Vec<Value> = list.iter().filter(|anchor| anchor.as_str().is_some_and(has)).cloned().collect();
        let more = ["points", "segments", "shapes"].iter().any(|key| names(&params, key));
        if !there.is_empty() {
            params.insert("anchors".into(), Value::Array(there));
        } else if more {
            params.remove("anchors");
        } else {
            return Ok(None);
        }
    }
    if names_attached(&params) {
        params = on_other(&own.info.hints, &params, &other.info.hints)?;
    }
    Ok(Some(params))
}

#[cfg(test)]
#[path = "every_master_tests.rs"]
mod tests;
