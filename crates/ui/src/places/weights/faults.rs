//! Letters whose drawings do not blend, and letters that blend and may still turn between them: found a few at a time
//! while the place shows, with what is wrong and what puts it right.
//!
//! The engine says which drawings cannot blend, where shapes stand in another order, where a path begins at another
//! point, and which point is smooth in the drawings and breaks between them. [`Rule`] parts the letters to repair from
//! those to look at, as the panel Checks does.

use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::interp::instance::is_drawn;
use glyphcraft_model::{Font, Glyph, Layer, Shape};
use serde_json::{Value, json};

use super::WeightsWords;
use super::axis::Axis;
use crate::places::PlaceCx;
use crate::places::edit::checks::blending::{self, Repaired};
use crate::places::edit::checks::found::{Grade, Writing};
use crate::places::shared::doc::Doc;
use crate::shell::font_audit::run::{MAX_CHECKS, Severity};

/// How many nodes are looked at in one pass.
const WORK: usize = 12_000;
/// Most differences read of one letter.
const MAX_TOLD: usize = 200;

/// What is wrong.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// Nothing is drawn here, and in another drawing something is.
    Undrawn,
    /// Other numbers of points.
    Points,
    /// Other numbers of shapes: in this drawing, and in the others.
    Shapes(u64, u64),
    /// Built of other letters, or drawn here and built there.
    Parts,
    /// The same shapes in another order, or beginning elsewhere, so that they do not even match in number: the engine
    /// calls the letter matchable.
    Mixed,
    /// The same shapes in another order: the order that fits.
    Order(Vec<usize>),
    /// A path begins at another point: the shape, whether it runs the other way, and the node it should begin at once it
    /// runs the same way. `stops`: no file is written with it, as it turns inside out between the drawings.
    Start { shape: usize, reverse: bool, node: Option<usize>, stops: bool },
    /// An anchor only some drawings have, or another number of anchors.
    Anchors(Option<String>),
    /// A point that is smooth in the drawings and breaks between them.
    Kink(Kink),
    /// What the engine says, for the rest.
    Said(String),
}

impl What {
    /// The check of the engine that finds it; `None` for what no check has a name for.
    fn check(&self) -> Option<&'static str> {
        Some(match self {
            What::Points => "check.variations.nodeCount",
            What::Undrawn | What::Shapes(..) => "check.variations.pathCount",
            What::Parts => "check.variations.componentMismatch",
            What::Mixed => "check.variations.nodeTypeMismatch",
            What::Order(_) => "check.variations.contourOrder",
            What::Start { .. } => "check.variations.wrongStartPoint",
            What::Anchors(_) => "check.variations.anchorMismatch",
            What::Kink(_) => "check.variations.kink",
            What::Said(_) => return None,
        })
    }
}

/// The rule by which the panel Checks counts a fault or keeps it as a detail, for what stands between two drawings.
#[derive(Clone, Debug, Default)]
pub struct Rule(HashMap<String, Severity>);

impl Rule {
    pub fn read(cx: &mut PlaceCx<'_>) -> Rule {
        let listed = cx.query("audit.list", &json!({ "groups": ["variations"] })).unwrap_or_default();
        let checks = listed.get("checks").and_then(Value::as_array).into_iter().flatten().take(MAX_CHECKS);
        let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        Rule(checks.map(|c| (text(c, "id"), Severity::of(&text(c, "severity")))).collect())
    }

    /// The drawings blend all the same: somebody may look at the letter, and nothing has to be repaired.
    pub fn blends(&self, what: &What) -> bool {
        if matches!(what, What::Start { stops: true, .. }) {
            return false;
        }
        let Some(check) = what.check() else { return false };
        let severity = self.0.get(check).copied().unwrap_or(Severity::Fail);
        // How the files are written is no matter of these checks.
        Grade::of(check, severity == Severity::Fail, Writing::default()) == Grade::Detail
    }
}

/// Where a point breaks between two drawings.
#[derive(Clone, Debug, PartialEq)]
pub struct Kink {
    pub shape: usize,
    pub node: usize,
    /// How far it turns where that is worst, in degrees, and that place on every axis.
    pub angle: f64,
    pub location: Vec<f64>,
    /// The drawings on either side: layer ids.
    pub between: (String, String),
}

impl Kink {
    /// Its place on the axis of the row of weights; `None` when it lies beside the row.
    pub fn place(&self, doc: &Doc) -> Option<f64> {
        let axis = Axis::of(doc)?;
        self.location.get(axis.index).copied().filter(|_| axis.on_row(&self.location))
    }
}

/// What is wrong with a letter between its drawings.
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    pub what: What,
    /// The drawing that differs, and the one it differs from: layer ids. Empty when the engine names none.
    pub layer: String,
    pub against: String,
    /// The place of the fault in the drawing that differs.
    pub at: Option<(f64, f64)>,
}

impl Fault {
    /// Whether the drawing has to begin again from the others ([`super::again`]): no order or first point puts it right.
    pub fn begins_again(&self) -> bool {
        matches!(self.what, What::Undrawn | What::Points | What::Shapes(..) | What::Parts) && !self.layer.is_empty()
    }

    /// The fault as the drawing `held` of `glyph` has it, where that one is not drawn either: the engine names one of them.
    pub fn at(&self, glyph: &Glyph, held: Option<&str>) -> Option<Fault> {
        let own = held.and_then(|id| glyph.layer(id)).filter(|l| self.what == What::Undrawn && l.id != self.layer && !is_drawn(l))?;
        Some(Fault { layer: own.id.clone(), ..self.clone() })
    }

    /// The steps that put it right with the points it has, one after the other; none when it has to begin again or
    /// somebody has to draw.
    fn steps(&self, glyph: &str) -> Vec<(&'static str, Value)> {
        let layer = &self.layer;
        match &self.what {
            What::Order(order) => vec![("glyph.setShapeOrder", json!({ "glyph": glyph, "layer": layer, "order": order }))],
            What::Start { shape, reverse, node: Some(node), .. } => {
                let turn = ("path.reverseContours", json!({ "glyph": glyph, "layer": layer, "shapes": [shape] }));
                let begin = ("path.makeNodeFirst", json!({ "glyph": glyph, "layer": layer, "point": [shape, node] }));
                reverse.then_some(turn).into_iter().chain([begin]).collect()
            }
            // All drawings of the letter at once, as the button for several letters does it.
            What::Mixed => vec![("audit.fix", blending::call([&Arc::<str>::from(glyph)]))],
            _ => Vec::new(),
        }
    }

    /// What the repair is called, on its button and as an undo step.
    pub fn label<'w>(&self, words: &'w WeightsWords) -> &'w str {
        match self.what {
            What::Start { .. } => words.repair_start.as_str(),
            What::Order(_) | What::Mixed => words.repair_order.as_str(),
            _ => words.repair_again.as_str(),
        }
    }

    /// Puts it right with the points it has, in one undo step.
    pub fn repair(&self, glyph: &str, words: &WeightsWords) -> Option<CommandRef> {
        let mut steps = self.steps(glyph);
        if steps.len() > 1 {
            let steps: Vec<Value> = steps.iter().map(|(command, params)| json!({ "command": command, "params": params })).collect();
            return Some(CommandRef::with_params("command.batch", json!({ "label": self.label(words), "steps": steps })));
        }
        steps.pop().map(|(id, params)| CommandRef::with_params(id, params))
    }

    /// Where on the axis of the row of weights it shows most: at the kink, else halfway between the two drawings. `None`
    /// when that lies beside the row.
    pub fn place(&self, doc: &Doc, glyph: &Glyph) -> Option<f64> {
        if let What::Kink(kink) = &self.what {
            return kink.place(doc);
        }
        let axis = Axis::of(doc)?;
        let at = |id: &str| {
            let weight = axis.drawn.iter().find(|(_, master)| master == id).map(|(v, _)| *v);
            weight.or_else(|| axis.of_layer(doc, layer(glyph, id)?))
        };
        Some((at(&self.layer)? + at(&self.against)?) / 2.0)
    }
}

/// A letter as it was looked at, and what is wrong with it.
type Seen = (Arc<Glyph>, Option<Rc<Fault>>);

/// The font's letters as far as they were looked at.
#[derive(Default)]
pub struct Faults {
    font: Option<Arc<Font>>,
    known: HashMap<Arc<str>, Seen>,
    waiting: VecDeque<Arc<str>>,
    rule: Option<Rule>,
    bad: Rc<Vec<Arc<str>>>,
    look: Rc<Vec<Arc<str>>>,
    /// The letter whose kink was last tried, the point, and how far the drawings would move.
    tried: Option<(Arc<Glyph>, [usize; 2], Option<f64>)>,
}

impl Faults {
    /// The letters that do not blend, in the order of the font.
    pub fn list(&self) -> Rc<Vec<Arc<str>>> {
        Rc::clone(&self.bad)
    }

    /// The letters that blend and may still turn between the drawings, in the order of the font.
    pub fn to_look(&self) -> Rc<Vec<Arc<str>>> {
        Rc::clone(&self.look)
    }

    /// Whether the letter blends all the same, for a fault [`Faults::of`] gave.
    pub fn blends(&self, fault: &Fault) -> bool {
        self.rule.as_ref().is_some_and(|rule| rule.blends(&fault.what))
    }

    pub fn of(&self, name: &str) -> Option<Rc<Fault>> {
        self.known.get(name).and_then(|(_, fault)| fault.clone())
    }

    /// How far the drawings of `name` move at most when the engine smooths the kink; `None` when it can't with a small
    /// change.
    pub fn smoothing(&mut self, cx: &mut PlaceCx<'_>, name: &str, kink: &Kink) -> Option<f64> {
        let glyph = Arc::clone(cx.view.doc.font.glyph(name)?);
        let point = [kink.shape, kink.node];
        if let Some((_, _, moved)) = self.tried.as_ref().filter(|(g, p, _)| Arc::ptr_eq(g, &glyph) && *p == point) {
            return *moved;
        }
        let reply = cx.query("interpolation.kinks", &json!({ "glyphs": [name], "repair": true })).ok();
        let kinks = reply.as_ref().and_then(|r| r.pointer("/glyphs/0/kinks")).and_then(Value::as_array);
        let is = |k: &&Value| k.get("shape") == Some(&json!(kink.shape)) && k.get("node") == Some(&json!(kink.node));
        let moved = kinks.and_then(|k| k.iter().find(is)).and_then(|k| k.pointer("/repair/moved")).and_then(Value::as_f64);
        self.tried = Some((glyph, point, moved));
        moved
    }

    /// The letters to repair that blend once their shapes and first points stand in one order and their paths run the
    /// same way.
    pub fn matchable(&self) -> Repaired {
        let mut out = Repaired::default();
        let locked = |name: &str| self.font.as_ref().and_then(|font| font.glyph(name)).is_some_and(|glyph| glyph.info.locked);
        for name in self.bad.iter().filter(|name| !locked(name)) {
            match self.of(name).as_deref().map(|fault| &fault.what) {
                Some(What::Mixed) => out.matchable.push(Arc::clone(name)),
                Some(What::Start { stops: true, node: Some(_), .. }) => out.opposite.push(Arc::clone(name)),
                _ => {}
            }
        }
        out
    }

    /// Whether every letter of `font` was looked at as it is there.
    pub fn settled(&self, font: &Arc<Font>) -> bool {
        self.waiting.is_empty() && self.font.as_ref().is_some_and(|seen| Arc::ptr_eq(seen, font))
    }

    /// Looks at some of the letters that changed, the held one first. `true` while letters wait.
    pub fn work(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        // A drag changes the font at every step; it is looked at when it ends.
        if cx.changing() {
            return false;
        }
        let font = Arc::clone(&cx.view.doc.font);
        self.sync(&font);
        if self.waiting.is_empty() {
            return false;
        }
        if let Some(at) = self.waiting.iter().position(|n| *n == cx.focus.glyph)
            && let Some(name) = self.waiting.remove(at)
        {
            self.waiting.push_front(name);
        }
        let mut names: Vec<Arc<str>> = Vec::new();
        let mut work = 0;
        while work < WORK {
            let Some(name) = self.waiting.pop_front() else { break };
            work += font.glyph(&name).map_or(1, |g| weight_of(g));
            names.push(name);
        }
        if self.rule.is_none() {
            self.rule = Some(Rule::read(cx));
        }
        let asked: Vec<&str> = names.iter().map(|n| &**n).collect();
        let Ok(reply) = cx.query("interpolation.checkCompatibility", &json!({ "glyphs": asked, "startPoints": true })) else {
            // The axes and drawings of this font make no blend at all; that is no fault of a letter.
            self.waiting.clear();
            return false;
        };
        let reports = reply.get("glyphs").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let mut clean: Vec<Arc<str>> = Vec::new();
        for name in names {
            let Some(glyph) = font.glyph(&name) else { continue };
            let report = reports.iter().find(|r| r.get("glyph").and_then(Value::as_str) == Some(&*name));
            let fault = report.and_then(|r| read(glyph, r, matchable(&reply, &name)));
            if fault.is_none() {
                clean.push(Arc::clone(&name));
            }
            self.known.insert(name, (Arc::clone(glyph), fault.map(Rc::new)));
        }
        let asked: Vec<&str> = clean.iter().map(|n| &**n).collect();
        let reply = cx.query("interpolation.kinks", &json!({ "glyphs": asked })).unwrap_or_default();
        for told in reply.get("glyphs").and_then(Value::as_array).into_iter().flatten() {
            let name = told.get("glyph").and_then(Value::as_str).unwrap_or_default();
            if let Some(fault) = kink(&font, told)
                && let Some(known) = self.known.get_mut(name)
            {
                known.1 = Some(Rc::new(fault));
            }
        }
        self.count(&font);
        !self.waiting.is_empty()
    }

    /// Puts the letters that changed since the last pass on the list.
    fn sync(&mut self, font: &Arc<Font>) {
        if self.font.as_ref().is_some_and(|f| Arc::ptr_eq(f, font)) {
            return;
        }
        let same =
            |f: &Arc<Font>| Arc::ptr_eq(&f.masters, &font.masters) && Arc::ptr_eq(&f.axes, &font.axes) && Arc::ptr_eq(&f.instances, &font.instances);
        if !self.font.as_ref().is_some_and(same) {
            self.known.clear();
            self.tried = None;
        }
        self.font = Some(Arc::clone(font));
        self.waiting.clear();
        let mut known = HashMap::new();
        if font.masters.len() > 1 && !font.axes.is_empty() {
            for glyph in font.glyphs.as_arcs() {
                let name: Arc<str> = glyph.name.as_str().into();
                match self.known.remove(&name) {
                    Some(old) if Arc::ptr_eq(&old.0, glyph) => {
                        known.insert(name, old);
                    }
                    _ => self.waiting.push_back(name),
                }
            }
        }
        self.known = known;
        self.count(font);
    }

    fn count(&mut self, font: &Font) {
        let (mut bad, mut look): (Vec<Arc<str>>, Vec<Arc<str>>) = (Vec::new(), Vec::new());
        for glyph in font.glyphs.as_arcs() {
            let Some((_, Some(fault))) = self.known.get(glyph.name.as_str()) else { continue };
            let list = if self.blends(fault) { &mut look } else { &mut bad };
            list.push(glyph.name.as_str().into());
        }
        if *self.bad != bad {
            self.bad = Rc::new(bad);
        }
        if *self.look != look {
            self.look = Rc::new(look);
        }
    }
}

/// The letter of `list` that stands after `held` in the font, else its first.
pub fn next(list: &[Arc<str>], font: &Font, held: &str) -> Option<Arc<str>> {
    let place = |name: &str| font.glyphs.as_arcs().iter().position(|g| g.name == name);
    let here = place(held);
    list.iter().find(|n| place(n) > here).or_else(|| list.first()).cloned()
}

/// What keeps the drawings of one letter from blending, one fault for each drawing that differs.
pub fn of_one(cx: &mut PlaceCx<'_>, glyph: &Arc<Glyph>) -> Vec<Fault> {
    let font = Arc::clone(&cx.view.doc.font);
    if font.masters.len() < 2 || font.axes.is_empty() {
        return Vec::new();
    }
    let Ok(reply) = cx.query("interpolation.checkCompatibility", &json!({ "glyphs": [glyph.name], "startPoints": true })) else {
        return Vec::new();
    };
    let rule = Rule::read(cx);
    let mixed = matchable(&reply, &glyph.name);
    let mut out: Vec<Fault> = Vec::new();
    for key in ["mismatches", "crossings", "starts", "opposite"] {
        let told = reply.pointer("/glyphs/0").and_then(|report| report.get(key)).and_then(Value::as_array);
        for one in told.into_iter().flatten().take(MAX_TOLD) {
            if let Some(fault) = read(glyph, &json!({ key: [one] }), mixed)
                && !rule.blends(&fault.what)
                && out.iter().all(|f| f.layer != fault.layer)
            {
                out.push(fault);
            }
        }
    }
    // The engine counts drawings with nothing in them as alike, and may name one of them for all.
    if let Some(fault) = out.iter().find(|f| f.what == What::Undrawn).cloned() {
        for master in font.masters.iter() {
            if let Some(more) = fault.at(glyph, Some(&master.id)).filter(|more| out.iter().all(|f| f.layer != more.layer)) {
                out.push(more);
            }
        }
    }
    out
}

/// How much there is to look at in a glyph.
fn weight_of(glyph: &Glyph) -> usize {
    let nodes = |s: &Shape| if let Shape::Path(p) = s { p.nodes.len() } else { 1 };
    glyph.layers.iter().map(|l| 8 + l.shapes.iter().map(nodes).sum::<usize>()).sum()
}

fn layer<'g>(glyph: &'g Glyph, id: &str) -> Option<&'g Layer> {
    glyph.layers.iter().find(|l| l.id == id)
}

/// The shapes the engine counts: all but images.
fn outline(layer: &Layer) -> impl Iterator<Item = &Shape> {
    layer.shapes.iter().filter(|s| !matches!(s, Shape::Image(_)))
}

/// Whether the engine's reply says that the letter blends once its drawings stand in one order.
fn matchable(reply: &Value, name: &str) -> bool {
    reply.get("matchable").and_then(Value::as_array).is_some_and(|names| names.iter().any(|n| n.as_str() == Some(name)))
}

/// A mismatch that another order can bring about.
fn of_order(mismatch: &Value) -> bool {
    let kind = mismatch.get("kind").and_then(Value::as_str);
    matches!(kind, Some("nodeCount" | "segmentType" | "shapeKind" | "componentGlyph"))
}

/// The first fault in the engine's report on a letter; of one that is `matchable` the first that this repairs.
fn read(glyph: &Glyph, report: &Value, matchable: bool) -> Option<Fault> {
    let first = |key: &str| report.get(key).and_then(Value::as_array).and_then(|a| a.first());
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let count = |v: &Value, key: &str| v.get(key).and_then(Value::as_u64);
    let index = |v: &Value, key: &str| count(v, key).and_then(|n| usize::try_from(n).ok());
    let told = report.get("mismatches").and_then(Value::as_array);
    let mixed = told.filter(|_| matchable).and_then(|told| told.iter().find(|m| of_order(m)));
    if let Some(m) = mixed.or_else(|| first("mismatches")) {
        let (mut against, mut id) = (text(m, "layerA"), text(m, "layerB"));
        let shapes = (text(m, "kind") == "shapeCount").then(|| (count(m, "b").unwrap_or_default(), count(m, "a").unwrap_or_default()));
        // Between a drawing and one with nothing in it the fault is the empty one's, however many of those there are.
        if let Some((own, 0)) = shapes
            && own > 0
        {
            std::mem::swap(&mut against, &mut id);
        }
        let at = index(m, "shape").and_then(|shape| {
            let Shape::Path(path) = outline(layer(glyph, &id)?).nth(shape)? else { return None };
            let node = path.nodes.get(index(m, "node").unwrap_or(0))?;
            Some((node.x, node.y))
        });
        let what = match text(m, "kind").as_str() {
            "shapeCount" => match shapes.unwrap_or_default() {
                (0, _) | (_, 0) => What::Undrawn,
                (own, others) => What::Shapes(own, others),
            },
            _ if mixed.is_some() => What::Mixed,
            "nodeCount" | "segmentType" => What::Points,
            "shapeKind" | "componentGlyph" => What::Parts,
            "anchorName" => What::Anchors(Some(text(m, "name"))),
            "anchorCount" => What::Anchors(None),
            _ => What::Said(text(m, "message")),
        };
        return Some(Fault { what, layer: id, against, at });
    }
    // Where a path starts, for its place on the canvas.
    let begins = |path: &Shape| if let Shape::Path(path) = path { path.nodes.first().map(|n| (n.x, n.y)) } else { None };
    let starts = report.get("starts").and_then(Value::as_array);
    let stops = |s: &Value| s.get("stops").and_then(Value::as_bool).unwrap_or_default();
    let stopping = starts.and_then(|starts| starts.iter().find(|s| stops(s)));
    // A path no start is told for, such as one of an alternate drawing, turns inside out all the same.
    if stopping.is_none()
        && let Some(m) = first("opposite")
    {
        let id = text(m, "layerB");
        let at = index(m, "shape").and_then(|shape| begins(outline(layer(glyph, &id)?).nth(shape)?));
        return Some(Fault { what: What::Said(text(m, "message")), layer: id, against: text(m, "layerA"), at });
    }
    let Some(c) = first("crossings").filter(|_| stopping.is_none()) else {
        let s = stopping.or_else(|| first("starts"))?;
        let (id, shape) = (text(s, "layerB"), index(s, "shape")?);
        let at = layer(glyph, &id).and_then(|l| l.shapes.get(shape)).and_then(begins);
        let reverse = s.get("reverse").and_then(Value::as_bool).unwrap_or_default();
        let what = What::Start { shape, reverse, node: index(s, "node"), stops: stops(s) };
        return Some(Fault { what, layer: id, against: text(s, "layerA"), at });
    };
    let order: Vec<usize> = c.get("order")?.as_array()?.iter().filter_map(|v| v.as_u64().and_then(|n| usize::try_from(n).ok())).collect();
    let id = text(c, "layerB");
    let at = index(c, "shapeB").and_then(|shape| outline(layer(glyph, &id)?).nth(shape)).and_then(begins);
    Some(Fault { what: What::Order(order), layer: id, against: text(c, "layerA"), at })
}

/// The worst of the kinks the engine tells of one letter.
fn kink(font: &Font, told: &Value) -> Option<Fault> {
    let number = |k: &Value, key: &str| k.get(key).and_then(Value::as_f64);
    let index = |k: &Value, key: &str| k.get(key).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok());
    let turn = |k: &Value| number(k, "angle").unwrap_or_default();
    let worst = told.get("kinks")?.as_array()?.iter().max_by(|a, b| turn(a).total_cmp(&turn(b)))?;
    let layer = |i: usize| worst.get("layers").and_then(|l| l.get(i)).and_then(Value::as_str).map(str::to_string);
    let place = worst.get("location")?;
    let location = font.axes.iter().map(|a| number(place, &a.tag)).collect::<Option<Vec<f64>>>()?;
    let kink = Kink { shape: index(worst, "shape")?, node: index(worst, "node")?, angle: turn(worst), location, between: (layer(0)?, layer(1)?) };
    Some(Fault { what: What::Kink(kink), layer: String::new(), against: String::new(), at: number(worst, "x").zip(number(worst, "y")) })
}
