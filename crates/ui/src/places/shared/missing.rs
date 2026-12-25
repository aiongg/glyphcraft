//! What a glyph whose masters don't match lacks: the styles that can't be calculated, the first cause, the master it is
//! said of, and what puts it right.
//!
//! The engine says which styles have no picture (`glyphcraft_interp::missing`) and why (`causes` of
//! `interpolation.checkCompatibility`). Here one master is chosen to be named ([`Cause::layer`]): the one that differs
//! from most of the others; without a majority the one that was changed last; and if nobody changed one, both.
//!
//! Weights between can be calculated and be broken all the same, where a path begins at another node, runs the other
//! way or stands in another order in a master: they are distorted ([`Told::distorts`]). Anchors that only one master
//! has are no cause here. A glyph that matches and lacks styles all the same is made of one that doesn't: then
//! [`Told::about`] is that one.
//!
//! [`Watch`] looks at the glyph in hand when it, a glyph it is made of or the masters changed, and not while something is
//! dragged or a path is open. What it found last can be read anywhere in the window with [`of`].

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use egui::{Context, Id};
use glyphcraft_engine::components::align;
use glyphcraft_engine::interp::Designspace;
use glyphcraft_engine::interp::instance::is_drawn;
use glyphcraft_engine::interp::labels::layer_title;
use glyphcraft_engine::interp::missing;
use glyphcraft_engine::interp_cache::SessionInterpExt as _;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, Layer, NodeKind, Path, Shape};
use serde_json::{Value, json};

use super::doc::Doc;
use super::part_names::{Outline, Part};
use super::store::Parts;
use crate::places::PlaceCx;

/// Most glyphs whose last changed master is remembered.
const MAX_CHANGED: usize = 4_000;
/// Most glyphs one is made of that are looked at for a path that begins elsewhere or runs the other way.
const MAX_PARTS: usize = 16;
/// The tools whose picks stay between two gestures: nothing is being drawn with them.
const PICKS: [&str; 3] = [glyphcraft_tools::hoi::ID, "thickness", "measurement"];

/// What keeps the masters from matching, in the order in which it is said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A smart part has no drawings for its properties in a master.
    Smart,
    Empty,
    /// Paths here, components there.
    Kinds,
    Components,
    Paths,
    Order,
    Nodes,
    /// One segment is a line in the named drawing and a curve in the other, or the other way round.
    Line,
    Curve,
    /// As many nodes, some of another kind.
    Types,
    Direction,
    Start,
    Other,
}

impl Kind {
    /// The kind the engine calls `name`; `None` for anchors, which keep no weight from being calculated.
    fn of(name: &str) -> Option<Kind> {
        Some(match name {
            "smart" => Kind::Smart,
            "empty" => Kind::Empty,
            "kinds" => Kind::Kinds,
            "components" => Kind::Components,
            "paths" => Kind::Paths,
            "order" => Kind::Order,
            "nodes" => Kind::Nodes,
            "types" => Kind::Types,
            "direction" => Kind::Direction,
            "start" => Kind::Start,
            "anchors" => return None,
            _ => Kind::Other,
        })
    }
}

/// Whom the named master is compared with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Against {
    /// Most of the masters.
    Rest,
    /// One other master, and the named one is the one to change.
    One,
    /// One other master, and nobody can say which of the two to change.
    Either,
}

/// Why the masters of a glyph don't match.
#[derive(Clone, Debug, PartialEq)]
pub struct Cause {
    pub kind: Kind,
    /// The drawing that is named: its layer, the master it belongs to, and what it is called.
    pub layer: String,
    pub master: String,
    pub title: String,
    /// What the drawing it is compared with is called.
    pub other: String,
    pub against: Against,
    /// The path it is about, counted from 1, and what a person sees in it.
    pub path: usize,
    pub outline: Outline,
    /// Where the path begins elsewhere: the node of the named drawing at which it begins in the other.
    pub begin: Option<usize>,
    /// How many paths, components or nodes the named drawing has, and the other.
    pub count: u64,
    pub others: u64,
    /// The named drawing is made of components, and the other is not.
    pub made: bool,
    /// The components of the drawing that is made of some, each once.
    pub parts: Vec<Part>,
    /// The component the named drawing lacks, and the one that only it has.
    pub lacks: Option<Part>,
    pub extra: Option<Part>,
    /// The steps that put the named drawing right; none where somebody has to draw.
    pub repair: Vec<Value>,
}

impl Cause {
    /// Whether the sentence about it begins with the name of the master.
    pub fn begins_with_a_name(&self) -> bool {
        match self.kind {
            Kind::Kinds | Kind::Paths | Kind::Other => true,
            Kind::Components => self.lacks.is_none() && self.extra.is_none(),
            Kind::Smart | Kind::Empty | Kind::Order | Kind::Nodes | Kind::Line | Kind::Curve | Kind::Types | Kind::Direction | Kind::Start => false,
        }
    }
}

/// What is known of a glyph whose masters don't match.
#[derive(Clone, Debug, PartialEq)]
pub struct Told {
    pub glyph: Arc<str>,
    /// The glyph whose masters don't match: `glyph`, or one it is made of.
    pub about: Arc<str>,
    /// The names of the styles without a picture, in the order of the font; an empty one for a style without a name. None
    /// where the font has no styles between the masters.
    pub styles: Vec<String>,
    /// There are no such styles, but weights between the masters that can't be calculated.
    pub between: bool,
    /// The same styles by their place in the font, each with the nearest master that has a drawing.
    pub missing: Vec<missing::MissingStyle>,
    /// The styles can be calculated, but come out broken: a path runs the other way or begins elsewhere in a master. Then
    /// `missing` is empty, and these are the same styles by their place in the font.
    pub distorts: bool,
    pub distorted: Vec<usize>,
    /// `None` where the engine names none.
    pub cause: Option<Cause>,
}

/// The glyph in hand of one slot, as it was last looked at.
#[derive(Default)]
pub struct Watch {
    doc: u64,
    font: Option<Arc<Font>>,
    /// The glyph, then the ones it is made of.
    made_of: Parts,
    told: Option<Arc<Told>>,
    /// The master layer of a glyph that was changed last, by the document and the name of the glyph.
    changed: HashMap<(u64, String), String>,
}

fn key(slot: Id) -> Id {
    slot.with("places.missing")
}

/// What Edit found missing of `glyph`, the glyph in hand of `slot`.
pub fn of(ctx: &Context, slot: Id, glyph: &str) -> Option<Arc<Told>> {
    ctx.data(|d| d.get_temp::<Option<Arc<Told>>>(key(slot))).flatten().filter(|told| *told.glyph == *glyph)
}

/// The names of the styles without a picture of `glyph`, as in [`Told::styles`]; `None` where the font has styles and each
/// has one. The last answer is kept, so it can be asked for in each pass while the pointer rests on a letter.
pub fn styles_of(ctx: &Context, font: &Arc<Font>, glyph: &str) -> Option<Vec<String>> {
    type Kept = (Weak<Font>, String, Option<Vec<String>>);
    let id = Id::unique("places.missing.styles");
    if let Some((of, name, styles)) = ctx.data(|d| d.get_temp::<Kept>(id))
        && of.as_ptr() == Arc::as_ptr(font)
        && name == glyph
    {
        return styles;
    }
    let missing = Designspace::new(font).map(|space| missing::styles(font, &space, glyph)).unwrap_or_default();
    let styles = (!missing.is_empty() || !has_styles(font)).then(|| names(font, &missing));
    ctx.data_mut(|d| d.insert_temp::<Kept>(id, (Arc::downgrade(font), glyph.to_string(), styles.clone())));
    styles
}

fn names(font: &Font, missing: &[missing::MissingStyle]) -> Vec<String> {
    missing.iter().map(|style| font.instances.get(style.instance).map(|instance| instance.name.clone()).unwrap_or_default()).collect()
}

/// Whether the font has styles other than variable ones.
fn has_styles(font: &Font) -> bool {
    font.instances.iter().any(|style| style.kind.as_deref() != Some("variable"))
}

/// Whether something is being drawn or dragged: what is missing then is not the last word.
fn under_way(cx: &mut PlaceCx<'_>) -> bool {
    if cx.changing() {
        return true;
    }
    let app = cx.old_window();
    let tools = &app.tools.toolbox;
    app.session.interaction().is_some() || tools.busy() || (tools.open() && !PICKS.contains(&tools.active_id()))
}

impl Watch {
    /// What is missing of the glyph in hand; `None` when its masters match.
    pub fn follow(&mut self, ctx: &Context, cx: &mut PlaceCx<'_>) -> Option<Arc<Told>> {
        let (doc, font) = (cx.view.doc.id, Arc::clone(&cx.view.doc.font));
        let Some(held) = font.glyph(&cx.glyph).cloned() else {
            self.font = None;
            self.keep(ctx, cx.slot, None);
            return None;
        };
        let same = self.font.is_some() && self.doc == doc && self.made_of.glyphs.first().is_some_and(|seen| seen.name == held.name);
        if same {
            if self.font.as_ref().is_some_and(|seen| Arc::ptr_eq(seen, &font)) || under_way(cx) {
                return self.told.clone();
            }
            if self.is_as_seen(&font) {
                self.font = Some(font);
                return self.told.clone();
            }
            if let Some(before) = self.made_of.glyphs.first().cloned() {
                self.note(doc, &before, &held);
            }
        }
        let told = self.ask(&font, &held, cx).map(Arc::new);
        self.doc = doc;
        self.made_of = Parts::of(&font, &held);
        self.font = Some(font);
        self.keep(ctx, cx.slot, told);
        self.told.clone()
    }

    /// Whether `font` has the glyph, its parts, the masters and the styles as they were looked at.
    fn is_as_seen(&self, font: &Font) -> bool {
        self.font.as_ref().is_some_and(|seen| {
            Arc::ptr_eq(&seen.masters, &font.masters)
                && seen.axes.shares(&font.axes)
                && Arc::ptr_eq(&seen.instances, &font.instances)
                && Arc::ptr_eq(&seen.info, &font.info)
                && seen.glyphs.len() == font.glyphs.len()
        }) && self.made_of.stand_in(font)
    }

    fn keep(&mut self, ctx: &Context, slot: Id, told: Option<Arc<Told>>) {
        if self.told != told {
            // The strip of the axes was drawn before.
            ctx.request_repaint();
        }
        self.told = told;
        ctx.data_mut(|d| d.insert_temp(key(slot), self.told.clone()));
    }

    /// Notes which master of a glyph was changed; nothing where several were at once.
    fn note(&mut self, doc: u64, before: &Glyph, now: &Glyph) {
        let mut changed = now.layers.iter().filter(|layer| before.layers.iter().find(|l| l.id == layer.id).is_none_or(|l| l.shapes != layer.shapes));
        let key = (doc, now.name.clone());
        match (changed.next(), changed.next()) {
            (Some(layer), None) => {
                if self.changed.len() >= MAX_CHANGED {
                    self.changed.clear();
                }
                self.changed.insert(key, layer.id.clone());
            }
            (Some(_), Some(_)) => {
                self.changed.remove(&key);
            }
            (None, _) => {}
        }
    }

    fn ask(&self, font: &Font, held: &Glyph, cx: &mut PlaceCx<'_>) -> Option<Told> {
        if font.masters.len() < 2 || font.axes.is_empty() || !cx.old_window().session.compat_indicators() {
            return None;
        }
        let space = cx.old_window().session.designspace().ok()?;
        let missing = missing::styles(font, &space, &held.name);
        let mut about: &Glyph = held;
        let mut cause = self.cause(font, held, cx);
        if cause.is_none() {
            let because = missing.iter().find(|style| style.because != held.name).and_then(|style| font.glyph(&style.because));
            if let Some(part) = because {
                about = part;
                cause = self.cause(font, part, cx);
            }
        }
        if cause.is_none() && missing.is_empty() {
            return self.distorted(font, held, cx);
        }
        let styles = names(font, &missing);
        // Nothing is said of the weights between where the others blend without an empty master, nor where a part cannot
        // be drawn: the list of styles doesn't know parts.
        let silent = cause.as_ref().is_some_and(|cause| cause.kind == Kind::Smart || (cause.kind == Kind::Empty && has_styles(font)));
        let between = styles.is_empty() && !silent;
        Some(Told {
            glyph: held.name.as_str().into(),
            about: about.name.as_str().into(),
            styles,
            between,
            missing,
            distorts: false,
            distorted: Vec::new(),
            cause,
        })
    }

    /// A glyph whose weights can all be calculated, but not from nodes that correspond: `held`, or the first one it is made
    /// of with such a fault. The engine says which styles lose by it (`breaks`); without a style to look at, the weights
    /// between are meant.
    fn distorted(&self, font: &Font, held: &Glyph, cx: &mut PlaceCx<'_>) -> Option<Told> {
        let made_of = Parts::of(font, font.glyph(&held.name)?);
        for about in made_of.glyphs.iter().take(MAX_PARTS) {
            let causes = causes(about, cx);
            let between = !has_styles(font);
            let bends = |told: &&Value| {
                let bent = matches!(kind_of(told), Some(Kind::Order | Kind::Direction | Kind::Start));
                bent && !stops(told) && (between || breaks(told).next().is_some())
            };
            let Some(first) = causes.iter().find(bends) else { continue };
            let Some(cause) = self.told_of(about, first, cx) else { continue };
            let mut distorted: Vec<usize> = causes.iter().filter(bends).flat_map(breaks).collect();
            distorted.sort_unstable();
            distorted.dedup();
            let name = |i: &usize| font.instances.get(*i).map(|instance| instance.name.clone()).unwrap_or_default();
            return Some(Told {
                glyph: held.name.as_str().into(),
                about: about.name.as_str().into(),
                styles: distorted.iter().map(name).collect(),
                between,
                missing: Vec::new(),
                distorts: true,
                distorted,
                cause: Some(cause),
            });
        }
        None
    }

    /// The first cause that keeps a weight between the masters of `glyph` from being calculated.
    fn cause(&self, font: &Font, glyph: &Glyph, cx: &mut PlaceCx<'_>) -> Option<Cause> {
        if let Some(empty) = undrawn(font, glyph) {
            return Some(empty);
        }
        let causes = causes(glyph, cx);
        let told = causes.iter().find(|told| stops(told) && kind_of(told).is_some())?;
        let mut cause = self.told_of(glyph, told, cx)?;
        if cause.kind == Kind::Smart {
            // One sentence names every master in which the part lacks them.
            let same = causes.iter().filter(|other| kind_of(other) == Some(Kind::Smart) && other.get("name") == told.get("name"));
            let layers =
                same.filter_map(|other| other.get("layer").and_then(Value::as_str)).filter_map(|id| glyph.layers.iter().find(|l| l.id == id));
            cause.title = layers.map(|layer| layer_title(font, layer)).collect::<Vec<_>>().join(", ");
        }
        Some(cause)
    }

    /// One of the engine's causes, with the master to name.
    fn told_of(&self, glyph: &Glyph, told: &Value, cx: &PlaceCx<'_>) -> Option<Cause> {
        cause_of(&cx.view.doc, glyph, told, |first, second| self.changed_last(glyph, first, second, cx))
    }

    /// Which of two drawings of a glyph was changed last: `false` for `first`. The one that is no longer as the file has it;
    /// else the one that changed while the glyph was in hand.
    fn changed_last(&self, glyph: &Glyph, first: &Layer, second: &Layer, cx: &PlaceCx<'_>) -> Option<bool> {
        let saved = cx.saved_font().and_then(|font| font.glyph(&glyph.name).cloned());
        if let Some(saved) = saved {
            let is_new = |layer: &Layer| saved.layers.iter().find(|l| l.id == layer.id).is_none_or(|l| l.shapes != layer.shapes);
            match (is_new(first), is_new(second)) {
                (true, false) => return Some(false),
                (false, true) => return Some(true),
                _ => {}
            }
        }
        let last = self.changed.get(&(cx.view.doc.id, glyph.name.clone()))?;
        if *last == first.id { Some(false) } else { (*last == second.id).then_some(true) }
    }
}

/// `told`, one of the engine's causes, with the master of `glyph` to name. Where no majority says which of two drawings is at
/// fault, `changed` says it: `false` for the first. `None` for anchors, which keep no weight from being calculated.
pub fn cause_of(doc: &Doc, glyph: &Glyph, told: &Value, changed: impl FnOnce(&Layer, &Layer) -> Option<bool>) -> Option<Cause> {
    let mut kind = kind_of(told)?;
    let layer = |key: &str| told.get(key).and_then(Value::as_str).and_then(|id| glyph.layers.iter().find(|l| l.id == id));
    let (first, second) = (layer("layer")?, layer("against")?);
    let (against, turned) = if told.get("majority").and_then(Value::as_bool).unwrap_or_default() {
        (Against::Rest, false)
    } else {
        changed(first, second).map_or((Against::Either, false), |turned| (Against::One, turned))
    };
    let (named, other) = if turned { (second, first) } else { (first, second) };
    let number = |key: &str| told.get(key).and_then(Value::as_u64).unwrap_or_default();
    let (count, others) = if turned { (number("others"), number("count")) } else { (number("count"), number("others")) };
    let mut steps = told.get(if turned { "repairAgainst" } else { "repair" }).and_then(Value::as_array).cloned().unwrap_or_default();
    let at = told.get("shape").and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok()).unwrap_or_default();
    let path = first.shapes.iter().take(at.saturating_add(1)).filter(|shape| matches!(shape, Shape::Path(_))).count().max(1);
    let begin = told.get(if turned { "beginAgainst" } else { "begin" }).and_then(Value::as_u64).and_then(|node| usize::try_from(node).ok());
    let made = components(named).next().is_some() && !named.shapes.iter().any(|shape| matches!(shape, Shape::Path(_)));
    let mut parts: Vec<Part> = Vec::new();
    // For a smart part it is the one the engine names.
    let lacking_poles = (kind == Kind::Smart).then(|| told.get("name").and_then(Value::as_str)).flatten();
    if let Some(name) = lacking_poles {
        parts.push(Part::of(doc, name));
    }
    for name in components(if made { named } else { other }).filter(|_| kind != Kind::Smart) {
        if !parts.iter().any(|part| part.name == name) {
            parts.push(Part::of(doc, name));
        }
    }
    if matches!(kind, Kind::Nodes | Kind::Types)
        && let Some((segment, repair)) = one_segment(glyph, named, other, path - 1)
    {
        (kind, steps) = (segment, repair);
    }
    // The sentence about a smart part names that part, whatever else the two drawings are made of.
    let (lacks, extra) = if kind == Kind::Smart { (None, None) } else { (lacking(named, other), lacking(other, named)) };
    if kind == Kind::Components
        && let (None, Some(extra)) = (lacks, extra)
    {
        // A repair never takes a component away.
        steps = add_to_others(&doc.font, doc.data.as_deref(), glyph, named, (against != Against::Rest).then_some(other), extra).unwrap_or_default();
    }
    Some(Cause {
        kind,
        layer: named.id.clone(),
        master: named.master.clone(),
        title: layer_title(&doc.font, named),
        other: layer_title(&doc.font, other),
        against,
        path,
        // The named drawing is the one that may run the wrong way.
        outline: Outline::of(other, path - 1),
        begin,
        count,
        others,
        made,
        parts,
        lacks: lacks.map(|name| Part::of(doc, name)),
        extra: extra.map(|name| Part::of(doc, name)),
        repair: steps,
    })
}

/// Why the masters of `glyph` don't match, as the engine says it, the first cause first.
fn causes(glyph: &Glyph, cx: &mut PlaceCx<'_>) -> Vec<Value> {
    let reply = cx.query("interpolation.checkCompatibility", &json!({ "glyphs": [glyph.name], "startPoints": true })).unwrap_or_default();
    reply.pointer("/glyphs/0/causes").and_then(Value::as_array).cloned().unwrap_or_default()
}

/// Whether a cause keeps the weights between from being calculated.
fn stops(told: &Value) -> bool {
    told.get("stops").and_then(Value::as_bool).unwrap_or(true)
}

/// The styles that come out broken by a cause, by their place in the font.
fn breaks(told: &Value) -> impl Iterator<Item = usize> {
    let styles = told.get("breaks").and_then(Value::as_array).into_iter().flatten();
    styles.filter_map(|style| style.get("index").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok()))
}

fn kind_of(told: &Value) -> Option<Kind> {
    Kind::of(told.get("cause").and_then(Value::as_str).unwrap_or_default())
}

/// The first master that `glyph` has no layer of, while another one has a drawing: as an empty one, which nothing can be
/// copied into yet.
fn undrawn(font: &Font, glyph: &Glyph) -> Option<Cause> {
    let drawn = glyph.layers.iter().find(|layer| layer.is_master_layer() && is_drawn(layer))?;
    let master = font.masters.iter().find(|master| glyph.layer(&master.id).is_none())?;
    Some(Cause {
        kind: Kind::Empty,
        layer: master.id.clone(),
        master: master.id.clone(),
        title: font.master_label(master).to_string(),
        other: layer_title(font, drawn),
        against: Against::Rest,
        path: 1,
        outline: Outline::default(),
        begin: None,
        count: 0,
        others: 0,
        made: false,
        parts: Vec::new(),
        lacks: None,
        extra: None,
        repair: Vec::new(),
    })
}

/// Where the path `at` (from 0) has as many segments in both drawings and one of them is a line here and a curve there:
/// which it is in `named`, and the step that makes a curve of the line where it is sure to come out like the other.
fn one_segment(glyph: &Glyph, named: &Layer, other: &Layer, at: usize) -> Option<(Kind, Vec<Value>)> {
    let nth = |layer: &'_ Layer| {
        let mut paths =
            layer.shapes.iter().enumerate().filter_map(|(i, shape)| if let Shape::Path(path) = shape { Some((i, path.clone())) } else { None });
        paths.nth(at)
    };
    let ((shape, own), (_, there)) = (nth(named)?, nth(other)?);
    // Each segment by the node that ends it.
    let ends = |path: &Path| -> Vec<(usize, NodeKind)> {
        path.indices_from_start().filter_map(|i| path.nodes.get(i).filter(|node| node.on_curve()).map(|node| (i, node.kind))).collect()
    };
    let (mine, theirs) = (ends(&own), ends(&there));
    if own.closed != there.closed || mine.len() != theirs.len() {
        return None;
    }
    let mut differ = mine.iter().zip(&theirs).filter(|(a, b)| a.1 != b.1);
    let (Some((mine, theirs)), None) = (differ.next(), differ.next()) else { return None };
    match (mine.1, theirs.1) {
        (NodeKind::Line, NodeKind::Curve | NodeKind::QCurve) => {
            let nodes = |layer: &Layer, kind: NodeKind| {
                layer.shapes.iter().any(|shape| matches!(shape, Shape::Path(path) if path.nodes.iter().any(|node| node.kind == kind)))
            };
            // The curve is a cubic one only where the drawing has such curves, and it gets two handles.
            let cubic = nodes(named, NodeKind::Curve) && !glyph.layers.iter().any(|layer| nodes(layer, NodeKind::QCurve));
            let fits = cubic && own.nodes.len() + 2 == there.nodes.len();
            let params = json!({ "glyph": glyph.name, "layer": named.id, "segments": [[shape, mine.0]], "matchLayers": false });
            Some((Kind::Line, if fits { vec![json!({ "command": "path.convertSegmentToCurve", "params": params })] } else { Vec::new() }))
        }
        (NodeKind::Curve | NodeKind::QCurve, NodeKind::Line) => Some((Kind::Curve, Vec::new())),
        _ => None,
    }
}

/// The steps that add the component `extra`, which `named` has, to `other`, or to every drawing that lacks it. `None` where
/// it would not come to stand by itself, or where another component differs too.
fn add_to_others(font: &Font, data: Option<&GlyphData>, glyph: &Glyph, named: &Layer, other: Option<&Layer>, extra: &str) -> Option<Vec<Value>> {
    let placed = align::aligned_components_with(font, data, &glyph.name, named);
    let is_extra = |i: &usize| matches!(named.shapes.get(*i), Some(Shape::Component(c)) if c.glyph == extra);
    if !placed.iter().any(|(i, _)| is_extra(i)) {
        return None;
    }
    let blends = |layer: &&Layer| layer.is_master_layer() || !layer.info.attrs.coordinates.is_empty();
    let all: Vec<&Layer> = match other {
        Some(other) => vec![other],
        None => glyph.layers.iter().filter(blends).filter(|layer| layer.id != named.id).collect(),
    };
    let mut steps = Vec::new();
    for layer in all {
        if lacking(named, layer).is_some() {
            return None;
        }
        match components(named).count().checked_sub(components(layer).count()) {
            Some(0) => {}
            Some(1) if lacking(layer, named) == Some(extra) => steps.push(json!({
                "command": "glyph.addComponent",
                "params": { "glyph": glyph.name, "layer": layer.id, "component": extra, "matchLayers": false },
            })),
            _ => return None,
        }
    }
    Some(steps)
}

fn components(layer: &Layer) -> impl Iterator<Item = &str> {
    layer.shapes.iter().filter_map(|shape| if let Shape::Component(c) = shape { Some(c.glyph.as_str()) } else { None })
}

/// The first component `other` has more often than `layer`.
fn lacking<'a>(layer: &Layer, other: &'a Layer) -> Option<&'a str> {
    let count = |layer: &Layer, name: &str| components(layer).filter(|part| *part == name).count();
    components(other).find(|name| count(layer, name) < count(other, name))
}
