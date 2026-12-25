//! The same edit, by the same addresses, on the other layers of the glyph that interpolate with the
//! edited one, in the edit's undo step: `matchLayers` of Add Node, Delete, Make Node First,
//! Reverse Contours (M9.35, row `edit.toggleMatchWhenEditing`), Move and Reshape Segment, and the
//! "in All Masters" commands (M3.52, [`super::masters`]). The Select All Layers tool sends both
//! forms (`glyphcraft_tools::all_layers`).
//!
//! - `matchLayers` is `true`, or a list of layer ids: then a command that only moves something ([`moves`])
//!   reaches only those of the matching layers, and a command that adds or takes away nodes reaches them all, so that
//!   the layers stay compatible. `"together"` leaves out the alternates of another range than the edited layer's
//!   (`everyMaster` of `command.batch`, [`crate::cmd::every_master`]).
//! - A layer takes part when it is a master, intermediate or alternate layer and the edited side of
//!   it has the edited layer's shapes and node types ([`super::signature`]), in the same order of the
//!   lists, since the edit names nodes by their index. With `matchLayers`, a
//!   backup layer and the background match nothing; an "in All Masters" command edits the side its
//!   targets name, and takes its addresses from any layer.
//! - A master or intermediate layer that does not match is left alone and named in the result. An
//!   alternate layer may be drawn differently, so it is left alone unnamed, as is a layer with no
//!   shapes yet.
//! - What depends on the drawing (the parameter a segment is split at, the new type of a toggled
//!   node, how nodes pair up) is settled on the edited layer and repeated on the others, so the
//!   layers stay compatible.
//! - After the edit every matched layer must have the edited layer's shapes and node types again;
//!   otherwise, as when one layer refuses the edit, the whole edit is refused. With `"together"` only that layer is put
//!   back and listed in `skipped` with `why: "refused"`, and the others keep the edit.

use std::cell::RefCell;
use std::collections::BTreeMap;

use glyphcraft_geom::CutAxis;
use glyphcraft_interp::labels::layer_title;
use glyphcraft_model::{Font, Layer, LayerParts, LayerPartsMut, LayerSide, Shape};
use serde_json::{Value, json};

use super::{Sig, signature};
use crate::params::{Params, Targets};
use crate::{EngineError, Result};

/// How the id of a command that edits every matching layer ends.
const IN_ALL_MASTERS: &str = "InAllMasters";

/// The value of `matchLayers` that reaches the layers which blend with the edited one, and no alternate of another range.
pub(in crate::cmd) const TOGETHER: &str = "together";

/// Whether `p` asks for the layers that blend with the edited one ([`TOGETHER`]).
pub(in crate::cmd) fn is_together(p: &Params) -> bool {
    p.get("matchLayers").and_then(Value::as_str) == Some(TOGETHER)
}

/// How a layer is built differently from another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::cmd) enum Differs {
    Empty,
    /// The lists of one path begin at different nodes.
    Start,
    Shapes,
}

impl Differs {
    /// The word a reply says it with.
    pub fn word(self) -> &'static str {
        match self {
            Differs::Empty => "empty",
            Differs::Start => "start",
            Differs::Shapes => "shapes",
        }
    }

    pub fn reason(self) -> &'static str {
        match self {
            Differs::Empty => "it is empty",
            Differs::Start => "one of the two lists a path from a handle on; Make Node First on that path's start node puts it right",
            Differs::Shapes => "its shapes or node types differ from the edited layer's",
        }
    }
}

/// How the foreground of `layer` is built differently from that of `edited`; `None` when both are built the same. With
/// `by_place`, for an edit that names nodes by their place, the lists must begin at the same node as well.
pub(in crate::cmd) fn differs(layer: &Layer, edited: &Layer, by_place: bool) -> Option<Differs> {
    differs_from(edited, by_place)(layer)
}

/// [`differs`] for many layers beside one that is `edited`, whose drawing is gone through once.
pub(in crate::cmd) fn differs_from(edited: &Layer, by_place: bool) -> impl Fn(&Layer) -> Option<Differs> + use<> {
    let sig = signature(edited.parts(LayerSide::Foreground));
    move |layer| {
        let own = signature(layer.parts(LayerSide::Foreground));
        if own == sig {
            None
        } else if own.is_empty() {
            Some(Differs::Empty)
        } else if own.len() == sig.len() && own.iter().zip(&sig).all(|(a, b)| a.same_from_start(b)) {
            by_place.then_some(Differs::Start)
        } else {
            Some(Differs::Shapes)
        }
    }
}

/// The commands beside `selection.` and `transform.` that only move, turn or size what there is ([`moves`]). They keep every
/// path, node and component and its kind, which is all that [`difference`] looks at. Corner or smooth is none of that, and
/// moves handles; so does alignment with components.
const MOVES: &[&str] = &[
    "capComponent.setScale",
    "component.disableAutomaticAlignment",
    "component.enableAutomaticAlignment",
    "component.setInstanceLocation",
    "component.setTransform",
    "cornerComponent.setScale",
    "filter.adjustStems",
    "filter.changeWeight",
    "filter.changeXHeight",
    "filter.condenseExtend",
    "fitCurve.applyStep",
    "fitCurve.balanceHandles",
    "fitCurve.decrease",
    "fitCurve.increase",
    "fitCurve.setHandleLength",
    "glyph.transformMetrics",
    "path.alignNodesToExtremes",
    "path.harmonizeHandles",
    "path.harmonizeNodes",
    "path.makeParallel",
    "path.reshapeSegment",
    "path.roundCoordinates",
    "path.scaleToSameSize",
    "path.setCurveTension",
    "path.slideNode",
    "path.spacePoints",
    "path.toggleNodeType",
    "path.toggleNodeTypeInAllMasters",
    "path.toggleNodeTypeKeepingOutline",
    "path.toggleSuperSmooth",
    "path.transformations",
    "smartComponent.setValue",
    "spacing.autoSpace",
    "spacing.centerInWidth",
];

/// Whether the command `id` moves what there is, and adds or takes away nothing. What it is given can say otherwise:
/// [`crate::cmd::every_master::only_moves`].
pub fn moves(id: &str) -> bool {
    id.starts_with("selection.") || id.starts_with("transform.") || MOVES.contains(&id)
}

/// Whether `p` belongs to an "in All Masters" command.
fn all_masters(p: &Params) -> bool {
    p.command().ends_with(IN_ALL_MASTERS)
}

/// The undo label of the command of `p`, whose one-layer form is labelled `base`.
pub(in crate::cmd) fn undo_label(p: &Params, base: &str) -> String {
    if all_masters(p) { format!("{base} in All Masters") } else { base.to_string() }
}

/// What is edited beside the layer the targets name.
#[derive(Default)]
pub(in crate::cmd) struct Plan {
    glyph: String,
    side: LayerSide,
    /// The edited layer's id.
    source: String,
    /// The ids of the layers that take the same edit.
    layers: Vec<String>,
    /// The layers left alone, for the reply.
    skipped: Vec<Value>,
    /// A layer that cannot take the edit is put back and the others keep it ([`TOGETHER`]).
    together: bool,
    /// The layers that were put back, by their ids, each with the reason.
    refused: RefCell<Vec<(String, String)>>,
}

/// Why a layer whose edited side is `parts` does not take the edits of a layer with the shapes `sig` that name
/// `anchors`; `None` when it does.
fn difference(parts: LayerParts, sig: &[Sig], anchors: &[String]) -> Option<String> {
    let own = signature(parts);
    if own != sig {
        let same = own.len() == sig.len() && own.iter().zip(sig).all(|(a, b)| a.same_from_start(b));
        return Some(if same {
            "one of the two lists a path from a handle on; Make Node First on that path's start node puts it right".into()
        } else {
            "its shapes or node types differ from the edited layer's".into()
        });
    }
    anchors.iter().find(|a| parts.anchor(a).is_none()).map(|name| format!("it has no anchor `{name}`"))
}

/// Whether a layer that does not match is named to the user: a master or intermediate layer with shapes.
fn is_named(layer: &Layer, side: LayerSide) -> bool {
    layer.info.attrs.axis_rules.is_empty() && !layer.parts(side).shapes.is_empty()
}

/// What `matchLayers` does with a layer when another one of its glyph is edited.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayerMatch {
    /// It is the edited layer.
    Edited,
    /// It takes the same edits.
    Matched,
    /// It is left alone, for `reason`; `named` when a command lists it in `skipped`.
    LeftAlone { reason: String, named: bool },
}

/// What `matchLayers` does with `layer` while `side` of `edited`, a layer of the same glyph, is edited.
pub fn layer_match(layer: &Layer, edited: &Layer, side: LayerSide) -> LayerMatch {
    let left = |reason: &str, named: bool| LayerMatch::LeftAlone { reason: reason.into(), named };
    if layer.id == edited.id {
        LayerMatch::Edited
    } else if side != LayerSide::Foreground {
        left("the background is edited on its own", false)
    } else if !edited.is_source_layer() {
        left("the edited layer is not a master, intermediate or alternate layer", false)
    } else if !layer.is_source_layer() {
        left("it is not a master, intermediate or alternate layer", false)
    } else {
        match difference(layer.parts(side), &signature(edited.parts(side)), &[]) {
            None => LayerMatch::Matched,
            Some(reason) => LayerMatch::LeftAlone { reason, named: is_named(layer, side) },
        }
    }
}

impl Plan {
    /// The layers that match the one `t` names, before the edit; `None` without `matchLayers` in a command for one
    /// layer.
    pub(in crate::cmd) fn of(font: &Font, p: &Params, t: &Targets) -> Result<Option<Plan>> {
        let all = all_masters(p);
        let listed = p.get("matchLayers").and_then(Value::as_array);
        let together = is_together(p);
        if !all && !together && listed.is_none() && !p.bool_or("matchLayers", false)? {
            return Ok(None);
        }
        let r = t.resolve(font)?;
        let mut plan = Plan { glyph: r.glyph.name.clone(), side: t.side, source: r.layer.id.clone(), together, ..Plan::default() };
        if !all && (t.side != LayerSide::Foreground || !r.layer.is_source_layer()) {
            return Ok(Some(plan));
        }
        let sig = signature(r.parts);
        let only = listed.filter(|_| moves(p.command()));
        let named = |l: &Layer| only.is_none_or(|ids| ids.iter().any(|id| id.as_str() == Some(l.id.as_str())));
        let rules = &r.layer.info.attrs.axis_rules;
        let set = |l: &Layer| !together || l.info.attrs.axis_rules == *rules;
        // An anchor is found by its name, so a layer without it can take all the rest.
        let anchors: &[String] = if together { &[] } else { &t.anchors };
        for layer in r.glyph.layers.iter().filter(|l| l.id != plan.source && l.is_source_layer() && named(l) && set(l)) {
            let Some(reason) = difference(layer.parts(t.side), &sig, anchors) else {
                plan.layers.push(layer.id.clone());
                continue;
            };
            if is_named(layer, t.side) {
                let name = layer_title(font, layer);
                plan.skipped.push(json!({"glyph": plan.glyph, "layer": layer.id, "reason": format!("{name}: {reason}")}));
            }
        }
        Ok(Some(plan))
    }

    /// Takes out of the match each layer `why` gives a reason against; a master or intermediate
    /// layer is then listed as skipped.
    pub(in crate::cmd) fn leave_out(&mut self, font: &Font, why: impl Fn(&Layer) -> Option<String>) {
        let Some(g) = font.glyph(&self.glyph) else { return };
        for layer in &g.layers {
            if !self.layers.contains(&layer.id) {
                continue;
            }
            let Some(reason) = why(layer) else { continue };
            self.layers.retain(|id| *id != layer.id);
            if layer.info.attrs.axis_rules.is_empty() {
                let name = layer_title(font, layer);
                self.skipped.push(json!({"glyph": self.glyph, "layer": layer.id, "reason": format!("{name}: {reason}")}));
            }
        }
    }

    /// The matched layers.
    pub(in crate::cmd) fn layers<'f>(&self, font: &'f Font) -> Vec<&'f Layer> {
        font.glyph(&self.glyph).map(|g| g.layers.iter().filter(|l| self.layers.contains(&l.id)).collect()).unwrap_or_default()
    }

    /// Where a cut goes on every matched layer, by the layers' ids: what `f` finds for each. A layer on which a level or upright
    /// cut can't stay so refuses the whole edit, since the layers would no longer match.
    pub(in crate::cmd) fn carry_cut<T>(
        &self,
        font: &Font,
        p: &Params,
        f: impl Fn(&Layer) -> std::result::Result<std::result::Result<T, CutAxis>, String>,
    ) -> Result<BTreeMap<String, T>> {
        let mut out = BTreeMap::new();
        for layer in self.layers(font) {
            let name = layer_title(font, layer);
            let cut = f(layer).map_err(|m| p.bad(format!("{name}: {m}")))?;
            let cut = cut.map_err(|axis| {
                p.bad(match axis {
                    CutAxis::Level => format!("no level line crosses the same sides in {name}. Nothing was changed"),
                    CutAxis::Upright => format!("no upright line crosses the same sides in {name}. Nothing was changed"),
                })
            })?;
            out.insert(layer.id.clone(), cut);
        }
        Ok(out)
    }

    /// `t` on every matched layer. Guides, annotations and hints belong to one layer: `t` without them, and nothing when
    /// it names nothing else.
    pub(in crate::cmd) fn targets(&self, t: &Targets) -> Vec<Targets> {
        let mut outline = t.clone();
        outline.guides.clear();
        outline.annotations.clear();
        if t.has_lists() && !outline.has_lists() {
            return Vec::new();
        }
        let on = |id: &String| {
            let mut at = outline.clone();
            at.layer = Some(id.clone());
            at
        };
        self.layers.iter().map(on).collect()
    }

    /// Makes the edit `f` on every matched layer: `f` gets `t` naming that layer. An edit that changes shapes is
    /// followed by [`Plan::check`].
    pub(in crate::cmd) fn apply_targets(
        &self,
        font: &mut Font,
        p: &Params,
        t: &Targets,
        mut f: impl FnMut(&mut Font, &Targets) -> Result<()>,
    ) -> Result<()> {
        for id in &self.layers {
            let mut at = t.clone();
            at.layer = Some(id.clone());
            let was = if self.together { font.glyph(&self.glyph).and_then(|g| g.layers.iter().find(|l| l.id == *id)).cloned() } else { None };
            if let Err(e) = f(font, &at) {
                if let Some(was) = was.filter(|_| !matches!(e, EngineError::Cancelled)) {
                    if let Some(layer) = font.glyph_mut(&self.glyph)?.layers.iter_mut().find(|l| l.id == *id) {
                        *layer = was;
                    }
                    self.refused.borrow_mut().push((id.clone(), message(e)));
                    continue;
                }
                let name = font.glyph(&self.glyph).and_then(|g| g.layers.iter().find(|l| l.id == *id)).map(|l| layer_title(font, l));
                return Err(p.bad(format!("matching layer {}: {}", name.unwrap_or_else(|| id.clone()), message(e))));
            }
        }
        Ok(())
    }

    /// Makes the edit `f` on every matched layer, after it was made on the edited one. `f` gets the layer's id and
    /// its edited side.
    pub(in crate::cmd) fn apply(
        &self,
        font: &mut Font,
        p: &Params,
        mut f: impl FnMut(&str, &mut LayerPartsMut) -> std::result::Result<(), String>,
    ) -> Result<()> {
        self.apply_layers(font, p, |layer| {
            let id = layer.id.clone();
            f(&id, &mut layer.parts_mut(self.side))
        })
    }

    /// [`Plan::apply`] for an edit of more than one side of the layer, such as its hints.
    pub(in crate::cmd) fn apply_layers(
        &self,
        font: &mut Font,
        p: &Params,
        mut f: impl FnMut(&mut Layer) -> std::result::Result<(), String>,
    ) -> Result<()> {
        if self.layers.is_empty() {
            return Ok(());
        }
        let names: Vec<(String, String)> = {
            let g = font.glyph(&self.glyph).ok_or_else(|| p.bad(format!("there is no glyph `{}`", self.glyph)))?;
            g.layers.iter().filter(|l| self.layers.contains(&l.id)).map(|l| (l.id.clone(), layer_title(font, l))).collect()
        };
        let mut g = font.glyph_mut(&self.glyph)?;
        let edited: Option<Vec<Sig>> = g.layers.iter().find(|l| l.id == self.source).map(|l| signature(l.parts(self.side)));
        for (id, name) in names {
            let Some(layer) = g.layers.iter_mut().find(|l| l.id == id) else { continue };
            let was = self.together.then(|| layer.clone());
            let made = f(layer);
            let differs = Some(signature(layer.parts(self.side))) != edited;
            match (made, was) {
                (Ok(()), _) if !differs => {}
                (made, Some(was)) => {
                    *layer = was;
                    let why = made.err().unwrap_or_else(|| "the result would be built differently from the edited layer's".into());
                    self.refused.borrow_mut().push((id, why));
                }
                (Err(m), None) => return Err(p.bad(format!("matching layer {name}: {m}"))),
                (Ok(()), None) => return Err(incompatible(p, &name)),
            }
        }
        Ok(())
    }

    /// Refuses the edit when a matched layer no longer has the edited layer's shapes and node types.
    pub(in crate::cmd) fn check(&self, font: &Font, p: &Params) -> Result<()> {
        let Some(g) = font.glyph(&self.glyph) else { return Ok(()) };
        let edited: Option<Vec<Sig>> = g.layers.iter().find(|l| l.id == self.source).map(|l| signature(l.parts(self.side)));
        match self.layers(font).into_iter().find(|l| Some(signature(l.parts(self.side))) != edited) {
            Some(layer) => Err(incompatible(p, &layer_title(font, layer))),
            None => Ok(()),
        }
    }

    /// The matched and skipped layers, added to the reply.
    pub(in crate::cmd) fn report(plans: Vec<Plan>, reply: &mut Value) {
        let Some(out) = reply.as_object_mut() else { return };
        let (mut matched, mut skipped) = (Vec::new(), Vec::new());
        for plan in plans {
            let refused = plan.refused.into_inner();
            let took = plan.layers.iter().filter(|id| !refused.iter().any(|(layer, _)| layer == *id));
            matched.extend(took.map(|id| json!({"glyph": plan.glyph, "layer": id})));
            skipped.extend(plan.skipped);
            skipped.extend(refused.into_iter().map(|(id, why)| json!({"glyph": plan.glyph, "layer": id, "why": "refused", "reason": why})));
        }
        out.insert("matched".into(), Value::Array(matched));
        out.insert("skipped".into(), Value::Array(skipped));
    }
}

fn incompatible(p: &Params, layer: &str) -> EngineError {
    p.bad(format!("after the edit, layer {layer} would no longer match the edited one; edit the layers one at a time"))
}

/// What `e` says, without the name of the command.
fn message(e: EngineError) -> String {
    match e {
        EngineError::BadParams { message, .. } => message,
        other => other.to_string(),
    }
}

/// The path at `shape` of a matched layer.
pub(super) fn path_at<'a>(parts: &'a mut LayerPartsMut, shape: usize) -> std::result::Result<&'a mut glyphcraft_model::Path, String> {
    match parts.shapes.get_mut(shape) {
        Some(Shape::Path(path)) => Ok(path),
        _ => Err(format!("shape {shape} is not a path")),
    }
}
