//! How a glyph is built, kept the same in all its masters: `everyMaster` of `command.batch`.
//!
//! The weights between two masters are calculated from them, which works only while both have the same paths, nodes and
//! components in the same order. So a step that changes how a glyph is built ([`goes`]) is made on the other masters too, in
//! the same undo step, when the batch asks for it. Without `everyMaster` a command changes the layers it names, as it always
//! did.
//!
//! | [`Goes`] | What the other masters get | Example |
//! |---|---|---|
//! | `Settled` | what was worked out on the layer in hand, at the same nodes | Add Node, Delete, Cut, Paste |
//! | `Repeated` | the same command, worked out on their own drawing | Decompose, Flip, Union |
//! | `Together` | one result, worked out for all of them at once | Convert to Quadratic |
//! | `EachWay` | the order, the starts and the directions of the one in hand, also when that one stays as it is | Correct Path Direction |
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
//!   The commands of the Knife and a paste ([`ALL_OR_NONE`]) are refused as a whole instead.
//! - Nodes, paths and components are the same by their place in the list. An anchor is found by its name, a corner, cap or
//!   segment component or brush by its kind and the nodes it sits on ([`super::attachment_match`]). A layer that has
//!   the anchor already which a step adds, or lacks the one it removes, is as it should be and is not listed.
//! - The others get only what the step did to the layer in hand. When that is the same after the step as before, so are they,
//!   whatever the reply says: the fonts before and after are compared, not the lists of what was skipped. `Free`, `EachWay`
//!   and `Replaced` steps are made on every layer in any case, `EachWay` ones also on those built differently, each by itself.
//!   A paste gives each layer its own, also when the one in hand gets nothing.
//! - A glyph that is in the end as it was before the batch keeps its last-change time, and a font that is so counts as
//!   unchanged.
//! - A path or a component that is locked on one of the layers which take part counts as locked on all of them ([`Locks`]), for
//!   the commands that respect a lock ([`respects`]). A merge ([`MERGES`]) that would change such a path in one of the layers
//!   leaves the glyph as it is on all of them.
//! - `everyMaster: "listed"` is for steps that name all their layers, as Batch Edit does for all masters: they stay on these,
//!   each set of layers that match goes by the two rules above, its first layer as the one in hand, and one that matches no
//!   other goes by itself.
//! - Deleting or cutting all there is empties the layer in hand only: whoever does that draws this one weight anew.
//! - Cut copies the parts of all the layers it takes them from, and Paste gives each its own
//!   ([`super::clipboard_masters`]), so that both together leave every shape and anchor that was cut whole where it was, at the
//!   end of its list, alike in every master. Some nodes of a path come back as an open path. What sat on a path, such as a
//!   corner component, does not come back. A paste of anything else is made on the layer it names. A layer that matches again
//!   after a paste, as when all of the one in hand was cut, is not listed.
//! - A layer for which a paste has nothing is listed with `why: "nothing"`.
//! - A layer that would come out of a step with as many nodes as the one in hand, but whose nodes might not pair up with those, is
//!   put back as it was before that step and listed with `why: "unsure"`. The step made on the drawing halfway between the two tells
//!   ([`between`]); in a preview, and where that can't, the nodes themselves do ([`order::is_sure`]). What other steps of the batch did to
//!   it stays, and it may still have as many nodes as the one in hand.
//! - `apart` lists the layers that were built the same before the batch and do not match after it: those that are built
//!   differently now, and those that have as many nodes of the same kinds but not the same ones ([`marks`]), which would twist the
//!   weights between. `replaced` lists those that were built differently and whose drawing was made anew.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_hinting::Upkeep;
use glyphcraft_interp::labels::layer_title;
use glyphcraft_model::{Font, Glyph, Layer, Shape};
use serde_json::{Map, Value, json};

use super::attachment_match::{attached, names_attached, on_other};
pub use super::clipboard_masters::Open;
use super::node::{Differs, TOGETHER, differs, moves};
pub use super::pathops::LOCKED_PATH;
use super::pathops::{MERGES, put_glyph_back, same_but_for_order};
use super::transform::last_turn;
use super::widths::new_layer_width;
use crate::clock::same_but_last_change;
use crate::{EngineError, Result, Session};
use marks::Marks;

#[path = "every_master_between.rs"]
mod between;
#[path = "every_master_marks.rs"]
mod marks;
#[path = "every_master_order.rs"]
mod order;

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
    /// As `Together`, on every layer that needs it, whether the one in hand does or not.
    EachWay,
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

/// The settled commands that change nothing when the others can't take them, not even the layer in hand: cut in one master alone, a
/// glyph has no weights between them.
const ALL_OR_NONE: &[&str] = &[PASTE, "path.addNodesAtLine", "path.cutWithLine", "path.openAtLine"];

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
const AT_ONCE: &[&str] = &["path.convertToQuadratic"];

/// The commands that put right what may be wrong in one master alone.
const EACH_WAY: &[&str] = &["path.correctPathDirection"];

/// Repeat Last Filter.
pub const REPEAT: &str = "filter.repeatLastFilter";

/// Transform Again.
const AGAIN: &str = "transform.again";

/// The commands that work whatever is drawn.
const FREE: &[&str] = &["glyph.resetAnchors", "glyph.setAnchors"];

const CUT: &str = "edit.cut";
const PASTE: &str = "edit.paste";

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
        // Without a list it cuts all there is.
        CUT => (cuts_drawing(params) || !["segments", "guides", "annotations"].iter().any(|key| filled(key))).then_some(Goes::Settled(CUT)),
        PASTE => Some(Goes::Settled(PASTE)),
        "glyph.createComposite" => Some(Goes::Replaced),
        "path.expandOutline" => Some(Goes::Twin("path.expandOutlineForAllMasters")),
        // A negative scale flips.
        "transform.scale" | "transform.reverseScale" => {
            let x = number("x")?;
            (x < 0.0 || number("y").unwrap_or(x) < 0.0).then_some(Goes::Repeated)
        }
        "transform.each" => {
            let x = number("scaleX").unwrap_or(100.0);
            let turn = number("rotate").unwrap_or(0.0);
            let flips = x < 0.0 || number("scaleY").unwrap_or(x) < 0.0;
            (flips || (turn % QUARTER == 0.0 && turn % 360.0 != 0.0)).then_some(Goes::Repeated)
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
        _ if EACH_WAY.contains(&id) => Some(Goes::EachWay),
        _ if FREE.contains(&id) => Some(Goes::Free),
        _ => SETTLED.iter().find(|(own, _)| *own == id).map(|(_, all)| Goes::Settled(all)),
    }
}

/// [`goes`] in the font as it is: Repeat Last Filter goes where the filter it repeats went, and deleting PostScript or
/// TrueType hints, which belong to one layer, stays, as does a paste that has nothing of its own for the other masters.
pub fn goes_now(s: &Session, id: &str, params: &Map<String, Value>) -> Option<Goes> {
    if id == PASTE && !pastes_own(s.font().ok()?, params) {
        return None;
    }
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

/// Whether the command `id`, run with `params` in the font as it is, only moves, turns or sizes what there is. A layer that
/// matched before still does when it is left without it, so a drawing that is not used between the masters needs none of it.
/// Not so for a copy, nor for a flip or a quarter turn, after which the nodes stand in each other's places ([`goes`]).
pub fn only_moves(s: &Session, id: &str, params: &Map<String, Value>) -> bool {
    if !moves(id) || params.get("duplicate") == Some(&Value::Bool(true)) {
        return false;
    }
    let builds_too = match id {
        "filter.changeWeight" => params.get("cleanup") == Some(&Value::Bool(true)),
        // The layer it is drawn from can be built otherwise.
        "component.setInstanceLocation" => params.contains_key("layerName"),
        // The export string can hold a flip.
        "path.transformations" => params.contains_key("string"),
        "component.setTransform" => in_hand(s, params).is_some_and(|layer| super::component::turns_over(layer, params)),
        "cornerComponent.setScale" | "capComponent.setScale" => in_hand(s, params).is_some_and(|layer| super::corner::turns_over(layer, params)),
        _ => false,
    };
    if builds_too {
        return false;
    }
    let builds = if id == AGAIN { last_turn(s).is_some_and(|(id, told)| goes(id, &told).is_some()) } else { goes(id, params).is_some() };
    !builds
}

/// The layer that `params` name, as it was before a preview changed it.
fn in_hand<'s>(s: &'s Session, params: &Map<String, Value>) -> Option<&'s Layer> {
    let font = s.interaction_start().or_else(|| s.font().ok())?;
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let glyph = font.glyph(text("glyph")?)?;
    match text("layer") {
        Some(id) => layer_of(glyph, id),
        None => layer_of(glyph, &font.masters.first()?.id),
    }
}

/// Whether the `edit.paste` that `params` ask for gives each master of the glyph its own shapes: the clipboard text has them.
pub fn pastes_own(font: &Font, params: &Map<String, Value>) -> bool {
    super::clipboard::pastes_own(font, params)
}

/// Whether the `edit.paste` that `params` ask for, made on every master, has something for another than the one it names. `open` are
/// the documents that are open, of which the active one has `font`.
pub fn pastes_into_others(font: &Font, params: &Map<String, Value>, open: &Open) -> bool {
    super::clipboard::pastes_into_others(font, params, open)
}

/// Whether the cut that `params` ask for names nodes, shapes or anchors.
fn cuts_drawing(params: &Map<String, Value>) -> bool {
    ["points", "shapes", "anchors"].iter().any(|key| names(params, key))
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

/// The layers of `glyph` that take a step on its layer `own` which names parts by their place, also masters without a layer
/// where nothing is drawn yet.
pub(super) fn takers(font: &Font, glyph: &str, own: &str) -> Vec<String> {
    Part::of(font, glyph, own, Some(true), false).take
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

/// [`differs`]; with `each_way`, for a step that puts the direction and the start of paths right, not when only these differ.
fn stands_apart(layer: &Layer, own: &Layer, lists: bool, each_way: bool) -> Option<Differs> {
    differs(layer, own, lists).filter(|_| !(each_way && same_but_for_order(&layer.shapes, &own.shapes)))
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
    /// The document the batch began in, by its id, and its font then.
    doc: u64,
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
    /// Why a layer did not take the running step, by glyph and layer.
    reasons: HashMap<(String, String), String>,
    /// The layers for which the running step has nothing, by glyph and layer.
    nothing: HashSet<(String, String)>,
    /// The layers whose nodes were not those of the layer in hand any more after a step: the glyph, the layer in hand and the layer.
    twisted: Vec<(String, String, String)>,
    /// The steps name all the layers they are for.
    listed: bool,
}

/// The layers of one glyph that a step is about.
struct Part {
    glyph: String,
    /// The layer in hand.
    own: String,
    /// Those that take the step as well.
    take: Vec<String>,
    /// Those that are built differently: the id, the name, and why.
    leave: Vec<(String, String, Differs)>,
}

impl Part {
    /// For a step on the layer `own` of `glyph`. `lists`: whether the step names parts by their place; `None` when it works
    /// whatever is drawn. With `each_way`, a layer takes part also when only the direction or the start of paths differs.
    fn of(font: &Font, glyph: &str, own: &str, lists: Option<bool>, each_way: bool) -> Part {
        let mut part = Part { glyph: glyph.to_string(), own: own.to_string(), take: Vec::new(), leave: Vec::new() };
        let Some(glyph) = font.glyph(glyph) else { return part };
        let Some(own) = layer_of(glyph, own) else { return part };
        for other in blends_with(glyph, own) {
            match lists.and_then(|lists| stands_apart(other, own, lists, each_way)) {
                None => part.take.push(other.id.clone()),
                Some(why) => part.leave.push((other.id.clone(), layer_title(font, other), why)),
            }
        }
        if own.info.attrs.axis_rules.is_empty() {
            for master in font.masters.iter().filter(|m| layer_of(glyph, &m.id).is_none()) {
                if own.shapes.is_empty() {
                    // Nothing is drawn yet: what is built is built in every master. Anchors alone make no drawing.
                    part.take.extend(lists.map(|_| master.id.clone()));
                } else {
                    part.leave.push((master.id.clone(), font.master_label(master).to_string(), Differs::Empty));
                }
            }
        }
        part
    }

    /// The layers `listed` of `glyph` by sets that match, the first of each in hand. `lists` and `each_way` as in [`Part::of`].
    fn listed(font: &Font, glyph: &str, listed: &[&str], lists: bool, each_way: bool) -> Vec<Part> {
        let Some(from) = font.glyph(glyph) else { return Vec::new() };
        let mut out: Vec<Part> = Vec::new();
        for layer in listed.iter().filter_map(|id| layer_of(from, id)).filter(|layer| layer.is_source_layer()) {
            let same = |part: &&mut Part| {
                let own = layer_of(from, &part.own);
                own.is_some_and(|own| own.info.attrs.axis_rules == layer.info.attrs.axis_rules && stands_apart(layer, own, lists, each_way).is_none())
            };
            match out.iter_mut().find(same) {
                Some(part) => part.take.push(layer.id.clone()),
                None => out.push(Part { glyph: glyph.to_string(), own: layer.id.clone(), take: Vec::new(), leave: Vec::new() }),
            }
        }
        out
    }
}

/// Why a master is left alone in which the command finds nothing to do, though it changed another one.
pub const NOTHING: &str = "there is nothing to change";

/// Why a layer gets nothing of a step that would leave it with nodes of which it isn't sure that they pair up.
const UNSURE: &str = "it isn't sure which of its nodes would belong to those of the edited layer";

impl EveryMaster {
    /// `listed`: the steps name all the layers they are for.
    pub fn new(s: &Session, listed: bool) -> Result<Self> {
        let doc = s.doc()?;
        Ok(Self {
            doc: doc.id,
            before: Arc::clone(&doc.font),
            touched: Vec::new(),
            seen: HashSet::new(),
            matched: Vec::new(),
            taken: HashSet::new(),
            skipped: Vec::new(),
            named: HashSet::new(),
            replaced: Vec::new(),
            reasons: HashMap::new(),
            nothing: HashSet::new(),
            twisted: Vec::new(),
            listed,
        })
    }

    /// Runs the step `id` and, when it builds, the same on the other masters. The result is that of the layer in hand.
    pub fn run(&mut self, s: &mut Session, id: &str, params: &Value) -> Result<Value> {
        let Some(map) = params.as_object() else { return s.execute(id, params) };
        if self.listed {
            return self.on_listed(s, id, map);
        }
        let Some((goes, place)) = goes_now(s, id, map).and_then(|goes| Some((goes, Place::of(s.font().ok()?, map)?))) else {
            return s.execute(id, params);
        };
        s.with_hold(|s| self.on_all(s, id, map, goes, &place))
    }

    /// Runs a step that builds on the layer it names and on those that blend with it.
    fn on_all(&mut self, s: &mut Session, id: &str, map: &Map<String, Value>, goes: Goes, place: &Place) -> Result<Value> {
        self.touch(place.glyphs.iter().map(|glyph| (glyph.clone(), place.layer.clone())));
        let mut alone = map.clone();
        alone.remove("matchLayers");
        let font = Arc::clone(&s.doc()?.font);
        if id == CUT {
            // Also when the cut stays on one layer, a paste into another glyph can give each master its own.
            alone.insert("everyMaster".into(), json!(true));
        }
        let all = |layer: &Layer| empties(layer, map) || (id == CUT && !cuts_drawing(map));
        if ["edit.delete", CUT].contains(&id) && place.glyphs.iter().filter_map(|g| layer_of(font.glyph(g)?, &place.layer)).any(all) {
            return s.execute(id, &Value::Object(alone));
        }
        let lists = match goes {
            Goes::Replaced => return self.replaced(s, &font, id, alone, place),
            Goes::Free => None,
            Goes::Settled(_) => Some(true),
            Goes::Repeated | Goes::Together | Goes::EachWay | Goes::Twin(_) => Some(names_parts(map)),
        };
        let parts: Vec<Part> = place.glyphs.iter().map(|glyph| Part::of(&font, glyph, &place.layer, lists, goes == Goes::EachWay)).collect();
        let merges = MERGES.contains(&id) && alone.get("ignoreLocks") != Some(&Value::Bool(true));
        let lock = if merges { Some(Lock::Path) } else { respects(id) };
        let lent = Lent::to(s, lock.filter(|_| lists.is_some()), &parts)?;
        // What the step is compared with has the lent locks too.
        let was = Arc::clone(&s.doc()?.font);
        let marks = Marks::put(s, id, &alone, &parts)?;
        let reply = match goes {
            Goes::Settled(all) => self.settled(s, (id, all), &alone, &parts),
            Goes::Together => self.together(s, id, alone.clone(), place, parts.iter()),
            Goes::EachWay => {
                let reply = self.together(s, id, alone.clone(), place, parts.iter())?;
                self.by_itself(s, id, &alone, &parts)?;
                Ok(reply)
            }
            Goes::Twin(all) => self.twin(s, &was, (id, all), &alone, place, &parts),
            Goes::Repeated | Goes::Free | Goes::Replaced => self.repeated(s, &was, id, &alone, place, &parts, lists.is_none()),
        };
        let reply = match reply {
            Err(e) if lent.in_hand && !matches!(e, EngineError::Cancelled) => {
                let kept = self.kept_by_lock(s, id, &Value::Object(alone), &font)?;
                let held = merges && kept.get("locked") == Some(&Value::Bool(true));
                let skipped = |glyph: &String| json!({"glyph": glyph, "layer": place.layer, "reason": LOCKED_PATH});
                return Ok(if held { json!({"glyphs": [], "skipped": place.glyphs.iter().map(skipped).collect::<Vec<_>>()}) } else { kept });
            }
            reply => reply?,
        };
        self.unmark(s, marks)?;
        let reply = if merges { self.keep_locked_alike(s, &was, &parts, reply)? } else { reply };
        self.settle(s, &was, &parts, goes)?;
        lent.take_back(s)?;
        Ok(reply)
    }

    /// After a merge on the layers `parts` one by one: a glyph that a locked path kept from it on one of them is as in `was` on all of
    /// them. The `reply` lists it in `skipped` and says nothing else of it.
    fn keep_locked_alike(&mut self, s: &mut Session, was: &Font, parts: &[Part], mut reply: Value) -> Result<Value> {
        let refused = |part: &&Part| {
            let why = |id: &String| self.reasons.get(&(part.glyph.clone(), id.clone()));
            part.take.iter().any(|id| why(id).is_some_and(|why| why == LOCKED_PATH))
        };
        let held: Vec<&Part> = parts.iter().filter(refused).collect();
        if held.is_empty() {
            return Ok(reply);
        }
        s.edit_told("Keep Glyphs", |font, told| {
            for part in &held {
                if let Some(old) = was.glyph(&part.glyph) {
                    put_glyph_back(font, told, old, |layer| layer.id == part.own || part.take.contains(&layer.id))?;
                }
            }
            Ok(())
        })?;
        let layers = |part: &&Part| part.take.iter().chain([&part.own]).map(|id| (part.glyph.clone(), id.clone())).collect::<Vec<_>>();
        s.upkeep.forget(&held.iter().flat_map(layers).collect());
        let names: HashSet<&str> = held.iter().map(|part| part.glyph.as_str()).collect();
        self.twisted.retain(|(name, ..)| !names.contains(name.as_str()));
        let named = |glyph: Option<&Value>| glyph.and_then(Value::as_str).is_some_and(|name| names.contains(name));
        if let Some(reply) = reply.as_object_mut() {
            if let Some(Value::Array(glyphs)) = reply.get_mut("glyphs") {
                glyphs.retain(|glyph| !named(Some(glyph)));
            }
            // Its places are those of the drawing that is gone.
            if named(reply.get("selection").and_then(|selection| selection.get("glyph"))) {
                reply.remove("selection");
            }
        }
        let entry = |part: &&Part| json!({"glyph": part.glyph, "layer": part.own, "reason": LOCKED_PATH});
        super::common::report_locked(&mut reply, held.iter().map(entry).collect());
        Ok(reply)
    }

    /// For a step that failed with locks lent to the layer in hand: it may have refused a part that is locked on another layer
    /// only. Then that lock keeps the glyph as it is, on all of them, and the reply says so with `locked`, unless the step would
    /// change nothing without it either. What fails without those locks too is an error. `font` is the one before the step.
    fn kept_by_lock(&mut self, s: &mut Session, id: &str, params: &Value, font: &Arc<Font>) -> Result<Value> {
        put_font(s, font)?;
        let reply = s.execute(id, params)?;
        let changes = !s.font()?.same_as(font);
        put_font(s, font)?;
        s.upkeep = Upkeep::default();
        self.reasons.clear();
        Ok(if changes { json!({ "glyphs": [], "skipped": [], "locked": true }) } else { reply })
    }

    /// Takes the marks off after a step, and keeps what they say. A layer that was put back is one the step refused.
    fn unmark(&mut self, s: &mut Session, marks: Marks) -> Result<()> {
        let left = marks.take_off(s)?;
        self.twisted.extend(left.twisted);
        for (glyph, layer) in &left.unsure {
            self.keep_reason(glyph, layer, UNSURE);
        }
        s.upkeep.forget(&left.unsure.into_iter().collect());
        Ok(())
    }

    fn touch(&mut self, places: impl Iterator<Item = (String, String)>) {
        for at in places {
            if self.seen.insert(at.clone()) {
                self.touched.push(at);
            }
        }
    }

    /// Runs a step that names its layers on these and no other.
    fn on_listed(&mut self, s: &mut Session, id: &str, map: &Map<String, Value>) -> Result<Value> {
        let params = Value::Object(map.clone());
        let list = |key: &str| map.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>();
        let (layers, mut glyphs) = (list("layers"), list("glyphs"));
        glyphs.extend(map.get("glyph").and_then(Value::as_str));
        let goes = goes_now(s, id, map).filter(|goes| !matches!(goes, Goes::Free | Goes::Replaced));
        let Some(goes) = goes.filter(|_| !layers.is_empty() && map.get("side").and_then(Value::as_str) != Some("background")) else {
            return s.execute(id, &params);
        };
        s.with_hold(|s| self.on_sets(s, id, map, goes, (layers.as_slice(), glyphs.as_slice())))
    }

    /// Runs a step that builds on the `layers` it names of `glyphs`, those that match as one set.
    fn on_sets(&mut self, s: &mut Session, id: &str, map: &Map<String, Value>, goes: Goes, (layers, glyphs): (&[&str], &[&str])) -> Result<Value> {
        let params = Value::Object(map.clone());
        let font = Arc::clone(&s.doc()?.font);
        let each_way = goes == Goes::EachWay;
        let parts: Vec<Part> = glyphs.iter().flat_map(|glyph| Part::listed(&font, glyph, layers, names_parts(map), each_way)).collect();
        self.touch(parts.iter().map(|part| (part.glyph.clone(), part.own.clone())));
        let lent = Lent::to(s, respects(id), &parts)?;
        let was = Arc::clone(&s.doc()?.font);
        let marks = Marks::put(s, id, map, &parts)?;
        let reply = if matches!(goes, Goes::Together | Goes::EachWay) && !parts.is_empty() {
            self.together_listed(s, id, map, &parts, unmatched(&font, glyphs, layers))
        } else {
            s.execute(id, &params)
        };
        let reply = match reply {
            Err(e) if lent.in_hand && !matches!(e, EngineError::Cancelled) => {
                return self.kept_by_lock(s, id, &params, &font);
            }
            reply => reply?,
        };
        self.because(&reply);
        self.unmark(s, marks)?;
        self.settle(s, &was, &parts, goes)?;
        lent.take_back(s)?;
        Ok(reply)
    }

    /// Compares the font with `was`, from before the step. A glyph that is the same on the layer in hand gets its other layers
    /// back; of any other the layers that changed are noted, and those that did not, with the reason. One that is the same
    /// for no reason and still matches is as the step would make it. A `Free` or `EachWay` step is made on every layer in any
    /// case, and a paste gives each its own, whether the one in hand gets something or not.
    fn settle(&mut self, s: &mut Session, was: &Font, parts: &[Part], goes: Goes) -> Result<()> {
        let each_way = goes == Goes::EachWay;
        let free = each_way || goes == Goes::Free;
        let reasons = std::mem::take(&mut self.reasons);
        let mut back: Vec<&Part> = Vec::new();
        // Whether something is left of the step.
        let mut left = false;
        {
            let now = s.font()?;
            for part in parts {
                let locked = was.glyph(&part.glyph).is_some_and(|glyph| glyph.info.locked);
                if locked || !(free || goes == Goes::Settled(PASTE) || changed(was, now, &part.glyph, &part.own)) {
                    if part.take.iter().any(|id| changed(was, now, &part.glyph, id)) {
                        back.push(part);
                    }
                    continue;
                }
                left = true;
                let there = |id: &str| now.glyph(&part.glyph).and_then(|glyph| layer_of(glyph, id));
                let again = |id: &str| there(id).zip(there(&part.own)).is_some_and(|(other, own)| differs(other, own, true).is_none());
                for (id, name, why) in &part.leave {
                    if goes == Goes::Settled(PASTE) && again(id) {
                        continue;
                    }
                    if !each_way || *why == Differs::Empty {
                        self.skip(&part.glyph, id, name, why.word(), why.reason());
                    } else if changed(was, now, &part.glyph, id) {
                        self.took(&part.glyph, id);
                    } else if let Some(reason) = reasons.get(&(part.glyph.clone(), id.clone())) {
                        self.refused_one(was, &part.glyph, id, reason);
                    }
                }
                for id in &part.take {
                    if changed(was, now, &part.glyph, id) {
                        self.took(&part.glyph, id);
                        continue;
                    }
                    let parted = there(id).zip(there(&part.own)).is_some_and(|(other, own)| differs(other, own, false).is_some());
                    match reasons.get(&(part.glyph.clone(), id.clone())) {
                        Some(reason) => self.refused_one(was, &part.glyph, id, reason),
                        None if parted && !free => self.refused_one(was, &part.glyph, id, NOTHING),
                        None => {}
                    }
                }
            }
        }
        // What the step says of hints it removed is not so for a layer that is as it was.
        let undone: Vec<&Part> = if left { back.clone() } else { parts.iter().collect() };
        let layers = |part: &&Part| {
            part.take.iter().chain((!left).then_some(&part.own)).map(|id| (part.glyph.to_string(), id.to_string())).collect::<Vec<_>>()
        };
        s.upkeep.forget(&undone.iter().flat_map(layers).collect());
        if back.is_empty() {
            return Ok(());
        }
        s.edit_told("Keep Layers", |font, told| {
            for part in back {
                let mut glyph = font.glyph_mut(&part.glyph)?;
                glyph
                    .layers
                    .retain(|layer| !part.take.contains(&layer.id) || was.glyph(&part.glyph).is_some_and(|g| layer_of(g, &layer.id).is_some()));
                for layer in glyph.layers.iter_mut().filter(|layer| part.take.contains(&layer.id)) {
                    if let Some(old) = was.glyph(&part.glyph).and_then(|g| layer_of(g, &layer.id)) {
                        *layer = old.clone();
                        told.done.put_back(&part.glyph, &old.id);
                    }
                }
            }
            Ok(())
        })
    }

    /// Keeps the reasons that `reply` gives for layers it skipped.
    fn because(&mut self, reply: &Value) {
        // A command whose `skipped` are nodes lists the layers by themselves.
        let listed = ["skipped", "skippedLayers"].iter().filter_map(|key| reply.get(*key)?.as_array());
        for entry in listed.flatten() {
            let text = |key: &str| entry.get(key).and_then(Value::as_str);
            if let (Some(glyph), Some(layer)) = (text("glyph"), text("layer")) {
                if text("why") == Some("nothing") {
                    self.nothing.insert((glyph.to_string(), layer.to_string()));
                }
                self.keep_reason(glyph, layer, text("reason").unwrap_or_default());
            }
        }
    }

    fn keep_reason(&mut self, glyph: &str, layer: &str, reason: &str) {
        self.reasons.insert((glyph.to_string(), layer.to_string()), reason.to_string());
    }

    /// What the batch says of the other masters.
    pub fn report(self, s: &mut Session, reply: &mut Map<String, Value>) -> Result<()> {
        self.keep_times(s)?;
        let after = s.font()?;
        let mut apart = Vec::new();
        let mut listed = HashSet::new();
        for (name, id) in &self.touched {
            for other in parted(&self.before, after, name, id) {
                listed.insert((name.clone(), other.id.clone()));
                apart.push(json!({"glyph": name, "layer": other.id, "name": layer_title(after, other), "why": "shapes"}));
            }
        }
        for (name, own, id) in self.twisted {
            let layer = |id: &str| after.glyph(&name).and_then(|glyph| layer_of(glyph, id));
            // A later step may have drawn it anew, put components in place of the paths, or put it back.
            let paths = |layer: &Layer| layer.shapes.iter().any(|shape| matches!(shape, Shape::Path(_)));
            let alike = |other: &&Layer| paths(other) && layer(&own).is_some_and(|own| differs(other, own, false).is_none());
            let Some(other) = layer(&id).filter(alike) else { continue };
            if [&own, &id].iter().any(|id| changed(&self.before, after, &name, id)) && listed.insert((name.clone(), id.clone())) {
                apart.push(json!({"glyph": name, "layer": id, "name": layer_title(after, other), "why": "twisted"}));
            }
        }
        let pair = |(glyph, layer): (String, String)| json!({"glyph": glyph, "layer": layer});
        reply.insert("matched".into(), Value::Array(self.matched.into_iter().map(pair).collect()));
        reply.insert("skipped".into(), Value::Array(self.skipped));
        reply.insert("apart".into(), Value::Array(apart));
        reply.insert("replaced".into(), Value::Array(self.replaced));
        Ok(())
    }

    /// Gives each glyph that is as it was before the batch its last-change time back: a lock that was lent, or a layer that got
    /// its drawing back, has set it ([`Session::edit`]). A font of which nothing else has changed is put back itself, since an
    /// equal one counts as modified.
    fn keep_times(&self, s: &mut Session) -> Result<()> {
        // A step may have shown another document, or closed this one.
        let Some(at) = s.docs.iter().position(|doc| doc.id == self.doc) else { return Ok(()) };
        let shown = s.active.replace(at);
        let out = self.keep_times_here(s);
        s.active = shown;
        out
    }

    fn keep_times_here(&self, s: &mut Session) -> Result<()> {
        let doc = s.doc()?;
        if Arc::ptr_eq(&doc.font, &self.before) {
            return Ok(());
        }
        let names: BTreeSet<&str> = self.touched.iter().map(|(glyph, _)| glyph.as_str()).collect();
        let stamped = names.into_iter().filter_map(|name| {
            let (was, now) = (self.before.glyph(name)?, doc.font.glyph(name)?);
            (was.info.last_change != now.info.last_change && same_but_last_change(was, now)).then(|| (name, was.info.last_change.clone()))
        });
        let stamped: Vec<(&str, Option<String>)> = stamped.collect();
        if !stamped.is_empty() {
            // Only the time differs, so this sets no new one.
            s.edit("Keep Times", |font| {
                for (name, time) in stamped {
                    font.glyph_mut(name)?.info.last_change = time;
                }
                Ok(())
            })?;
        }
        // One that a step has saved is unchanged as it is.
        let doc = s.doc()?;
        if doc.modified() && doc.font.same_as(&self.before) {
            put_font(s, &self.before)?;
        }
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

    fn refused_one(&mut self, font: &Font, glyph: &str, id: &str, reason: &str) {
        let layer = font.glyph(glyph).and_then(|g| layer_of(g, id));
        let master = || font.masters.iter().find(|m| m.id == id).map_or_else(|| id.to_string(), |m| font.master_label(m).to_string());
        let title = layer.map_or_else(master, |l| layer_title(font, l));
        let nothing = self.nothing.remove(&(glyph.to_string(), id.to_string()));
        let why = match reason {
            _ if nothing => "nothing",
            UNSURE => "unsure",
            _ => "refused",
        };
        self.skip(glyph, id, &title, why, reason);
    }

    /// Makes the step with the command that finds the matching layers itself, `all`.
    fn settled(&mut self, s: &mut Session, (id, all): (&str, &str), alone: &Map<String, Value>, parts: &[Part]) -> Result<Value> {
        // A layer the glyph lacks has nothing these commands could change, but Paste makes it.
        let font = Arc::clone(&s.doc()?.font);
        let there = |part: &Part| part.take.iter().any(|id| font.glyph(&part.glyph).is_some_and(|g| layer_of(g, id).is_some()));
        if id != PASTE && !parts.iter().any(there) {
            return s.execute(id, &Value::Object(alone.clone()));
        }
        let mut every = alone.clone();
        every.insert("matchLayers".into(), json!(TOGETHER));
        match s.execute(all, &Value::Object(every)) {
            Ok(reply) => {
                self.because(&reply);
                Ok(reply)
            }
            // Pasted on its own, the layer in hand would get the shape of the master that was copied.
            Err(e) if ALL_OR_NONE.contains(&id) => Err(e),
            Err(e) => {
                // The command cannot be done with the others in view, or not at all: then this fails as well.
                let reply = s.execute(id, &Value::Object(alone.clone()))?;
                let reason = said(e)?;
                for part in parts {
                    part.take.iter().for_each(|other| self.keep_reason(&part.glyph, other, &reason));
                }
                Ok(reply)
            }
        }
    }

    /// Makes the step on the layer in hand, and then on the others of each glyph it changed.
    #[allow(clippy::too_many_arguments)]
    fn repeated(
        &mut self,
        s: &mut Session,
        was: &Font,
        id: &str,
        alone: &Map<String, Value>,
        place: &Place,
        parts: &[Part],
        free: bool,
    ) -> Result<Value> {
        let reply = s.execute(id, &Value::Object(alone.clone()))?;
        let mut other = alone.clone();
        let named = |map: &Map<String, Value>| ["points", "segments", "shapes", "anchors"].iter().any(|key| map.contains_key(*key));
        let had = named(&other) || OWN.iter().any(|key| other.contains_key(*key));
        for key in OWN {
            other.remove(*key);
        }
        if had && !named(&other) {
            // Only guides, notes or the picture were named, and they belong to one layer.
            return Ok(reply);
        }
        let runs = {
            let now = s.font()?;
            let takes = |part: &&Part| {
                let locked = was.glyph(&part.glyph).is_some_and(|glyph| glyph.info.locked);
                !locked && (free || changed(was, now, &part.glyph, &part.own))
            };
            runs(parts.iter().filter(takes))
        };
        for (layers, glyphs) in runs {
            self.add_layers(s, &glyphs, &layers)?;
            if other.contains_key("glyphs") {
                other.insert("glyphs".into(), json!(glyphs));
            }
            // One that cannot take the step fails the command for all the layers it names, so only many glyphs go together.
            if other.contains_key("layers") && glyphs.len() > 1 {
                other.insert("layers".into(), json!(layers));
                if let Ok(reply) = s.execute(id, &Value::Object(other.clone())) {
                    self.because(&reply);
                    continue;
                }
            }
            for layer in layers {
                let mut params = other.clone();
                if let Some(name) = glyphs.first() {
                    match on_layer(was, name, (place.layer.as_str(), layer.as_str()), id, params, &reply) {
                        Ok(Some(own)) => params = own,
                        Ok(None) => continue,
                        Err(why) => {
                            self.keep_reason(name, &layer, &why);
                            continue;
                        }
                    }
                }
                if params.contains_key("layers") {
                    params.insert("layers".into(), json!([layer]));
                } else {
                    params.insert("layer".into(), json!(layer));
                }
                match s.execute(id, &Value::Object(params)) {
                    Ok(reply) => self.because(&reply),
                    Err(e) => {
                        let reason = said(e)?;
                        glyphs.iter().for_each(|name| self.keep_reason(name, &layer, &reason));
                    }
                }
            }
        }
        Ok(reply)
    }

    /// Makes the step with one run of the command for all layers of a glyph.
    fn together<'p>(
        &mut self,
        s: &mut Session,
        id: &str,
        mut alone: Map<String, Value>,
        place: &Place,
        parts: impl Iterator<Item = &'p Part>,
    ) -> Result<Value> {
        for key in ["layer", "side"] {
            alone.remove(key);
        }
        alone.insert("matchLayers".into(), json!(TOGETHER));
        let font = Arc::clone(&s.doc()?.font);
        let mut out: Option<Map<String, Value>> = None;
        for (others, glyphs) in runs(parts) {
            let there = |id: &String| glyphs.iter().filter_map(|name| font.glyph(name)).all(|g| layer_of(g, id).is_some());
            let others: Vec<String> = others.into_iter().filter(there).collect();
            let layers: Vec<&String> = std::iter::once(&place.layer).chain(&others).collect();
            alone.insert("layers".into(), json!(layers));
            if alone.contains_key("glyphs") {
                alone.insert("glyphs".into(), json!(glyphs));
            }
            let reply = s.execute(id, &Value::Object(alone.clone()))?;
            self.because(&reply);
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

    /// Makes the step on the layers that are built differently from the one in hand, on each by itself.
    fn by_itself(&mut self, s: &mut Session, id: &str, alone: &Map<String, Value>, parts: &[Part]) -> Result<()> {
        let left = |part: &Part| {
            let drawn = part.leave.iter().filter(|(.., why)| *why != Differs::Empty);
            Part { glyph: part.glyph.clone(), own: part.own.clone(), take: drawn.map(|(id, ..)| id.clone()).collect(), leave: Vec::new() }
        };
        let left: Vec<Part> = parts.iter().map(left).filter(|part| !part.take.is_empty()).collect();
        let mut params = alone.clone();
        for key in ["glyph", "layer", "side"] {
            params.remove(key);
        }
        for (layers, glyphs) in runs(left.iter()) {
            params.insert("glyphs".into(), json!(glyphs));
            params.insert("layers".into(), json!(layers));
            match s.execute(id, &Value::Object(params.clone())) {
                Ok(reply) => self.because(&reply),
                Err(e) => {
                    let reason = said(e)?;
                    for name in &glyphs {
                        layers.iter().for_each(|layer| self.keep_reason(name, layer, &reason));
                    }
                }
            }
        }
        Ok(())
    }

    /// [`EveryMaster::together`] for the sets of layers that a step names. The layers `rest`, with their glyphs, get the command as
    /// it is.
    fn together_listed(
        &mut self,
        s: &mut Session,
        id: &str,
        map: &Map<String, Value>,
        parts: &[Part],
        rest: BTreeMap<Vec<&str>, Vec<&str>>,
    ) -> Result<Value> {
        let mut by: BTreeMap<&str, Vec<&Part>> = BTreeMap::new();
        for part in parts {
            by.entry(part.own.as_str()).or_default().push(part);
        }
        let mut out = Map::new();
        let mut add = |reply: Value| match reply {
            Value::Object(reply) if out.is_empty() => out = reply,
            Value::Object(reply) => add_up(&mut out, reply),
            _ => {}
        };
        for (own, parts) in by {
            let place = Place { layer: own.to_string(), glyphs: parts.iter().map(|part| part.glyph.clone()).collect() };
            add(self.together(s, id, map.clone(), &place, parts.iter().copied())?);
        }
        for (layers, glyphs) in rest {
            let mut params = map.clone();
            params.insert("layers".into(), json!(layers));
            if params.contains_key("glyphs") {
                params.insert("glyphs".into(), json!(glyphs));
            }
            add(s.execute(id, &Value::Object(params))?);
        }
        out.remove("selection");
        Ok(Value::Object(out))
    }

    fn twin(
        &mut self,
        s: &mut Session,
        font: &Font,
        (id, all): (&str, &str),
        alone: &Map<String, Value>,
        place: &Place,
        parts: &[Part],
    ) -> Result<Value> {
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
                // The paths that were selected are gone.
                if let (Some(out), [name]) = (reply.as_object_mut(), place.glyphs.as_slice()) {
                    out.insert("selection".into(), json!({"glyph": name, "layer": place.layer}));
                }
                return Ok(reply);
            }
        }
        self.repeated(s, font, id, alone, place, parts, false)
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
        self.because(&reply);
        let reasons = std::mem::take(&mut self.reasons);
        let open = |name: &&String| font.glyph(name).is_some_and(|glyph| !glyph.info.locked);
        for name in place.glyphs.iter().filter(open) {
            for id in &masters {
                match reasons.get(&(name.clone(), id.clone())) {
                    _ if changed(font, s.font()?, name, id) => self.took(name, id),
                    Some(reason) => self.refused_one(font, name, id, reason),
                    None => {}
                }
            }
            let Some(glyph) = font.glyph(name) else { continue };
            let Some(own) = layer_of(glyph, &place.layer) else { continue };
            // The layer in hand may itself be one between the masters.
            for layer in std::iter::once(own).chain(blends_with(glyph, own)).filter(|l| !l.is_master_layer()) {
                match s.execute(id, &json!({"glyph": name, "layer": layer.id})) {
                    Ok(_) if layer.id == own.id || !changed(font, s.font()?, name, &layer.id) => {}
                    Ok(_) => self.took(name, &layer.id),
                    Err(e) => self.refused_one(font, name, &layer.id, &said(e)?),
                }
            }
            for other in blends_with(glyph, own).filter(|other| differs(other, own, false).is_some_and(|why| why != Differs::Empty)) {
                if changed(font, s.font()?, name, &other.id) {
                    self.replaced.push(json!({"glyph": name, "layer": other.id, "name": layer_title(font, other)}));
                }
            }
        }
        Ok(reply)
    }
}

/// The layers `layers` of `glyphs` that are in no [`Part`]: those that are no source of their glyph, such as color layers and kept
/// versions, and those that aren't there, of which the command says so itself. The glyphs by these layers.
fn unmatched<'a>(font: &Font, glyphs: &[&'a str], layers: &[&'a str]) -> BTreeMap<Vec<&'a str>, Vec<&'a str>> {
    let mut out: BTreeMap<Vec<&str>, Vec<&str>> = BTreeMap::new();
    for name in glyphs {
        let source = |id: &str| font.glyph(name).and_then(|glyph| layer_of(glyph, id)).is_some_and(Layer::is_source_layer);
        let rest: Vec<&str> = layers.iter().copied().filter(|id| !source(id)).collect();
        if !rest.is_empty() {
            out.entry(rest).or_default().push(name);
        }
    }
    out
}

/// Whether the layer `id` of `glyph` is another one in `now` than in `was`. An empty layer that was added is no change, nor is a mark.
fn changed(was: &Font, now: &Font, glyph: &str, id: &str) -> bool {
    match (was.glyph(glyph).and_then(|g| layer_of(g, id)), now.glyph(glyph).and_then(|g| layer_of(g, id))) {
        (Some(was), Some(now)) => was != now && !marks::only_marks_differ(was, now),
        (None, Some(made)) => !(made.shapes.is_empty() && made.anchors.is_empty()),
        (Some(_), None) => true,
        (None, None) => false,
    }
}

/// The glyphs of `parts` by the layers that take the step too: those that go to the same ones go together, so that a selection
/// of thousands makes a few steps.
fn runs<'p>(parts: impl Iterator<Item = &'p Part>) -> Vec<(Vec<String>, Vec<String>)> {
    let mut runs: Vec<(Vec<String>, Vec<String>)> = Vec::new();
    let mut at: HashMap<&[String], usize> = HashMap::new();
    for part in parts {
        let run = *at.entry(part.take.as_slice()).or_insert_with(|| {
            runs.push((part.take.clone(), Vec::new()));
            runs.len().saturating_sub(1)
        });
        if let Some((_, glyphs)) = runs.get_mut(run) {
            glyphs.push(part.glyph.clone());
        }
    }
    runs
}

/// Puts `font`, an earlier one of the active document, back as it was.
fn put_font(s: &mut Session, font: &Arc<Font>) -> Result<()> {
    let doc = s.doc_mut()?;
    if !Arc::ptr_eq(&doc.font, font) {
        doc.font = Arc::clone(font);
        doc.bump_revision();
    }
    Ok(())
}

/// What a lock is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lock {
    Component,
    Path,
}

impl Lock {
    fn on(self, shape: &Shape) -> bool {
        match (self, shape) {
            (Lock::Component, Shape::Component(component)) => component.info.locked,
            (Lock::Path, Shape::Path(path)) => path.info.locked,
            _ => false,
        }
    }

    fn kind(self, shape: &Shape) -> bool {
        matches!((self, shape), (Lock::Component, Shape::Component(_)) | (Lock::Path, Shape::Path(_)))
    }
}

/// The locks of the parts that the command `id` passes over. Remove Overlap and the booleans pass over none and leave the whole glyph
/// alone where they would change a locked path; every other command changes what is locked like anything else.
pub fn respects(id: &str) -> Option<Lock> {
    match id {
        "component.decompose" | "component.flatten" | "glyph.decomposeGlyph" | "glyph.setComponents" => Some(Lock::Component),
        "path.transformations" | "transform.mirrorHorizontal" | "transform.mirrorVertical" => Some(Lock::Component),
        "transform.reverseScale" | "transform.rotateClockwise" | "transform.rotateCounterclockwise" | "transform.scale" => Some(Lock::Component),
        "path.detectComponent" | "path.erase" | "path.findIntersections" | "path.setNodes" | "path.simplify" => Some(Lock::Path),
        _ => None,
    }
}

/// What is locked in one glyph, of the paths or components a step is about: their places in the list of shapes, on the layers
/// that take part.
#[derive(Clone, Debug, PartialEq)]
pub struct Locks {
    pub glyph: String,
    /// The layer in hand, and what is locked on it.
    pub own: String,
    pub here: BTreeSet<usize>,
    /// What is locked on another layer and not on the one in hand, by the layer's id.
    pub elsewhere: Vec<(String, BTreeSet<usize>)>,
    /// How many paths or components the step is about.
    pub of: usize,
}

impl Locks {
    /// Everything that is locked, here or elsewhere.
    pub fn every(&self) -> BTreeSet<usize> {
        self.elsewhere.iter().flat_map(|(_, list)| list).chain(&self.here).copied().collect()
    }

    /// Whether there is something the step is about, and all of it is locked.
    pub fn is_all(&self) -> bool {
        self.of > 0 && self.every().len() == self.of
    }

    fn of(font: &Font, lock: Lock, params: &Map<String, Value>, part: &Part) -> Option<Locks> {
        let glyph = font.glyph(&part.glyph)?;
        let own = layer_of(glyph, &part.own)?;
        let named = named_shapes(params);
        let about = |at: usize| named.as_ref().is_none_or(|named| named.contains(&at));
        let on = |layer: &Layer| -> BTreeSet<usize> {
            layer.shapes.iter().enumerate().filter(|(at, shape)| about(*at) && lock.on(shape)).map(|(at, _)| at).collect()
        };
        let here = on(own);
        let elsewhere = part.take.iter().filter_map(|id| Some((id.clone(), &on(layer_of(glyph, id)?) - &here)));
        Some(Locks {
            glyph: part.glyph.clone(),
            own: part.own.clone(),
            elsewhere: elsewhere.filter(|(_, list)| !list.is_empty()).collect(),
            of: own.shapes.iter().enumerate().filter(|(at, shape)| about(*at) && lock.kind(shape)).count(),
            here,
        })
    }
}

/// What is locked in the glyphs of `font` that the step `id` with `params` is about, when it is a building one that respects
/// locks: on the layer in hand and, unless `matchLayers: false` keeps the step there, on those that match it.
pub fn locks(font: &Font, id: &str, params: &Map<String, Value>) -> Vec<Locks> {
    let Some(lock) = respects(id).filter(|_| goes(id, params).is_some()) else { return Vec::new() };
    let mut map = params.clone();
    let kept = map.remove("matchLayers") == Some(Value::Bool(false));
    let Some(place) = Place::of(font, &map) else { return Vec::new() };
    let part = |glyph: &String| {
        let mut part = Part::of(font, glyph, &place.layer, Some(names_parts(&map)), false);
        if kept {
            part.take.clear();
        }
        Locks::of(font, lock, &map, &part)
    };
    place.glyphs.iter().filter_map(part).collect()
}

/// The places of the shapes that `params` name, by themselves or by a node; `None` when the step is about all of them.
fn named_shapes(params: &Map<String, Value>) -> Option<BTreeSet<usize>> {
    let index = |v: &Value| usize::try_from(v.as_u64()?).ok();
    let list = |key: &str| params.get(key).and_then(Value::as_array).into_iter().flatten();
    let mut out: BTreeSet<usize> = ["components", "shapes"].iter().flat_map(|key| list(key)).filter_map(index).collect();
    out.extend(["points", "segments"].iter().flat_map(|key| list(key)).filter_map(|at| index(at.get(0)?)));
    out.extend(params.get("component").and_then(index));
    let named = ["anchors", "annotations", "component", "components", "guides", "points", "segments", "shapes"];
    // The components of `glyph.setComponents` are names.
    let names = list("components").any(Value::is_string);
    (!names && named.iter().any(|key| names_some(params, key))).then_some(out)
}

/// Whether `params` name something under `key`, a list or a single one.
fn names_some(params: &Map<String, Value>, key: &str) -> bool {
    params.get(key).is_some_and(|v| v.as_array().map_or(!v.is_null(), |list| !list.is_empty()))
}

/// Glyph, layer, and the shapes that are locked there during the step, in their order, each with whether it got the lock.
type LentLayer = (String, String, Vec<(Shape, bool)>);

/// The locks that a step's layers got from each other, to be taken off again.
#[derive(Default)]
struct Lent {
    layers: Vec<LentLayer>,
    /// The layer in hand got one.
    in_hand: bool,
}

impl Lent {
    /// Locks on each layer of `parts` what is locked on another layer of the same part, for a command that respects the lock `lock`.
    /// Also what the step doesn't name: it may be in the way of what it does.
    fn to(s: &mut Session, lock: Option<Lock>, parts: &[Part]) -> Result<Lent> {
        let Some(lock) = lock else { return Ok(Lent::default()) };
        let mut lent = Lent::default();
        let mut places: Vec<BTreeSet<usize>> = Vec::new();
        {
            let font = s.font()?;
            let all = Map::new();
            for part in parts {
                let Some(every) = Locks::of(font, lock, &all, part).map(|locks| locks.every()).filter(|every| !every.is_empty()) else { continue };
                // A locked glyph takes no edit, and no step changes it.
                let Some(glyph) = font.glyph(&part.glyph).filter(|glyph| !glyph.info.locked) else { continue };
                for id in std::iter::once(&part.own).chain(&part.take) {
                    let Some(layer) = layer_of(glyph, id) else { continue };
                    let own: BTreeSet<usize> = layer.shapes.iter().enumerate().filter(|(_, shape)| lock.on(shape)).map(|(at, _)| at).collect();
                    let more = &every - &own;
                    if more.is_empty() {
                        continue;
                    }
                    let locked = |at: &usize| {
                        let mut shape = layer.shapes.get(*at)?.clone();
                        set_lock(&mut shape, true);
                        Some((shape, more.contains(at)))
                    };
                    lent.in_hand |= *id == part.own;
                    lent.layers.push((part.glyph.clone(), id.clone(), every.iter().filter_map(locked).collect()));
                    places.push(more);
                }
            }
        }
        if !places.is_empty() {
            s.edit("Lock", |font| {
                for ((name, id, ..), places) in lent.layers.iter().zip(&places) {
                    let mut glyph = font.glyph_mut(name)?;
                    let Some(layer) = glyph.layers.iter_mut().find(|l| l.id == *id) else { continue };
                    for (_, shape) in layer.shapes.iter_mut().enumerate().filter(|(at, _)| places.contains(at)) {
                        set_lock(shape, true);
                    }
                }
                Ok(())
            })?;
        }
        Ok(lent)
    }

    /// Takes these locks off again, and no other: neither one that was there nor one the step made. A command that respects a lock
    /// leaves the shape as it is and among the others in its order, so it is found by comparing, two that are alike by their
    /// order.
    fn take_back(self, s: &mut Session) -> Result<()> {
        if self.layers.is_empty() {
            return Ok(());
        }
        s.edit("Unlock", |font| {
            for (name, id, mut locked) in self.layers {
                let mut glyph = font.glyph_mut(&name)?;
                let Some(layer) = glyph.layers.iter_mut().find(|l| l.id == id) else { continue };
                for shape in &mut layer.shapes {
                    let Some(at) = locked.iter().position(|(kept, _)| kept == shape) else { continue };
                    if locked.remove(at).1 {
                        set_lock(shape, false);
                    }
                }
            }
            Ok(())
        })
    }
}

fn set_lock(shape: &mut Shape, on: bool) {
    match shape {
        Shape::Path(path) => path.info.locked = on,
        Shape::Component(component) => component.info.locked = on,
        _ => {}
    }
}

/// Adds the reply `more` of a step for other glyphs to `out`: lists go on, numbers add up.
fn add_up(out: &mut Map<String, Value>, more: Map<String, Value>) {
    for (key, value) in more {
        match (out.get_mut(&key), value) {
            // A glyph may be in several sets of layers.
            (Some(Value::Array(list)), Value::Array(more)) if ["glyphs", "skipped"].contains(&key.as_str()) => {
                let known: HashSet<String> = list.iter().map(Value::to_string).collect();
                list.extend(more.into_iter().filter(|entry| !known.contains(&entry.to_string())));
            }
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

/// Whether `reply` says that a locked path kept a merge from a glyph.
fn holds(reply: &Value) -> bool {
    let mut skipped = reply.get("skipped").and_then(Value::as_array).into_iter().flatten();
    skipped.any(|entry| entry.get("reason").and_then(Value::as_str) == Some(LOCKED_PATH))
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

#[cfg(test)]
#[path = "every_master_made_up.rs"]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod made_up;

#[cfg(test)]
#[path = "every_master_search_tests.rs"]
mod search;
