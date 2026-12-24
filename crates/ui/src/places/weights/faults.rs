//! Letters whose drawings do not blend: found a few at a time while the place shows, with what is wrong and what puts
//! it right.
//!
//! The engine says which drawings cannot blend and where shapes stand in another order. A path that begins at another
//! point blends without a complaint and comes out crumpled, so its start is compared here. A letter without any of these
//! may still have a point that is smooth in the drawings and breaks between them; the engine finds those too.

use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_model::{Font, Glyph, Layer, Path, Shape};
use serde_json::{Value, json};

use super::axis::Axis;
use crate::places::PlaceCx;
use crate::places::shared::doc::Doc;

/// How many nodes are looked at in one pass.
const WORK: usize = 12_000;
/// Longest path whose start is compared.
const MAX_NODES: usize = 300;
/// Most differences read of one letter.
const MAX_TOLD: usize = 200;
/// Most letters put right in one step.
const MAX_AT_ONCE: usize = 500;
/// Two paths are alike as they stand when their points lie this near on average: squared, in parts of the letter's box.
const NEAR: f64 = 0.004;
/// Another start is the right one when it brings the points nearer than this part of what they are now.
const BETTER: f64 = 0.35;

/// What is wrong.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// Other numbers of points.
    Points,
    /// Other numbers of shapes: in this drawing, and in the others.
    Shapes(u64, u64),
    /// Built of other letters, or drawn here and built there.
    Parts,
    /// The same shapes in another order, or beginning elsewhere, so that they do not even match in number.
    Mixed,
    /// The same shapes in another order: the order that fits.
    Order(Vec<usize>),
    /// A path begins at another point: the shape, and the node it should begin at.
    Start(usize, usize),
    /// An anchor only some drawings have, or another number of anchors.
    Anchors(Option<String>),
    /// A point that is smooth in the drawings and breaks between them.
    Kink(Kink),
    /// What the engine says, for the rest.
    Said(String),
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
    /// Whether it can be put right without anybody looking: nothing is drawn anew.
    pub fn safe(&self) -> bool {
        matches!(self.what, What::Order(_) | What::Start(..) | What::Mixed)
    }

    /// The step that puts it right.
    fn step(&self, glyph: &str) -> Option<(&'static str, Value)> {
        match &self.what {
            What::Order(order) => Some(("glyph.setShapeOrder", json!({ "glyph": glyph, "layer": self.layer, "order": order }))),
            What::Start(shape, node) => Some(("path.makeNodeFirst", json!({ "glyph": glyph, "layer": self.layer, "point": [shape, node] }))),
            What::Mixed => Some(("glyph.matchMasters", json!({ "glyph": glyph, "reference": self.against }))),
            What::Points | What::Shapes(..) | What::Parts if !self.layer.is_empty() => {
                Some(("layers.reInterpolate", json!({ "glyph": glyph, "layer": self.layer })))
            }
            _ => None,
        }
    }

    pub fn repair(&self, glyph: &str) -> Option<CommandRef> {
        self.step(glyph).map(|(id, params)| CommandRef::with_params(id, params))
    }
}

/// The font's letters as far as they were looked at.
#[derive(Default)]
pub struct Faults {
    font: Option<Arc<Font>>,
    known: HashMap<Arc<str>, (Arc<Glyph>, Option<Rc<Fault>>)>,
    waiting: VecDeque<Arc<str>>,
    bad: Rc<Vec<Arc<str>>>,
    /// The letter whose kink was last tried, the point, and how far the drawings would move.
    tried: Option<(Arc<Glyph>, [usize; 2], Option<f64>)>,
}

impl Faults {
    /// The letters that do not blend, in the order of the font.
    pub fn list(&self) -> Rc<Vec<Arc<str>>> {
        Rc::clone(&self.bad)
    }

    pub fn of(&self, name: &str) -> Option<Rc<Fault>> {
        self.known.get(name).and_then(|(_, fault)| fault.clone())
    }

    /// The letter after `held` that does not blend.
    pub fn next(&self, font: &Font, held: &str) -> Option<Arc<str>> {
        let place = |name: &str| font.glyphs.as_arcs().iter().position(|g| g.name == name);
        let here = place(held);
        self.bad.iter().find(|n| place(n) > here).or_else(|| self.bad.first()).cloned()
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

    /// The step that puts right every letter where nothing has to be drawn anew, with their number.
    pub fn repair_all(&self, label: &str) -> Option<(CommandRef, usize)> {
        let steps: Vec<Value> = self
            .bad
            .iter()
            .filter_map(|name| {
                let fault = self.of(name).filter(|f| f.safe())?;
                let (command, params) = fault.step(name)?;
                Some(json!({ "command": command, "params": params }))
            })
            .take(MAX_AT_ONCE)
            .collect();
        let count = steps.len();
        (count > 0).then(|| (CommandRef::with_params("command.batch", json!({ "label": label, "steps": steps })), count))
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
        let asked: Vec<&str> = names.iter().map(|n| &**n).collect();
        let Ok(reply) = cx.query("interpolation.checkCompatibility", &json!({ "glyphs": asked })) else {
            // The axes and drawings of this font make no blend at all; that is no fault of a letter.
            self.waiting.clear();
            return false;
        };
        let reports = reply.get("glyphs").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let mut clean: Vec<Arc<str>> = Vec::new();
        for name in names {
            let Some(glyph) = font.glyph(&name) else { continue };
            let report = reports.iter().find(|r| r.get("glyph").and_then(Value::as_str) == Some(&*name));
            let fault = report.and_then(|r| read(glyph, r)).or_else(|| start(&font, glyph));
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
        let bad = |g: &&Arc<Glyph>| self.known.get(g.name.as_str()).is_some_and(|(_, fault)| fault.is_some());
        let list: Vec<Arc<str>> = font.glyphs.as_arcs().iter().filter(bad).map(|g| g.name.as_str().into()).collect();
        if *self.bad != list {
            self.bad = Rc::new(list);
        }
    }
}

/// What is wrong with the drawings of one letter, one fault for each drawing that differs, without the points that break
/// between them.
pub fn of_one(cx: &mut PlaceCx<'_>, glyph: &Arc<Glyph>) -> Vec<Fault> {
    let font = Arc::clone(&cx.view.doc.font);
    if font.masters.len() < 2 || font.axes.is_empty() {
        return Vec::new();
    }
    let Ok(reply) = cx.query("interpolation.checkCompatibility", &json!({ "glyphs": [glyph.name] })) else { return Vec::new() };
    let mut out: Vec<Fault> = Vec::new();
    for key in ["mismatches", "crossings"] {
        let told = reply.pointer("/glyphs/0").and_then(|report| report.get(key)).and_then(Value::as_array);
        for one in told.into_iter().flatten().take(MAX_TOLD) {
            if let Some(fault) = read(glyph, &json!({ key: [one] }))
                && out.iter().all(|f| f.layer != fault.layer)
            {
                out.push(fault);
            }
        }
    }
    if out.is_empty() {
        out.extend(start(&font, glyph));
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

/// The first fault in the engine's report on a letter.
fn read(glyph: &Glyph, report: &Value) -> Option<Fault> {
    let first = |key: &str| report.get(key).and_then(Value::as_array).and_then(|a| a.first());
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let count = |v: &Value, key: &str| v.get(key).and_then(Value::as_u64);
    let index = |v: &Value, key: &str| count(v, key).and_then(|n| usize::try_from(n).ok());
    if let Some(m) = first("mismatches") {
        let (against, id) = (text(m, "layerA"), text(m, "layerB"));
        let at = index(m, "shape").and_then(|shape| {
            let Shape::Path(path) = outline(layer(glyph, &id)?).nth(shape)? else { return None };
            let node = path.nodes.get(index(m, "node").unwrap_or(0))?;
            Some((node.x, node.y))
        });
        let mixed = || match (layer(glyph, &against), layer(glyph, &id)) {
            (Some(a), Some(b)) => kinds(a) == kinds(b),
            _ => false,
        };
        let what = match text(m, "kind").as_str() {
            "shapeCount" => What::Shapes(count(m, "b").unwrap_or_default(), count(m, "a").unwrap_or_default()),
            "nodeCount" | "segmentType" | "shapeKind" | "componentGlyph" if mixed() => What::Mixed,
            "nodeCount" | "segmentType" => What::Points,
            "shapeKind" | "componentGlyph" => What::Parts,
            "anchorName" => What::Anchors(Some(text(m, "name"))),
            "anchorCount" => What::Anchors(None),
            _ => What::Said(text(m, "message")),
        };
        return Some(Fault { what, layer: id, against, at });
    }
    let c = first("crossings")?;
    let order: Vec<usize> = c.get("order")?.as_array()?.iter().filter_map(|v| v.as_u64().and_then(|n| usize::try_from(n).ok())).collect();
    let id = text(c, "layerB");
    let at = index(c, "shapeB").and_then(|shape| {
        let Shape::Path(path) = outline(layer(glyph, &id)?).nth(shape)? else { return None };
        path.nodes.first().map(|n| (n.x, n.y))
    });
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

/// What a layer is made of, whatever the order.
fn kinds(layer: &Layer) -> Vec<String> {
    let mut out: Vec<String> = outline(layer)
        .map(|shape| match shape {
            Shape::Path(p) => {
                let on = p.nodes.iter().filter(|n| n.on_curve()).count();
                let lines = p.nodes.iter().filter(|n| n.kind == glyphcraft_model::NodeKind::Line).count();
                format!("{} {} {on} {lines}", p.closed, p.nodes.len())
            }
            Shape::Component(c) => format!("part {}", c.glyph),
            _ => String::new(),
        })
        .collect();
    out.sort();
    out
}

/// A path that begins at another point in one drawing than in the others.
fn start(font: &Font, glyph: &Glyph) -> Option<Fault> {
    let layers: Vec<&Layer> = font.masters.iter().filter_map(|m| glyph.layer(&m.id)).collect();
    let against = |i: usize| -> Vec<Fault> {
        let Some(base) = layers.get(i) else { return Vec::new() };
        layers.iter().filter(|l| l.id != base.id).filter_map(|l| other_start(base, l)).collect()
    };
    let mut found = against(0);
    // When most differ from the first drawing, the first one is the odd one.
    if layers.len() > 2 && found.len() * 2 >= layers.len() {
        let second = against(1);
        if second.len() < found.len() {
            found = second;
        }
    }
    found.into_iter().next()
}

/// The points of a layer as parts of the box around them.
struct Frame {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Frame {
    fn of(layer: &Layer) -> Option<Frame> {
        let nodes = || layer.shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(&p.nodes) } else { None }).flatten();
        let first = nodes().next()?;
        let all = nodes().fold((first.x, first.y, first.x, first.y), |b, n| (b.0.min(n.x), b.1.min(n.y), b.2.max(n.x), b.3.max(n.y)));
        let frame = Frame { x: all.0, y: all.1, w: (all.2 - all.0).max(1.0), h: (all.3 - all.1).max(1.0) };
        [frame.x, frame.y, frame.w, frame.h].iter().all(|v| v.is_finite()).then_some(frame)
    }

    fn points(&self, path: &Path) -> Vec<(f64, f64)> {
        path.nodes.iter().map(|n| ((n.x - self.x) / self.w, (n.y - self.y) / self.h)).collect()
    }
}

/// The first path of `layer` that lies much nearer to its counterpart in `base` when it begins at another node.
fn other_start(base: &Layer, layer: &Layer) -> Option<Fault> {
    if base.shapes.len() != layer.shapes.len() {
        return None;
    }
    let (of_base, of_layer) = (Frame::of(base)?, Frame::of(layer)?);
    for (shape, pair) in base.shapes.iter().zip(&layer.shapes).enumerate() {
        let (Shape::Path(a), Shape::Path(b)) = pair else { continue };
        let count = a.nodes.len();
        if !(a.closed && b.closed) || count != b.nodes.len() || !(3..=MAX_NODES).contains(&count) {
            continue;
        }
        let (pa, pb) = (of_base.points(a), of_layer.points(b));
        let cost = |by: usize| -> f64 {
            let turned = pb.iter().cycle().skip(by);
            pa.iter().zip(turned).map(|(p, q)| (p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sum::<f64>() / count as f64
        };
        let now = cost(0);
        if now.is_nan() || now <= NEAR {
            continue;
        }
        let fits = |by: usize| a.nodes.iter().zip(b.nodes.iter().cycle().skip(by)).all(|(p, q)| p.kind == q.kind);
        let starts = b.nodes.iter().enumerate().skip(1).filter(|(_, n)| n.on_curve()).map(|(i, _)| i);
        let best = starts.filter(|i| fits(*i)).map(|i| (cost(i), i)).min_by(|x, y| x.0.total_cmp(&y.0));
        if let Some((there, node)) = best
            && there < now * BETTER
        {
            let at = b.nodes.first().map(|n| (n.x, n.y));
            return Some(Fault { what: What::Start(shape, node), layer: layer.id.clone(), against: base.id.clone(), at });
        }
    }
    None
}
