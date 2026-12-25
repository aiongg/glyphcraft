//! What is missing of a glyph whose masters don't match: the styles, the first cause, the master it is said of, and what
//! puts it right.
//!
//! The engine says which styles have no picture (`glyphcraft_interp::missing`) and why (`causes` of
//! `interpolation.checkCompatibility`). Here one master is chosen to be named ([`Cause::layer`]): the one that differs
//! from most of the others; without a majority the one that was changed last; and if nobody changed one, both.
//!
//! A cause that leaves the weights between calculable, such as an anchor only one master has, is none here. A glyph that
//! matches and lacks styles all the same is made of one that doesn't: then [`Told::about`] is that one.
//!
//! [`Watch`] looks at the glyph in hand when it, a glyph it is made of or the masters changed, and not while something is
//! dragged or a path is open. What it found last can be read anywhere in the window with [`of`].

use std::collections::HashMap;
use std::sync::Arc;

use egui::{Context, Id};
use glyphcraft_engine::interp::labels::layer_title;
use glyphcraft_engine::interp::missing;
use glyphcraft_engine::interp_cache::SessionInterpExt as _;
use glyphcraft_model::{Font, Glyph, Layer, Shape};
use serde_json::{Value, json};

use super::store::parts;
use crate::places::PlaceCx;

/// Most glyphs whose last changed master is remembered.
const MAX_CHANGED: usize = 4_000;
/// The tools whose picks stay between two gestures: nothing is being drawn with them.
const PICKS: [&str; 3] = [glyphcraft_tools::hoi::ID, "thickness", "measurement"];

/// What keeps the masters from matching, in the order in which it is said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Empty,
    /// Paths here, components there.
    Kinds,
    Components,
    Paths,
    Order,
    Nodes,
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
    /// The path it is about, counted from 1.
    pub path: usize,
    /// How many paths, components or nodes the named drawing has, and the other.
    pub count: u64,
    pub others: u64,
    /// The named drawing is made of components, and the other is not.
    pub made: bool,
    /// The component the named drawing lacks.
    pub lacks: Option<String>,
    /// The steps that put the named drawing right; none where somebody has to draw.
    pub repair: Vec<Value>,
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
    /// The same styles by their place in the font, each with the nearest master that has a drawing.
    pub missing: Vec<missing::MissingStyle>,
    /// `None` where the engine names none.
    pub cause: Option<Cause>,
}

/// The glyph in hand of one slot, as it was last looked at.
#[derive(Default)]
pub struct Watch {
    doc: u64,
    font: Option<Arc<Font>>,
    /// The glyph, then the ones it is made of.
    made_of: Vec<Arc<Glyph>>,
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
        let Some(held) = font.glyph(&cx.focus.glyph).cloned() else {
            self.font = None;
            self.keep(ctx, cx.slot, None);
            return None;
        };
        let same = self.font.is_some() && self.doc == doc && self.made_of.first().is_some_and(|seen| seen.name == held.name);
        if same {
            if self.font.as_ref().is_some_and(|seen| Arc::ptr_eq(seen, &font)) || under_way(cx) {
                return self.told.clone();
            }
            if self.is_as_seen(&font) {
                self.font = Some(font);
                return self.told.clone();
            }
            if let Some(before) = self.made_of.first().cloned() {
                self.note(doc, &before, &held);
            }
        }
        let told = self.ask(&font, &held, cx).map(Arc::new);
        self.doc = doc;
        self.made_of.clear();
        parts(&font, &held, 0, &mut self.made_of);
        self.font = Some(font);
        self.keep(ctx, cx.slot, told);
        self.told.clone()
    }

    /// Whether `font` has the glyph, its parts, the masters and the styles as they were looked at.
    fn is_as_seen(&self, font: &Font) -> bool {
        self.font.as_ref().is_some_and(|seen| {
            Arc::ptr_eq(&seen.masters, &font.masters)
                && Arc::ptr_eq(&seen.axes, &font.axes)
                && Arc::ptr_eq(&seen.instances, &font.instances)
                && Arc::ptr_eq(&seen.info, &font.info)
                && seen.glyphs.len() == font.glyphs.len()
        }) && self.made_of.iter().all(|glyph| font.glyph(&glyph.name).is_some_and(|now| Arc::ptr_eq(now, glyph)))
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
            return None;
        }
        let name = |style: &missing::MissingStyle| font.instances.get(style.instance).map(|instance| instance.name.clone()).unwrap_or_default();
        let styles = missing.iter().map(name).collect();
        Some(Told { glyph: held.name.as_str().into(), about: about.name.as_str().into(), styles, missing, cause })
    }

    /// The first cause that keeps a weight between the masters of `glyph` from being calculated.
    fn cause(&self, font: &Font, glyph: &Glyph, cx: &mut PlaceCx<'_>) -> Option<Cause> {
        let reply = cx.query("interpolation.checkCompatibility", &json!({ "glyphs": [glyph.name], "startPoints": true })).ok()?;
        let causes = reply.pointer("/glyphs/0/causes")?.as_array()?;
        let stops = |told: &&Value| told.get("stops").and_then(Value::as_bool).unwrap_or(true);
        let (kind, told) =
            causes.iter().filter(stops).find_map(|told| Some((Kind::of(told.get("cause").and_then(Value::as_str).unwrap_or_default())?, told)))?;
        let layer = |key: &str| told.get(key).and_then(Value::as_str).and_then(|id| glyph.layers.iter().find(|l| l.id == id));
        let (first, second) = (layer("layer")?, layer("against")?);
        let majority = told.get("majority").and_then(Value::as_bool).unwrap_or_default();
        let (against, turned) = if majority {
            (Against::Rest, false)
        } else {
            match self.changed_last(glyph, first, second, cx) {
                Some(turned) => (Against::One, turned),
                None => (Against::Either, false),
            }
        };
        let (named, other) = if turned { (second, first) } else { (first, second) };
        let number = |key: &str| told.get(key).and_then(Value::as_u64).unwrap_or_default();
        let (count, others) = if turned { (number("others"), number("count")) } else { (number("count"), number("others")) };
        let steps = told.get(if turned { "repairAgainst" } else { "repair" }).and_then(Value::as_array).cloned();
        let at = told.get("shape").and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok()).unwrap_or_default();
        Some(Cause {
            kind,
            layer: named.id.clone(),
            master: named.master.clone(),
            title: layer_title(font, named),
            other: layer_title(font, other),
            against,
            path: first.shapes.iter().take(at.saturating_add(1)).filter(|shape| matches!(shape, Shape::Path(_))).count().max(1),
            count,
            others,
            made: components(named).next().is_some() && !named.shapes.iter().any(|shape| matches!(shape, Shape::Path(_))),
            lacks: lacking(named, other),
            repair: steps.unwrap_or_default(),
        })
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

fn components(layer: &Layer) -> impl Iterator<Item = &str> {
    layer.shapes.iter().filter_map(|shape| if let Shape::Component(c) = shape { Some(c.glyph.as_str()) } else { None })
}

/// The first component `other` has more often than `layer`.
fn lacking(layer: &Layer, other: &Layer) -> Option<String> {
    let count = |layer: &Layer, name: &str| components(layer).filter(|part| *part == name).count();
    components(other).find(|name| count(layer, name) < count(other, name)).map(str::to_string)
}
