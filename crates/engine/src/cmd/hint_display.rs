//! `hint.displayItems`: what Edit View draws for a layer's hints, in font units, so any front end
//! can draw the hint layers from one query.
//!
//! Rows: `hint.displayItems`, `hinting.ps.manual.display`, `hinting.tt.instructions.badgeColours`,
//! `hinting.tt.tool.pixelBackdrop`.
//!
//! - `kind: "ps"`: each PostScript hint as `hint.ps.listHints` reports it, with its span, the
//!   nodes its ends are linked to, where its markers and badge sit and the selection that picks it.
//!   Markers of horizontal hints stand at the glyph's origin x, those of vertical hints at the
//!   master's descender; the badge sits beside them (left of the column, below the row). A front
//!   end moves them out by its own lane width.
//! - `kind: "tt"`: the on-curve nodes with their exported point numbers, and each instruction with
//!   its target and reference points, the badge's anchor, the side it moves out to and its slot in a
//!   stack of badges on one spot. With `ppem`, the pixel cells of the grid-fitted glyph, rendered as
//!   `hint.tt.renderPreview` renders them, the grid-fitted outline of an instructed glyph and the
//!   unhinted outline of an instance that is not at the layer's master, both in font units.

use glyphcraft_compile::{Flavour, Options};
use glyphcraft_geom::{BezPath, PathEl};
use glyphcraft_hinting::{Direction, NodeRef, PointMap, TtInstruction, TtKind, TtPoint};
use glyphcraft_model::{Font, Layer, NodeKind, Path, Shape, Target};
use glyphcraft_render::hinted::{HintedRenderer, MAX_PPEM, MIN_PPEM};
use serde_json::{Map, Value, json};

use super::hint_preview::{build, intent, intent_name, png};
use super::layer_display::vertical_span;
use super::*;
use crate::EngineError;
use crate::params::{Params, TargetKind};

/// Most pixel cells listed as coverage numbers; a larger raster comes as its PNG only.
pub const MAX_COVERAGE_CELLS: usize = 1 << 18;
/// Font units a ghost hint's span reaches into the glyph: the widths the CFF encoding gives a top
/// ghost (−20) and a bottom ghost (−21).
const GHOST_TOP: f64 = 20.0;
const GHOST_BOTTOM: f64 = 21.0;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "hint.displayItems",
            "Display Hints",
            [],
            None,
            "{glyph: name, layer?: id (default: the main master's layer), kind: \"ps\" | \"tt\", ppem?: number (tt: a whole pixel size 1 to 400; adds the pixel cells), intent?: 'grayscale'|'cleartype'|'directwrite' (tt, with ppem; default 'grayscale'), instance?: name (tt, with ppem: a static instance or master id to render; default: the layer's master)} what Edit View draws for the layer's hints, in font units. ps → {glyph, layer, kind, left, bottom, hintSource, sourceLayer, hints: [{index, direction, kind, origin, size, span: [lo, hi], nodes: {origin, target}, points: [[shape, node]], markers: [{end: \"origin\" | \"target\", at: [x, y], linked}], badge: {at: [x, y], side: \"left\" | \"below\", label, arrow?: \"up\" | \"down\"}, selection: {hints: [index]}, warnings}], warnings}. tt → {glyph, layer, kind, composite, pointCount, nodes: [{shape, node, path, at: [x, y], point}], instructions: [{index, type: \"snap\" | \"stem\" | \"tripleStem\" | \"shift\" | \"interpolate\" | \"delta\", variableDrop?: \"extraNode\" | \"delta\" | \"intermediateLayer\" (why a variable export leaves it out, as in `hint.tt.listInstructions`), direction, target: [x, y], targetNode?: [path, node], targetPoint, references: [[x, y]], badge: {at: [x, y], side: \"left\" | \"below\", slot}, selection: {instructions: [index]}}], pixels?: {ppem, intent, instance, instructed, hinted, message?, unit, width, height, left, top, bounds: [x0, y0, x1, y1], fitted?: [[[x, y, onCurve]]] (the grid-fitted outline of an instructed glyph), instanceOutline?: [[[x, y, onCurve]]] (the unhinted outline of an instance not at the layer's master), coverage?: [[0-255]], png}, warnings}",
            has_doc,
            display_items
        )
        .targets(&[TargetKind::Layer]),
    ]
}

fn display_items(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("hint.displayItems", v)?;
    match p.str("kind")? {
        "ps" => {
            for key in ["ppem", "intent", "instance"] {
                if p.get(key).is_some() {
                    return Err(p.bad(format!("`{key}` applies to kind \"tt\" only")));
                }
            }
            ps_items(s, &p)
        }
        "tt" => tt_items(s, &p),
        other => Err(p.bad(format!("`kind` must be \"ps\" or \"tt\", got \"{other}\""))),
    }
}

// ── PostScript ──────────────────────────────────────────────────────────────────────────────────

fn ps_items(s: &mut Session, p: &Params) -> Result<Value> {
    let mut args = Map::new();
    args.insert("glyph".into(), json!(p.str("glyph")?));
    if let Some(l) = p.opt_str("layer")? {
        args.insert("layer".into(), json!(l));
    }
    let listed = super::hint_ps::list(s, &Value::Object(args)).map_err(rename)?;
    let font = s.font()?;
    let layer_id = listed.get("layer").and_then(Value::as_str).unwrap_or_default();
    let glyph = font.glyph(p.str("glyph")?).ok_or_else(|| p.bad("the glyph is gone"))?;
    let layer = glyph.layers.iter().find(|l| l.id == layer_id).ok_or_else(|| p.bad(format!("the glyph has no layer `{layer_id}`")))?;
    let bottom = font.master(&layer.master).map(|m| vertical_span(font, m).0).ok().filter(|b| b.is_finite()).unwrap_or(0.0);
    let left = 0.0;
    let hints: Vec<Value> =
        listed.get("hints").and_then(Value::as_array).map(|a| a.iter().map(|h| ps_item(h, layer, left, bottom)).collect()).unwrap_or_default();
    Ok(json!({
        "glyph": listed.get("glyph"),
        "layer": layer_id,
        "kind": "ps",
        "left": left,
        "bottom": bottom,
        "hintSource": listed.get("hintSource"),
        "sourceLayer": listed.get("sourceLayer"),
        "hints": hints,
        "warnings": listed.get("warnings"),
    }))
}

/// An error of the listing as this command's error.
fn rename(e: EngineError) -> EngineError {
    match e {
        EngineError::BadParams { message, .. } => EngineError::BadParams { command: "hint.displayItems".into(), message },
        other => other,
    }
}

/// One entry of `hint.ps.listHints` with its display parts.
fn ps_item(h: &Value, layer: &Layer, left: f64, bottom: f64) -> Value {
    let mut out = h.as_object().cloned().unwrap_or_default();
    let index = h.get("index").and_then(Value::as_u64).unwrap_or(0);
    let horizontal = h.get("direction").and_then(Value::as_str) == Some("horizontal");
    let kind = h.get("kind").and_then(Value::as_str).unwrap_or("stem");
    let origin = h.get("origin").and_then(Value::as_f64).filter(|o| o.is_finite());
    let size = h.get("size").and_then(Value::as_f64).filter(|s| s.is_finite());
    let target = origin.zip(size).map(|(o, s)| o + s).filter(|t| t.is_finite());
    let span = match (kind, origin) {
        ("stem", Some(o)) => {
            let t = target.unwrap_or(o);
            json!([o.min(t), o.max(t)])
        }
        ("ghostTop", Some(o)) => json!([o - GHOST_TOP, o]),
        ("ghostBottom", Some(o)) => json!([o, o + GHOST_BOTTOM]),
        _ => Value::Null,
    };
    let place = |edge: f64| if horizontal { json!([left, edge]) } else { json!([edge, bottom]) };
    let link = |end: &str| h.get("nodes").and_then(|n| n.get(end)).filter(|v| !v.is_null()).cloned();
    let mut markers = Vec::new();
    if let Some(o) = origin {
        markers.push(json!({"end": "origin", "at": place(o), "linked": link("origin").is_some()}));
    }
    if let (Some(t), "stem") = (target, kind) {
        markers.push(json!({"end": "target", "at": place(t), "linked": link("target").is_some()}));
    }
    let points: Vec<Value> = ["origin", "target"]
        .iter()
        .filter_map(|end| link(end))
        .filter_map(|pair| {
            let path = usize::try_from(pair.get(0)?.as_u64()?).ok()?;
            let node = pair.get(1)?.as_u64()?;
            Some(json!([shape_of_path(layer, path)?, node]))
        })
        .collect();
    let badge = origin.map(|o| {
        let mid = target.map_or(o, |t| (o + t) / 2.0);
        let mut b = Map::new();
        b.insert("at".into(), place(mid));
        b.insert("side".into(), json!(if horizontal { "left" } else { "below" }));
        let label = match size {
            Some(s) if kind == "stem" => format!("{} / {}", number(o), number(s)),
            _ => number(o),
        };
        b.insert("label".into(), json!(label));
        match kind {
            "ghostTop" => {
                b.insert("arrow".into(), json!("up"));
            }
            "ghostBottom" => {
                b.insert("arrow".into(), json!("down"));
            }
            _ => {}
        }
        Value::Object(b)
    });
    out.insert("span".into(), span);
    out.insert("points".into(), Value::Array(points));
    out.insert("markers".into(), Value::Array(markers));
    out.insert("badge".into(), badge.unwrap_or(Value::Null));
    out.insert("selection".into(), json!({"hints": [index]}));
    Value::Object(out)
}

/// A number as a badge writes it, as a field shows it: at most two decimals, no trailing zeros, no
/// negative zero.
fn number(v: f64) -> String {
    if !v.is_finite() {
        return String::new();
    }
    let rounded = (v * 100.0).round() / 100.0;
    let rounded = if rounded == 0.0 { 0.0 } else { rounded };
    let text = format!("{rounded:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The shape index of the `path`-th path of `layer` (paths counted without components).
fn shape_of_path(layer: &Layer, path: usize) -> Option<usize> {
    layer.shapes.iter().enumerate().filter(|(_, s)| matches!(s, Shape::Path(_))).nth(path).map(|(i, _)| i)
}

// ── TrueType ────────────────────────────────────────────────────────────────────────────────────

fn tt_items(s: &mut Session, p: &Params) -> Result<Value> {
    let ppem = p.opt_int("ppem", i64::from(MIN_PPEM), i64::from(MAX_PPEM))?.and_then(|n| u16::try_from(n).ok());
    if ppem.is_none() {
        for key in ["intent", "instance"] {
            if p.get(key).is_some() {
                return Err(p.bad(format!("`{key}` needs `ppem`")));
            }
        }
    }
    let intent = intent(p)?;
    let font = s.font()?;
    let r = super::hint_tt::read(p, font)?;
    let res = r.target.resolve(font)?;
    let (glyph, layer) = (res.glyph, res.layer);
    let mut warnings = Vec::new();
    let target = Target::Master(layer.master.clone());
    let options = Options { remove_overlap: true, ..Options::default() };
    let map = match glyphcraft_compile::points::point_indexes(font, &target, &glyph.name, &options) {
        Ok(m) => m,
        Err(e) => {
            warnings.push(format!("the point numbers cannot be computed: {e}"));
            None
        }
    };
    let composite = map.is_none() && layer.shapes.iter().any(|s| matches!(s, Shape::Component(_)));
    let mut nodes = Vec::new();
    let mut path_index = 0usize;
    for (shape, s) in layer.shapes.iter().enumerate() {
        let Shape::Path(path) = s else { continue };
        for (n, node) in path.nodes.iter().enumerate() {
            if node.kind == NodeKind::OffCurve || !node.x.is_finite() || !node.y.is_finite() {
                continue;
            }
            let point = map.as_ref().and_then(|m| m.point(NodeRef::new(path_index, n)));
            nodes.push(json!({"shape": shape, "node": n, "path": path_index, "at": [node.x, node.y], "point": point}));
        }
        path_index += 1;
    }
    let mut stacked: Vec<((i64, i64, bool), usize)> = Vec::new();
    let mut instructions = Vec::with_capacity(r.list.len());
    let drops = super::hint_tt_more::variable_drops(font, &glyph.name, layer, &r.list);
    for (index, ins) in r.list.iter().enumerate() {
        let Some(at) = point_at(layer, &ins.target) else {
            warnings.push(format!("instruction {index}: its point is not on the layer"));
            continue;
        };
        let references: Vec<[f64; 2]> = [ins.origin, ins.other].iter().flatten().filter_map(|p| point_at(layer, p)).collect();
        let horizontal = ins.direction == Direction::Horizontal;
        let anchor = match (&ins.kind, references.first()) {
            (TtKind::Stem { .. } | TtKind::Shift, Some(o)) => [(o[0] + at[0]) / 2.0, (o[1] + at[1]) / 2.0],
            _ => at,
        };
        let spot = (anchor[0].round() as i64, anchor[1].round() as i64, horizontal);
        let slot = match stacked.iter_mut().find(|(s, _)| *s == spot) {
            Some((_, n)) => {
                *n += 1;
                *n - 1
            }
            None => {
                stacked.push((spot, 1));
                0
            }
        };
        let mut m = Map::new();
        m.insert("index".into(), json!(index));
        m.insert("type".into(), json!(type_name(ins)));
        if let Some(Some(drop)) = drops.get(index) {
            m.insert("variableDrop".into(), json!(drop.name()));
        }
        m.insert("direction".into(), json!(if horizontal { "horizontal" } else { "vertical" }));
        m.insert("target".into(), json!(at));
        if let TtPoint::Node(n) = ins.target {
            m.insert("targetNode".into(), json!([n.path, n.node]));
        }
        m.insert("targetPoint".into(), json!(map.as_ref().and_then(|pm| pm.resolve(&ins.target))));
        m.insert("references".into(), json!(references));
        m.insert("badge".into(), json!({"at": anchor, "side": if horizontal { "below" } else { "left" }, "slot": slot}));
        m.insert("selection".into(), json!({"instructions": [index]}));
        instructions.push(Value::Object(m));
    }
    let mut out = json!({
        "glyph": glyph.name,
        "layer": layer.id,
        "kind": "tt",
        "composite": composite,
        "pointCount": map.as_ref().map(|m| m.count),
        "nodes": nodes,
        "instructions": instructions,
    });
    if let Some(ppem) = ppem {
        let instance = p.opt_str("instance")?.map_or_else(|| layer.master.clone(), str::to_string);
        let glyph_name = glyph.name.clone();
        let master = layer.master.clone();
        if let Some(px) = pixels(s, &glyph_name, &instance, &master, ppem, intent, &mut warnings)?
            && let Some(o) = out.as_object_mut()
        {
            o.insert("pixels".into(), px);
        }
    }
    if let Some(o) = out.as_object_mut() {
        o.insert("warnings".into(), json!(warnings));
    }
    Ok(out)
}

fn type_name(ins: &TtInstruction) -> &'static str {
    match ins.kind {
        TtKind::Snap { .. } => "snap",
        TtKind::Stem { triple: Some(_), .. } => "tripleStem",
        TtKind::Stem { .. } => "stem",
        TtKind::Shift => "shift",
        TtKind::Interpolate => "interpolate",
        TtKind::Delta { .. } => "delta",
    }
}

/// The pixel cells of `glyph` at `ppem`, from the instance built as `hint.tt.renderPreview` builds
/// it, with the grid-fitted outline of an instructed glyph and, when the instance is not at the
/// edited `master`, the instance's unhinted outline. `None`, with a warning, when the glyph is not
/// exported.
fn pixels(
    s: &Session,
    glyph: &str,
    instance: &str,
    master: &str,
    ppem: u16,
    intent: glyphcraft_render::hinted::Intent,
    warnings: &mut Vec<String>,
) -> Result<Option<Value>> {
    let font = s.font()?;
    let upm = f64::from(font.units_per_em.max(1));
    let same_master = at_master(font, instance, master);
    let args = json!({"instance": instance});
    let bp = Params::new("hint.displayItems", &args)?;
    let built = build(s, &bp, Flavour::TrueType)?;
    warnings.extend(built.warnings.iter().cloned());
    let Some(gid) = built.glyph_order.iter().position(|g| g == glyph).and_then(|g| u32::try_from(g).ok()) else {
        warnings.push(format!("`{glyph}` is not exported, so it has no pixel preview"));
        return Ok(None);
    };
    let renderer =
        HintedRenderer::new(built.bytes.clone(), intent).map_err(|e| EngineError::Internal(format!("the preview font cannot be read: {e}")))?;
    let outline = renderer.outline(gid, ppem).map_err(|e| bp.bad(e.to_string()))?;
    let b = renderer.pixels(gid, ppem).map_err(|e| bp.bad(e.to_string()))?;
    let unit = upm / f64::from(ppem);
    let (w, h) = (b.image.width, b.image.height);
    let (left, top) = (f64::from(b.left), f64::from(b.top));
    let bounds = [left * unit, (top - f64::from(h)) * unit, (left + f64::from(w)) * unit, top * unit];
    let mut m = Map::new();
    m.insert("ppem".into(), json!(ppem));
    m.insert("intent".into(), json!(intent_name(intent)));
    m.insert("instance".into(), json!(built.label));
    let instructed = renderer.has_instructions(gid);
    m.insert("instructed".into(), json!(instructed));
    m.insert("hinted".into(), json!(outline.hinted));
    if let Some(message) = &outline.message {
        m.insert("message".into(), json!(message));
    }
    m.insert("unit".into(), json!(unit));
    m.insert("width".into(), json!(w));
    m.insert("height".into(), json!(h));
    m.insert("left".into(), json!(b.left));
    m.insert("top".into(), json!(b.top));
    m.insert("bounds".into(), json!(bounds));
    if instructed {
        m.insert("fitted".into(), contours(&outline.path, unit));
    }
    if !same_master {
        let plain = HintedRenderer::new(built.bytes.clone(), intent)
            .map_err(|e| EngineError::Internal(format!("the preview font cannot be read: {e}")))?
            .without_hinting();
        let unhinted = plain.outline(gid, ppem).map_err(|e| bp.bad(e.to_string()))?;
        m.insert("instanceOutline".into(), contours(&unhinted.path, unit));
    }
    let cells = (w as usize).saturating_mul(h as usize);
    if cells <= MAX_COVERAGE_CELLS && w > 0 {
        // Alpha of each RGBA pixel, rows from the top.
        let alpha: Vec<u8> = b.image.pixels.as_chunks::<4>().0.iter().map(|[_, _, _, a]| *a).collect();
        let rows: Vec<Value> = alpha.chunks(w as usize).map(|row| json!(row)).collect();
        m.insert("coverage".into(), Value::Array(rows));
    } else {
        warnings.push(format!("{cells} pixels is more than {MAX_COVERAGE_CELLS}; the coverage comes as the PNG only"));
    }
    m.insert("png".into(), json!(png(&bp, &b)?));
    Ok(Some(Value::Object(m)))
}

/// Whether `instance` (a master id, an instance name or `#n`) sits at master `master`, so its
/// unhinted outline is the master's own.
fn at_master(font: &Font, instance: &str, master: &str) -> bool {
    if font.masters.iter().any(|m| m.id == instance) {
        return instance == master;
    }
    let index = match instance.strip_prefix('#') {
        Some(n) => n.parse::<usize>().ok(),
        None => font.instances.iter().position(|i| i.name == instance),
    };
    index.and_then(|i| font.instances.get(i)).and_then(|i| font.master_at(&i.location.in_order(&font.axes))).is_some_and(|m| m.id == master)
}

/// The contours of `path`, in pixels, as lists of `[x, y, onCurve]` in font units (`unit` per pixel).
fn contours(path: &BezPath, unit: f64) -> Value {
    let at = |q: glyphcraft_geom::Point, on: bool| json!([q.x * unit, q.y * unit, on]);
    let mut out: Vec<Value> = Vec::new();
    let mut current: Vec<Value> = Vec::new();
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(q) => {
                if !current.is_empty() {
                    out.push(Value::Array(std::mem::take(&mut current)));
                }
                current.push(at(q, true));
            }
            PathEl::LineTo(q) => current.push(at(q, true)),
            PathEl::QuadTo(a, q) => current.extend([at(a, false), at(q, true)]),
            PathEl::CurveTo(a, b, q) => current.extend([at(a, false), at(b, false), at(q, true)]),
            PathEl::ClosePath => {
                if !current.is_empty() {
                    out.push(Value::Array(std::mem::take(&mut current)));
                }
            }
        }
    }
    if !current.is_empty() {
        out.push(Value::Array(current));
    }
    Value::Array(out)
}

/// Where an instruction's point is on `layer`, in font units: a node, the crossing of the two
/// segments ending at an intersection's nodes (their midpoint when the lines do not cross), the
/// origin for the left side bearing point, the advance for the right one.
fn point_at(layer: &Layer, p: &TtPoint) -> Option<[f64; 2]> {
    let at = match p {
        TtPoint::Node(r) => r.resolve(layer).map(|n| [n.x, n.y])?,
        TtPoint::Intersection { a, b } => {
            let end = |r: &NodeRef| r.resolve(layer).map(|n| [n.x, n.y]);
            let (pa, pb) = (end(a)?, end(b)?);
            let start = |r: &NodeRef| r.path(layer).and_then(|path| previous_on_curve(path, r.node));
            let mid = [(pa[0] + pb[0]) / 2.0, (pa[1] + pb[1]) / 2.0];
            match (start(a), start(b)) {
                (Some(sa), Some(sb)) => crossing(sa, pa, sb, pb).unwrap_or(mid),
                _ => mid,
            }
        }
        TtPoint::Lsb => [0.0, 0.0],
        TtPoint::Rsb => [if layer.width.is_finite() { layer.width } else { 0.0 }, 0.0],
    };
    (at[0].is_finite() && at[1].is_finite()).then_some(at)
}

/// The on-curve node before `node` on `path`, where the segment that ends at `node` starts.
fn previous_on_curve(path: &Path, node: usize) -> Option<[f64; 2]> {
    let n = path.nodes.len();
    if node >= n {
        return None;
    }
    let before: Vec<usize> = if path.closed { (1..n).map(|k| (node + n - k) % n).collect() } else { (0..node).rev().collect() };
    before.into_iter().filter_map(|i| path.nodes.get(i)).find(|nd| nd.kind != NodeKind::OffCurve).map(|nd| [nd.x, nd.y])
}

/// Where the line through `a0` and `a1` crosses the line through `b0` and `b1`.
fn crossing(a0: [f64; 2], a1: [f64; 2], b0: [f64; 2], b1: [f64; 2]) -> Option<[f64; 2]> {
    let (ax, ay, bx, by) = (a1[0] - a0[0], a1[1] - a0[1], b1[0] - b0[0], b1[1] - b0[1]);
    let d = ax * by - ay * bx;
    if !d.is_finite() || d.abs() < 1e-9 {
        return None;
    }
    let u = ((b0[0] - a0[0]) * by - (b0[1] - a0[1]) * bx) / d;
    let p = [a0[0] + u * ax, a0[1] + u * ay];
    (p[0].is_finite() && p[1].is_finite()).then_some(p)
}
