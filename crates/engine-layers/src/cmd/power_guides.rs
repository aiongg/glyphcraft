//! Power guides and guide extras (M13.36). Rows: `guide.makePowerGuide`,
//! `guide.addPowerGuides`, `guide.unlinkPowerGuides`, `guide.movePowerGuide`,
//! `guide.powerGuideScope`, `guide.setThickness`, `guide.addMarkers`, `guide.setAppearance`.
//!
//! A power guide is a guide with links to nodes ([`glyphcraft_model::guide_data`]). Moving it
//! with `guide.movePowerGuide` moves its linked nodes by the same distance, at right angles to
//! the guide. Unlinked nodes between two parallel power guides of the same layer move in
//! proportion to where they sit between them, as stretching the space between the guides would
//! move them. Nodes beyond the outermost power guides stay where they are. An off-curve node
//! whose on-curve neighbour (the one it belongs to) is linked moves with that neighbour. Links to
//! guides that are not parallel to the moved one play no part in the move.
//!
//! Local guides link nodes of their own layer side. Global guides link nodes of the master
//! layers (foreground) of any glyph, so one move reshapes every linked glyph, as one undo step;
//! a locked glyph keeps its outline and the result names it.
//!
//! A master's metric lines and the far edges of their alignment zones take links as global
//! guides do, addressed as `{scope: "metric" | "zone", index}` with the metric's index. Moving a
//! metric line sets the metric's position, which takes its zone along; moving a zone edge sets the
//! zone's size. The `guides.powerGuideKinds` setting limits which kinds take new links.

pub use glyphcraft_engine_base::cmd::power_guides::*;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_geom::{BezPath, Line, Point, Vec2, round_to_grid};
use glyphcraft_hinting::{Edge, HintingError, PsHint, ps_hints, set_ps_hints};
use glyphcraft_model::guide_data::{self, Link, MAX_GUIDE_MARKERS, MAX_GUIDE_THICKNESS, MAX_MAGNETISM, MetricLine};
use glyphcraft_model::guide_follow::{Holder, can_place, place_x, placed};
use glyphcraft_model::{Font, Guide, LayerSide, MAX_COORDINATE, MAX_LAYER_GUIDES, MAX_OUTLINE_ELEMENTS, Master, MetricValue, Path, Shape};
use glyphcraft_pathops::stems::{StemDirection, StemOptions, detect_stems};
use serde_json::{Value, json};

use super::common::{each_layer, grid, in_range, scope};
use super::guide::guide_ref;
use super::hint_ps::hint_warnings;
use super::metric_defs::misfit;
use super::*;
use crate::EngineError;
use crate::params::{GuideRef, GuideScope, MAX_TARGETS, Params, TargetKind, Targets, kind};
use crate::settings::POWER_GUIDE_KINDS;

/// A node lies on a guide when it is at most this far from it, in font units.
pub const LINK_TOLERANCE: f64 = 0.5;
/// Two guides are parallel when their angles differ by at most this many degrees (or 180 less).
const PARALLEL_DEGREES: f64 = 0.01;
/// Markers closer than this, in font units, are one marker.
const MARKER_MERGE: f64 = 0.01;

const GUIDE_DOC: &str = "{scope: \"local\" | \"global\", index}";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "guide.makePowerGuide",
            "Make Power Guide",
            ["Path", "Guides"],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\", guides: [{scope: \"local\" | \"global\" | \"metric\" | \"zone\", index}…], nodes?: [[shape, node]…], allGlyphs?: bool} link nodes to each guide, making it a power guide: the nodes given, else every on-curve node of an unlocked path lying on it (within 0.5 units). `metric` is the metric line of that index and `zone` the far edge of its alignment zone, both of the layer's master. The guides.powerGuideKinds setting limits the kinds. Moving a power guide (guide.movePowerGuide) moves its linked nodes with it. A global guide, metric line or zone links nodes of a master layer's foreground only. A locked guide or a locked glyph refuses it, and so does a guide on which no node lies. With `allGlyphs: true` (global guides only, without `nodes`) the on-curve nodes lying on them in every glyph of the layer's master are linked; locked glyphs stay as they are and are named → {guides: [{scope, index, links, added}], skipped?: [{glyph, reason}]}",
            has_doc,
            make_power_guide
        )
        .targets(&[TargetKind::Layer, TargetKind::Guides])
        .context(&["canvas.guide"]),
        cmd!(
            "guide.addPowerGuides",
            "Add Power Guides",
            ["Path", "Guides"],
            None,
            "{glyph: name | glyphs: [names], layer?: id | layers?: [ids] (default: the first master's layer)} add a local power guide along each edge of every horizontal and vertical stem of the layers' closed, unlocked paths, linked to the on-curve nodes lying on it. An existing parallel guide at the same place takes the links instead of a new one. Locked glyphs are skipped → {glyphs, skipped: [{glyph, layer?, reason}], guides: added, links: added}",
            has_doc,
            add_power_guides
        )
        .targets(&[crate::params::TargetKind::Glyphs]),
        cmd!(
            "guide.unlinkPowerGuides",
            "Unlink Power Guides",
            ["Path", "Guides"],
            None,
            "{glyph: name | glyphs: [names], layer?: id | layers?: [ids] (default: the first master's layer), side?: \"foreground\" | \"background\", guides?: [{scope, index}…], nodes?: [[shape, node]…], allGlyphs?: bool} remove power-guide links without moving anything; the guides stay as ordinary guides. `guides` takes metric lines and zones as guide.makePowerGuide does. With `guides`, every link of those guides goes (a metric line or zone, or a global guide's links in other glyphs too); with `nodes`, only the links to those nodes; with neither, every link of each glyph's named layers: its local guides' links and its entries in its masters' global guides, metric lines and zones. `guides` and `nodes` need one `glyph` and at most one `layer`. A locked guide named in `guides` refuses it; other locked guides keep their links. Locked glyphs refuse it (one `glyph`) or are skipped. With `allGlyphs: true` (`guides` naming global guides, without `nodes`) the links of those guides go in every unlocked glyph; locked glyphs keep theirs and are named → {unlinked: count, glyphs, skipped}",
            has_doc,
            unlink_power_guides
        )
        .targets(&[TargetKind::Layer, TargetKind::Guides])
        .context(&["canvas.guide"]),
        cmd!(
            "guide.movePowerGuide",
            "Move Power Guide",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", guide: {scope, index}, x?: number, y?: number} move a guide's knob to (x, y), or a metric line or zone edge (scope metric or zone) to height y, which sets the metric's position or its zone's size; rounded to the font's grid. Reshapes the outlines its links hold: linked nodes move with the guide, unlinked nodes between two parallel power guides of the same layer move in proportion, nodes beyond the outermost power guides stay; moved nodes are rounded to the grid. A global guide reshapes every glyph it links, as one undo step; locked glyphs keep their outline and are listed in `skipped`. A locked guide refuses it, and a locked glyph refuses a move of its local guide → {guide: {scope, index}, distance, glyphs, skipped: [{glyph, reason}], nodes: moved}",
            has_doc,
            move_power_guide
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            "guide.setThickness",
            "Set Guide Thickness",
            ["Path", "Guides"],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", guide: {scope, index}, thickness?: number, toHint?: bool} give a guide a second edge `thickness` units away, at right angles: on the left of the guide's direction when positive, on the right when negative, from -10000 to 10000. The band between the edges shows on the canvas; 0 removes it. Kept in the guide's user data. With `toHint: true`, a negative thickness (default: the one the guide has) becomes a PostScript stem hint instead: the guide loses its band, and the layer gets a hint at the end of its list that covers the band and runs from its upper or right edge down or to the left, so its size is negative. That takes a local guide of the foreground that is horizontal or vertical. A locked guide or glyph refuses it → {guide: {scope, index}, thickness, hint?: index, warnings?: [text]} (`hint` and `warnings` with `toHint`)",
            has_doc,
            set_thickness
        )
        .targets(&[TargetKind::Layer])
        .context(&["canvas.guide"]),
        cmd!(
            "guide.addMarkers",
            "Add Guide Markers",
            ["Path", "Guides"],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", guide: {scope, index}, positions?: [number], auto?: bool, clear?: bool} add markers along a guide: at the distances given (font units from the guide's knob, in the guide's direction), and with `auto: true` wherever the guide crosses the outlines of the layer side's paths and components. `clear: true` removes every marker and takes neither. A guide holds at most 256 markers, kept in its user data. A locked guide refuses it → {guide: {scope, index}, markers: [distances]}",
            has_doc,
            add_markers
        )
        .targets(&[TargetKind::Layer])
        .context(&["canvas.guide"]),
        cmd!(
            "guide.setAppearance",
            "Guide Color and Magnetism",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", guide: {scope, index}, color?: \"r,g,b,a\" | [r, g, b, a] (numbers from 0 to 1; \"\" or null clears it), magnetism?: number (screen points from 0 to 100 within which dragged points snap to the guide; 0 turns it off), showMeasurements?: bool} set a guide's own color, its magnetism (kept in its user data) and whether it shows the distances where it crosses the outlines. A locked guide refuses it → {guide: {scope, index}, color: text | null, magnetism: number | null, showMeasurements}",
            has_doc,
            set_appearance
        )
        .targets(&[TargetKind::Layer])
        .context(&["canvas.guide"]),
    ]
}

// ── geometry ────────────────────────────────────────────────────────────────────────────────────
// The guides here are placed in the layer they are read in (`guide_follow::placed`).

fn knob(g: &Guide) -> Point {
    Point::new(g.x, g.y)
}

/// The guide's unit direction, exact for an upright or level guide, so that a move across it leaves the other
/// coordinate alone.
fn direction(g: &Guide) -> Vec2 {
    let a = if g.angle.is_finite() { g.angle.to_radians() } else { 0.0 };
    let exact = |v: f64| if v.abs() < 1e-12 { 0.0 } else { v };
    Vec2::new(exact(a.cos()), exact(a.sin()))
}

/// The guide's unit normal: its direction turned a quarter turn counter-clockwise.
fn normal(g: &Guide) -> Vec2 {
    let d = direction(g);
    Vec2::new(-d.y, d.x)
}

/// Whether `p` lies on the guide.
fn on_guide(g: &Guide, p: Point) -> bool {
    (p - knob(g)).dot(normal(g)).abs() <= LINK_TOLERANCE
}

fn parallel(a: &Guide, b: &Guide) -> bool {
    let d = (a.angle - b.angle).rem_euclid(180.0);
    d.is_finite() && (d <= PARALLEL_DEGREES || d >= 180.0 - PARALLEL_DEGREES)
}

/// The on-curve nodes of the unlocked paths in `shapes` that lie on the guide where the outline has them.
fn nodes_on(shapes: &[Shape], g: &Guide) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (si, shape) in shapes.iter().enumerate() {
        let Shape::Path(path) = shape else { continue };
        if path.info.locked {
            continue;
        }
        for (ni, n) in path.settled().nodes.iter().enumerate() {
            if n.on_curve() && on_guide(g, n.point()) {
                out.push((si, ni));
            }
        }
    }
    out
}

/// One power guide as a move sees it: where it was along the moved guide's normal, how far it
/// moves, and the nodes it holds in the layer being reshaped.
struct Anchor {
    at: f64,
    delta: f64,
    nodes: Vec<(usize, usize)>,
}

/// The on-curve node an off-curve node belongs to: the one before it, else the one after it.
fn owner(path: &Path, i: usize) -> Option<usize> {
    let count = path.nodes.len();
    let prev = if i > 0 {
        Some(i - 1)
    } else if path.closed && count > 0 {
        Some(count - 1)
    } else {
        None
    };
    let next = if i + 1 < count {
        Some(i + 1)
    } else if path.closed {
        Some(0)
    } else {
        None
    };
    let on = |j: Option<usize>| j.filter(|j| *j != i && path.nodes.get(*j).is_some_and(|n| n.on_curve()));
    on(prev).or_else(|| on(next))
}

/// How far a node at `u` along the normal moves: in proportion between the nearest anchors on
/// either side, not at all beyond the outermost ones.
fn spaced(bounds: &[(f64, f64)], u: f64) -> f64 {
    let lo = bounds.iter().filter(|(at, _)| *at <= u).max_by(|a, b| a.0.total_cmp(&b.0));
    let hi = bounds.iter().filter(|(at, _)| *at >= u).min_by(|a, b| a.0.total_cmp(&b.0));
    match (lo, hi) {
        (Some(&(a, da)), Some(&(b, db))) => {
            let span = b - a;
            if span.abs() < 1e-9 { da } else { da + (u - a) / span * (db - da) }
        }
        _ => 0.0,
    }
}

/// Moves the nodes of the unlocked paths in `shapes` for a guide move along `n`, measured from
/// `origin`. The first anchor is the moved guide: its links win over the others'. Moved nodes are
/// rounded to the grid `step`. Returns how many nodes moved.
fn reshape(shapes: &mut [Shape], origin: Point, n: Vec2, anchors: &[Anchor], step: f64) -> std::result::Result<usize, String> {
    let mut linked: HashMap<(usize, usize), f64> = HashMap::new();
    for a in anchors {
        for key in &a.nodes {
            linked.entry(*key).or_insert(a.delta);
        }
    }
    let bounds: Vec<(f64, f64)> = anchors.iter().map(|a| (a.at, a.delta)).collect();
    let mut moved = 0usize;
    for (si, shape) in shapes.iter_mut().enumerate() {
        let Shape::Path(path) = shape else { continue };
        if path.info.locked {
            continue;
        }
        let read = path.settled().into_owned();
        let deltas: Vec<f64> = (0..read.nodes.len())
            .map(|i| {
                let Some(node) = read.nodes.get(i) else { return 0.0 };
                if node.locked {
                    return 0.0;
                }
                if let Some(d) = linked.get(&(si, i)) {
                    return *d;
                }
                if !node.on_curve()
                    && let Some(d) = owner(&read, i).and_then(|o| linked.get(&(si, o)))
                {
                    return *d;
                }
                spaced(&bounds, (node.point() - origin).dot(n))
            })
            .collect();
        for (node, d) in path.nodes.iter_mut().zip(deltas) {
            if d == 0.0 {
                continue;
            }
            // Along an axis the guide does not cross the node keeps its coordinate, on the grid or not.
            let moved_to = |v: f64, by: f64| if by == 0.0 { v } else { round_to_grid(v + by, step) };
            let (x, y) = (moved_to(node.x, n.x * d), moved_to(node.y, n.y * d));
            if (x, y) == (node.x, node.y) {
                continue;
            }
            if !(in_range(x) && in_range(y)) {
                return Err(format!("a node would move to ({x}, {y}), beyond the coordinate limit of {MAX_COORDINATE}"));
            }
            node.move_to(Point::new(x, y));
            moved += 1;
        }
    }
    Ok(moved)
}

/// Where the guide crosses the paths and components in `shapes`, of a layer of `master`: distances
/// from its knob along its direction, sorted, near repeats merged. A path that makes no outline and
/// a component of a missing glyph are left out.
fn crossings(font: &Font, master: &str, shapes: &[Shape], g: &Guide, p: &Params) -> Result<Vec<f64>> {
    let (k, d) = (knob(g), direction(g));
    let reach = 4.0 * MAX_COORDINATE;
    let line = Line::new(k - d * reach, k + d * reach);
    let mut out = Vec::new();
    let mut budget = MAX_OUTLINE_ELEMENTS;
    for shape in shapes {
        let bez = match shape {
            Shape::Path(path) => match path.to_bez() {
                Ok(bez) => bez,
                Err(_) => continue,
            },
            Shape::Component(c) if font.glyph(&c.glyph).is_some() && c.transform.numbers().iter().all(|v| v.is_finite()) => {
                font.component_outline(c, master)?
            }
            Shape::Component(_) | Shape::Image(_) | Shape::Raw(_) => continue,
        };
        budget = budget.checked_sub(bez.elements().len()).ok_or_else(|| p.bad("the outline is too large to find where the guide crosses it"))?;
        for seg in bez.segments() {
            for hit in seg.intersect_line(line) {
                let along = ((hit.line_t * 2.0 - 1.0) * reach * 100.0).round() / 100.0;
                if along.is_finite() {
                    out.push(along);
                }
            }
        }
    }
    out.sort_by(f64::total_cmp);
    out.dedup_by(|a, b| (*a - *b).abs() < MARKER_MERGE);
    Ok(out)
}

// ── parameters and access ───────────────────────────────────────────────────────────────────────

fn guide_json(r: GuideRef) -> Value {
    json!({"scope": r.scope.as_str(), "index": r.index})
}

/// `glyph`, `layer?`, `side?` and one `guide`, without target lists.
fn single_guide(p: &Params) -> Result<(Targets, GuideRef)> {
    let mut t = Targets::parse(p)?;
    if t.has_lists() {
        return Err(p.bad(format!("takes one `guide`: {GUIDE_DOC}, not target lists")));
    }
    let r = guide_ref(p, "guide")?;
    t.guides = vec![r];
    Ok((t, r))
}

fn locked_guide(p: &Params, r: GuideRef) -> EngineError {
    p.bad(format!("{} guide {} is locked: unlock it first (guide.unlock)", r.scope.as_str(), r.index))
}

/// The guide `r` of the target layer, as stored, and the layer's master id.
fn read_guide(font: &Font, t: &Targets, r: GuideRef, p: &Params) -> Result<(Guide, String)> {
    let rt = t.resolve(font)?;
    let list = match r.scope {
        GuideScope::Local => rt.parts.guides,
        GuideScope::Global => rt.master.guides.as_slice(),
    };
    let g = list.get(r.index).ok_or_else(|| p.bad(format!("{} guide {} does not resolve", r.scope.as_str(), r.index)))?;
    Ok((g.clone(), rt.master.id.clone()))
}

/// Runs `f` on guide `r` of the target layer, for editing. A local guide checks the glyph lock;
/// a global one belongs to the master. Call inside [`Session::edit`].
fn edit_guide<T>(font: &mut Font, t: &Targets, r: GuideRef, p: &Params, f: impl FnOnce(&mut Guide) -> Result<T>) -> Result<T> {
    let master = t.resolve(font)?.master.id.clone();
    let gone = || p.bad(format!("{} guide {} does not resolve", r.scope.as_str(), r.index));
    match r.scope {
        GuideScope::Local => t.edit_layer(font, |l| f(l.parts_mut(t.side).guides.get_mut(r.index).ok_or_else(gone)?)),
        GuideScope::Global => {
            let masters = Arc::make_mut(&mut font.masters);
            let m = masters.iter_mut().find(|m| m.id == master).ok_or_else(|| p.bad(format!("there is no master `{master}`")))?;
            f(m.guides.get_mut(r.index).ok_or_else(gone)?)
        }
    }
}

/// [`edit_guide`] for a change to one guide that a locked guide refuses.
fn change_guide<T>(font: &mut Font, t: &Targets, r: GuideRef, p: &Params, f: impl FnOnce(&mut Guide) -> Result<T>) -> Result<T> {
    edit_guide(font, t, r, p, |g| {
        if g.locked {
            return Err(locked_guide(p, r));
        }
        f(g)
    })
}

fn data_error<'p>(p: &'p Params<'_>) -> impl Fn(String) -> EngineError + 'p {
    move |e| p.bad(e)
}

// ── metric lines and zones ──────────────────────────────────────────────────────────────────────

fn scope_name(line: MetricLine) -> &'static str {
    if line.zone { "zone" } else { "metric" }
}

/// The metric line or zone `v` addresses; `None` for anything else.
fn line_ref(p: &Params, v: Option<&Value>) -> Result<Option<MetricLine>> {
    let Some(o) = v.and_then(Value::as_object) else { return Ok(None) };
    let zone = match o.get("scope").and_then(Value::as_str) {
        Some("metric") => false,
        Some("zone") => true,
        _ => return Ok(None),
    };
    let metric = o.get("index").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok());
    let metric = metric.ok_or_else(|| p.bad(format!("a guide address is {GUIDE_DOC}")))?;
    Ok(Some(MetricLine { metric, zone }))
}

/// The parameters with the metric lines and zones taken out of `guides`, and those, repeats
/// dropped. A `guides` list that empties is removed.
fn split_lines(command: &'static str, v: &Value) -> Result<(Value, Vec<MetricLine>)> {
    let p = Params::new(command, v)?;
    let mut lines = Vec::new();
    let mut rest = v.clone();
    let Some(list) = v.get("guides").and_then(Value::as_array) else { return Ok((rest, lines)) };
    if list.len() > MAX_TARGETS {
        return Err(p.bad(format!("`guides` holds {} entries; at most {MAX_TARGETS} are allowed", list.len())));
    }
    let mut seen = HashSet::new();
    let mut guides = Vec::new();
    for item in list {
        match line_ref(&p, Some(item))? {
            Some(line) => {
                if seen.insert(line) {
                    lines.push(line);
                }
            }
            None => guides.push(item.clone()),
        }
    }
    if let Some(o) = rest.as_object_mut()
        && !lines.is_empty()
    {
        if guides.is_empty() {
            o.remove("guides");
        } else {
            o.insert("guides".into(), Value::Array(guides));
        }
    }
    Ok((rest, lines))
}

/// Where the line lies for `master`, or why there is none.
fn line_at(font: &Font, master: &Master, line: MetricLine, p: &Params) -> Result<f64> {
    guide_data::line_position(font, master, line).ok_or_else(|| {
        let what = if line.zone { "alignment zone" } else { "metric line" };
        p.bad(format!("metric {} has no {what} in master `{}`", line.metric, font.master_label(master)))
    })
}

/// A horizontal guide at height `y`.
fn level(y: f64) -> Guide {
    Guide { y, ..Guide::default() }
}

fn master_mut<'f>(font: &'f mut Font, id: &str, p: &Params) -> Result<&'f mut Master> {
    Arc::make_mut(&mut font.masters).iter_mut().find(|m| m.id == id).ok_or_else(|| p.bad(format!("there is no master `{id}`")))
}

/// Refuses a kind of line the `guides.powerGuideKinds` setting leaves out.
fn check_kind(s: &Session, p: &Params, kind: &str) -> Result<()> {
    let setting = s.settings().get(POWER_GUIDE_KINDS).ok();
    let allowed = setting.as_ref().and_then(Value::as_str).unwrap_or_default();
    if allowed.split(',').any(|k| k.trim().eq_ignore_ascii_case(kind)) {
        Ok(())
    } else {
        Err(p.bad(format!("{kind} lines take no power-guide links: the setting {POWER_GUIDE_KINDS} is \"{allowed}\"")))
    }
}

// ── commands ────────────────────────────────────────────────────────────────────────────────────

fn make_power_guide(s: &mut Session, v: &Value) -> Result<Value> {
    let (rest, lines) = split_lines("guide.makePowerGuide", v)?;
    let p = Params::new("guide.makePowerGuide", &rest)?;
    let t = Targets::parse(&p)?;
    if t.guides.is_empty() && lines.is_empty() {
        return Err(p.bad(format!("`guides` is required: [{GUIDE_DOC}…]")));
    }
    if !(t.points.is_empty() && t.segments.is_empty() && t.shapes.is_empty() && t.anchors.is_empty() && t.annotations.is_empty()) {
        return Err(p.bad("takes `guides` and `nodes` only"));
    }
    let nodes = node_list(&p, "nodes")?;
    let all = p.bool_or("allGlyphs", false)?;
    if all && (nodes.is_some() || !lines.is_empty() || t.guides.iter().any(|r| r.scope != GuideScope::Global)) {
        return Err(p.bad("`allGlyphs` takes global guides only, without `nodes`"));
    }
    let font = s.font()?;
    let rt = t.resolve(font)?;
    if !all {
        crate::check_unlocked(rt.glyph)?;
    }
    if let Some(list) = &nodes {
        for &(si, ni) in list {
            if rt.parts.path(si).and_then(|path| path.nodes.get(ni)).is_none() {
                return Err(p.bad(format!("`nodes`: [{si}, {ni}] does not resolve to a node of a path")));
            }
        }
    }
    let master_layer = rt.layer.is_master_layer() && t.side == LayerSide::Foreground;
    for &r in &t.guides {
        check_kind(s, &p, r.scope.as_str())?;
    }
    for &line in &lines {
        check_kind(s, &p, scope_name(line))?;
    }
    if !lines.is_empty() && !master_layer {
        return Err(p.bad("a metric line or zone links nodes of a master layer's foreground only"));
    }
    let mut line_links = guide_data::line_links(rt.master);
    let mut held: HashSet<(MetricLine, Link)> = line_links.iter().cloned().collect();
    let mut line_out = Vec::with_capacity(lines.len());
    for &line in &lines {
        let y = line_at(font, rt.master, line, &p)?;
        let picked = match &nodes {
            Some(list) => list.clone(),
            None => nodes_on(rt.parts.shapes, &level(y)),
        };
        if picked.is_empty() {
            return Err(p.bad(format!("no node lies on {} {}: give `nodes`", scope_name(line), line.metric)));
        }
        let mut added = 0usize;
        for (si, ni) in picked {
            let entry = (line, Link::global(t.glyph.as_str(), si, ni));
            if held.insert(entry.clone()) {
                line_links.push(entry);
                added += 1;
            }
        }
        let links = line_links.iter().filter(|(l, _)| *l == line).count();
        line_out.push(json!({"scope": scope_name(line), "index": line.metric, "links": links, "added": added}));
    }
    let master = rt.master.id.clone();
    let mut plan = Vec::with_capacity(t.guides.len());
    let mut skipped = BTreeMap::new();
    for &r in &t.guides {
        let (g, _) = read_guide(font, &t, r, &p)?;
        if g.locked {
            return Err(locked_guide(&p, r));
        }
        if r.scope == GuideScope::Global && !master_layer {
            return Err(p.bad("a global guide links nodes of a master layer's foreground only"));
        }
        let picked: Vec<Link> = if all {
            let mut picked = Vec::new();
            for glyph in font.glyphs.iter() {
                let Some(layer) = glyph.layer(&master) else { continue };
                let on = nodes_on(&layer.shapes, &placed(&g, Holder::Master, layer.width));
                if glyph.info.locked {
                    if !on.is_empty() {
                        skipped.insert(glyph.name.to_string(), "locked");
                    }
                    continue;
                }
                picked.extend(on.into_iter().map(|(si, ni)| Link::global(glyph.name.as_str(), si, ni)));
                if picked.len() > guide_data::MAX_POWER_LINKS {
                    break;
                }
            }
            picked
        } else {
            let on = match &nodes {
                Some(list) => list.clone(),
                None => nodes_on(rt.parts.shapes, &placed(&g, r.scope.into(), rt.layer.width)),
            };
            let link = |(si, ni)| match r.scope {
                GuideScope::Local => Link::local(si, ni),
                GuideScope::Global => Link::global(t.glyph.as_str(), si, ni),
            };
            on.into_iter().map(link).collect()
        };
        if picked.is_empty() {
            let hint = if all { "" } else { ": give `nodes`" };
            return Err(p.bad(format!("no node lies on {} guide {}{hint}", r.scope.as_str(), r.index)));
        }
        let mut links = guide_data::links(&g);
        let mut held: HashSet<Link> = links.iter().cloned().collect();
        let before = links.len();
        for link in picked {
            if held.insert(link.clone()) {
                links.push(link);
            }
        }
        let added = links.len() - before;
        plan.push((r, links, added));
    }
    s.edit("Make Power Guide", |font| {
        for (r, links, _) in &plan {
            change_guide(font, &t, *r, &p, |g| guide_data::set_links(g, links).map_err(data_error(&p)))?;
        }
        if !lines.is_empty() {
            guide_data::set_line_links(master_mut(font, &master, &p)?, &line_links).map_err(data_error(&p))?;
        }
        Ok(())
    })?;
    let mut out: Vec<Value> =
        plan.iter().map(|(r, links, added)| json!({"scope": r.scope.as_str(), "index": r.index, "links": links.len(), "added": added})).collect();
    out.extend(line_out);
    if all {
        let skipped: Vec<Value> = skipped.into_iter().map(|(glyph, reason)| json!({"glyph": glyph, "reason": reason})).collect();
        return Ok(json!({ "guides": out, "skipped": skipped }));
    }
    Ok(json!({ "guides": out }))
}

fn add_power_guides(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("guide.addPowerGuides", v)?;
    check_kind(s, &p, "local")?;
    let sc = scope(&p, s.font()?)?;
    let (mut guides, mut links) = (0usize, 0usize);
    let out = s.edit("Add Power Guides", |font| {
        each_layer(font, &sc, p.command(), |_, layer| {
            let mut outline = BezPath::new();
            for shape in &layer.shapes {
                let Shape::Path(path) = shape else { continue };
                if !path.closed || path.info.locked {
                    continue;
                }
                if let Ok(bez) = path.to_bez() {
                    for el in bez.elements() {
                        outline.push(*el);
                    }
                }
            }
            if outline.elements().is_empty() {
                return Ok(Some("the layer has no closed, unlocked paths".into()));
            }
            let mut lines: Vec<(bool, f64)> = Vec::new();
            for stem in detect_stems(&outline, &StemOptions::default()) {
                let vertical = match stem.direction {
                    StemDirection::Vertical => true,
                    StemDirection::Horizontal => false,
                    StemDirection::Diagonal => continue,
                };
                for edge in [stem.first, stem.second] {
                    let mid = if vertical { (edge.p0.x + edge.p1.x) / 2.0 } else { (edge.p0.y + edge.p1.y) / 2.0 };
                    let at = (mid * 100.0).round() / 100.0;
                    if at.is_finite() && !lines.iter().any(|(v, x)| *v == vertical && (x - at).abs() <= LINK_TOLERANCE) {
                        lines.push((vertical, at));
                    }
                }
            }
            let (before_guides, before_links) = (guides, links);
            for (vertical, at) in lines {
                let new = Guide {
                    x: if vertical { at } else { 0.0 },
                    y: if vertical { 0.0 } else { at },
                    angle: if vertical { 90.0 } else { 0.0 },
                    ..Guide::default()
                };
                let on = nodes_on(&layer.shapes, &new);
                if on.is_empty() {
                    continue;
                }
                let width = layer.width;
                let list = &mut layer.info.guides;
                let index = match list.iter().position(|g| !g.locked && parallel(g, &new) && on_guide(&placed(g, Holder::Layer, width), knob(&new))) {
                    Some(i) => i,
                    None => {
                        if list.len() >= MAX_LAYER_GUIDES {
                            return Err(p.bad(format!("a layer holds at most {MAX_LAYER_GUIDES} guides")));
                        }
                        list.push(new);
                        guides += 1;
                        list.len() - 1
                    }
                };
                let Some(g) = list.get_mut(index) else { continue };
                let mut held = guide_data::links(g);
                let mut seen: HashSet<Link> = held.iter().cloned().collect();
                for (si, ni) in on {
                    let link = Link::local(si, ni);
                    if seen.insert(link.clone()) {
                        held.push(link);
                        links += 1;
                    }
                }
                guide_data::set_links(g, &held).map_err(data_error(&p))?;
            }
            if (guides, links) == (before_guides, before_links) {
                return Ok(Some("no horizontal or vertical stem with nodes on its edges".into()));
            }
            Ok(None)
        })
    })?;
    let mut v = out.to_json();
    if let Some(o) = v.as_object_mut() {
        o.insert("guides".into(), json!(guides));
        o.insert("links".into(), json!(links));
    }
    Ok(v)
}

/// Removes from `g` the links `drop` picks; how many went.
fn drop_links(g: &mut Guide, p: &Params, mut drop: impl FnMut(&Link) -> bool) -> Result<usize> {
    let all = guide_data::links(g);
    let keep: Vec<Link> = all.iter().filter(|l| !drop(l)).cloned().collect();
    let gone = all.len() - keep.len();
    if gone > 0 {
        guide_data::set_links(g, &keep).map_err(data_error(p))?;
    }
    Ok(gone)
}

fn unlink_power_guides(s: &mut Session, v: &Value) -> Result<Value> {
    let (rest, lines) = split_lines("guide.unlinkPowerGuides", v)?;
    let p = Params::new("guide.unlinkPowerGuides", &rest)?;
    let nodes: Option<HashSet<(usize, usize)>> = node_list(&p, "nodes")?.map(|list| list.into_iter().collect());
    let named = p.get("guides").is_some() || !lines.is_empty() || nodes.is_some();
    let mut unlinked = 0usize;
    let mut glyphs: Vec<String> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    if named {
        if p.get("layers").is_some() {
            return Err(p.bad("`guides` and `nodes` name things in one layer: give `layer`, not `layers`"));
        }
        let t = Targets::parse(&p)?;
        if !(t.points.is_empty() && t.segments.is_empty() && t.shapes.is_empty() && t.anchors.is_empty() && t.annotations.is_empty()) {
            return Err(p.bad("takes `guides` and `nodes` only"));
        }
        let all = p.bool_or("allGlyphs", false)?;
        if all && (nodes.is_some() || !lines.is_empty() || t.guides.is_empty() || t.guides.iter().any(|r| r.scope != GuideScope::Global)) {
            return Err(p.bad("`allGlyphs` takes `guides` naming global guides only, without `nodes`"));
        }
        let font = s.font()?;
        let rt = t.resolve(font)?;
        if !all {
            crate::check_unlocked(rt.glyph)?;
        }
        let master_layer = rt.layer.is_master_layer() && t.side == LayerSide::Foreground;
        if all && !master_layer {
            return Err(p.bad("a global guide links nodes of a master layer's foreground only"));
        }
        // The locked glyphs, whose links stay.
        let locked: HashSet<String> =
            if all { font.glyphs.iter().filter(|g| g.info.locked).map(|g| g.name.to_string()).collect() } else { HashSet::new() };
        let mut kept: BTreeSet<String> = BTreeSet::new();
        let explicit = !t.guides.is_empty() || !lines.is_empty();
        let refs: Vec<GuideRef> = if explicit {
            t.guides.clone()
        } else {
            let local = (0..rt.parts.guides.len()).map(|index| GuideRef { scope: GuideScope::Local, index });
            let global = (0..if master_layer { rt.master.guides.len() } else { 0 }).map(|index| GuideRef { scope: GuideScope::Global, index });
            local.chain(global).collect()
        };
        let master = rt.master.id.clone();
        let mut bare = t.clone();
        bare.guides.clear();
        let glyph = t.glyph.clone();
        s.edit("Unlink Power Guides", |font| {
            for r in refs {
                unlinked += edit_guide(font, &bare, r, &p, |g| {
                    if g.locked {
                        return if explicit { Err(locked_guide(&p, r)) } else { Ok(0) };
                    }
                    let mine = |l: &Link| match r.scope {
                        GuideScope::Local => l.glyph.is_none(),
                        GuideScope::Global => master_layer && l.glyph.as_deref() == Some(glyph.as_str()),
                    };
                    if all {
                        return drop_links(g, &p, |l| {
                            let held = l.glyph.as_deref().filter(|name| locked.contains(*name));
                            kept.extend(held.map(str::to_owned));
                            held.is_none()
                        });
                    }
                    drop_links(g, &p, |l| match &nodes {
                        Some(list) => mine(l) && list.contains(&(l.shape, l.node)),
                        None => explicit || mine(l),
                    })
                })?;
            }
            if master_layer {
                unlinked += drop_line_links(master_mut(font, &master, &p)?, &p, |line, l| {
                    let mine = l.glyph.as_deref() == Some(glyph.as_str());
                    let picked = !explicit || lines.contains(&line);
                    match &nodes {
                        Some(list) => picked && mine && list.contains(&(l.shape, l.node)),
                        None => picked && (explicit || mine),
                    }
                })?;
            }
            if unlinked == 0 {
                return Err(p.bad("there are no power-guide links to remove"));
            }
            Ok(())
        })?;
        skipped.extend(kept.into_iter().map(|glyph| json!({"glyph": glyph, "reason": "the glyph is locked"})));
        glyphs.push(t.glyph);
    } else {
        let sc = scope(&p, s.font()?)?;
        let side = match p.opt_str("side")? {
            None => LayerSide::Foreground,
            Some(text) => LayerSide::parse(text).ok_or_else(|| p.bad(format!("`side` must be \"foreground\" or \"background\", got \"{text}\"")))?,
        };
        s.edit("Unlink Power Guides", |font| {
            // Links removed per glyph, and per master the glyphs whose links go from its guides and lines.
            let mut counts: HashMap<&str, usize> = HashMap::new();
            let mut by_master: BTreeMap<String, HashSet<&str>> = BTreeMap::new();
            for name in &sc.glyphs {
                let Some(glyph) = font.glyph(name) else { return Err(p.bad(format!("there is no glyph `{name}`"))) };
                if glyph.info.locked {
                    if sc.single {
                        return Err(EngineError::Locked(name.clone()));
                    }
                    skipped.push(json!({"glyph": name, "reason": "the glyph is locked"}));
                    continue;
                }
                for l in glyph.layers.iter().filter(|l| sc.layers.contains(&l.id) && l.is_master_layer() && side == LayerSide::Foreground) {
                    by_master.entry(l.master.clone()).or_default().insert(name.as_str());
                }
                let mut count = 0usize;
                {
                    let mut g = font.glyph_mut(name)?;
                    for layer in g.layers.iter_mut().filter(|l| sc.layers.contains(&l.id)) {
                        for guide in layer.parts_mut(side).guides.iter_mut().filter(|g| !g.locked) {
                            count += drop_links(guide, &p, |_| true)?;
                        }
                    }
                }
                *counts.entry(name.as_str()).or_default() += count;
            }
            // A master's links are read once, however many glyphs are named.
            if !by_master.is_empty() {
                for m in Arc::make_mut(&mut font.masters).iter_mut() {
                    let Some(names) = by_master.get(&m.id) else { continue };
                    let mut named = |l: &Link| {
                        let Some(name) = l.glyph.as_deref().and_then(|n| names.get(n)) else { return false };
                        *counts.entry(*name).or_default() += 1;
                        true
                    };
                    for guide in m.guides.iter_mut().filter(|g| !g.locked) {
                        drop_links(guide, &p, &mut named)?;
                    }
                    drop_line_links(m, &p, |_, l| named(l))?;
                }
            }
            for name in &sc.glyphs {
                if let Some(count) = counts.remove(name.as_str()).filter(|n| *n > 0) {
                    glyphs.push(name.clone());
                    unlinked += count;
                }
            }
            if unlinked == 0 {
                return Err(p.bad("there are no power-guide links to remove"));
            }
            Ok(())
        })?;
    }
    Ok(json!({"unlinked": unlinked, "glyphs": glyphs, "skipped": skipped}))
}

/// Removes from the master's metric lines and zones the links `drop` picks; how many went.
fn drop_line_links(m: &mut Master, p: &Params, mut drop: impl FnMut(MetricLine, &Link) -> bool) -> Result<usize> {
    let mut links = guide_data::line_links(m);
    let before = links.len();
    links.retain(|(line, link)| !drop(*line, link));
    let gone = before - links.len();
    if gone > 0 {
        guide_data::set_line_links(m, &links).map_err(data_error(p))?;
    }
    Ok(gone)
}

/// A linked metric line or zone as one glyph sees it: the line, its height and the nodes.
type HeldLine = (MetricLine, f64, Vec<(usize, usize)>);

/// The linked nodes on each of the master's metric lines and zones, by glyph.
fn lines_by_glyph(font: &Font, master: &Master) -> BTreeMap<String, Vec<HeldLine>> {
    let mut nodes: BTreeMap<String, BTreeMap<MetricLine, Vec<(usize, usize)>>> = BTreeMap::new();
    for (line, link) in guide_data::line_links(master) {
        if let Some(glyph) = link.glyph {
            nodes.entry(glyph).or_default().entry(line).or_default().push((link.shape, link.node));
        }
    }
    let held = |lines: BTreeMap<MetricLine, Vec<(usize, usize)>>| {
        lines.into_iter().filter_map(|(line, nodes)| guide_data::line_position(font, master, line).map(|y| (line, y, nodes))).collect()
    };
    nodes.into_iter().map(|(glyph, lines)| (glyph, held(lines))).collect()
}

/// The nodes that global guides hold, by glyph: each guide's index in the master with its nodes.
type GlobalNodes = HashMap<String, Vec<(usize, Vec<(usize, usize)>)>>;

/// The nodes held by the guides of `global` that are parallel to `moved`.
fn global_nodes(global: &[Guide], moved: &Guide) -> GlobalNodes {
    let mut out = GlobalNodes::new();
    for (index, g) in global.iter().enumerate().filter(|(_, g)| parallel(g, moved)) {
        for link in guide_data::links(g) {
            let Some(glyph) = link.glyph else { continue };
            let list = out.entry(glyph).or_default();
            match list.last_mut() {
                Some((i, nodes)) if *i == index => nodes.push((link.shape, link.node)),
                _ => list.push((index, vec![(link.shape, link.node)])),
            }
        }
    }
    out
}

/// The power guides a layer holds that are parallel to `moved` (before the move), as anchors of
/// a move of `delta` along `moved`'s normal. `moved_ref` is the moved guide's place among them;
/// it comes first. `moved` is placed in the layer, which is `width` wide; `local` and `global` are
/// as stored, and `held` is what [`global_nodes`] gives for `global`.
#[allow(clippy::too_many_arguments)]
fn anchors_for(
    moved: &Guide,
    delta: f64,
    moved_links: Vec<(usize, usize)>,
    local: &[Guide],
    global: &[Guide],
    held: &GlobalNodes,
    width: f64,
    glyph: &str,
    skip: Option<GuideRef>,
) -> Vec<Anchor> {
    let (origin, n) = (knob(moved), normal(moved));
    let mut out = vec![Anchor { at: 0.0, delta, nodes: moved_links }];
    let own = local.iter().enumerate().filter(|(_, g)| parallel(g, moved)).map(|(index, g)| {
        let nodes: Vec<(usize, usize)> = guide_data::links(g).into_iter().filter(|l| l.glyph.is_none()).map(|l| (l.shape, l.node)).collect();
        (GuideScope::Local, index, g, nodes)
    });
    let shared = held.get(glyph).into_iter().flatten();
    let shared = shared.filter_map(|(index, nodes)| Some((GuideScope::Global, *index, global.get(*index)?, nodes.clone())));
    for (scope, index, g, nodes) in own.chain(shared) {
        if skip == Some(GuideRef { scope, index }) || nodes.is_empty() {
            continue;
        }
        let at = (knob(&placed(g, scope.into(), width)) - origin).dot(n);
        if at.is_finite() {
            out.push(Anchor { at, delta: 0.0, nodes });
        }
    }
    out
}

fn move_power_guide(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("guide.movePowerGuide", v)?;
    if let Some(line) = line_ref(&p, p.get("guide"))? {
        return move_line(s, &p, line);
    }
    let (t, r) = single_guide(&p)?;
    let (x, y) = (p.opt_f64("x")?, p.opt_f64("y")?);
    if x.is_none() && y.is_none() {
        return Err(p.bad("give `x`, `y` or both: the guide's new knob position"));
    }
    let font = s.font()?;
    let (stored, master) = read_guide(font, &t, r, &p)?;
    if stored.locked {
        return Err(locked_guide(&p, r));
    }
    let rt = t.resolve(font)?;
    let width = rt.layer.width;
    let old = placed(&stored, r.scope.into(), width);
    if r.scope == GuideScope::Local {
        crate::check_unlocked(rt.glyph)?;
    }
    let step = grid(font);
    let (nx, ny) = (round_to_grid(x.unwrap_or(old.x), step), round_to_grid(y.unwrap_or(old.y), step));
    if !(in_range(nx) && in_range(ny) && can_place(&stored, nx, r.scope.into(), width)) {
        return Err(p.bad(format!("`x` and `y` must be within the coordinate limit of {MAX_COORDINATE}")));
    }
    let delta = (Point::new(nx, ny) - knob(&old)).dot(normal(&old));
    let links = guide_data::links(&old);
    // The layers the move reshapes: (glyph, layer id, side, the moved guide's nodes in it).
    type Reshaped = (String, String, LayerSide, Vec<(usize, usize)>);
    let mut layers: Vec<Reshaped> = Vec::new();
    match r.scope {
        GuideScope::Local => {
            let nodes = links.iter().filter(|l| l.glyph.is_none()).map(|l| (l.shape, l.node)).collect();
            layers.push((t.glyph.clone(), rt.layer.id.clone(), t.side, nodes));
        }
        GuideScope::Global => {
            let mut places: HashMap<&str, usize> = HashMap::new();
            for l in links.iter() {
                let Some(name) = &l.glyph else { continue };
                let at = *places.entry(name).or_insert(layers.len());
                match layers.get_mut(at) {
                    Some(entry) => entry.3.push((l.shape, l.node)),
                    None => layers.push((name.clone(), master.clone(), LayerSide::Foreground, vec![(l.shape, l.node)])),
                }
            }
        }
    }
    let mut done: Vec<String> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    let mut moved_nodes = 0usize;
    let lines_held = font.master(&master).map(|m| lines_by_glyph(font, m)).unwrap_or_default();
    s.edit("Move Power Guide", |font| {
        let global: Vec<Guide> = font.master(&master).map(|m| m.guides.clone()).unwrap_or_default();
        let held = global_nodes(&global, &old);
        for (name, layer_id, side, nodes) in layers {
            let Some(glyph) = font.glyph(&name) else {
                skipped.push(json!({"glyph": name, "reason": "there is no such glyph"}));
                continue;
            };
            if glyph.info.locked {
                skipped.push(json!({"glyph": name, "reason": "the glyph is locked: its outline is kept"}));
                continue;
            }
            let Some(layer) = glyph.layers.iter().find(|l| l.id == layer_id) else {
                skipped.push(json!({"glyph": name, "reason": format!("the glyph has no layer `{layer_id}`")}));
                continue;
            };
            let local = layer.parts(side).guides.to_vec();
            let global_here: &[Guide] = if layer.is_master_layer() && side == LayerSide::Foreground { &global } else { &[] };
            // A global guide has its own place in each glyph.
            let here = placed(&stored, r.scope.into(), layer.width);
            let mut anchors = anchors_for(&here, delta, nodes, &local, global_here, &held, layer.width, &name, Some(r));
            if layer.is_master_layer() && side == LayerSide::Foreground && parallel(&here, &level(0.0)) {
                let (origin, n) = (knob(&here), normal(&here));
                anchors.extend(lines_held.get(&name).into_iter().flatten().map(|(_, y, nodes)| Anchor {
                    at: (Point::new(origin.x, *y) - origin).dot(n),
                    delta: 0.0,
                    nodes: nodes.clone(),
                }));
            }
            let mut g = font.glyph_mut(&name)?;
            let Some(layer) = g.layers.iter_mut().find(|l| l.id == layer_id) else { continue };
            let count = reshape(layer.parts_mut(side).shapes, knob(&here), normal(&here), &anchors, step)
                .map_err(|e| p.bad(format!("glyph `{name}`: {e}")))?;
            moved_nodes += count;
            done.push(name);
        }
        change_guide(font, &t, r, &p, |g| {
            place_x(g, nx, r.scope.into(), width);
            g.y = ny;
            Ok(())
        })
    })?;
    Ok(json!({"guide": guide_json(r), "distance": delta, "glyphs": done, "skipped": skipped, "nodes": moved_nodes}))
}

/// `guide.movePowerGuide` of a metric line or zone edge.
fn move_line(s: &mut Session, p: &Params, line: MetricLine) -> Result<Value> {
    let t = Targets::parse(p)?;
    if t.has_lists() {
        return Err(p.bad(format!("takes one `guide`: {GUIDE_DOC}, not target lists")));
    }
    if p.get("x").is_some() {
        return Err(p.bad("a metric line or zone moves by `y` only"));
    }
    let y = p.f64("y")?;
    let font = s.font()?;
    let rt = t.resolve(font)?;
    if !(rt.layer.is_master_layer() && t.side == LayerSide::Foreground) {
        return Err(p.bad("a metric line or zone moves from a master layer's foreground only"));
    }
    let master = rt.master;
    let old = line_at(font, master, line, p)?;
    let step = grid(font);
    let y = round_to_grid(y, step);
    let value = master.metric_values.at_place(&font.metrics, line.metric);
    let new = if line.zone { MetricValue { pos: value.pos, over: y - value.pos } } else { MetricValue { pos: y, over: value.over } };
    if !(in_range(y) && in_range(new.pos) && in_range(new.over)) {
        return Err(p.bad(format!("`y` must be within the coordinate limit of {MAX_COORDINATE}")));
    }
    if line.zone && new.over == 0.0 {
        return Err(p.bad("a zone cannot end on its own metric line"));
    }
    if let Some(problem) = font.metrics.get(line.metric).and_then(|d| misfit(&d.kind, new.pos, line.zone.then_some(new.over))) {
        return Err(p.bad(problem));
    }
    let delta = y - old;
    // A metric takes its zone's far edge along; a zone edge moves alone.
    let moves = |l: MetricLine| l.metric == line.metric && (l.zone || !line.zone);
    let master_id = master.id.clone();
    let held_by_guides = global_nodes(&master.guides, &level(old));
    // Per glyph, the anchors of its move, measured from the line's old height: the moved lines first.
    let mut plan: Vec<(String, Vec<Anchor>)> = Vec::new();
    for (name, mut held) in lines_by_glyph(font, master) {
        if !held.iter().any(|(l, ..)| moves(*l)) {
            continue;
        }
        held.sort_by_key(|(l, ..)| !moves(*l));
        let mut anchors: Vec<Anchor> =
            held.into_iter().map(|(l, at, nodes)| Anchor { at: at - old, delta: if moves(l) { delta } else { 0.0 }, nodes }).collect();
        if let Some(layer) = font.glyph(&name).and_then(|g| g.layers.iter().find(|l| l.id == master_id)) {
            // Guides parallel to the line stay, and space the nodes between them and it. The
            // first anchor is the line itself, which `anchors` already holds.
            let guides = anchors_for(&level(old), 0.0, Vec::new(), &layer.info.guides, &master.guides, &held_by_guides, layer.width, &name, None);
            anchors.extend(guides.into_iter().skip(1));
        }
        plan.push((name, anchors));
    }
    let mut done: Vec<String> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    let mut moved_nodes = 0usize;
    s.edit("Move Power Guide", |font| {
        for (name, anchors) in plan {
            let Some(glyph) = font.glyph(&name) else {
                skipped.push(json!({"glyph": name, "reason": "there is no such glyph"}));
                continue;
            };
            if glyph.info.locked {
                skipped.push(json!({"glyph": name, "reason": "the glyph is locked: its outline is kept"}));
                continue;
            }
            if !glyph.layers.iter().any(|l| l.id == master_id) {
                skipped.push(json!({"glyph": name, "reason": format!("the glyph has no layer `{master_id}`")}));
                continue;
            }
            let mut g = font.glyph_mut(&name)?;
            let Some(layer) = g.layers.iter_mut().find(|l| l.id == master_id) else { continue };
            let count = reshape(layer.parts_mut(LayerSide::Foreground).shapes, Point::new(0.0, old), Vec2::new(0.0, 1.0), &anchors, step)
                .map_err(|e| p.bad(format!("glyph `{name}`: {e}")))?;
            moved_nodes += count;
            done.push(name);
        }
        let defs = font.metrics.clone();
        if let Some(def) = defs.get(line.metric) {
            master_mut(font, &master_id, p)?.metric_values.put(&defs, def.id, new);
        }
        Ok(())
    })?;
    let guide = json!({"scope": scope_name(line), "index": line.metric});
    Ok(json!({"guide": guide, "distance": delta, "glyphs": done, "skipped": skipped, "nodes": moved_nodes}))
}

fn set_thickness(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("guide.setThickness", v)?;
    let (t, r) = single_guide(&p)?;
    if p.bool_or("toHint", false)? {
        return band_to_hint(s, &p, &t, r);
    }
    let thickness = p.f64("thickness")?;
    s.edit("Set Guide Thickness", |font| change_guide(font, &t, r, &p, |g| guide_data::set_thickness(g, Some(thickness)).map_err(data_error(&p))))?;
    Ok(json!({"guide": guide_json(r), "thickness": thickness}))
}

/// `guide.setThickness` with `toHint`: takes the band off guide `r` and adds the stem hint that
/// covers it, as one undo step.
fn band_to_hint(s: &mut Session, p: &Params, t: &Targets, r: GuideRef) -> Result<Value> {
    if r.scope == GuideScope::Global || t.side == LayerSide::Background {
        return Err(p.bad("`toHint` takes a local guide of the foreground: a hint belongs to one layer's outline"));
    }
    let font = s.font()?;
    let (stored, _) = read_guide(font, t, r, p)?;
    let thickness = match p.opt_f64("thickness")? {
        Some(v) => v,
        None => guide_data::thickness(&stored).ok_or_else(|| p.bad("the guide has no thickness: give `thickness`"))?,
    };
    if !(thickness < 0.0 && guide_data::valid_thickness(thickness)) {
        return Err(p.bad(format!("`toHint` takes a negative thickness, down to -{MAX_GUIDE_THICKNESS}, got {thickness}")));
    }
    let layer = t.resolve(font)?.layer;
    let g = placed(&stored, Holder::Layer, layer.width);
    let horizontal = parallel(&g, &level(0.0));
    if !horizontal && !parallel(&g, &Guide { angle: 90.0, ..Guide::default() }) {
        return Err(p.bad(format!(
            "`toHint` takes a horizontal or vertical guide, this one is at {} {degrees}",
            g.angle,
            degrees = glyphcraft_model::noun(g.angle, "degree", "degrees")
        )));
    }
    let (at, across) = if horizontal { (g.y, normal(&g).y) } else { (g.x, normal(&g).x) };
    let other = at + thickness * across.signum();
    if !(in_range(at) && in_range(other)) {
        return Err(p.bad(format!("the hint's edges must be within ±{MAX_COORDINATE}")));
    }
    let hint = PsHint::stem(horizontal, Edge::Value(at.max(other)), Edge::Value(at.min(other)));
    let failed = |e: HintingError| p.bad(e.to_string());
    let mut hints: Vec<PsHint> = ps_hints(layer).map_err(failed)?.into_iter().map(|(_, h)| h).collect();
    let index = hints.len();
    let warnings = hint_warnings(&layer.resolved(), index, &hint);
    hints.push(hint);
    s.edit("Convert Guide to Hint", |font| {
        change_guide(font, t, r, p, |g| guide_data::set_thickness(g, None).map_err(data_error(p)))?;
        t.edit_layer(font, |l| set_ps_hints(l, &hints).map_err(failed))
    })?;
    Ok(json!({"guide": guide_json(r), "thickness": 0.0, "hint": index, "warnings": warnings}))
}

fn add_markers(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("guide.addMarkers", v)?;
    let (t, r) = single_guide(&p)?;
    let clear = p.bool_or("clear", false)?;
    let auto = p.bool_or("auto", false)?;
    let positions: Option<Vec<f64>> = match p.opt_array("positions")? {
        None => None,
        Some(list) => {
            if list.len() > MAX_GUIDE_MARKERS {
                return Err(p.bad(format!("`positions` holds {} values; a guide holds at most {MAX_GUIDE_MARKERS} markers", list.len())));
            }
            Some(
                list.iter()
                    .map(|v| {
                        v.as_f64().filter(|d| d.is_finite()).ok_or_else(|| p.bad(format!("`positions` must hold finite numbers, found {}", kind(v))))
                    })
                    .collect::<Result<_>>()?,
            )
        }
    };
    if clear && (auto || positions.is_some()) {
        return Err(p.bad("`clear` takes neither `positions` nor `auto`"));
    }
    if !clear && !auto && positions.is_none() {
        return Err(p.bad("give `positions`, `auto: true` or `clear: true`"));
    }
    let font = s.font()?;
    let (g, _) = read_guide(font, &t, r, &p)?;
    let mut markers = if clear { Vec::new() } else { guide_data::markers(&g) };
    for d in positions.unwrap_or_default() {
        markers.push(d);
    }
    if auto {
        let rt = t.resolve(font)?;
        markers.extend(crossings(font, &rt.layer.master, rt.parts.shapes, &placed(&g, r.scope.into(), rt.layer.width), &p)?);
    }
    markers.sort_by(f64::total_cmp);
    markers.dedup_by(|a, b| (*a - *b).abs() < MARKER_MERGE);
    if markers.len() > MAX_GUIDE_MARKERS {
        return Err(p.bad(format!("the guide would hold {} markers; at most {MAX_GUIDE_MARKERS} are allowed", markers.len())));
    }
    let label = if clear { "Clear Guide Markers" } else { "Add Guide Markers" };
    s.edit(label, |font| change_guide(font, &t, r, &p, |g| guide_data::set_markers(g, &markers).map_err(data_error(&p))))?;
    Ok(json!({"guide": guide_json(r), "markers": markers}))
}

/// A colour as the guide's `r,g,b,a` text, or `None` to clear it.
fn color_text(p: &Params) -> Result<Option<Option<String>>> {
    let bad = |found: &str| {
        p.bad(format!("`color` must be \"r,g,b,a\" or [r, g, b, a] with numbers from 0 to 1, or \"\" or null to clear it; got {found}"))
    };
    let numbers: Vec<f64> = match p.get("color") {
        None => return Ok(None),
        Some(Value::Null) => return Ok(Some(None)),
        Some(Value::String(text)) if text.trim().is_empty() => return Ok(Some(None)),
        Some(Value::String(text)) => text.split(',').map(|c| c.trim().parse::<f64>().ok()).collect::<Option<_>>().ok_or_else(|| bad(text))?,
        Some(Value::Array(items)) => items.iter().map(Value::as_f64).collect::<Option<_>>().ok_or_else(|| bad("a list that is not all numbers"))?,
        Some(other) => return Err(bad(kind(other))),
    };
    if numbers.len() != 4 || !numbers.iter().all(|c| (0.0..=1.0).contains(c)) {
        return Err(bad(&format!("{numbers:?}")));
    }
    let text: Vec<String> = numbers.iter().map(|c| format!("{}", (c * 1000.0).round() / 1000.0)).collect();
    Ok(Some(Some(text.join(","))))
}

fn set_appearance(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("guide.setAppearance", v)?;
    let (t, r) = single_guide(&p)?;
    let color = color_text(&p)?;
    let magnetism = p.opt_f64("magnetism")?;
    if let Some(m) = magnetism
        && !(0.0..=MAX_MAGNETISM).contains(&m)
    {
        return Err(p.bad(format!("`magnetism` must be from 0 to {MAX_MAGNETISM} screen points, got {m}")));
    }
    let measurements = match p.get("showMeasurements") {
        None => None,
        Some(_) => Some(p.bool_or("showMeasurements", false)?),
    };
    if color.is_none() && magnetism.is_none() && measurements.is_none() {
        return Err(p.bad("give `color`, `magnetism`, `showMeasurements` or several"));
    }
    let after = s.edit("Guide Appearance", |font| {
        change_guide(font, &t, r, &p, |g| {
            if let Some(c) = &color {
                g.color.clone_from(c);
            }
            if let Some(m) = magnetism {
                guide_data::set_magnetism(g, Some(m)).map_err(data_error(&p))?;
            }
            if let Some(on) = measurements {
                g.show_measurement = on;
            }
            Ok(g.clone())
        })
    })?;
    Ok(json!({
        "guide": guide_json(r),
        "color": after.color,
        "magnetism": guide_data::magnetism(&after),
        "showMeasurements": after.show_measurement,
    }))
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::Node;

    use super::*;
    use glyphcraft_engine::Session;

    fn run(s: &mut Session, id: &str, p: Value) -> Value {
        s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
    }

    fn add_path(s: &mut Session, glyph: &str, points: &[(f64, f64)]) -> usize {
        let nodes: Vec<Value> = points.iter().map(|(x, y)| json!({"x": x, "y": y})).collect();
        run(s, "path.addPath", json!({"glyph": glyph, "nodes": nodes, "closed": true}))["shape"].as_u64().unwrap() as usize
    }

    fn xs(s: &Session, glyph: &str) -> Vec<f64> {
        let font = s.font().unwrap();
        let id = font.default_master().unwrap().id.clone();
        let layer = font.glyph(glyph).unwrap().layer(&id).unwrap();
        match &layer.shapes[0] {
            Shape::Path(p) => p.nodes.iter().map(|n: &Node| n.x).collect(),
            other => panic!("not a path: {other:?}"),
        }
    }

    fn local_guide(s: &Session, glyph: &str, index: usize) -> Guide {
        let font = s.font().unwrap();
        let id = font.default_master().unwrap().id.clone();
        font.glyph(glyph).unwrap().layer(&id).unwrap().info.guides[index].clone()
    }

    fn global_guide(s: &Session, index: usize) -> Guide {
        s.font().unwrap().default_master().unwrap().guides[index].clone()
    }

    /// A bar from x 100 to 300 with nodes at x 100, 200 and 300.
    const BAR: [(f64, f64); 6] = [(100.0, 0.0), (100.0, 100.0), (200.0, 100.0), (300.0, 100.0), (300.0, 0.0), (200.0, 0.0)];

    fn vertical(s: &mut Session, glyph: &str, x: f64) -> Value {
        run(s, "guide.add", json!({"glyph": glyph, "x": x, "angle": 90}))["guide"].clone()
    }

    #[test]
    fn moving_a_power_guide_moves_its_nodes_and_spaces_the_rest_in_one_undo_step() {
        let mut s = Session::with_document();
        add_path(&mut s, "A", &BAR);
        let left = vertical(&mut s, "A", 100.0);
        let right = vertical(&mut s, "A", 300.0);
        let r = run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [left, right]}));
        assert_eq!(r["guides"][0]["links"], json!(2), "{r}");
        assert_eq!(r["guides"][1]["links"], json!(2), "{r}");
        let r = run(&mut s, "guide.movePowerGuide", json!({"glyph": "A", "guide": right, "x": 400}));
        assert_eq!(r["distance"].as_f64().map(f64::abs), Some(100.0), "{r}");
        // The linked nodes follow the guide; the middle ones keep their place between the guides.
        assert_eq!(xs(&s, "A"), vec![100.0, 100.0, 250.0, 400.0, 400.0, 250.0]);
        assert_eq!(local_guide(&s, "A", 1).x, 400.0);
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(xs(&s, "A"), BAR.iter().map(|p| p.0).collect::<Vec<_>>());
        assert_eq!(local_guide(&s, "A", 1).x, 300.0);
    }

    #[test]
    fn a_global_power_guide_reshapes_every_linked_glyph_but_keeps_locked_ones() {
        let mut s = Session::with_document();
        for glyph in ["A", "B"] {
            add_path(&mut s, glyph, &BAR);
        }
        let g = run(&mut s, "guide.addGlobal", json!({"x": 300, "angle": 90}))["guide"].clone();
        for glyph in ["A", "B"] {
            run(&mut s, "guide.makePowerGuide", json!({"glyph": glyph, "guides": [g]}));
        }
        assert_eq!(guide_data::links(&global_guide(&s, 0)).len(), 4);
        run(&mut s, "glyph.toggleLocked", json!({"glyph": "B", "locked": true}));
        let r = run(&mut s, "guide.movePowerGuide", json!({"glyph": "A", "guide": g, "x": 350}));
        assert_eq!(r["glyphs"], json!(["A"]), "{r}");
        assert_eq!(r["skipped"][0]["glyph"], json!("B"), "{r}");
        // No other power guide: only the linked nodes move.
        assert_eq!(xs(&s, "A"), vec![100.0, 100.0, 200.0, 350.0, 350.0, 200.0]);
        assert_eq!(xs(&s, "B"), BAR.iter().map(|p| p.0).collect::<Vec<_>>());
        // A locked glyph refuses a move of its own local guide.
        let local = vertical(&mut s, "A", 100.0);
        run(&mut s, "glyph.toggleLocked", json!({"glyph": "A", "locked": true}));
        assert!(s.execute("guide.movePowerGuide", &json!({"glyph": "A", "guide": local, "x": 90})).is_err());
    }

    #[test]
    fn unlinking_leaves_ordinary_guides_and_outlines() {
        let mut s = Session::with_document();
        add_path(&mut s, "A", &BAR);
        let left = vertical(&mut s, "A", 100.0);
        let right = vertical(&mut s, "A", 300.0);
        run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [left, right]}));
        let r = run(&mut s, "guide.unlinkPowerGuides", json!({"glyph": "A", "nodes": [[0, 0]]}));
        assert_eq!(r["unlinked"], json!(1), "{r}");
        assert_eq!(guide_data::links(&local_guide(&s, "A", 0)), vec![Link::local(0, 1)]);
        let r = run(&mut s, "guide.unlinkPowerGuides", json!({"glyphs": ["A"]}));
        assert_eq!(r["unlinked"], json!(3), "{r}");
        assert!(!guide_data::is_power_guide(&local_guide(&s, "A", 1)));
        assert_eq!(xs(&s, "A"), BAR.iter().map(|p| p.0).collect::<Vec<_>>());
        assert!(s.execute("guide.unlinkPowerGuides", &json!({"glyph": "A"})).is_err(), "nothing left to unlink");
    }

    /// Reading the 100,000 links again for each glyph would take minutes.
    #[test]
    fn unlinking_many_glyphs_reads_the_links_of_a_master_once() {
        const GLYPHS: usize = 2_000;
        let mut s = Session::with_document();
        let guide = run(&mut s, "guide.addGlobal", json!({"x": 300, "angle": 90}))["guide"].clone();
        assert_eq!(guide["index"], json!(0));
        let names: Vec<String> = (0..GLYPHS).map(|i| format!("g{i}")).collect();
        s.edit("setup", |font| {
            for name in &names {
                font.add_glyph(name, Vec::new(), 500.0)?;
            }
            // Every glyph has 48 links, and "A" the rest.
            let of = |i: usize| names.get(i % (GLYPHS + 100)).cloned().unwrap_or_else(|| "A".into());
            let links: Vec<Link> = (0..guide_data::MAX_POWER_LINKS).map(|i| Link::global(of(i), 0, i)).collect();
            guide_data::set_links(&mut Arc::make_mut(&mut font.masters)[0].guides[0], &links).map_err(EngineError::Internal)?;
            Ok(())
        })
        .unwrap();
        run(&mut s, "glyph.toggleLocked", json!({"glyph": "g7", "locked": true}));
        let of = |s: &Session, name: &str| guide_data::links(&global_guide(s, 0)).iter().filter(|l| l.glyph.as_deref() == Some(name)).count();
        let (kept, locked) = (of(&s, "A"), of(&s, "g7"));
        let r = run(&mut s, "guide.unlinkPowerGuides", json!({"glyphs": names}));
        assert_eq!(r["unlinked"], json!(guide_data::MAX_POWER_LINKS - kept - locked));
        assert_eq!(r["glyphs"].as_array().map(Vec::len), Some(GLYPHS - 1));
        assert_eq!(r["skipped"].as_array().map(Vec::len), Some(1));
        assert_eq!(guide_data::links(&global_guide(&s, 0)).len(), kept + locked);
    }

    #[test]
    fn linking_all_glyphs_to_a_global_guide_is_one_undo_step_and_leaves_locked_glyphs() {
        let mut s = Session::with_document();
        for glyph in ["A", "B", "C"] {
            add_path(&mut s, glyph, &BAR);
        }
        run(&mut s, "glyph.toggleLocked", json!({"glyphs": ["C"], "locked": true}));
        let g = run(&mut s, "guide.addGlobal", json!({"y": 100}))["guide"].clone();
        let id = s.font().unwrap().default_master().unwrap().id.clone();
        let linked = |s: &Session| {
            let links = guide_data::links(&s.font().unwrap().master(&id).unwrap().guides[0]);
            let mut glyphs: Vec<String> = links.into_iter().filter_map(|link| link.glyph.map(|name| name.to_string())).collect();
            glyphs.dedup();
            glyphs
        };
        let r = run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [g], "allGlyphs": true}));
        assert_eq!(linked(&s), ["A", "B"], "{r}");
        assert_eq!(r["skipped"][0]["glyph"], json!("C"), "{r}");
        run(&mut s, "edit.undo", json!({}));
        assert!(linked(&s).is_empty());
        // Unlinking all leaves the links of a glyph that is locked.
        run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [g], "allGlyphs": true}));
        run(&mut s, "glyph.toggleLocked", json!({"glyphs": ["B"], "locked": true}));
        let r = run(&mut s, "guide.unlinkPowerGuides", json!({"glyph": "A", "guides": [g], "allGlyphs": true}));
        assert_eq!(linked(&s), ["B"], "{r}");
        assert_eq!(r["skipped"][0]["glyph"], json!("B"), "{r}");
    }

    #[test]
    fn add_power_guides_puts_linked_guides_on_the_stem_edges() {
        let mut s = Session::with_document();
        // A vertical stem 80 wide and 600 tall.
        add_path(&mut s, "I", &[(100.0, 0.0), (100.0, 600.0), (180.0, 600.0), (180.0, 0.0)]);
        let r = run(&mut s, "guide.addPowerGuides", json!({"glyphs": ["I"]}));
        assert_eq!(r["guides"], json!(2), "{r}");
        let font = s.font().unwrap();
        let id = font.default_master().unwrap().id.clone();
        let guides = &font.glyph("I").unwrap().layer(&id).unwrap().info.guides;
        let mut at: Vec<(f64, usize)> = guides.iter().map(|g| (g.x, guide_data::links(g).len())).collect();
        at.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(at, vec![(100.0, 2), (180.0, 2)]);
        assert!(guides.iter().all(|g| g.angle == 90.0));
    }

    #[test]
    fn thickness_markers_and_magnetism_are_kept_in_glyphs_user_data() {
        let mut s = Session::with_document();
        add_path(&mut s, "A", &BAR);
        let g = vertical(&mut s, "A", 150.0);
        run(&mut s, "guide.setThickness", json!({"glyph": "A", "guide": g, "thickness": 20}));
        let r = run(&mut s, "guide.addMarkers", json!({"glyph": "A", "guide": g, "positions": [40], "auto": true}));
        // The vertical guide at x 150 crosses the bar's top and bottom edges.
        assert_eq!(r["markers"], json!([0.0, 40.0, 100.0]), "{r}");
        let r =
            run(&mut s, "guide.setAppearance", json!({"glyph": "A", "guide": g, "magnetism": 8, "color": [1, 0, 0, 1], "showMeasurements": true}));
        assert_eq!(r["color"], json!("1,0,0,1"), "{r}");
        assert!(s.execute("guide.setThickness", &json!({"glyph": "A", "guide": g, "thickness": f64::MAX})).is_err());
        let text = glyphcraft_io_glyphs::write(s.font().unwrap()).unwrap();
        assert!(text.contains("com.glyphcraft.guideThickness"), "{text}");
        let back = glyphcraft_io_glyphs::read(&text).unwrap();
        let id = back.default_master().unwrap().id.clone();
        let guide = &back.glyph("A").unwrap().layer(&id).unwrap().info.guides[0];
        assert_eq!(guide_data::thickness(guide), Some(20.0));
        assert_eq!(guide_data::markers(guide), vec![0.0, 40.0, 100.0]);
        assert_eq!(guide_data::magnetism(guide), Some(8.0));
        assert!(guide.show_measurement);
    }

    #[test]
    fn automatic_markers_stand_where_the_guide_crosses_components() {
        let mut s = Session::with_document();
        add_path(&mut s, "A", &BAR);
        // `B` is the bar at half its height, 300 up, beside a component of a glyph that is not there.
        s.edit("components", |font| {
            let id = font.default_master()?.id.clone();
            let mut half = glyphcraft_model::Component::new("A", 0.0, 300.0);
            half.transform = glyphcraft_model::Transform::Matrix([1.0, 0.0, 0.0, 0.5, 0.0, 300.0]);
            let mut g = font.glyph_mut("B")?;
            let layer = g.layer_mut(&id).ok_or_else(|| EngineError::Internal("no layer".into()))?;
            layer.shapes = vec![Shape::Component(half), Shape::Component(glyphcraft_model::Component::new("nowhere", 0.0, 0.0))];
            Ok(())
        })
        .unwrap();
        let g = vertical(&mut s, "B", 150.0);
        let r = run(&mut s, "guide.addMarkers", json!({"glyph": "B", "guide": g, "auto": true}));
        let ruler = run(&mut s, "measure.ruler", json!({"glyph": "B", "guide": g}));
        let at: Vec<f64> = ruler["crossings"].as_array().unwrap().iter().map(|c| c["distance"].as_f64().unwrap().round()).collect();
        assert_eq!((&r["markers"], at), (&json!([300.0, 350.0]), vec![300.0, 350.0]), "{ruler}");
        run(&mut s, "guide.setThickness", json!({"glyph": "B", "guide": g, "thickness": -20}));
        for query in ["guide.list", "guide.displayItems"] {
            let listed = run(&mut s, query, json!({"glyph": "B"}))["guides"][0].clone();
            assert_eq!((&listed["markers"], &listed["thickness"]), (&json!([300.0, 350.0]), &json!(-20.0)), "{query}: {listed}");
        }
    }

    #[test]
    fn a_locked_guide_refuses_every_change() {
        let mut s = Session::with_document();
        add_path(&mut s, "A", &BAR);
        let g = vertical(&mut s, "A", 100.0);
        run(&mut s, "guide.lock", json!({"glyph": "A", "guides": [g]}));
        for (id, extra) in [
            ("guide.makePowerGuide", json!({"guides": [g]})),
            ("guide.setThickness", json!({"guide": g, "thickness": 5})),
            ("guide.addMarkers", json!({"guide": g, "positions": [1]})),
            ("guide.setAppearance", json!({"guide": g, "magnetism": 3})),
            ("guide.movePowerGuide", json!({"guide": g, "x": 120})),
        ] {
            let mut params = extra;
            params["glyph"] = json!("A");
            let e = s.execute(id, &params).unwrap_err().to_string();
            assert!(e.contains("locked"), "{id}: {e}");
        }
    }
}
