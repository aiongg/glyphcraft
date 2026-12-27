//! Cap components (`capComponent.*`): attach a cap glyph to the two nodes that end a stroke,
//! decompose it, swap its glyph, scale it, choose its alignment and its place along the stem, and turn Fit on or off.
//!
//! A cap component is a `Cap` hint on the layer (`glyphcraft_model::attach`); outline resolution
//! fits it into the path. Commands address caps by their position in the layer's hint list
//! (`caps: [indices]`) and nodes in the model's order (`points: [[shape, node]]`); the hint
//! counts a closed path's nodes in the file's order, start node last, as a corner's does. Caps
//! live on the foreground only. An edit keeps every other key of the stored hint and its
//! spelling.

pub use glyphcraft_engine_base::cmd::attach_cap::*;

use glyphcraft_model::attach::{self, CAP_FIT_BIT, CapHint, MAX_CAP_SCALE};
use glyphcraft_model::corner::CornerAlignment;
use glyphcraft_model::plist::{Dict, Number, Str, Value as Plist};
use glyphcraft_model::{Font, Hint, LayerSide, MAX_COORDINATE, MAX_LAYER_HINTS, Shape};
use serde_json::{Value, json};

use super::attachment_match::{Attached, edit_matched};
use super::corner::{file_index, pair, parse_flip, parse_mode, set_entry};
use super::node::{Plan, with_matched};
use super::*;
use crate::params::{Params, TargetKind, Targets};

const NO_LISTS: &str = "addresses caps with `caps` and takes no target lists";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "capComponent.add",
            "Add Cap Component",
            [],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), points: [[shape, node], [shape, node]], cap: name, matchLayers?: bool} attaches the cap glyph `cap` (its name starts with _cap.) to two neighboring on-curve nodes of one path, given in either order: the stroke end between them is replaced by the cap's open path. It is stored on the first of the two in path order, aligned to both sides, with Fit on: it is as wide as the stroke end in every layer. `capComponent.setFit` and `capComponent.setAlignment` change that. Two nodes on different paths, nodes that are not neighbors and an off-curve node are refused. A pair that already holds a cap gets the new one in its place. Foreground only; at most 4,096 hints per layer. A locked glyph refuses it. matchLayers: the cap also goes onto the same two nodes of every other master, intermediate and alternate layer whose foreground has this layer's shapes and node types; the master and intermediate layers that differ are listed in `skipped` and left alone; one undo step → {glyph, layer, caps: [hint index], replaced: bool, warning?: why the layer's caps cannot be fitted, selection: {glyph, layer, caps}, matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
            has_doc,
            add
        )
        .targets(&[TargetKind::Points]),
        cmd!(
            "capComponent.decompose",
            "Decompose Cap",
            [],
            None,
            "{glyph: name, layer?: id, caps?: [hint indices] (default: every cap of the layer)} fits the chosen caps into their paths and removes them; the other caps and corners keep their nodes. A cap that cannot be fitted (its glyph is missing, its stem end has zero length, the scale is too large) is an error and nothing changes → {glyph, layer, decomposed: number, selection: {glyph, layer}}",
            has_doc,
            decompose
        ),
        cmd!(
            "capComponent.setFit",
            "Fit Cap to Stroke",
            [],
            None,
            "{glyph: name, layer?: id, caps: [hint indices], fit: bool, matchLayers?: bool} turns Fit on or off: with Fit on, the cap's horizontal scale is the width of the stroke end over the cap's own width (node1 to node2, or without them from one end of its path to the other; its drawn width, then its advance width, when that is 0) and the stored horizontal scale is kept but not used; matchLayers: the same change also goes to the cap on the same nodes of every other master, intermediate and alternate layer whose foreground has this layer's shapes and node types, in the same undo step; a master or intermediate layer that differs or has no such cap is left alone and listed in `skipped` → {glyph, layer, caps, warning?, selection: {glyph, layer, caps}, matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
            has_doc,
            set_fit
        ),
        cmd!(
            "capComponent.setGlyph",
            "Replace Cap Component",
            [],
            None,
            "{glyph: name, layer?: id, caps: [hint indices], cap: name, matchLayers?: bool} gives the listed caps the cap glyph `cap`, keeping their nodes, scale, alignment and Fit; matchLayers: the same change also goes to the cap on the same nodes of every other master, intermediate and alternate layer whose foreground has this layer's shapes and node types, in the same undo step; a master or intermediate layer that differs or has no such cap is left alone and listed in `skipped` → {glyph, layer, caps, warning?, selection: {glyph, layer, caps}, matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
            has_doc,
            set_glyph
        ),
        cmd!(
            "capComponent.setScale",
            "Set Cap Scale",
            [],
            None,
            "{glyph: name, layer?: id, caps: [hint indices], scaleX?: percent, scaleY?: percent, flip?: \"horizontal\" | \"vertical\", matchLayers?: bool} sets the horizontal (along the stroke end) and vertical scale of the listed caps, about the cap's origin or node1; a negative value mirrors the cap. `flip` then negates the horizontal or vertical scale of each cap; with Fit on a horizontal flip changes only the stored scale, and the computed one keeps its sign. Give at least one; a scale is not 0 and within ±10,000 percent; matchLayers: the same change also goes to the cap on the same nodes of every other master, intermediate and alternate layer whose foreground has this layer's shapes and node types, in the same undo step; a master or intermediate layer that differs or has no such cap is left alone and listed in `skipped` → {glyph, layer, caps, warning?, selection: {glyph, layer, caps}, matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
            has_doc,
            set_scale
        ),
        cmd!(
            "capComponent.setAlignment",
            "Set Cap Alignment",
            [],
            None,
            "{glyph: name, layer?: id, caps: [hint indices], mode: \"left\" | \"right\" | \"both\" | \"none\", matchLayers?: bool} sets how the listed caps turn: left follows the side before the first node, right the side after the second, both the line between the two nodes, none keeps the cap as drawn; Fit is kept; matchLayers: the same change also goes to the cap on the same nodes of every other master, intermediate and alternate layer whose foreground has this layer's shapes and node types, in the same undo step; a master or intermediate layer that differs or has no such cap is left alone and listed in `skipped` → {glyph, layer, caps, warning?, selection: {glyph, layer, caps}, matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
            has_doc,
            set_alignment
        ),
        cmd!(
            "capComponent.setPlace",
            "Set Cap Place",
            [],
            None,
            "{glyph: name, layer?: id, caps: [hint indices], place: units, matchLayers?: bool} sets where the listed caps sit along the stem: `place` font units out of the stem from the two nodes, into it when negative, 0 on them. Each side of the stem goes straight on to the cap, or ends sooner, so slanted sides keep their slant; with Fit on the cap is as wide as the stem is there. The two nodes stay where they are drawn. Within ±1,000,000; a cap further in than a side of the stem is long cannot be fitted, is left out of the outline and named in `warning`; matchLayers: the same change also goes to the cap on the same nodes of every other master, intermediate and alternate layer whose foreground has this layer's shapes and node types, in the same undo step; a master or intermediate layer that differs or has no such cap is left alone and listed in `skipped` → {glyph, layer, caps, warning?, selection: {glyph, layer, caps}, matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
            has_doc,
            set_place
        ),
    ]
}

/// The target object, refused on the background and with target lists (other than `points`
/// when `points_allowed`).
fn foreground_targets(p: &Params, points_allowed: bool, why: &str) -> Result<Targets> {
    let t = Targets::parse(p)?;
    if t.side != LayerSide::Foreground {
        return Err(p.bad("cap components sit on the foreground only"));
    }
    let others = !(t.segments.is_empty() && t.shapes.is_empty() && t.anchors.is_empty() && t.guides.is_empty() && t.annotations.is_empty());
    if others || (!points_allowed && !t.points.is_empty()) {
        return Err(p.bad(why));
    }
    Ok(t)
}

/// `caps`: hint indices, at least one, each once.
pub(super) fn cap_list(p: &Params) -> Result<Vec<usize>> {
    let list = p.array("caps")?;
    if list.is_empty() {
        return Err(p.bad("`caps` must not be empty"));
    }
    if list.len() > MAX_LAYER_HINTS {
        return Err(p.bad(format!("`caps` names {} caps; a layer holds at most {MAX_LAYER_HINTS} hints", list.len())));
    }
    let mut out = Vec::new();
    for v in list {
        let i = v.as_u64().and_then(|i| usize::try_from(i).ok()).ok_or_else(|| p.bad(format!("`caps` must hold hint indices, found {v}")))?;
        if !out.contains(&i) {
            out.push(i);
        }
    }
    Ok(out)
}

/// Refuses a scale factor of 0, or one that is not a number or beyond the model's limit.
fn check_factor(p: &Params, key: &str, f: f64) -> Result<()> {
    if !f.is_finite() || f == 0.0 || f.abs() > MAX_CAP_SCALE {
        return Err(p.bad(format!("`{key}` must not be 0 and lie within ±{} percent, got {}", MAX_CAP_SCALE * 100.0, f * 100.0)));
    }
    Ok(())
}

/// The cap on the two nodes `a` and `b` (model order) of path `shape`: its path and file-order
/// first node, the earlier of the two in path order.
fn cap_target(p: &Params, layer: &glyphcraft_model::Layer, (sa, a): (usize, usize), (sb, b): (usize, usize)) -> Result<(usize, usize)> {
    if sa != sb {
        return Err(p.bad(format!("`points`: [{sa}, {a}] and [{sb}, {b}] lie on two paths; a cap sits on two nodes of one path")));
    }
    let path = match layer.shapes.get(sa) {
        Some(Shape::Path(path)) => path,
        Some(_) => return Err(p.bad(format!("`points`: shape {sa} is not a path"))),
        None => {
            return Err(p.bad(format!(
                "`points`: shape {sa} does not resolve: the layer has {} {shapes}",
                layer.shapes.len(),
                shapes = glyphcraft_model::noun(layer.shapes.len(), "shape", "shapes")
            )));
        }
    };
    let len = path.nodes.len();
    for n in [a, b] {
        match path.nodes.get(n) {
            None => {
                return Err(p.bad(format!(
                    "`points`: [{sa}, {n}] does not resolve: path {sa} has {len} {nodes}",
                    nodes = glyphcraft_model::noun(len, "node", "nodes")
                )));
            }
            Some(node) if !node.on_curve() => return Err(p.bad(format!("`points`: [{sa}, {n}] is an off-curve node; a cap sits on on-curve nodes"))),
            Some(_) => {}
        }
    }
    let next = |n: usize| if path.closed { Some((n + 1) % len) } else { Some(n + 1).filter(|&m| m < len) };
    let first = if next(a) == Some(b) {
        a
    } else if next(b) == Some(a) {
        b
    } else {
        return Err(p.bad(format!("`points`: nodes {a} and {b} of path {sa} are not neighbors; a cap sits on the two nodes of one straight segment")));
    };
    Ok((sa, file_index(path.closed, len, first)))
}

/// The cap of each hint, `None` for other hints and for caps that cannot be read.
fn cap_targets(hints: &[Hint]) -> Vec<Option<(usize, usize)>> {
    hints.iter().map(|h| attach::cap_hint(h).ok().flatten().map(|c| (c.shape, c.node))).collect()
}

/// Why the caps of the layer cannot be fitted, if they cannot.
pub(super) fn fit_warning(font: &Font, glyph: &str, layer: &str) -> Option<String> {
    let l = font.glyph(glyph)?.layers.iter().find(|l| l.id == layer)?;
    attach::insert_attachments(font, l).err().map(|e| e.to_string())
}

/// The common part of a result: glyph, layer, caps, warning and selection.
fn result(s: &Session, p: &Params, t: &Targets, layer: &str, caps: &[usize]) -> Result<Value> {
    let mut selection = Targets::new(p.command(), t.glyph.clone(), Some(layer.to_string())).to_json();
    if let Some(o) = selection.as_object_mut() {
        o.insert("caps".into(), json!(caps));
    }
    let mut out = json!({ "glyph": t.glyph, "layer": layer, "caps": caps, "selection": selection });
    if let Some(w) = fit_warning(s.font()?, &t.glyph, layer)
        && let Some(o) = out.as_object_mut()
    {
        o.insert("warning".into(), json!(w));
    }
    Ok(out)
}

// ── Commands ────────────────────────────────────────────────────────────────────────────────────

fn add(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("capComponent.add", v)?;
    let name = p.str("cap")?.to_string();
    let mut t = foreground_targets(&p, true, "takes its two nodes as `points` and no other target list")?;
    let mut points = Vec::new();
    for &pt in &t.points {
        if !points.contains(&pt) {
            points.push(pt);
        }
    }
    let &[one, two] = points.as_slice() else {
        return Err(p.bad(format!("give the cap's two nodes as `points`, found {}", points.len())));
    };
    check_cap_glyph(&p, s.font()?, &name, &t.glyph)?;
    let layer = t.layer_id(s.font()?)?;
    t.layer = Some(layer.clone());
    let plan = Plan::of(s.font()?, &p, &t)?;
    let (index, replaced) = s.edit("Add Cap Component", |font| {
        let out = t.edit_layer(font, |l| add_cap(&p, l, &name, one, two))?;
        if let Some(plan) = &plan {
            plan.apply_targets(font, &p, &t, |font, at| at.edit_layer(font, |l| add_cap(&p, l, &name, one, two).map(|_| ())))?;
        }
        Ok(out)
    })?;
    let mut out = result(s, &p, &t, &layer, &[index])?;
    if let Some(o) = out.as_object_mut() {
        o.insert("replaced".into(), json!(replaced));
    }
    Ok(with_matched(out, plan))
}

/// Attaches the cap `name` to the nodes `one` and `two` of `l`. Returns its hint index and
/// whether it replaced a cap.
fn add_cap(p: &Params, l: &mut glyphcraft_model::Layer, name: &str, one: (usize, usize), two: (usize, usize)) -> Result<(usize, bool)> {
    let (shape, node) = cap_target(p, l, one, two)?;
    let hint = CapHint::fitted(name, shape, node).to_hint();
    if let Some(i) = cap_targets(&l.info.hints).iter().position(|c| *c == Some((shape, node)))
        && let Some(slot) = l.info.hints.get_mut(i)
    {
        slot.say(hint);
        return Ok((i, true));
    }
    if l.info.hints.len() >= MAX_LAYER_HINTS {
        return Err(p.bad(format!("the layer already holds {MAX_LAYER_HINTS} hints, the most allowed")));
    }
    l.info.hints.push(hint);
    Ok((l.info.hints.len() - 1, false))
}

fn decompose(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("capComponent.decompose", v)?;
    let mut t = foreground_targets(&p, false, NO_LISTS)?;
    let chosen = match p.opt_array("caps")? {
        Some(_) => Some(cap_list(&p)?),
        None => None,
    };
    let count = s.edit("Decompose Cap", |font| {
        let (layer, count) = {
            let r = t.resolve(font)?;
            crate::check_unlocked(r.glyph)?;
            let hints = &r.layer.info.hints;
            let which: Vec<usize> = match &chosen {
                Some(list) => {
                    // The model's decompose takes segment components and brushes too.
                    for &i in list {
                        let hint = hints.get(i).ok_or_else(|| {
                            p.bad(format!(
                                "`caps`: {i} does not resolve: the layer has {} {hints}",
                                hints.len(),
                                hints = glyphcraft_model::noun(hints.len(), "hint", "hints")
                            ))
                        })?;
                        if !attach::is_cap(hint) {
                            return Err(p.bad(format!("`caps`: hint {i} is not a cap component")));
                        }
                    }
                    list.clone()
                }
                None => hints.iter().enumerate().filter(|(_, h)| attach::is_cap(h)).map(|(i, _)| i).collect(),
            };
            if which.is_empty() {
                return Err(p.bad("the layer has no cap components"));
            }
            let layer = attach::decompose_attachments(font, r.layer, &which).map_err(|e| p.bad(e.to_string()))?;
            (layer, which.len())
        };
        t.edit_layer(font, |l| {
            *l = layer;
            Ok(())
        })?;
        Ok(count)
    })?;
    t.layer = Some(t.layer_id(s.font()?)?);
    Ok(json!({"glyph": t.glyph, "layer": t.layer, "decomposed": count, "selection": t.to_json()}))
}

/// Runs `f` on the stored dictionary of each cap of `caps` on `l`.
fn change_caps(p: &Params, l: &mut glyphcraft_model::Layer, caps: &[usize], f: impl Fn(&CapHint, &mut Dict) -> Result<()>) -> Result<()> {
    let count = l.info.hints.len();
    for &i in caps {
        let hint = l.info.hints.get_mut(i).ok_or_else(|| {
            p.bad(format!("`caps`: {i} does not resolve: the layer has {count} {hints}", hints = glyphcraft_model::noun(count, "hint", "hints")))
        })?;
        let cap = attach::cap_hint(hint)
            .map_err(|m| p.bad(format!("`caps`: hint {i}: {m}")))?
            .ok_or_else(|| p.bad(format!("`caps`: hint {i} is not a cap component")))?;
        let Plist::Dict(d) = &mut hint.value else { return Err(p.bad(format!("`caps`: hint {i} is not a cap component"))) };
        f(&cap, d)?;
    }
    Ok(())
}

/// Runs `f` on each listed cap's stored dictionary, and with `matchLayers` on its counterparts, as
/// one undo step named `label`.
fn edit_caps(s: &mut Session, p: &Params, label: &str, f: impl Fn(&CapHint, &mut Dict) -> Result<()>) -> Result<Value> {
    let mut t = foreground_targets(p, false, NO_LISTS)?;
    let caps = cap_list(p)?;
    let layer = t.layer_id(s.font()?)?;
    t.layer = Some(layer.clone());
    let lists = [(Attached::Cap, caps.clone())];
    let plan = edit_matched(s, p, &t, label, &lists, |l, lists| lists.iter().try_for_each(|(_, list)| change_caps(p, l, list, &f)))?;
    Ok(with_matched(result(s, p, &t, &layer, &caps)?, plan))
}

/// Sets the scale of a cap's dictionary: `x` and `y` as factors where given, then negated on the
/// axis `flip` names (`true` horizontal). With Fit on the horizontal factor is stored all the same.
fn rescale(p: &Params, c: &CapHint, d: &mut Dict, x: Option<f64>, y: Option<f64>, flip: Option<bool>) -> Result<()> {
    let (mut sx, mut sy) = (x.unwrap_or(c.scale.x), y.unwrap_or(c.scale.y));
    match flip {
        Some(true) => sx = -sx,
        Some(false) => sy = -sy,
        None => {}
    }
    check_factor(p, "scaleX", sx)?;
    check_factor(p, "scaleY", sy)?;
    let value = (sx != 1.0 || sy != 1.0).then(|| pair(d, sx, sy));
    set_entry(d, "scale", value);
    Ok(())
}

/// Mirrors the listed caps of `l` in place, left to right (`horizontal`) or top to bottom.
pub(super) fn flip_caps(p: &Params, l: &mut glyphcraft_model::Layer, caps: &[usize], horizontal: bool) -> Result<()> {
    change_caps(p, l, caps, |c, d| rescale(p, c, d, None, None, Some(horizontal)))
}

/// Makes the dictionary `d` of the cap `c` its mirror image's, on a path that is mirrored and runs
/// as before: the scale is negated on one axis. An aligned cap turns with its stem end, so whatever
/// the mirror's axis that is the one across the stem end (`along` false).
pub(super) fn mirror(p: &Params, c: &CapHint, d: &mut Dict, along: bool) -> Result<()> {
    rescale(p, c, d, None, None, Some(along))
}

/// The dictionary `d` of the cap `c` on a path that was reversed: its two sides trade places.
pub(super) fn swap_sides(c: &CapHint, d: &mut Dict) {
    set_options(d, super::corner::swapped(c.alignment), c.fit);
}

/// Writes `options` for `alignment` and `fit`; 0 (left, Fit off) is written without the key.
fn set_options(d: &mut Dict, alignment: CornerAlignment, fit: bool) {
    let options = alignment.option() + if fit { CAP_FIT_BIT } else { 0 };
    set_entry(d, "options", (options != 0).then(|| Plist::Number(Number::int(options))));
}

fn set_fit(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("capComponent.setFit", v)?;
    let fit = p.get("fit").and_then(Value::as_bool).ok_or_else(|| p.bad("`fit` must be true or false"))?;
    edit_caps(s, &p, "Fit Cap to Stroke", |c, d| {
        set_options(d, c.alignment, fit);
        Ok(())
    })
}

fn set_glyph(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("capComponent.setGlyph", v)?;
    let name = p.str("cap")?;
    check_cap_glyph(&p, s.font()?, name, p.str("glyph")?)?;
    edit_caps(s, &p, "Replace Cap Component", |_, d| {
        set_entry(d, "name", Some(Plist::String(Str::new(name))));
        Ok(())
    })
}

fn set_scale(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("capComponent.setScale", v)?;
    let x = p.opt_f64("scaleX")?.map(|v| v / 100.0);
    let y = p.opt_f64("scaleY")?.map(|v| v / 100.0);
    let flip = parse_flip(&p)?;
    if x.is_none() && y.is_none() && flip.is_none() {
        return Err(p.bad("give `scaleX`, `scaleY` or `flip`"));
    }
    for (key, f) in [("scaleX", x), ("scaleY", y)] {
        if let Some(f) = f {
            check_factor(&p, key, f)?;
        }
    }
    edit_caps(s, &p, "Set Cap Scale", |c, d| rescale(&p, c, d, x, y, flip))
}

fn set_alignment(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("capComponent.setAlignment", v)?;
    let mode = parse_mode(&p, p.str("mode")?, false)?;
    edit_caps(s, &p, "Set Cap Alignment", |c, d| {
        set_options(d, mode, c.fit);
        Ok(())
    })
}

fn set_place(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("capComponent.setPlace", v)?;
    let place = p.f64("place")?;
    if place.abs() > MAX_COORDINATE {
        return Err(p.bad(format!("`place` must lie within ±{MAX_COORDINATE} units, got {place}")));
    }
    edit_caps(s, &p, "Set Cap Place", |_, d| {
        attach::set_cap_place(d, place);
        Ok(())
    })
}
