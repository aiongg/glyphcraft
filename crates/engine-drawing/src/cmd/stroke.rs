//! Strokes, masks and shape order (`docs/spec/03a-edit-view-drawing.md` §§ 17–18): the action
//! behind the Stroke palette, Expand Outline, the Mask flag, Filter › Shape Order, and the
//! composite of a layer's shapes that the canvas draws and export compiles.
//!
//! A path's stroke and mask are drawing attributes ([`ShapeAttrs`]) stored as the source's format
//! version states them; [`stroke_style`] and [`mask_mode`] read them, and the commands write them
//! back in the same form. The axis a forced axis-aligned cap uses has no model field and no known
//! key in the reference format: it is kept as a native extra entry ([`CAP_AXIS_KEY`]). Reading
//! the attributes and the composite live in `glyphcraft_compile::drawing`, which export uses too.

pub use glyphcraft_engine_base::cmd::stroke::*;

use std::collections::HashMap;

use glyphcraft_geom::cu2qu_multi::curves_to_quadratic;
use glyphcraft_geom::{BezPath, CubicBez, PathEl, Point, round_point};
use glyphcraft_model::nib::{self, Kind, Nib};
use glyphcraft_model::plist::{Str, Value as Plist};
use glyphcraft_model::{Dimension, Family, Font, Layer, LayerPartsMut, LayerSide, Node, NodeKind, Path, Shape, ShapeAttrs};
use glyphcraft_pathops::{Cap, CapAxis, Join, MAX_STROKE_WIDTH, MaskMode, QUADRATIC_TOLERANCE, StrokeSource, stroke_outlines_compatible};
use serde_json::{Value, json};

use super::common::{Scope, each_layer, grid, scope};
use super::*;
use crate::EngineError;
use crate::cmd::node::{Plan, with_matched};
use crate::params::{MAX_TARGETS, Params, TargetKind, Targets};

/// The keys `path.setStroke` reads besides the target.
const STROKE_KEYS: [&str; 10] = ["width", "height", "tip", "angle", "fill", "position", "join", "capStart", "capEnd", "capAxis"];

/// The largest angle a nib is given, either way; it is stored within a half turn.
const MAX_NIB_ANGLE: f64 = 360.0;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "path.setStroke",
            "Set Stroke",
            [],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\", shapes: [index] (paths), width?: number | null (font units, more than 0 and at most 10000; null removes the stroke and takes no other key), height?: number | null (the thickness of the nib; null: an even stroke), tip?: \"even\" | \"oval\" | \"flat\" (even: as wide in every direction; a nib on a stroke without one begins at 30 degrees and a quarter as thick as it is wide, and from one nib to the other the numbers stay; a path without a stroke gets one), angle?: degrees (how the nib is held, counter-clockwise from level; it needs a nib), startWidths?: {master id: number} (with `tip`: how wide the stroke of a path without one begins; default: the first vertical stem of the master, else a twelfth of the em), fill?: bool (a closed path is also filled), position?: percent (−100 wholly left of the path direction, 0 centered, 100 wholly right), join?: \"miter\" | \"round\" | \"bevel\" | \"roundFull\", capStart?: \"butt\" | \"round\" | \"square\" | \"roundInset\" | \"axisAligned\", capEnd?: same as capStart, capAxis?: \"auto\" | \"x\" | \"y\" (the axis an axis-aligned cap cuts along), matchLayers?: bool (with `tip` or `width: null`: the paths of every matching layer get that kind of stroke too, each with its own sizes, or lose theirs)} write the stroke attributes of the paths; keys not given keep their values. A flat nib is centered and makes ends and corners itself: position, join and caps are kept and count again with another tip. Width and height may differ by a factor of at most 100. A locked glyph refuses it → {glyph, layer, shapes: [index], strokes: [{shape, width, height, tip: \"even\" | \"oval\" | \"flat\" | null, angle, position, join, capStart, capEnd, capAxis, fill}], matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
            has_doc,
            set_stroke
        )
        .targets(&[TargetKind::Layer, TargetKind::Shapes]),
        cmd!(
            "path.expandOutline",
            "Expand Outline",
            [],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\", shapes?: [index] (stroked paths; default: every stroked path), keepCompatible?: bool = false} or {glyphs: [names], layer?: id | layers?: [ids], keepCompatible?: bool = false} replace each stroked path by the closed outlines of its stroke, rounded to the grid, and keep the stroked path of the foreground in the background; with `keepCompatible` the outlines have the same points as the other masters' would (their strokes are built with them: one contour for each segment, corner, cap and fill, overlapping and not united), and it is an error when the masters' stroked paths differ in place or structure or one is a mask. The new paths keep the path's other attributes (mask, color label) and have no stroke. Hints and corner components on the other paths keep pointing at the same nodes; those on an expanded path are removed. With one glyph, a layer without a stroked path, a listed shape that is not a stroked path, or a locked glyph is an error; with `glyphs` such layers are skipped → {glyph, layer, paths: count, selection: {glyph, layer, shapes: [index]}} or {glyphs: [names], skipped: [{glyph, layer?, reason}]}",
            has_doc,
            expand_outline
        )
        .targets(&[TargetKind::Layer, TargetKind::Shapes])
        .context(&["canvas.path"]),
        cmd!(
            "path.expandOutlineForAllMasters",
            "Expand Outline for All Masters",
            [],
            None,
            "{glyph: name, shapes?: [index] (default: every stroked path)} or {glyphs: [names]} Expand Outline on the master layer of every master. A master layer without a stroked path at the given shapes is skipped and listed; with one glyph it is an error when no master layer changes. When the united outlines of a glyph's masters would differ in points, the outlines are built as with `keepCompatible` where that is possible, and those layers are listed in `compatible` → {glyphs: [names], skipped: [{glyph, layer?, reason}], compatible: [{glyph, layer}]}",
            has_doc,
            expand_outline_all_masters
        )
        .targets(&[TargetKind::Layer, TargetKind::Shapes])
        .context(&["canvas.path"]),
        cmd!(
            "path.setMask",
            "Mask",
            [],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\", shapes: [index] (paths), mask?: bool, mode?: \"subtract\" | \"intersect\" (default subtract; gives a mask without `mask`)} set or clear the paths' mask flag; give `mask`, `mode` or both. A subtracting mask removes its outline (its stroke outline when stroked) from every shape before it in shape order, components included; an intersecting mask keeps only what lies inside it. A mask path stays an ordinary editable path. A locked glyph refuses it → {glyph, layer, shapes: [index], mask: bool, mode: \"subtract\" | \"intersect\" | null}",
            has_doc,
            set_mask
        )
        .targets(&[TargetKind::Layer, TargetKind::Shapes])
        .context(&["canvas.path"]),
        cmd!(
            "path.setReversePaths",
            "Draw and Export Reversed",
            [],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\", shapes: [index] (paths), reverse?: bool = true} set or clear the paths' Reverse Paths attribute. A flagged path is drawn and exported with its direction reversed; the path as stored does not change. A locked glyph refuses it → {glyph, layer, shapes: [index], reverse: bool}",
            has_doc,
            set_reverse_paths
        )
        .targets(&[TargetKind::Layer, TargetKind::Shapes])
        .context(&["canvas.path"]),
        cmd!(
            "filter.shapeOrder",
            "Shape Order",
            ["Filter"],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\", order: [index] (every shape index of the layer once, in the new order: the first is drawn first, at the bottom), matchLayers?: bool} reorder the layer's shapes. Masks act on the shapes before them, so the order decides what a mask cuts. The Shape Order dialog supplies `order`. matchLayers as for glyph.setShapeOrder. A locked glyph refuses it → {glyph, layer, order: [index], selection: {glyph, layer}, matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
            has_doc,
            shape_order
        )
        .targets(&[TargetKind::Layer]),
    ]
}

/// Whether the path is drawn as a stroke, which *Expand Outline* turns into shapes.
pub fn is_stroked(path: &Path) -> bool {
    stroke_style(&path.info.attrs).is_ok_and(|s| s.is_some())
}

// ── Set Stroke ──────────────────────────────────────────────────────────────────────────────────

/// What `path.setStroke` writes; `None` leaves a key as it is.
#[derive(Default)]
struct StrokeEdit {
    remove: bool,
    width: Option<f64>,
    /// `Some(None)` clears the height.
    height: Option<Option<f64>>,
    tip: Option<Kind>,
    angle: Option<f64>,
    fill: Option<bool>,
    /// −1 to 1.
    position: Option<f64>,
    join: Option<Join>,
    cap_start: Option<Cap>,
    cap_end: Option<Cap>,
    cap_axis: Option<CapAxis>,
}

fn size(p: &Params, key: &str) -> Result<Option<f64>> {
    let Some(v) = p.opt_f64(key)? else { return Ok(None) };
    if !(v > 0.0 && v <= MAX_STROKE_WIDTH) {
        return Err(p.bad(format!("`{key}` must be more than 0 and at most {MAX_STROKE_WIDTH}, got {v}")));
    }
    Ok(Some(v))
}

fn named<T>(p: &Params, key: &str, parse: fn(&str) -> Option<T>, choices: &str) -> Result<Option<T>> {
    let Some(name) = p.opt_str(key)? else { return Ok(None) };
    parse(name).map(Some).ok_or_else(|| p.bad(format!("`{key}` must be one of {choices}, got \"{name}\"")))
}

fn tip_named(name: &str) -> Option<Kind> {
    match name {
        "even" => Some(Kind::Even),
        "oval" => Some(Kind::Oval),
        "flat" => Some(Kind::Flat),
        _ => None,
    }
}

/// The word of `path.setStroke` for the kind of a stroke; `None` without one.
fn tip_name(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::Off => None,
        Kind::Even => Some("even"),
        Kind::Oval => Some("oval"),
        Kind::Flat => Some("flat"),
    }
}

impl StrokeEdit {
    fn read(p: &Params, raw: &Value) -> Result<Self> {
        let is_null = |key: &str| raw.get(key).is_some_and(Value::is_null);
        if !STROKE_KEYS.iter().any(|k| raw.get(k).is_some()) {
            return Err(p.bad(format!("give at least one of {}", STROKE_KEYS.join(", "))));
        }
        if is_null("width") {
            if let Some(k) = STROKE_KEYS.iter().skip(1).find(|k| raw.get(**k).is_some()) {
                return Err(p.bad(format!("`width: null` removes the stroke; `{k}` cannot be given with it")));
            }
            return Ok(Self { remove: true, ..Self::default() });
        }
        let position = match p.opt_f64("position")? {
            Some(v) if v.abs() > 100.0 => return Err(p.bad(format!("`position` must be from −100 to 100 (percent), got {v}"))),
            other => other.map(|v| v / 100.0),
        };
        let tip = named(p, "tip", tip_named, "even, oval, flat")?;
        if let Some(key) = ["height", "angle"].iter().find(|key| tip == Some(Kind::Even) && raw.get(**key).is_some_and(|v| !v.is_null())) {
            return Err(p.bad(format!("an even stroke has no `{key}`")));
        }
        if is_null("height") && matches!(tip, Some(Kind::Oval | Kind::Flat)) {
            return Err(p.bad("a nib needs a `height`; leave it out for a quarter of the width"));
        }
        if tip.is_none() && raw.get("startWidths").is_some() {
            return Err(p.bad("`startWidths` goes with `tip`"));
        }
        if let Some(v) = p.opt_f64("angle")?.filter(|v| v.abs() > MAX_NIB_ANGLE) {
            return Err(p.bad(format!("`angle` must be from −{MAX_NIB_ANGLE} to {MAX_NIB_ANGLE}, got {v}")));
        }
        Ok(Self {
            remove: false,
            tip,
            angle: p.opt_f64("angle")?,
            width: size(p, "width")?,
            height: if is_null("height") { Some(None) } else { size(p, "height")?.map(Some) },
            fill: if p.get("fill").is_some() { Some(p.bool_or("fill", false)?) } else { None },
            position,
            join: named(p, "join", Join::from_name, "miter, round, bevel, roundFull")?,
            cap_start: named(p, "capStart", Cap::from_name, "butt, round, square, roundInset, axisAligned")?,
            cap_end: named(p, "capEnd", Cap::from_name, "butt, round, square, roundInset, axisAligned")?,
            cap_axis: named(p, "capAxis", CapAxis::from_name, "auto, x, y")?,
        })
    }

    /// What every matching layer gets: the kind of the stroke, or none.
    fn kind_only(&self) -> Self {
        Self { remove: self.remove, tip: self.tip, ..Self::default() }
    }

    /// Writes the edit. `start`: the width of a stroke that a path without one gets.
    fn apply(&self, attrs: &mut ShapeAttrs, start: f64) -> std::result::Result<(), String> {
        if self.remove {
            clear_stroke(attrs);
            return Ok(());
        }
        if let Some(w) = self.width {
            attrs.stroke_width = Some(Dimension::Number(w));
        }
        if let Some(kind) = self.tip {
            nib::change(attrs, kind, start);
        }
        if let Some(h) = self.height {
            let was = Kind::of(attrs);
            attrs.stroke_height = h.map(Dimension::Number);
            match h {
                None => nib::set(attrs, Nib::default()),
                // A nib is made: its height counts everywhere.
                Some(_) if was == Kind::Even => nib::state_tip(attrs),
                Some(_) => {}
            }
        }
        if let Some(angle) = self.angle {
            if !nib::has_one(attrs) {
                return Err("an even stroke has no angle; give `tip` or `height` with it".into());
            }
            nib::set_angle(attrs, nib::half_turn(angle));
            nib::state_tip(attrs);
        }
        if let Some(f) = self.fill {
            attrs.fill = f;
        }
        if let Some(pos) = self.position {
            attrs.stroke_pos = Some(Dimension::Number(pos));
        }
        if let Some(j) = self.join {
            attrs.line_join = Some(j.code());
        }
        if let Some(c) = self.cap_start {
            attrs.line_cap_start = Some(c.code());
        }
        if let Some(c) = self.cap_end {
            attrs.line_cap_end = Some(c.code());
        }
        match self.cap_axis {
            None => {}
            Some(CapAxis::Auto) => {
                attrs.extra.remove(Family::Native, CAP_AXIS_KEY);
            }
            Some(axis) => attrs.extra.insert(Family::Native, CAP_AXIS_KEY, Plist::String(Str::from(axis.name()))),
        }
        Ok(())
    }

    /// Writes the edit to the paths `shapes`.
    fn write(&self, parts: &mut LayerPartsMut, shapes: &[usize], start: f64) -> std::result::Result<Vec<Value>, String> {
        let mut out = Vec::with_capacity(shapes.len());
        for &i in shapes {
            let path = parts.path_mut(i).ok_or_else(|| format!("shape {i} is not a path"))?;
            self.apply(&mut path.info.attrs, start)?;
            if let Ok(Some(style)) = stroke_style(&path.info.attrs) {
                style.check().map_err(|e| e.to_string())?;
            }
            path.info.tidy();
            out.push(describe(i, &path.info.attrs));
        }
        Ok(out)
    }
}

/// The share of the em that a stroke is wide when nothing else says how wide it begins.
const START_SHARE: f64 = 1.0 / 12.0;

/// How wide the stroke of a path without one begins on each of `layers`, by their ids: as `given` for the layer's master, else
/// its first vertical stem. The others begin as wide as the first of `layers`, whose own last resort is a share of the em.
fn start_widths(font: &Font, p: &Params, given: Option<&Value>, layers: &[&Layer]) -> Result<HashMap<String, f64>> {
    let mut stated = HashMap::new();
    if let Some(given) = given {
        let map = given.as_object().ok_or_else(|| p.bad("`startWidths` must be an object of master ids and widths"))?;
        for (id, width) in map {
            let width = width.as_f64().filter(|w| *w > 0.0 && *w <= MAX_STROKE_WIDTH);
            let width = width.ok_or_else(|| p.bad(format!("`startWidths`: a width must be more than 0 and at most {MAX_STROKE_WIDTH}")))?;
            stated.insert(id.as_str(), width);
        }
    }
    let own = |layer: &Layer| {
        let stem = || font.first_stem(font.master(&layer.master).ok()?, false).filter(|stem| *stem <= MAX_STROKE_WIDTH);
        stated.get(layer.master.as_str()).copied().or_else(stem)
    };
    let first = layers.first().and_then(|layer| own(layer)).unwrap_or_else(|| (f64::from(font.units_per_em) * START_SHARE).round().max(1.0));
    Ok(layers.iter().map(|layer| (layer.id.clone(), own(layer).unwrap_or(first))).collect())
}

/// The stroke attributes of a path as `path.setStroke` names them.
fn describe(index: usize, attrs: &ShapeAttrs) -> Value {
    let dim = |d: &Option<Dimension>| match d {
        None => Value::Null,
        Some(Dimension::Number(n)) => json!(n),
        Some(Dimension::Expression(e)) => json!(e),
    };
    let position = match &attrs.stroke_pos {
        None => json!(0.0),
        Some(Dimension::Number(n)) => json!(n * 100.0),
        Some(Dimension::Expression(e)) => json!(e),
    };
    let cap = |code: Option<u8>| code.and_then(Cap::from_code).unwrap_or_default().name();
    json!({
        "shape": index,
        "width": dim(&attrs.stroke_width),
        "height": dim(&attrs.stroke_height),
        "tip": tip_name(Kind::of(attrs)),
        "angle": nib::stored(attrs).angle,
        "position": position,
        "join": attrs.line_join.and_then(Join::from_code).unwrap_or_default().name(),
        "capStart": cap(attrs.line_cap_start),
        "capEnd": cap(attrs.line_cap_end),
        "capAxis": cap_axis(attrs).name(),
        "fill": attrs.fill,
    })
}

/// The paths a shape-list command acts on: `shapes` must be given and name paths.
fn path_targets(p: &Params, s: &Session) -> Result<Targets> {
    let t = Targets::parse(p)?;
    if t.shapes.is_empty() {
        return Err(p.bad("`shapes` is required: the paths to change"));
    }
    if !(t.points.is_empty() && t.segments.is_empty() && t.anchors.is_empty() && t.guides.is_empty() && t.annotations.is_empty()) {
        return Err(p.bad("takes `shapes` only"));
    }
    let r = t.resolve(s.font()?)?;
    if let Some(i) = t.shapes.iter().find(|i| r.parts.path(**i).is_none()) {
        return Err(p.bad(format!("shape {i} is not a path")));
    }
    Ok(t)
}

fn set_stroke(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("path.setStroke", value)?;
    let edit = StrokeEdit::read(&p, value)?;
    let t = path_targets(&p, s)?;
    let plan = Plan::of(s.font()?, &p, &t)?;
    if plan.is_some() && edit.tip.is_none() && !edit.remove {
        return Err(p.bad("`matchLayers` goes with `tip` or `width: null`"));
    }
    let starts = {
        let font = s.font()?;
        let mut layers = vec![t.resolve(font)?.layer];
        layers.extend(plan.iter().flat_map(|plan| plan.layers(font)));
        start_widths(font, &p, p.get("startWidths"), &layers)?
    };
    let layer = t.layer_id(s.font()?)?;
    let start = |id: &str| starts.get(id).copied().unwrap_or(1.0);
    let label = glyphcraft_engine_base::step_names::label("path.setStroke", value).unwrap_or("Set Stroke");
    let strokes = s.edit(label, |font| {
        let strokes = t.edit_layer(font, |l| edit.write(&mut l.parts_mut(t.side), &t.shapes, start(&layer)).map_err(|e| p.bad(e)))?;
        if let Some(plan) = &plan {
            let edit = edit.kind_only();
            plan.apply(font, &p, |id, parts| edit.write(parts, &t.shapes, start(id)).map(drop))?;
        }
        Ok(strokes)
    })?;
    Ok(with_matched(json!({"glyph": t.glyph, "layer": layer, "shapes": t.shapes, "strokes": strokes}), plan))
}

// ── Mask ────────────────────────────────────────────────────────────────────────────────────────

fn set_mask(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("path.setMask", value)?;
    let mode = named(&p, "mode", mask_mode_named, "\"subtract\", \"intersect\"")?;
    let mask = match (p.get("mask").is_some(), mode) {
        (false, None) => return Err(p.bad("give `mask` (true or false) or `mode`")),
        (false, Some(_)) => true,
        (true, _) => p.bool_or("mask", false)?,
    };
    if !mask && mode.is_some() {
        return Err(p.bad("`mode` sets a mask; it cannot be given with `mask: false`"));
    }
    let mode = mask.then_some(mode.unwrap_or(MaskMode::Subtract));
    let t = path_targets(&p, s)?;
    // Version 4 stores an intersecting mask as value 2; earlier versions read every value as a
    // subtracting mask, so there the mode is also kept in the native extra key.
    let v4 = format_version(s.font()?) >= 4;
    let label = match mode {
        None => "Unmask",
        Some(MaskMode::Subtract) => "Mask",
        Some(MaskMode::Intersect) => "Intersecting Mask",
    };
    s.edit(label, |font| {
        t.edit_layer(font, |layer| {
            let mut parts = layer.parts_mut(t.side);
            for &i in &t.shapes {
                let path = parts.path_mut(i).ok_or_else(|| p.bad(format!("shape {i} is not a path")))?;
                let attrs = &mut path.info.attrs;
                attrs.mask = mode.map(MaskMode::code);
                match mode {
                    Some(MaskMode::Intersect) if !v4 => attrs.extra.insert(Family::Native, MASK_MODE_KEY, Plist::String(Str::from("intersect"))),
                    _ => {
                        attrs.extra.remove(Family::Native, MASK_MODE_KEY);
                    }
                }
                path.info.tidy();
            }
            Ok(())
        })
    })?;
    let layer = t.layer_id(s.font()?)?;
    Ok(json!({"glyph": t.glyph, "layer": layer, "shapes": t.shapes, "mask": mask, "mode": mode.map(mask_mode_name)}))
}

fn mask_mode_named(name: &str) -> Option<MaskMode> {
    match name {
        "subtract" => Some(MaskMode::Subtract),
        "intersect" => Some(MaskMode::Intersect),
        _ => None,
    }
}

fn mask_mode_name(mode: MaskMode) -> &'static str {
    match mode {
        MaskMode::Subtract => "subtract",
        MaskMode::Intersect => "intersect",
    }
}

// ── Reverse Paths ───────────────────────────────────────────────────────────────────────────────

fn set_reverse_paths(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("path.setReversePaths", value)?;
    let reverse = p.bool_or("reverse", true)?;
    let t = path_targets(&p, s)?;
    s.edit(if reverse { "Reverse Paths" } else { "Stop Reversing Paths" }, |font| {
        t.edit_layer(font, |layer| {
            let mut parts = layer.parts_mut(t.side);
            for &i in &t.shapes {
                let path = parts.path_mut(i).ok_or_else(|| p.bad(format!("shape {i} is not a path")))?;
                path.info.attrs.reverse_paths = reverse;
                path.info.tidy();
            }
            Ok(())
        })
    })?;
    let layer = t.layer_id(s.font()?)?;
    Ok(json!({"glyph": t.glyph, "layer": layer, "shapes": t.shapes, "reverse": reverse}))
}

// ── Shape Order ─────────────────────────────────────────────────────────────────────────────────

fn shape_order(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("filter.shapeOrder", value)?;
    let mut t = Targets::parse(&p)?;
    if t.has_lists() {
        return Err(p.bad("takes `order`, not target lists"));
    }
    let list = p.opt_array("order")?.ok_or_else(|| p.bad("`order` is required: every shape index once, in the new order"))?;
    if list.len() > MAX_TARGETS {
        return Err(p.bad(format!("`order` holds {} entries; at most {MAX_TARGETS} are allowed", list.len())));
    }
    let order: Vec<usize> = list
        .iter()
        .map(|v| v.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(|| p.bad(format!("`order` must hold whole numbers from 0, found {v}"))))
        .collect::<Result<_>>()?;
    let count = t.resolve(s.font()?)?.parts.shapes.len();
    let mut seen = vec![false; count];
    for &i in &order {
        match seen.get_mut(i) {
            Some(slot) if !*slot => *slot = true,
            Some(_) => return Err(p.bad(format!("`order` names shape {i} twice"))),
            None => {
                return Err(p.bad(format!(
                    "`order`: shape {i} does not resolve: the layer has {count} {shapes}",
                    shapes = glyphcraft_model::noun(count, "shape", "shapes")
                )));
            }
        }
    }
    if order.len() != count {
        return Err(p.bad(format!("`order` needs one entry for each shape of the layer: it has {} for {count}", order.len())));
    }
    let put = |shapes: &mut Vec<Shape>| {
        let mut slots: Vec<Option<Shape>> = std::mem::take(shapes).into_iter().map(Some).collect();
        for &i in &order {
            let shape = slots.get_mut(i).and_then(Option::take).ok_or_else(|| format!("shape {i} does not resolve"))?;
            shapes.push(shape);
        }
        Ok(())
    };
    let plan = s.edit("Shape Order", |font| {
        let plan = Plan::of(font, &p, &t)?;
        t.edit_layer(font, |layer| put(layer.parts_mut(t.side).shapes).map_err(|m: String| p.bad(m)))?;
        if let Some(plan) = &plan {
            plan.apply(font, &p, |_, parts| put(parts.shapes))?;
        }
        Ok(plan)
    })?;
    t.layer = Some(t.layer_id(s.font()?)?);
    Ok(with_matched(json!({"glyph": t.glyph, "layer": t.layer, "order": order, "selection": t.to_json()}), plan))
}

// ── Expand Outline ──────────────────────────────────────────────────────────────────────────────

/// The paths that replace each stroked path, by shape index.
type Outlines = HashMap<usize, Vec<Path>>;

/// The united stroke outlines of the stroked paths of `shapes` (every one, or those at `only`),
/// rounded to `grid`. The outlines take the curve type of `shapes`, or with no curve among them
/// quadratic when `font_quadratic`. With `few`, they are drawn again with few nodes. With `only`, an
/// index that is not a stroked path fails.
fn united_outlines(shapes: &[Shape], only: Option<&[usize]>, grid: f64, font_quadratic: bool, few: bool) -> std::result::Result<Outlines, String> {
    if let Some(only) = only {
        for &i in only {
            match shapes.get(i) {
                Some(Shape::Path(path)) if is_stroked(path) => {}
                Some(_) => return Err(format!("shape {i} is not a stroked path")),
                None => {
                    return Err(format!(
                        "shape {i} does not resolve: the layer has {} {shapes}",
                        shapes.len(),
                        shapes = glyphcraft_model::noun(shapes.len(), "shape", "shapes")
                    ));
                }
            }
        }
    }
    let quadratic = glyphcraft_model::curve_type::quadratic_curves(shapes).unwrap_or(font_quadratic);
    let mut expanded = Outlines::new();
    for (i, shape) in shapes.iter().enumerate() {
        let Shape::Path(path) = shape else { continue };
        if only.is_some_and(|o| !o.contains(&i)) {
            continue;
        }
        let Some(style) = stroke_style(&path.info.attrs)? else { continue };
        let mut outline = glyphcraft_compile::thickness::stroke_path(path, &style).map_err(|e| format!("shape {i}: {e}"))?;
        if few {
            outline = glyphcraft_compile::thickness::redraw_path(&outline, path, &style).map_err(|e| format!("shape {i}: {e}"))?;
        }
        expanded.insert(i, to_paths(&outline, path, grid, quadratic).map_err(|e| format!("shape {i}: {e}"))?);
    }
    Ok(expanded)
}

/// Replaces the stroked paths of `shapes` (every one, or those at `only`) by the outlines of their
/// strokes: those in `ready`, else the united ones ([`united_outlines`]). Nothing changes when it
/// fails.
fn expand_shapes(
    shapes: &mut Vec<Shape>,
    only: Option<&[usize]>,
    grid: f64,
    font_quadratic: bool,
    ready: Option<&Outlines>,
) -> std::result::Result<Vec<usize>, String> {
    let mut expanded = match ready {
        Some(ready) => ready.clone(),
        None => united_outlines(shapes, only, grid, font_quadratic, true)?,
    };
    if expanded.is_empty() {
        return Ok(Vec::new());
    }
    let old = std::mem::take(shapes);
    let mut new = Vec::new();
    for (i, shape) in old.into_iter().enumerate() {
        match expanded.remove(&i) {
            Some(paths) => {
                for path in paths {
                    new.push(shapes.len());
                    shapes.push(Shape::Path(path).anew());
                }
            }
            None => shapes.push(shape),
        }
    }
    Ok(new)
}

/// Expand Outline on one side of `layer`. The middle lines of the foreground are kept in the background. The new paths are none of those they take the place of, so the end of the edit has
/// a PostScript end on an expanded path become a number at its node's place, and removes a TrueType instruction or corner
/// component on one. Returns the indices of the new paths.
fn expand_side(
    layer: &mut Layer,
    side: LayerSide,
    only: Option<&[usize]>,
    grid: f64,
    font_quadratic: bool,
    ready: Option<&Outlines>,
) -> std::result::Result<Vec<usize>, String> {
    let kept: Vec<Shape> = match side {
        LayerSide::Foreground => stroked(layer.parts(side).shapes, only).into_iter().map(|(_, path)| Shape::Path(path.clone())).collect(),
        LayerSide::Background | LayerSide::Mask | LayerSide::BackgroundMask => Vec::new(),
    };
    let new = expand_shapes(layer.parts_mut(side).shapes, only, grid, font_quadratic, ready)?;
    // Asking for the background would make one.
    if !new.is_empty() && !kept.is_empty() {
        layer.parts_mut(LayerSide::Background).shapes.extend(kept);
    }
    Ok(new)
}

// ── Outlines with the same points in every master ───────────────────────────────────────────────

/// The outlines of one glyph's layers, by layer id.
type GlyphOutlines = HashMap<String, Outlines>;

/// The stroked paths among `shapes` (every one, or those at `only`), by shape index.
fn stroked<'a>(shapes: &'a [Shape], only: Option<&[usize]>) -> Vec<(usize, &'a Path)> {
    shapes
        .iter()
        .enumerate()
        .filter_map(|(i, sh)| match sh {
            Shape::Path(p) if is_stroked(p) && only.is_none_or(|o| o.contains(&i)) => Some((i, p)),
            _ => None,
        })
        .collect()
}

/// The stroke outlines of `layers` (one glyph's, side `side`) built together, so that every
/// layer gets the same paths with the same node types. The layers must have stroked paths at the
/// same shape indices, none of them a mask. A layer without one (of those in `only`) is left out;
/// `required` names the layers that must not be.
fn compatible_outlines(
    layers: &[&Layer],
    required: &[String],
    side: LayerSide,
    only: Option<&[usize]>,
    grid: f64,
    font_quadratic: bool,
) -> std::result::Result<GlyphOutlines, String> {
    let shapes: Vec<(&Layer, Vec<(usize, &Path)>)> = layers.iter().map(|l| (*l, stroked(l.parts(side).shapes, only))).collect();
    let indices = |list: &[(usize, &Path)]| list.iter().map(|(i, _)| *i).collect::<Vec<_>>();
    let Some(want) = shapes.iter().map(|(_, list)| indices(list)).find(|v| !v.is_empty()) else { return Ok(GlyphOutlines::new()) };
    for (layer, list) in &shapes {
        let skipped = list.is_empty() && !required.contains(&layer.id);
        if !skipped && indices(list) != want {
            return Err(format!("layer `{}` does not have its stroked paths at the same shapes as the other masters", layer.id));
        }
    }
    let shapes: Vec<_> = shapes.into_iter().filter(|(_, list)| !list.is_empty()).collect();
    let quadratic = shapes.iter().any(|(l, _)| glyphcraft_model::curve_type::quadratic_curves(l.parts(side).shapes).unwrap_or(font_quadratic));
    let mut out: GlyphOutlines = shapes.iter().map(|(l, _)| (l.id.clone(), Outlines::new())).collect();
    for (slot, &i) in want.iter().enumerate() {
        let paths: Vec<&Path> = shapes.iter().filter_map(|(_, list)| list.get(slot).map(|(_, p)| *p)).collect();
        // Each piece of a mask would act on its own.
        if paths.iter().any(|p| p.info.attrs.mask.is_some_and(|m| m != 0)) {
            return Err(format!("shape {i} is a mask: its stroke cannot be expanded so that the masters still match"));
        }
        let mut beziers = Vec::with_capacity(paths.len());
        let mut styles = Vec::with_capacity(paths.len());
        let mut widths = Vec::with_capacity(paths.len());
        let mut spans = Vec::with_capacity(paths.len());
        let labels: Vec<&str> = shapes.iter().map(|(l, _)| l.id.as_str()).collect();
        let knots = glyphcraft_compile::thickness::matched_knots(&paths, &labels).map_err(|e| format!("shape {i}: {e}"))?;
        for (path, knots) in paths.iter().zip(knots) {
            beziers.push(knots.bez);
            styles.push(stroke_style(&path.info.attrs)?.ok_or_else(|| format!("shape {i} has no stroke"))?);
            widths.push(knots.widths);
            spans.push(knots.spans);
        }
        let sources: Vec<StrokeSource> = beziers
            .iter()
            .zip(&styles)
            .zip(widths.iter().zip(&spans))
            .map(|((path, style), (widths, spans))| StrokeSource { path, style: *style, widths, spans })
            .collect();
        let built = stroke_outlines_compatible(&sources).map_err(|e| format!("shape {i}: {e}"))?;
        let expanded = same_point_paths(&built, &paths, grid, quadratic);
        for ((layer, _), paths) in shapes.iter().zip(expanded) {
            if let Some(o) = out.get_mut(&layer.id) {
                o.insert(i, paths);
            }
        }
    }
    Ok(out)
}

/// The builder's contours as model paths, one list per source, with `templates`' attributes minus
/// the stroke. No node is dropped, however close to its neighbours, so the sources keep the same
/// ones; points are rounded to `grid`, and with `quadratic` each curve becomes the same number of
/// quadratic ones in every source.
fn same_point_paths(built: &[Vec<BezPath>], templates: &[&Path], grid: f64, quadratic: bool) -> Vec<Vec<Path>> {
    let at = |p: Point| round_point(p, grid);
    let mut out: Vec<Vec<Path>> = built.iter().map(|_| Vec::new()).collect();
    let count = built.first().map_or(0, Vec::len);
    for c in 0..count {
        let contours: Vec<&[PathEl]> = built.iter().filter_map(|s| s.get(c).map(BezPath::elements)).collect();
        let mut nodes: Vec<Vec<Node>> = contours.iter().map(|_| Vec::new()).collect();
        let mut last: Vec<Point> = contours.iter().map(|_| Point::ZERO).collect();
        let len = contours.first().map_or(0, |c| c.len());
        for e in 0..len {
            let cubics: Vec<CubicBez> = contours
                .iter()
                .zip(&last)
                .filter_map(|(els, &p0)| match els.get(e) {
                    Some(&PathEl::CurveTo(a, b, p)) => Some(CubicBez::new(p0, a, b, p)),
                    _ => None,
                })
                .collect();
            let splines = if quadratic && !cubics.is_empty() { curves_to_quadratic(&cubics, QUADRATIC_TOLERANCE) } else { None };
            for (k, ((els, nodes), last)) in contours.iter().zip(nodes.iter_mut()).zip(last.iter_mut()).enumerate() {
                match els.get(e) {
                    Some(&PathEl::MoveTo(p)) => *last = p,
                    Some(&PathEl::LineTo(p)) => {
                        let q = at(p);
                        nodes.push(Node::new(q.x, q.y, NodeKind::Line));
                        *last = p;
                    }
                    Some(&PathEl::CurveTo(a, b, p)) => {
                        let (off, kind) = match splines.as_ref().and_then(|s| s.get(k)) {
                            Some(quads) => (quads.iter().map(|q| q.p1).collect::<Vec<_>>(), NodeKind::QCurve),
                            None => (vec![a, b], NodeKind::Curve),
                        };
                        for q in off.into_iter().chain([p]).map(at) {
                            nodes.push(Node::new(q.x, q.y, NodeKind::OffCurve));
                        }
                        if let Some(n) = nodes.last_mut() {
                            n.kind = kind;
                        }
                        *last = p;
                    }
                    _ => {}
                }
            }
        }
        // A node is smooth only where it is in every source.
        for n in &mut nodes {
            mark_smooth(n, true);
        }
        let smooth: Vec<bool> = (0..nodes.first().map_or(0, Vec::len)).map(|i| nodes.iter().all(|n| n.get(i).is_some_and(|n| n.smooth))).collect();
        for ((out, mut nodes), template) in out.iter_mut().zip(nodes).zip(templates) {
            for (node, smooth) in nodes.iter_mut().zip(&smooth) {
                node.smooth = *smooth;
            }
            let mut path = Path::new(true, nodes);
            path.info = template.info.clone();
            clear_expanded(&mut path.info.attrs);
            path.info.tidy();
            out.push(path);
        }
    }
    out
}

/// The outlines `keepCompatible` gives the layers `targets` of `glyph`: built together with the
/// glyph's master layers.
fn kept_compatible(
    font: &Font,
    glyph: &str,
    targets: &[String],
    side: LayerSide,
    only: Option<&[usize]>,
    grid: f64,
    font_quadratic: bool,
) -> std::result::Result<GlyphOutlines, String> {
    let Some(g) = font.glyph(glyph) else { return Ok(GlyphOutlines::new()) };
    let masters: Vec<String> = font.masters.iter().map(|m| m.id.clone()).collect();
    let layers: Vec<&Layer> = g.layers.iter().filter(|l| targets.contains(&l.id) || masters.contains(&l.id)).collect();
    // Without a stroke to expand there is nothing to plan; each layer says so itself.
    if layers.iter().filter(|l| targets.contains(&l.id)).all(|l| stroked(l.parts(side).shapes, only).is_empty()) {
        return Ok(GlyphOutlines::new());
    }
    compatible_outlines(&layers, &masters, side, only, grid, font_quadratic)
}

/// What Expand Outline for All Masters puts in each master layer of `glyph`: the united outlines,
/// or, where those differ in points between the layers and the strokes can be built together,
/// the compatible ones (then `true`).
fn all_masters_outlines(
    font: &Font,
    glyph: &str,
    masters: &[String],
    only: Option<&[usize]>,
    grid: f64,
    font_quadratic: bool,
) -> (GlyphOutlines, bool) {
    let Some(g) = font.glyph(glyph) else { return (GlyphOutlines::new(), false) };
    let layers: Vec<&Layer> = g.layers.iter().filter(|l| masters.contains(&l.id)).collect();
    // A layer that fails is left to report its error when it is expanded.
    let united = |few: bool| -> GlyphOutlines {
        let outlines = |l: &&Layer| united_outlines(l.parts(LayerSide::Foreground).shapes, only, grid, font_quadratic, few).ok();
        layers.iter().filter_map(|l| outlines(l).map(|o| (l.id.clone(), o))).filter(|(_, o)| !o.is_empty()).collect()
    };
    let points = |o: &Outlines| {
        let mut list: Vec<_> = o
            .iter()
            .map(|(i, paths)| (*i, paths.iter().map(|p| (p.closed, p.nodes.iter().map(|n| n.kind).collect::<Vec<_>>())).collect::<Vec<_>>()))
            .collect();
        list.sort_by_key(|(i, _)| *i);
        list
    };
    let agree = |outlines: &GlyphOutlines| {
        let mut all = outlines.values().map(points);
        let first = all.next();
        all.all(|p| Some(p) == first)
    };
    let every_node = united(false);
    if agree(&every_node) {
        // Each master is drawn again by itself, so the masters may stop agreeing.
        let few = united(true);
        return (if few.len() == every_node.len() && agree(&few) { few } else { every_node }, false);
    }
    let united = every_node;
    let layers: Vec<&Layer> = layers.into_iter().filter(|l| united.contains_key(&l.id)).collect();
    match compatible_outlines(&layers, &[], LayerSide::Foreground, only, grid, font_quadratic) {
        Ok(built) => (built, true),
        Err(_) => (united, false),
    }
}

fn bad_for(command: &'static str) -> impl Fn(String) -> EngineError {
    move |message| EngineError::BadParams { command: command.into(), message }
}

fn expand_outline(s: &mut Session, value: &Value) -> Result<Value> {
    const ID: &str = "path.expandOutline";
    let p = Params::new(ID, value)?;
    let font = s.font()?;
    let step = grid(font);
    let font_quadratic = font.draws_quadratic();
    let keep = p.bool_or("keepCompatible", false)?;
    if p.get("glyphs").is_some() {
        if let Some(k) = ["shapes", "side"].iter().find(|k| p.get(k).is_some()) {
            return Err(p.bad(format!("`{k}` goes with one `glyph`; with `glyphs` every stroked path is expanded")));
        }
        let sc = scope(&p, font)?;
        let mut plans: HashMap<String, std::result::Result<GlyphOutlines, String>> = HashMap::new();
        if keep {
            for name in &sc.glyphs {
                crate::work::check()?;
                plans.insert(name.clone(), kept_compatible(font, name, &sc.layers, LayerSide::Foreground, None, step, font_quadratic));
            }
        }
        let out = s.edit("Expand Outline", |font| {
            each_layer(font, &sc, ID, |name, layer| {
                let ready = match plans.get(name) {
                    Some(Err(e)) => return Ok(Some(e.clone())),
                    Some(Ok(plan)) => plan.get(&layer.id),
                    None => None,
                };
                Ok(match expand_side(layer, LayerSide::Foreground, None, step, font_quadratic, ready) {
                    Ok(v) if v.is_empty() => Some("the layer has no stroked path".into()),
                    Ok(_) => None,
                    Err(e) => Some(e),
                })
            })
        })?;
        return Ok(out.to_json());
    }
    if p.get("layers").is_some() {
        return Err(p.bad("`layers` goes with `glyphs`; with one `glyph` give `layer`"));
    }
    let mut t = Targets::parse(&p)?;
    if !(t.points.is_empty() && t.segments.is_empty() && t.anchors.is_empty() && t.guides.is_empty() && t.annotations.is_empty()) {
        return Err(p.bad("takes `shapes` only"));
    }
    let only = (!t.shapes.is_empty()).then(|| t.shapes.clone());
    let bad = bad_for(ID);
    let plan = if keep {
        let font = s.font()?;
        let id = t.layer_id(font)?;
        // An index that is not a stroked path of the addressed layer is reported as such.
        if let Some(layer) = font.glyph(&t.glyph).and_then(|g| g.layers.iter().find(|l| l.id == id)) {
            united_outlines(layer.parts(t.side).shapes, only.as_deref(), step, font_quadratic, false).map_err(&bad)?;
        }
        Some(kept_compatible(font, &t.glyph, std::slice::from_ref(&id), t.side, only.as_deref(), step, font_quadratic).map_err(&bad)?)
    } else {
        None
    };
    let new = s.edit("Expand Outline", |font| {
        t.edit_layer(font, |layer| {
            let ready = plan.as_ref().and_then(|p| p.get(&layer.id));
            let new = expand_side(layer, t.side, only.as_deref(), step, font_quadratic, ready).map_err(&bad)?;
            if new.is_empty() {
                return Err(bad("the layer has no stroked path".into()));
            }
            Ok(new)
        })
    })?;
    t.layer = Some(t.layer_id(s.font()?)?);
    let count = new.len();
    t.shapes = new;
    Ok(json!({"glyph": t.glyph, "layer": t.layer, "paths": count, "selection": t.to_json()}))
}

fn expand_outline_all_masters(s: &mut Session, value: &Value) -> Result<Value> {
    const ID: &str = "path.expandOutlineForAllMasters";
    let p = Params::new(ID, value)?;
    if let Some(k) = ["layer", "layers", "side"].iter().find(|k| p.get(k).is_some()) {
        return Err(p.bad(format!("`{k}` is not taken: every master layer is expanded")));
    }
    let font = s.font()?;
    let step = grid(font);
    let font_quadratic = font.draws_quadratic();
    let mut sc: Scope = scope(&p, font)?;
    sc.layers = font.masters.iter().map(|m| m.id.clone()).collect();
    let only: Option<Vec<usize>> = match p.opt_array("shapes")? {
        None => None,
        Some(_) if !sc.single => return Err(p.bad("`shapes` goes with one `glyph`")),
        Some(_) => Some(Targets::parse(&p)?.shapes),
    };
    let mut plans: HashMap<String, (GlyphOutlines, bool)> = HashMap::new();
    for name in &sc.glyphs {
        crate::work::check()?;
        plans.insert(name.clone(), all_masters_outlines(font, name, &sc.layers, only.as_deref(), step, font_quadratic));
    }
    let (out, compatible) = s.edit("Expand Outline for All Masters", |font| {
        let mut compatible = Vec::new();
        let out = each_layer(font, &sc, ID, |name, layer| {
            let plan = plans.get(name);
            let ready = plan.and_then(|(p, _)| p.get(&layer.id));
            let expanded = expand_side(layer, LayerSide::Foreground, only.as_deref(), step, font_quadratic, ready);
            Ok(match expanded {
                Ok(v) if v.is_empty() => Some("the layer has no stroked path".into()),
                Ok(_) => {
                    if ready.is_some() && plan.is_some_and(|(_, c)| *c) {
                        compatible.push(json!({"glyph": name, "layer": layer.id}));
                    }
                    None
                }
                Err(e) => Some(e),
            })
        })?;
        Ok((out, compatible))
    })?;
    if sc.single && out.glyphs.is_empty() {
        let reasons: Vec<String> = out.skipped.iter().filter_map(|v| v.get("reason").and_then(Value::as_str)).map(str::to_string).collect();
        return Err(p.bad(format!("no master layer has a stroked path to expand ({})", reasons.join("; "))));
    }
    let mut reply = out.to_json();
    if let Some(o) = reply.as_object_mut() {
        o.insert("compatible".into(), Value::Array(compatible));
    }
    Ok(reply)
}
