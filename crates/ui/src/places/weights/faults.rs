//! Letters whose drawings do not blend, and letters that blend and may still turn between them: found a few at a time
//! while the place shows, with what is wrong and what puts it right.
//!
//! The engine says why the drawings don't match, which one is at fault and what repairs it (`causes` in the reply of
//! `interpolation.checkCompatibility`), and which point is smooth in the drawings and breaks between them. [`Rule`] parts
//! the letters to repair from those to look at, as the panel Checks does, where the engine does not say it.

use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::interp::instance::is_drawn;
use glyphcraft_model::{Font, Glyph, Layer, Path, Shape};
use serde_json::{Value, json};

use super::axis::Axis;
use super::edit::{batch, step};
use super::pane::Telling;
use crate::places::PlaceCx;
use crate::places::edit::checks::blending;
use crate::places::edit::checks::found::{Grade, Writing};
use crate::places::shared::doc::Doc;
use crate::places::shared::missing::{Cause, Kind, cause_of};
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
    /// As many points, of other kinds.
    Types,
    /// Other numbers of shapes: in this drawing, and in the others.
    Shapes(u64, u64),
    /// Built of other letters, or drawn here and built there.
    Parts,
    /// The same shapes in another order.
    Order,
    /// A path runs the other way.
    Direction,
    /// A path begins at another point.
    Start,
    /// An anchor only some drawings have, or another number of anchors.
    Anchors(Option<String>),
    /// A point that is smooth in the drawings and breaks between them.
    Kink(Kink),
    /// The drawings match, and this one has a flaw that the others do not have.
    Broken(Flaw),
    /// What the engine says, for the rest.
    Said(String),
}

/// What is wrong with a drawing that matches the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flaw {
    /// A path crosses itself.
    Crosses,
    /// A path has hardly any room left inside.
    Closed,
    /// A handle points back into its curve.
    Handle,
}

impl What {
    /// The check of the engine that finds it; `None` for what no check has a name for.
    fn check(&self) -> Option<&'static str> {
        Some(match self {
            What::Points => "check.variations.nodeCount",
            What::Undrawn | What::Shapes(..) => "check.variations.pathCount",
            What::Parts => "check.variations.componentMismatch",
            What::Types => "check.variations.nodeTypeMismatch",
            What::Order => "check.variations.contourOrder",
            What::Start | What::Direction => "check.variations.wrongStartPoint",
            What::Anchors(_) => "check.variations.anchorMismatch",
            What::Kink(_) => "check.variations.kink",
            What::Broken(_) | What::Said(_) => return None,
        })
    }
}

/// The rule by which the panel Checks counts a fault or keeps it as a detail, for what stands between two drawings.
#[derive(Clone, Debug, Default, PartialEq)]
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
        let Some(check) = what.check() else { return false };
        let severity = self.0.get(check).copied().unwrap_or(Severity::Fail);
        // How the files are written is no matter of these checks.
        Grade::of(check, severity == Severity::Fail, Writing::default()) == Grade::Detail
    }
}

impl Rule {
    /// [`Rule::blends`] for a fault, of which the engine may have said it.
    fn blend(&self, fault: &Fault) -> bool {
        fault.stops.map_or_else(|| self.blends(&fault.what), |stops| !stops)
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
    /// No more drawings are like the other one than like this one, so either may be the wrong one.
    pub either: bool,
    /// The path it is about: its place among the shapes of the drawing that differs.
    pub shape: Option<usize>,
    /// The place of the fault in the drawing that differs.
    pub at: Option<(f64, f64)>,
    /// Whether it keeps the drawings from blending, where the engine says so.
    stops: Option<bool>,
    /// The commands that put it right with the points it has; none when somebody has to draw.
    steps: Vec<Value>,
    /// One order for the shapes and first points of all drawings puts the letter right.
    matchable: bool,
    /// The styles that can be calculated and come out distorted by it.
    pub breaks: Vec<String>,
    /// The cause as every place of the window says it, where the engine names one.
    pub cause: Option<Cause>,
}

impl Fault {
    /// Whether the drawing has to begin again from the others ([`super::again`]): nothing it holds puts it right.
    pub fn begins_again(&self) -> bool {
        let drawn_anew = matches!(self.what, What::Undrawn | What::Points | What::Types | What::Shapes(..) | What::Parts | What::Broken(_));
        drawn_anew && !self.layer.is_empty() && self.steps.is_empty()
    }

    /// The drawings blend, and something comes out wrong all the same: a style, or the drawing itself.
    pub fn distorts(&self) -> bool {
        !self.breaks.is_empty() || matches!(self.what, What::Broken(_))
    }

    /// The drawing that has a flaw of its own, whatever lies between the drawings.
    pub fn flawed(&self) -> Option<&str> {
        matches!(self.what, What::Broken(_)).then_some(self.layer.as_str())
    }

    /// The fault as the drawing `held` of `glyph` has it, where that one is not drawn either: the engine names one of them.
    pub fn at(&self, glyph: &Glyph, held: Option<&str>) -> Option<Fault> {
        let own = held.and_then(|id| glyph.layer(id)).filter(|l| self.what == What::Undrawn && l.id != self.layer && !is_drawn(l))?;
        // The sentence of the cause names the other drawing.
        Some(Fault { layer: own.id.clone(), cause: None, ..self.clone() })
    }

    /// One order for the shapes and first points of all drawings puts the letter right.
    pub fn is_matchable(&self) -> bool {
        self.matchable
    }

    /// The path it is about.
    pub fn path<'g>(&self, glyph: &'g Glyph) -> Option<&'g Path> {
        match layer(glyph, &self.layer)?.shapes.get(self.shape?)? {
            Shape::Path(path) => Some(path),
            _ => None,
        }
    }

    /// What the repair is called, in a menu and as an undo step.
    pub fn label(&self, words: &Telling) -> String {
        let named = self.cause.as_ref().filter(|_| !self.steps.is_empty()).and_then(|cause| words.missing.repair_of(&words.parts, cause));
        named.unwrap_or_else(|| {
            let own = if self.steps.is_empty() { &words.own.repair_again } else { &words.own.repair_order };
            own.as_str().to_string()
        })
    }

    /// Puts it right with the points it has, in one undo step.
    pub fn repair(&self, words: &Telling) -> Option<CommandRef> {
        (!self.steps.is_empty()).then(|| batch(&self.label(words), self.steps.clone()))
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
    /// With the font and the settings it was read for, either of which holds severities of its own.
    rule: Option<((u64, u64, u64), Rule)>,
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

    /// The letters that blend and are worth a look, in the order of the font: first those that come out distorted, then those
    /// that may turn between the drawings.
    pub fn to_look(&self) -> Rc<Vec<Arc<str>>> {
        Rc::clone(&self.look)
    }

    /// Whether the letter blends all the same, for a fault [`Faults::of`] gave.
    pub fn blends(&self, fault: &Fault) -> bool {
        self.rule.as_ref().is_some_and(|(_, rule)| rule.blend(fault))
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

    /// The letters to repair that blend once their shapes and first points stand in one order.
    pub fn matchable(&self) -> Vec<Arc<str>> {
        let mixed = |name: &&Arc<str>| self.of(name).is_some_and(|fault| fault.matchable);
        self.bad.iter().filter(mixed).cloned().collect()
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
        let doc = Rc::clone(&cx.view.doc);
        let font = Arc::clone(&doc.font);
        self.sync(&font);
        let of = (doc.id, doc.revision, cx.app.session.settings().revision());
        if self.rule.as_ref().is_none_or(|(at, _)| *at != of) {
            let rule = Rule::read(cx);
            let other = self.rule.as_ref().is_some_and(|(_, old)| *old != rule);
            self.rule = Some((of, rule));
            if other {
                self.count(&font);
            }
        }
        if self.waiting.is_empty() {
            return false;
        }
        if let Some(at) = self.waiting.iter().position(|n| *n == cx.glyph)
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
            let fault = report.and_then(|r| read(&doc, glyph, r, matchable(&reply, &name)));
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
        type Names = Vec<Arc<str>>;
        let (mut bad, mut look, mut turns): (Names, Names, Names) = Default::default();
        for glyph in font.glyphs.as_arcs() {
            let Some((_, Some(fault))) = self.known.get(glyph.name.as_str()) else { continue };
            let list = if !self.blends(fault) {
                &mut bad
            } else if fault.distorts() {
                &mut look
            } else {
                &mut turns
            };
            list.push(glyph.name.as_str().into());
        }
        look.append(&mut turns);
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
    let doc = Rc::clone(&cx.view.doc);
    let font = &doc.font;
    if font.masters.len() < 2 || font.axes.is_empty() {
        return Vec::new();
    }
    let Ok(reply) = cx.query("interpolation.checkCompatibility", &json!({ "glyphs": [glyph.name], "startPoints": true })) else {
        return Vec::new();
    };
    let rule = Rule::read(cx);
    let mixed = matchable(&reply, &glyph.name);
    let report = reply.pointer("/glyphs/0");
    let told = |key: &str| report.and_then(|report| report.get(key)).and_then(Value::as_array).into_iter().flatten().take(MAX_TOLD);
    let causes = told("causes").filter_map(|cause| of_cause(&doc, glyph, cause, report?, mixed));
    let mut out: Vec<Fault> = causes.filter(|fault| !rule.blend(fault)).collect();
    // The causes are those of the masters; drawings that take their place at some weights are compared among themselves.
    for key in ["mismatches", "crossings"] {
        for one in told(key) {
            if let Some(fault) = read(&doc, glyph, &json!({ key: [one] }), mixed)
                && !rule.blend(&fault)
                && out.iter().all(|f| f.layer != fault.layer && f.layer != fault.against)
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
pub(super) fn outline(layer: &Layer) -> impl Iterator<Item = &Shape> {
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

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn index(v: &Value, key: &str) -> Option<usize> {
    v.get(key).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok())
}

/// Where a path starts, for its place on the canvas.
fn begins(shape: &Shape) -> Option<(f64, f64)> {
    if let Shape::Path(path) = shape { path.nodes.get(path.start()).map(|n| (n.x, n.y)) } else { None }
}

/// The place of the mismatch `m` in the drawing `id`.
fn place_of(glyph: &Glyph, m: &Value, id: &str) -> Option<(f64, f64)> {
    let shape = index(m, "shape")?;
    let Shape::Path(path) = outline(layer(glyph, id)?).nth(shape)? else { return None };
    // `node` counts in the path of `layerA`.
    let there = index(m, "node").and_then(|node| match outline(layer(glyph, &text(m, "layerA"))?).nth(shape)? {
        Shape::Path(own) => own.counterpart(node, path),
        _ => None,
    });
    path.nodes.get(there.unwrap_or_else(|| path.start())).map(|n| (n.x, n.y))
}

/// A cause of the engine's report on a letter, of which it says as well whether the letter is `matchable`.
fn of_cause(doc: &Doc, glyph: &Glyph, cause: &Value, report: &Value, matchable: bool) -> Option<Fault> {
    let (id, against) = (text(cause, "layer"), text(cause, "against"));
    let count = |key: &str| cause.get(key).and_then(Value::as_u64).unwrap_or_default();
    let name = || cause.get("name").and_then(Value::as_str).map(str::to_string);
    let what = match cause.get("cause").and_then(Value::as_str)? {
        "empty" => What::Undrawn,
        "kinds" | "components" => What::Parts,
        "paths" => What::Shapes(count("count"), count("others")),
        "order" => What::Order,
        "nodes" => What::Points,
        "types" => What::Types,
        "direction" => What::Direction,
        "start" => What::Start,
        "anchors" => What::Anchors(name()),
        "broken" => What::Broken(match cause.get("how").and_then(Value::as_str) {
            Some("closed") => Flaw::Closed,
            Some("handle") => Flaw::Handle,
            _ => Flaw::Crosses,
        }),
        _ => What::Said(text(cause, "message")),
    };
    let shape = index(cause, "shape");
    let is = |m: &&Value| [text(m, "layerA"), text(m, "layerB")].contains(&id) && index(m, "shape") == shape;
    let exact = report.get("mismatches").and_then(Value::as_array).and_then(|told| told.iter().find(is));
    let exact = exact.filter(|_| matches!(what, What::Points | What::Types)).and_then(|m| place_of(glyph, m, &id));
    // A flaw lies somewhere on the path, not where that begins.
    let start = || begins(layer(glyph, &id)?.shapes.get(shape?)?).filter(|_| !matches!(what, What::Broken(_)));
    let at = exact.or_else(start);
    // Nobody says here which of two drawings was changed last.
    let told = cause_of(doc, glyph, cause, |_, _| None).filter(|told| told.kind != Kind::Other);
    // An empty drawing begins as the others blend there, which is more than a copy of one of them.
    let steps = told.as_ref().filter(|_| what != What::Undrawn).map(|told| told.repair.clone()).unwrap_or_default();
    let styles = cause.get("breaks").and_then(Value::as_array).into_iter().flatten();
    let breaks = styles.take(MAX_TOLD).map(|style| text(style, "name")).collect();
    // Anchors keep nothing from being calculated, and are missing in what is.
    let stops = cause.get("stops").and_then(Value::as_bool).filter(|_| !matches!(what, What::Anchors(_)));
    let matchable = matchable && stops == Some(true) && !steps.is_empty();
    let either = cause.get("majority") == Some(&Value::Bool(false));
    Some(Fault { what, layer: id, against, either, shape, at, stops, steps, matchable, breaks, cause: told })
}

/// The first fault in the engine's report on a letter that is `matchable` or not: the first cause, else what it says of
/// drawings that are not compared for their cause.
fn read(doc: &Doc, glyph: &Glyph, report: &Value, matchable: bool) -> Option<Fault> {
    let first = |key: &str| report.get(key).and_then(Value::as_array).and_then(|a| a.first());
    if let Some(cause) = first("causes") {
        return of_cause(doc, glyph, cause, report, matchable);
    }
    let count = |v: &Value, key: &str| v.get(key).and_then(Value::as_u64);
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
        let at = place_of(glyph, m, &id);
        let what = match text(m, "kind").as_str() {
            "shapeCount" => match shapes.unwrap_or_default() {
                (0, _) | (_, 0) => What::Undrawn,
                (own, others) => What::Shapes(own, others),
            },
            _ if mixed.is_some() => What::Order,
            "nodeCount" => What::Points,
            "segmentType" => What::Types,
            "shapeKind" | "componentGlyph" => What::Parts,
            "anchorName" => What::Anchors(Some(text(m, "name"))),
            "anchorCount" => What::Anchors(None),
            _ => What::Said(text(m, "message")),
        };
        // All drawings of the letter at once, as the button for several letters does it.
        let steps = mixed.map(|_| step("audit.fix", blending::call([&Arc::<str>::from(glyph.name.as_str())]))).into_iter().collect();
        let stops = mixed.map(|_| true);
        let matchable = mixed.is_some();
        return Some(Fault { what, layer: id, against, either: true, shape: None, at, stops, steps, matchable, breaks: Vec::new(), cause: None });
    }
    let c = first("crossings")?;
    let id = text(c, "layerB");
    let shape = index(c, "shapeB");
    let at = shape.and_then(|shape| outline(layer(glyph, &id)?).nth(shape)).and_then(begins);
    let order = json!({ "glyph": glyph.name, "layer": id, "order": c.get("order")?, "matchLayers": false });
    let steps = vec![step("glyph.setShapeOrder", order)];
    let (what, against) = (What::Order, text(c, "layerA"));
    Some(Fault { what, layer: id, against, either: false, shape: None, at, stops: None, steps, matchable: false, breaks: Vec::new(), cause: None })
}

/// The worst of the kinks the engine tells of one letter.
fn kink(font: &Font, told: &Value) -> Option<Fault> {
    let number = |k: &Value, key: &str| k.get(key).and_then(Value::as_f64);
    let turn = |k: &Value| number(k, "angle").unwrap_or_default();
    let worst = told.get("kinks")?.as_array()?.iter().max_by(|a, b| turn(a).total_cmp(&turn(b)))?;
    let layer = |i: usize| worst.get("layers").and_then(|l| l.get(i)).and_then(Value::as_str).map(str::to_string);
    let place = worst.get("location")?;
    let location = font.axes.iter().map(|a| number(place, &a.tag)).collect::<Option<Vec<f64>>>()?;
    let kink = Kink { shape: index(worst, "shape")?, node: index(worst, "node")?, angle: turn(worst), location, between: (layer(0)?, layer(1)?) };
    let at = number(worst, "x").zip(number(worst, "y"));
    let (what, layer, against) = (What::Kink(kink), String::new(), String::new());
    let (steps, breaks) = (Vec::new(), Vec::new());
    Some(Fault { what, layer, against, either: false, shape: None, at, stops: None, steps, matchable: false, breaks, cause: None })
}
