//! Path attribute commands of full-colour layers: stroke, fill, gradient and the image-only effects
//! of the given paths (`docs/spec/15-color-fonts.md` § 6). Refused on other layers.
//!
//! Attributes are per path (`color.fullColor.attributesPerPath`). Every command takes the layer
//! and the paths as a target object (`glyph`, `layer?`, `side?`, `shapes?`); without `shapes` it
//! acts on every path of the layer. A command that a single listed path refuses changes nothing.
//!
//! A component takes a fill or a gradient as a whole, and no stroke, shadow or pattern: an export writes none for it.
//! Without a fill or a gradient of its own it shows the colors of its glyph, when that has any; removing the attribute
//! "color" gets those back.
//!
//! A colour parameter is `"#RRGGBB"`, `"#RRGGBBAA"` or the palette form `{palette, alpha?}` the
//! commands report, whose index must be a row of the palettes of the layer's master (65535, the
//! text colour, is always accepted). The `resolved` hex a report adds is ignored when sent back.
//!
//! Gradient geometry is stored as the file format stores it, as fractions of the path's bounds
//! (0,0 bottom left, 1,1 top right); `attributes.setGradientPosition` takes font units and
//! converts them. A gradient replaces the fill colour without clearing it, so removing the
//! gradient brings the fill back (`color.fullColor.gradientReplacesFill`). Fully transparent
//! colours are how a removed fill or stroke is stored (`color.fullColor.transparentSwatch`).
//! Shadows and the pattern image are never written to a font; only the PNG and PDF pictures of
//! `glyph.exportArtwork` draw them (`color.fullColor.imageOnlyEffects`).

pub use glyphcraft_engine_base::cmd::attributes::*;

use std::collections::{BTreeMap, HashSet};

use glyphcraft_color::Rgba;
use glyphcraft_color::paint::takes_paint;
use glyphcraft_color::palette::{self, FOREGROUND_INDEX};
use glyphcraft_geom::{Point, Rect, Several, Shape as _};
use glyphcraft_model::plist::{Str, Value as Plist};
use glyphcraft_model::{
    Color, ColorStop, Dimension, Extend, Family, Font, Gradient, GradientKind, Layer, MAX_GRADIENT_STOPS, Path, Shadow, Shape, ShapeAttrs,
};
use glyphcraft_pathops::MAX_STROKE_WIDTH;
use serde_json::{Map, Value, json};

use super::*;
use crate::params::{MAX_TARGETS, Params, TargetKind, Targets, kind};

/// The fill a new path on a full-colour layer gets: 50 % gray, opaque
/// (`color.fullColor.defaultGrayFill`).
pub const DEFAULT_FILL: Color = Color::Rgba([0.5, 0.5, 0.5, 1.0]);
/// The colour a stroke gets when a path without a stroke colour is given a width.
pub const DEFAULT_STROKE: Color = Color::Rgba([0.0, 0.0, 0.0, 1.0]);
/// What a removed fill or stroke is set to.
pub const TRANSPARENT: Color = Color::Rgba([0.0, 0.0, 0.0, 0.0]);
/// A shadow or inner shadow added without parameters.
const DEFAULT_SHADOW: Shadow = Shadow { blur: 10.0, color: Color::Rgba([0.0, 0.0, 0.0, 0.5]), offset: [10.0, -10.0] };
/// Largest shadow blur and offset, in font units.
const MAX_EFFECT: f64 = 10_000.0;
/// Largest gradient coordinate as a fraction of the path's bounds.
const MAX_RELATIVE: f64 = 1_000.0;

/// The `.glyphs` keys the readers keep untyped until they fill the typed fields; a command that
/// writes the typed field drops them so a file never holds both.
const GLYPHS_GRADIENT_KEY: &str = "gradient";
const GLYPHS_SHADOW_KEY: &str = "shadow";
const GLYPHS_INNER_SHADOW_KEY: &str = "shadowIn";

pub fn specs() -> Vec<CommandSpec> {
    let specs = vec![
        cmd!(
            "attributes.setStrokeWidth",
            "Set Stroke Width",
            [],
            None,
            "{glyph: name, layer: id (a full-color layer), side?: \"foreground\" | \"background\", shapes?: [index] (paths; `paths` is accepted too; default: every path of the layer), width: number | null (font units, 0 to 10000; null is 0, no visible stroke)} set the stroke width of the paths. A path without a stroke color gets an opaque black one. Refused on a layer that is not full-color and on a locked glyph → {glyph, layer, shapes: [index], attributes: [{shape, fill, fillTransparent, stroke: {width, alignment, color, transparent}, gradient, shadow, innerShadow, patternImage}]}",
            has_doc,
            set_stroke_width
        ),
        cmd!(
            "attributes.setStrokeAlignment",
            "Set Stroke Alignment",
            [],
            None,
            "{glyph: name, layer: id (a full-color layer), side?, shapes?: [index] (default: every path), alignment: \"center\" | \"inside\" | \"outside\"} place the stroke on the path, inside it (left of the path direction for a counter-clockwise path) or outside it → {glyph, layer, shapes, attributes} (as `attributes.setStrokeWidth`)",
            has_doc,
            set_stroke_alignment
        ),
        cmd!(
            "attributes.setStrokeColor",
            "Set Stroke Color",
            [],
            None,
            "{glyph: name, layer: id (a full-color layer), side?, shapes?: [index] (default: every path), color: \"#RRGGBB\" | \"#RRGGBBAA\" | {palette, alpha?}} set the stroke color of the paths → {glyph, layer, shapes, attributes} (as `attributes.setStrokeWidth`)",
            has_doc,
            set_stroke_color
        ),
        cmd!(
            "attributes.removeStroke",
            "Remove Stroke",
            [],
            None,
            "{glyph: name, layer: id (a full-color layer), side?, shapes?: [index] (default: every path)} set the stroke width of the paths to 0 and the stroke color to fully transparent → {glyph, layer, shapes, attributes} (as `attributes.setStrokeWidth`)",
            has_doc,
            remove_stroke
        ),
        cmd!(
            "attributes.setFillColor",
            "Set Fill Color",
            [],
            None,
            "{glyph: name, layer: id (a full-color layer), side?, shapes?: [index] (paths and components; default: every shape that takes a color), color: \"#RRGGBB\" | \"#RRGGBBAA\" | {palette, alpha?}} set the solid fill of the paths. Refused when a path has a gradient, which replaces the fill → {glyph, layer, shapes, attributes} (as `attributes.setStrokeWidth`)",
            has_doc,
            set_fill_color
        ),
        cmd!(
            "attributes.removeFill",
            "Remove Fill",
            [],
            None,
            "{glyph: name, layer: id (a full-color layer), side?, shapes?: [index] (paths and components; default: every shape that takes a color)} make the fill of the paths fully transparent. Refused when a path has a gradient → {glyph, layer, shapes, attributes} (as `attributes.setStrokeWidth`)",
            has_doc,
            remove_fill
        ),
        cmd!(
            "attributes.addGradient",
            "Add Gradient",
            [],
            None,
            "{glyph: name, layer: id (a full-color layer), side?, shapes?: [index] (paths and components; default: every shape that takes a color), type?: \"linear\" | \"radial\" | \"conic\" (default linear), stops?: [{offset: 0..1, color: \"#RRGGBBAA\" | {palette, alpha?}}] (2 to 256; default: the path's fill color at 0 and the same color fully transparent at 1), extend?: \"pad\" | \"repeat\" | \"reflect\" (default pad)} give the paths a gradient, which replaces their fill; a gradient they had is replaced. A new linear gradient runs from the left middle to the right middle of the path's bounds; a radial one is centered, from radius 0 to half the width; a conic one is centered and turns 360° → {glyph, layer, shapes, attributes} (as `attributes.setStrokeWidth`; gradient positions are fractions of the path's bounds)",
            has_doc,
            add_gradient
        ),
        cmd!(
            "attributes.removeGradient",
            "Remove Gradient",
            [],
            None,
            "{glyph: name, layer: id (a full-color layer), side?, shapes?: [index] (paths and components; default: every shape that takes a color)} remove the gradient of the paths, which shows their fill color again. Refused when none of the paths has a gradient → {glyph, layer, shapes, attributes} (as `attributes.setStrokeWidth`)",
            has_doc,
            remove_gradient
        ),
        cmd!(
            "attributes.setGradientType",
            "Set Gradient Type",
            [],
            None,
            "{glyph: name, layer: id (a full-color layer), side?, shapes?: [index] (paths and components; default: every shape that takes a color), type?: \"linear\" | \"radial\" | \"conic\", extend?: \"pad\" | \"repeat\" | \"reflect\"} change the gradient of the paths; at least one of `type` and `extend`. A new type places the gradient as `attributes.addGradient` does and keeps the stops. Refused when a path has no gradient → {glyph, layer, shapes, attributes} (as `attributes.setStrokeWidth`)",
            has_doc,
            set_gradient_type
        ),
        cmd!(
            "attributes.addGradientStop",
            "Add Gradient Stop",
            [],
            None,
            "{glyph: name, layer: id (a full-color layer), side?, shapes?: [index] (paths and components; default: every shape that takes a color), offset?: 0..1 (default: the middle of the widest gap between the path's stops, 0 and 1 counting as ends), color?: \"#RRGGBB\" | \"#RRGGBBAA\" | {palette, alpha?} (default: the gradient's color at `offset`)} insert a color stop into the gradient of each path, after the stops at the same offset. Refused when a path has no gradient or already has 256 stops → {glyph, layer, shapes, attributes, stops: [index] (the new stop's index, path by path)}",
            has_doc,
            add_gradient_stop
        ),
        cmd!(
            "attributes.removeGradientStop",
            "Remove Gradient Stop",
            [],
            None,
            "{glyph: name, layer: id (a full-color layer), side?, shapes?: [index] (paths and components; default: every shape that takes a color), stop: index} delete a color stop from the gradient of each path. Refused when a path has no gradient, no such stop, or only two stops → {glyph, layer, shapes, attributes} (as `attributes.setStrokeWidth`)",
            has_doc,
            remove_gradient_stop
        ),
        cmd!(
            "attributes.setGradientStopColor",
            "Set Gradient Stop Color",
            [],
            None,
            "{glyph: name, layer: id (a full-color layer), side?, shapes?: [index] (paths and components; default: every shape that takes a color), stop: index, color?: \"#RRGGBB\" | \"#RRGGBBAA\" | {palette, alpha?}, offset?: 0..1} recolor or move one color stop of the gradient of each path; at least one of `color` and `offset`. A moved stop is placed after the stops at its new offset. Refused when a path has no gradient or no such stop → {glyph, layer, shapes, attributes, stops: [index] (the stop's index afterwards, path by path)}",
            has_doc,
            set_gradient_stop_color
        ),
        cmd!(
            "attributes.setGradientStops",
            "Set Gradient Stops",
            [],
            None,
            "{glyph: name, layer: id (a full-color layer), side?, shapes?: [index] (paths and components; default: every shape that takes a color), stops: [{offset: 0..1, color: \"#RRGGBB\" | \"#RRGGBBAA\" | {palette, alpha?}}] (2 to 256)} replace the color stops of the gradient of each path with `stops`, sorted by offset (stops at one offset keep their order), as one undo step: what a gradient bar edit that adds, removes, moves and recolors stops at once sends. Refused when a path has no gradient → {glyph, layer, shapes, attributes} (as `attributes.setStrokeWidth`)",
            has_doc,
            set_gradient_stops
        ),
        cmd!(
            "attributes.setGradientPosition",
            "Set Gradient Position",
            [],
            None,
            "{glyph: name, layer: id (a full-color layer), side?, shapes?: [index] (paths and components; default: every shape that takes a color), start: [x, y], end?: [x, y], relative?: bool (default false: font units; true: fractions of the path's bounds, within ±1000)} place the gradient of each path: the start and end of a linear gradient, the center of a radial gradient's start circle and of its end circle, the center of a conic gradient (which takes no `end`). Without `end` the end moves with the start. Font units are converted to fractions of each path's bounds, so a path without width or height needs `relative`. Refused when a path has no gradient → {glyph, layer, shapes, attributes} (as `attributes.setStrokeWidth`)",
            has_doc,
            set_gradient_position
        ),
        cmd!(
            query "attributes.describe",
            "Describe Attributes",
            [],
            None,
            "{glyph: name, layer: id (a full-color layer), side?, shapes?: [index] (paths and components; default: every shape that takes a color)} what the paths share: → {glyph, layer, shapes, shared: {fill, strokeWidth, strokeAlignment, strokeColor, gradient, gradientType, gradientStops, strokeTransparent, fillTransparent, shadow, innerShadow, patternImage} (each the value every path has, or {mixed: true, range?: {least, most, none?: true (some have no number)}} when they differ, with the smallest and the largest of numbers; colors as the attribute commands report them: \"#RRGGBBAA\", or {palette, alpha, resolved?} with `resolved` the hex palette 0 gives), anyGradient: whether some path has a gradient, attributes: [one entry per path as the attribute commands report it]}",
            has_doc,
            describe_paths
        ),
        cmd!(
            "attributes.addAttribute",
            "Add Attribute",
            [],
            None,
            "{glyph: name, layer: id (a full-color layer), side?, shapes?: [index] (paths, and for a gradient components too; default: every one), attribute: \"gradient\" | \"shadow\" | \"innerShadow\" | \"patternImage\", …} add a style to the paths. `gradient` takes the parameters of `attributes.addGradient`. `shadow` and `innerShadow` take blur?: number (font units, 0 to 10000), offset?: [x, y] (font units, within ±10000), color?: \"#RRGGBBAA\" | {palette, alpha?}; a new one is black at 50 % opacity with blur 10 and offset [10, −10], and given keys change an existing one. Refused, as `gradient` is, on a path that keeps a value of that style from its file that can't be edited. `patternImage` takes image?: path (a file reference). Shadows and pattern images are drawn by image export only and never written to a font → {glyph, layer, shapes, attributes} (as `attributes.setStrokeWidth`)",
            has_doc,
            add_attribute
        ).files(const { &[FileParam::read("image")] }),
        cmd!(
            "attributes.removeAttribute",
            "Remove Attribute",
            [],
            None,
            "{glyph: name, layer: id (a full-color layer), side?, shapes?: [index] (paths, and for a gradient components too; default: every one), attribute: \"gradient\" | \"shadow\" | \"innerShadow\" | \"patternImage\" | \"color\" (components only: their own fill and gradient, so that they show their glyph's colors)} remove one added style from the paths; without its gradient a path shows its fill color again. Refused when none of the paths has that attribute → {glyph, layer, shapes, attributes} (as `attributes.setStrokeWidth`)",
            has_doc,
            remove_attribute
        ),
        cmd!(
            "attributes.setGradientGeometry",
            "Set Gradient Geometry",
            [],
            None,
            "{glyph: name, layer: id (a full-color layer), side?, shapes?: [index] (paths and components; default: every shape that takes a color), startRadius?, endRadius? (radial: fractions of the path's width, 0 to 1000), angle? (radial: the rotation of the ellipse in degrees, within ±360), circle?: bool (radial: circles stay circles in a box of any proportions, whatever the angle; other apps draw ellipses), startAngle?, sweep? (conic: degrees, within ±360; `sweep` is what a report calls the conic `angle`)} set the radii and angles of the gradient of each path; at least one. Refused when a path has no gradient or one of another type → {glyph, layer, shapes, attributes} (as `attributes.setStrokeWidth`)",
            has_doc,
            set_gradient_geometry
        ),
    ];
    specs.into_iter().map(|c| c.targets(&[TargetKind::Layer, TargetKind::Shapes])).collect()
}

// ── Helpers shared with other commands ────────────────────────────────────────────────────────────

/// A path about to be added to `layer`: on a full-colour layer, a path with neither a fill colour
/// nor a gradient gets the gray fill (`color.fullColor.defaultGrayFill`).
pub fn style_new_path(layer: &Layer, mut path: Path) -> Path {
    if is_full_color(layer) && path.info.attrs.fill_color.is_none() && !has_gradient(&path.info.attrs) {
        path.info.attrs.fill_color = Some(DEFAULT_FILL);
    }
    path
}

/// Whether `layer` is a full-colour layer, by the colour kind a layer resolves to: a master layer,
/// or a layer whose palette attribute takes precedence, is not one even with the full-colour flag.
pub(super) fn is_full_color(layer: &Layer) -> bool {
    matches!(glyphcraft_color::layers::kind(layer), Some(glyphcraft_color::layers::ColorLayerKind::FullColor))
}

/// Whether a colour is fully transparent, which the swatches show crossed out.
pub fn is_transparent(color: &Color) -> bool {
    match color {
        Color::Rgba([_, _, _, a]) => *a <= 0.0,
        Color::Palette { alpha, .. } => *alpha <= 0.0,
    }
}

/// Whether the path has a gradient, typed or still kept as the `.glyphs` value it was read from.
pub fn has_gradient(attrs: &ShapeAttrs) -> bool {
    attrs.gradient.is_some() || attrs.extra.get(Family::Glyphs, GLYPHS_GRADIENT_KEY).is_some()
}

/// A colour as the commands report it: `#RRGGBBAA`, or `{palette, alpha}` for a palette entry,
/// with `resolved`, its hex in `base` (palette 0), when that palette has the row.
pub fn color_json(color: &Color, base: &[Rgba]) -> Value {
    match color {
        Color::Rgba(c) => {
            let [r, g, b, a] = c.map(|v| if v.is_finite() { (v.clamp(0.0, 1.0) * 255.0).round() as u8 } else { 0 });
            json!(Rgba::new(r, g, b, a).hex())
        }
        Color::Palette { index, alpha } => {
            let mut out = json!({"palette": index, "alpha": alpha});
            if let (Some(entry), Value::Object(m)) = (base.get(usize::from(*index)), &mut out) {
                let [r, g, b, a] = entry.to_f64();
                let resolved = color_json(&Color::Rgba([r, g, b, a * alpha]), base);
                m.insert("resolved".into(), resolved);
            }
            out
        }
    }
}

/// The attributes of one path as the commands report them; `base` is palette 0.
pub fn describe(index: usize, attrs: &ShapeAttrs, base: &[Rgba]) -> Value {
    let color_json = |c: &Color| color_json(c, base);
    let dimension = |d: &Option<Dimension>| match d {
        None => Value::Null,
        Some(Dimension::Number(n)) => json!(n),
        Some(Dimension::Expression(e)) => json!(e),
    };
    let alignment = match &attrs.stroke_pos {
        None => json!("center"),
        Some(Dimension::Number(n)) => json!(alignment_name(*n)),
        Some(Dimension::Expression(e)) => json!(e),
    };
    let shadow = |s: &Option<Shadow>| match s {
        None => Value::Null,
        Some(s) => json!({"blur": s.blur, "offset": s.offset, "color": color_json(&s.color)}),
    };
    let pattern = attrs.extra.get(Family::Native, PATTERN_IMAGE_KEY).map(|v| json!(v.as_str().unwrap_or_default()));
    json!({
        "shape": index,
        "fill": attrs.fill_color.as_ref().map(color_json),
        "fillTransparent": attrs.fill_color.as_ref().is_some_and(is_transparent),
        "stroke": {
            "width": dimension(&attrs.stroke_width),
            "alignment": alignment,
            "color": attrs.stroke_color.as_ref().map(color_json),
            "transparent": attrs.stroke_color.as_ref().is_some_and(is_transparent),
        },
        "gradient": attrs.gradient.as_ref().map(|g| gradient_json(g, base)),
        "shadow": shadow(&attrs.shadow),
        "innerShadow": shadow(&attrs.shadow_in),
        "patternImage": pattern,
    })
}

fn alignment_name(position: f64) -> &'static str {
    if position < -0.5 {
        "inside"
    } else if position > 0.5 {
        "outside"
    } else {
        "center"
    }
}

fn gradient_json(g: &Gradient, base: &[Rgba]) -> Value {
    let point = |p: Point| json!([p.x, p.y]);
    let mut m = Map::new();
    match g.kind {
        GradientKind::Linear { start, end } => {
            m.insert("type".into(), json!("linear"));
            m.insert("start".into(), point(start));
            m.insert("end".into(), point(end));
        }
        GradientKind::Radial { start, end, start_radius, end_radius, angle, circle } => {
            m.insert("type".into(), json!("radial"));
            m.insert("start".into(), point(start));
            m.insert("end".into(), point(end));
            m.insert("startRadius".into(), json!(start_radius));
            m.insert("endRadius".into(), json!(end_radius));
            m.insert("angle".into(), json!(angle));
            if circle {
                m.insert("circle".into(), json!(true));
            }
        }
        GradientKind::Conic { center, start_angle, angle, control_radius } => {
            m.insert("type".into(), json!("conic"));
            m.insert("center".into(), point(center));
            m.insert("startAngle".into(), json!(start_angle));
            m.insert("angle".into(), json!(angle));
            m.insert("controlRadius".into(), json!(control_radius));
        }
    }
    let stops: Vec<Value> = g.stops.iter().map(|s| json!({"offset": s.offset, "color": color_json(&s.color, base)})).collect();
    m.insert("stops".into(), Value::Array(stops));
    m.insert("extend".into(), json!(extend_name(g.extend)));
    Value::Object(m)
}

fn extend_name(e: Extend) -> &'static str {
    match e {
        Extend::Pad => "pad",
        Extend::Repeat => "repeat",
        Extend::Reflect => "reflect",
    }
}

// ── Parameters ──────────────────────────────────────────────────────────────────────────────────

fn attrs_of(shape: &Shape) -> Option<&ShapeAttrs> {
    match shape {
        Shape::Path(path) => Some(&path.info.attrs),
        Shape::Component(c) => Some(&c.info.attrs),
        Shape::Image(_) | Shape::Raw(_) => None,
    }
}

/// The layer and paths a command acts on: a full-colour layer and the listed paths, or every
/// path of the layer when none is listed.
fn targets(p: &Params, s: &Session) -> Result<Targets> {
    find_targets(p, s, false)
}

/// As [`targets`], with the components that take a paint ([`takes_paint`]).
fn paint_targets(p: &Params, s: &Session) -> Result<Targets> {
    find_targets(p, s, true)
}

fn find_targets(p: &Params, s: &Session, components: bool) -> Result<Targets> {
    let mut t = Targets::parse(p)?;
    if !(t.points.is_empty() && t.segments.is_empty() && t.anchors.is_empty() && t.guides.is_empty() && t.annotations.is_empty()) {
        return Err(p.bad("takes `shapes` only"));
    }
    if let Some(list) = p.opt_array("paths")? {
        if !t.shapes.is_empty() {
            return Err(p.bad("give `shapes` or `paths`, not both"));
        }
        if list.len() > MAX_TARGETS {
            return Err(p.bad(format!("`paths` holds {} entries; at most {MAX_TARGETS} are allowed", list.len())));
        }
        let mut seen = HashSet::new();
        for v in list {
            let i = v
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| p.bad(format!("`paths` must hold whole numbers from 0, found {v}")))?;
            if seen.insert(i) {
                t.shapes.push(i);
            }
        }
    }
    let font = s.font()?;
    let r = t.resolve(font)?;
    if !is_full_color(r.layer) {
        return Err(p.bad(format!(
            "layer `{}` of `{}` is not a full-color layer: path attributes belong to the paths of full-color layers",
            r.layer.id, t.glyph
        )));
    }
    let takes = |shape: &Shape| matches!(shape, Shape::Path(_)) || components && takes_paint(shape);
    let shapes: Vec<usize> = if t.shapes.is_empty() {
        let all: Vec<usize> = r.parts.shapes.iter().enumerate().filter(|(_, shape)| takes(shape)).map(|(i, _)| i).collect();
        if all.is_empty() {
            let what = if components { "shape that takes a color" } else { "paths" };
            return Err(p.bad(format!("layer `{}` of `{}` has no {what}", r.layer.id, t.glyph)));
        }
        all
    } else {
        for &i in &t.shapes {
            match r.parts.shapes.get(i) {
                Some(shape) if takes(shape) => {}
                Some(Shape::Component(c)) if components => {
                    return Err(p.bad(format!("the component of `{}` keeps the colors of the color layers of `{}`", c.glyph, c.glyph)));
                }
                Some(Shape::Component(_)) => return Err(p.bad(format!("shape {i} is a component, which has a fill and no stroke or effect"))),
                _ => return Err(p.bad(format!("shape {i} is not a path"))),
            }
        }
        t.shapes.clone()
    };
    let layer = r.layer.id.clone();
    t.shapes = shapes;
    t.layer = Some(layer);
    Ok(t)
}

/// Runs `f` on the attributes of every target shape as one undo step, then tidies the shape's attribute box.
fn edit_attrs<T>(s: &mut Session, p: &Params, t: &Targets, label: &str, mut f: impl FnMut(usize, &mut ShapeAttrs) -> Result<T>) -> Result<Vec<T>> {
    s.edit(label, |font| {
        t.edit_layer(font, |layer| {
            let parts = layer.parts_mut(t.side);
            let mut out = Vec::with_capacity(t.shapes.len());
            for &i in &t.shapes {
                match parts.shapes.get_mut(i) {
                    Some(Shape::Path(path)) => {
                        out.push(f(i, &mut path.info.attrs)?);
                        path.info.tidy();
                    }
                    Some(Shape::Component(c)) => {
                        out.push(f(i, &mut c.info.attrs)?);
                        c.info.tidy();
                    }
                    _ => return Err(p.bad(format!("shape {i} is not a path"))),
                }
            }
            Ok(out)
        })
    })
}

/// Palette 0 of the palettes of `master`; empty when there is none or they cannot be read.
fn base_palette(font: &Font, master: &str) -> Vec<Rgba> {
    palette::read(font, Some(master)).ok().and_then(|p| p.palette(0).map(<[Rgba]>::to_vec)).unwrap_or_default()
}

/// Refuses a palette colour whose row the palettes of the target layer's master lack.
fn check_rows<'a>(p: &Params, s: &Session, t: &Targets, colors: impl IntoIterator<Item = &'a Color>) -> Result<()> {
    let mut used = colors.into_iter().filter_map(|c| match c {
        Color::Palette { index, .. } if *index != FOREGROUND_INDEX => Some(*index),
        _ => None,
    });
    let Some(first) = used.next() else { return Ok(()) };
    let highest = used.fold(first, u16::max);
    let font = s.font()?;
    let r = t.resolve(font)?;
    let rows = palette::read(font, Some(&r.layer.master)).map_err(|e| p.bad(e.to_string()))?.rows();
    if usize::from(highest) >= rows {
        return Err(p.bad(format!(
            "the palettes have {rows} {colors}, so there is no color {highest}",
            colors = glyphcraft_model::noun(rows, "color", "colors")
        )));
    }
    Ok(())
}

/// The command's result: the target and the attributes of every target path afterwards.
fn report(s: &Session, t: &Targets) -> Result<Value> {
    let font = s.font()?;
    let r = t.resolve(font)?;
    let base = base_palette(font, &r.layer.master);
    let attributes: Vec<Value> = t.shapes.iter().filter_map(|&i| r.parts.shapes.get(i).and_then(attrs_of).map(|a| describe(i, a, &base))).collect();
    Ok(json!({"glyph": t.glyph, "layer": t.layer, "shapes": t.shapes, "attributes": attributes}))
}

fn report_with(s: &Session, t: &Targets, key: &str, value: Value) -> Result<Value> {
    let mut out = report(s, t)?;
    if let Value::Object(m) = &mut out {
        m.insert(key.into(), value);
    }
    Ok(out)
}

/// What a colour parameter may be.
const COLOR_FORMS: &str = "\"#RRGGBB\", \"#RRGGBBAA\" or {palette, alpha?}";

/// `#RRGGBB` or `#RRGGBBAA` as an RGBA colour, or `{palette, alpha?}` as a palette entry. Whether
/// the palettes have the row is checked by [`check_rows`], which knows the layer.
fn parse_color(p: &Params, key: &str, v: &Value) -> Result<Color> {
    match v {
        Value::String(text) => {
            let rgba = Rgba::parse_hex(text).ok_or_else(|| p.bad(format!("`{key}` must be a color {COLOR_FORMS}, got \"{text}\"")))?;
            Ok(Color::Rgba(rgba.to_f64()))
        }
        Value::Object(o) => {
            if let Some(other) = o.keys().find(|k| !matches!(k.as_str(), "palette" | "alpha" | "resolved")) {
                return Err(p.bad(format!("`{key}` has an unknown key `{other}`: a palette color is {{palette, alpha?}}")));
            }
            let index = o
                .get("palette")
                .and_then(Value::as_u64)
                .and_then(|n| u16::try_from(n).ok())
                .ok_or_else(|| p.bad(format!("`{key}.palette` must be a color index from 0 to 65535")))?;
            let alpha = match o.get("alpha") {
                None => 1.0,
                Some(a) => {
                    a.as_f64().filter(|a| (0.0..=1.0).contains(a)).ok_or_else(|| p.bad(format!("`{key}.alpha` must be a number from 0 to 1")))?
                }
            };
            Ok(Color::Palette { index, alpha })
        }
        other => Err(p.bad(format!("`{key}` must be a color {COLOR_FORMS}, found {}", kind(other)))),
    }
}

fn opt_color(p: &Params, key: &str) -> Result<Option<Color>> {
    p.get(key).map(|v| parse_color(p, key, v)).transpose()
}

fn color(p: &Params, key: &str) -> Result<Color> {
    opt_color(p, key)?.ok_or_else(|| p.bad(format!("`{key}` is required: {COLOR_FORMS}")))
}

fn check_offset(p: &Params, key: &str, offset: f64) -> Result<f64> {
    if (0.0..=1.0).contains(&offset) { Ok(offset) } else { Err(p.bad(format!("`{key}` must be from 0 to 1, got {offset}"))) }
}

fn opt_offset(p: &Params) -> Result<Option<f64>> {
    p.opt_f64("offset")?.map(|o| check_offset(p, "offset", o)).transpose()
}

fn stop_index(p: &Params) -> Result<usize> {
    let n = p.opt_int("stop", 0, MAX_GRADIENT_STOPS as i64)?.ok_or_else(|| p.bad("`stop` is required: the stop's index"))?;
    usize::try_from(n).map_err(|_| p.bad("`stop` must be a whole number from 0"))
}

/// `[x, y]` with both numbers finite and within ±`limit`.
fn point(p: &Params, key: &str, limit: f64) -> Result<Option<Point>> {
    let Some(list) = p.opt_array(key)? else { return Ok(None) };
    let bad = || p.bad(format!("`{key}` must be [x, y]: two finite numbers within ±{limit}"));
    let [x, y] = list.as_slice() else { return Err(bad()) };
    match (x.as_f64(), y.as_f64()) {
        (Some(x), Some(y)) if x.is_finite() && y.is_finite() && x.abs() <= limit && y.abs() <= limit => Ok(Some(Point::new(x, y))),
        _ => Err(bad()),
    }
}

fn default_kind(p: &Params, name: &str) -> Result<GradientKind> {
    let center = Point::new(0.5, 0.5);
    match name {
        "linear" => Ok(GradientKind::Linear { start: Point::new(0.0, 0.5), end: Point::new(1.0, 0.5) }),
        "radial" => Ok(GradientKind::Radial { start: center, end: center, start_radius: 0.0, end_radius: 0.5, angle: 0.0, circle: false }),
        "conic" => Ok(GradientKind::Conic { center, start_angle: 0.0, angle: 360.0, control_radius: 0.5 }),
        other => Err(p.bad(format!("`type` must be linear, radial or conic, got \"{other}\""))),
    }
}

fn kind_name(k: &GradientKind) -> &'static str {
    match k {
        GradientKind::Linear { .. } => "linear",
        GradientKind::Radial { .. } => "radial",
        GradientKind::Conic { .. } => "conic",
    }
}

fn opt_extend(p: &Params) -> Result<Option<Extend>> {
    match p.opt_str("extend")? {
        None => Ok(None),
        Some("pad") => Ok(Some(Extend::Pad)),
        Some("repeat") => Ok(Some(Extend::Repeat)),
        Some("reflect") => Ok(Some(Extend::Reflect)),
        Some(other) => Err(p.bad(format!("`extend` must be pad, repeat or reflect, got \"{other}\""))),
    }
}

/// Puts `stop` into `stops` after every stop at the same or a lower offset; returns its index.
fn insert_stop(stops: &mut Vec<ColorStop>, stop: ColorStop) -> usize {
    let at = stops.iter().position(|s| s.offset > stop.offset).unwrap_or(stops.len());
    stops.insert(at, stop);
    at
}

/// The colour a gradient paints at `offset`: the stops' colours mixed linearly, the nearer stop's
/// colour when one of the two is a palette entry, the end colour beyond the stops.
fn color_at(stops: &[ColorStop], offset: f64) -> Color {
    let before = stops.iter().filter(|s| s.offset <= offset).max_by(|a, b| a.offset.total_cmp(&b.offset));
    let after = stops.iter().filter(|s| s.offset >= offset).min_by(|a, b| a.offset.total_cmp(&b.offset));
    match (before, after) {
        (Some(a), Some(b)) => match (a.color, b.color) {
            (Color::Rgba(x), Color::Rgba(y)) => {
                let span = b.offset - a.offset;
                let f = if span > 0.0 { ((offset - a.offset) / span).clamp(0.0, 1.0) } else { 0.0 };
                let mut mixed = x;
                for (m, (u, v)) in mixed.iter_mut().zip(x.iter().zip(y.iter())) {
                    *m = u + (v - u) * f;
                }
                Color::Rgba(mixed)
            }
            _ if offset - a.offset <= b.offset - offset => a.color,
            _ => b.color,
        },
        (Some(a), None) => a.color,
        (None, Some(b)) => b.color,
        (None, None) => DEFAULT_FILL,
    }
}

fn transparent_version(c: Color) -> Color {
    match c {
        Color::Rgba([r, g, b, _]) => Color::Rgba([r, g, b, 0.0]),
        Color::Palette { index, .. } => Color::Palette { index, alpha: 0.0 },
    }
}

fn gradient_mut<'a>(p: &Params, i: usize, attrs: &'a mut ShapeAttrs) -> Result<&'a mut Gradient> {
    attrs.gradient.as_mut().ok_or_else(|| p.bad(format!("shape {i} has no gradient")))
}

fn refuse_gradient(p: &Params, i: usize, attrs: &ShapeAttrs) -> Result<()> {
    if has_gradient(attrs) {
        return Err(p.bad(format!("shape {i} has a gradient, which replaces the fill: remove the gradient first")));
    }
    Ok(())
}

// ── Stroke ──────────────────────────────────────────────────────────────────────────────────────

fn set_stroke_width(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("attributes.setStrokeWidth", value)?;
    let width = match (value.get("width"), p.opt_f64("width")?) {
        (None, _) => return Err(p.bad("`width` is required: font units, or null for 0")),
        (Some(_), None) => 0.0,
        (Some(_), Some(w)) if (0.0..=MAX_STROKE_WIDTH).contains(&w) => w,
        (Some(_), Some(w)) => return Err(p.bad(format!("`width` must be from 0 to {MAX_STROKE_WIDTH}, got {w}"))),
    };
    let t = targets(&p, s)?;
    edit_attrs(s, &p, &t, "Set Stroke Width", |_, a| {
        a.stroke_width = Some(Dimension::Number(width));
        if width > 0.0 && a.stroke_color.is_none() {
            a.stroke_color = Some(DEFAULT_STROKE);
        }
        Ok(())
    })?;
    report(s, &t)
}

fn set_stroke_alignment(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("attributes.setStrokeAlignment", value)?;
    let position = match p.str("alignment")? {
        "center" => None,
        "inside" => Some(-1.0),
        "outside" => Some(1.0),
        other => return Err(p.bad(format!("`alignment` must be center, inside or outside, got \"{other}\""))),
    };
    let t = targets(&p, s)?;
    edit_attrs(s, &p, &t, "Set Stroke Alignment", |_, a| {
        a.stroke_pos = position.map(Dimension::Number);
        Ok(())
    })?;
    report(s, &t)
}

fn set_stroke_color(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("attributes.setStrokeColor", value)?;
    let c = color(&p, "color")?;
    let t = targets(&p, s)?;
    check_rows(&p, s, &t, [&c])?;
    edit_attrs(s, &p, &t, "Set Stroke Color", |_, a| {
        a.stroke_color = Some(c);
        Ok(())
    })?;
    report(s, &t)
}

fn remove_stroke(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("attributes.removeStroke", value)?;
    let t = targets(&p, s)?;
    edit_attrs(s, &p, &t, "Remove Stroke", |_, a| {
        a.stroke_width = Some(Dimension::Number(0.0));
        a.stroke_color = Some(TRANSPARENT);
        Ok(())
    })?;
    report(s, &t)
}

// ── Fill ────────────────────────────────────────────────────────────────────────────────────────

fn set_fill_color(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("attributes.setFillColor", value)?;
    let c = color(&p, "color")?;
    let t = paint_targets(&p, s)?;
    check_rows(&p, s, &t, [&c])?;
    edit_attrs(s, &p, &t, "Set Fill Color", |i, a| {
        refuse_gradient(&p, i, a)?;
        a.fill_color = Some(c);
        Ok(())
    })?;
    report(s, &t)
}

fn remove_fill(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("attributes.removeFill", value)?;
    let t = paint_targets(&p, s)?;
    edit_attrs(s, &p, &t, "Remove Fill", |i, a| {
        refuse_gradient(&p, i, a)?;
        a.fill_color = Some(TRANSPARENT);
        Ok(())
    })?;
    report(s, &t)
}

// ── Gradient ────────────────────────────────────────────────────────────────────────────────────

/// What `attributes.addGradient` (and `attributes.addAttribute` with `gradient`) writes.
struct NewGradient {
    kind: GradientKind,
    stops: Option<Vec<ColorStop>>,
    extend: Extend,
}

impl NewGradient {
    fn read(p: &Params) -> Result<Self> {
        let gradient_kind = default_kind(p, p.opt_str("type")?.unwrap_or("linear"))?;
        let stops = stop_list(p, "stops")?;
        Ok(Self { kind: gradient_kind, stops, extend: opt_extend(p)?.unwrap_or_default() })
    }

    /// The colours the parameters name.
    fn colors(&self) -> impl Iterator<Item = &Color> {
        self.stops.iter().flatten().map(|s| &s.color)
    }

    fn apply(&self, attrs: &mut ShapeAttrs) {
        let stops = self.stops.clone().unwrap_or_else(|| {
            let fill = attrs.fill_color.unwrap_or(DEFAULT_FILL);
            vec![ColorStop { offset: 0.0, color: fill }, ColorStop { offset: 1.0, color: transparent_version(fill) }]
        });
        attrs.gradient = Some(Gradient { kind: self.kind, stops, extend: self.extend });
        attrs.extra.remove(Family::Glyphs, GLYPHS_GRADIENT_KEY);
    }
}

/// The colour stops listed under `key`, sorted by offset (a stable sort: stops at one offset keep their order); `None`
/// when `key` is absent. At least two and at most [`MAX_GRADIENT_STOPS`].
fn stop_list(p: &Params, key: &str) -> Result<Option<Vec<ColorStop>>> {
    let Some(list) = p.opt_array(key)? else { return Ok(None) };
    if list.len() < 2 {
        return Err(p.bad(format!("a gradient needs at least two stops, got {}", list.len())));
    }
    if list.len() > MAX_GRADIENT_STOPS {
        return Err(p.bad(format!("`{key}` holds {} stops; at most {MAX_GRADIENT_STOPS} are allowed", list.len())));
    }
    let mut stops = list
        .iter()
        .enumerate()
        .map(|(n, v)| {
            let Value::Object(o) = v else {
                return Err(p.bad(format!("each stop must be an object {{offset, color}}, found {}", kind(v))));
            };
            let offset_key = format!("{key}[{n}].offset");
            let offset = o
                .get("offset")
                .and_then(Value::as_f64)
                .filter(|f| f.is_finite())
                .ok_or_else(|| p.bad(format!("`{offset_key}` must be a number from 0 to 1")))?;
            let offset = check_offset(p, &offset_key, offset)?;
            let color_key = format!("{key}[{n}].color");
            let color = parse_color(p, &color_key, o.get("color").ok_or_else(|| p.bad(format!("`{color_key}` is required")))?)?;
            Ok(ColorStop { offset, color })
        })
        .collect::<Result<Vec<_>>>()?;
    stops.sort_by(|a, b| a.offset.total_cmp(&b.offset));
    Ok(Some(stops))
}

fn add_gradient(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("attributes.addGradient", value)?;
    let new = NewGradient::read(&p)?;
    let t = paint_targets(&p, s)?;
    check_rows(&p, s, &t, new.colors())?;
    edit_attrs(s, &p, &t, "Add Gradient", |i, a| {
        Style::Gradient.refuse_kept(&p, i, a)?;
        new.apply(a);
        Ok(())
    })?;
    report(s, &t)
}

fn remove_gradient(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("attributes.removeGradient", value)?;
    let t = paint_targets(&p, s)?;
    {
        let r = t.resolve(s.font()?)?;
        if !t.shapes.iter().any(|&i| r.parts.shapes.get(i).and_then(attrs_of).is_some_and(has_gradient)) {
            return Err(p.bad("none of the shapes has a gradient"));
        }
    }
    edit_attrs(s, &p, &t, "Remove Gradient", |_, a| {
        a.gradient = None;
        a.extra.remove(Family::Glyphs, GLYPHS_GRADIENT_KEY);
        Ok(())
    })?;
    report(s, &t)
}

fn set_gradient_type(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("attributes.setGradientType", value)?;
    let new_kind = p.opt_str("type")?.map(|name| default_kind(&p, name)).transpose()?;
    let extend = opt_extend(&p)?;
    if new_kind.is_none() && extend.is_none() {
        return Err(p.bad("give `type`, `extend` or both"));
    }
    let t = paint_targets(&p, s)?;
    edit_attrs(s, &p, &t, "Set Gradient Type", |i, a| {
        let g = gradient_mut(&p, i, a)?;
        if let Some(k) = new_kind.filter(|k| kind_name(k) != kind_name(&g.kind)) {
            g.kind = k;
        }
        if let Some(e) = extend {
            g.extend = e;
        }
        Ok(())
    })?;
    report(s, &t)
}

fn add_gradient_stop(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("attributes.addGradientStop", value)?;
    let given = opt_offset(&p)?;
    let c = opt_color(&p, "color")?;
    let t = paint_targets(&p, s)?;
    check_rows(&p, s, &t, &c)?;
    let indices = edit_attrs(s, &p, &t, "Add Gradient Stop", |i, a| {
        let g = gradient_mut(&p, i, a)?;
        if g.stops.len() >= MAX_GRADIENT_STOPS {
            return Err(p.bad(format!("the gradient of shape {i} already has {MAX_GRADIENT_STOPS} stops")));
        }
        let offset = given.unwrap_or_else(|| widest_gap_middle(&g.stops));
        let color = c.unwrap_or_else(|| color_at(&g.stops, offset));
        Ok(insert_stop(&mut g.stops, ColorStop { offset, color }))
    })?;
    report_with(s, &t, "stops", json!(indices))
}

fn remove_gradient_stop(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("attributes.removeGradientStop", value)?;
    let stop = stop_index(&p)?;
    let t = paint_targets(&p, s)?;
    edit_attrs(s, &p, &t, "Remove Gradient Stop", |i, a| {
        let g = gradient_mut(&p, i, a)?;
        if stop >= g.stops.len() {
            return Err(p.bad(format!("the gradient of shape {i} has no stop {stop}: it has {}", g.stops.len())));
        }
        if g.stops.len() <= 2 {
            return Err(p.bad(format!("the gradient of shape {i} has two stops, the fewest a gradient can have")));
        }
        g.stops.remove(stop);
        Ok(())
    })?;
    report(s, &t)
}

fn set_gradient_stop_color(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("attributes.setGradientStopColor", value)?;
    let stop = stop_index(&p)?;
    let c = opt_color(&p, "color")?;
    let offset = opt_offset(&p)?;
    if c.is_none() && offset.is_none() {
        return Err(p.bad("give `color`, `offset` or both"));
    }
    let t = paint_targets(&p, s)?;
    check_rows(&p, s, &t, &c)?;
    let indices = edit_attrs(s, &p, &t, "Set Gradient Stop Color", |i, a| {
        let g = gradient_mut(&p, i, a)?;
        if stop >= g.stops.len() {
            return Err(p.bad(format!("the gradient of shape {i} has no stop {stop}: it has {}", g.stops.len())));
        }
        let mut edited = g.stops.remove(stop);
        if let Some(c) = c {
            edited.color = c;
        }
        match offset {
            Some(o) => {
                edited.offset = o;
                Ok(insert_stop(&mut g.stops, edited))
            }
            None => {
                g.stops.insert(stop, edited);
                Ok(stop)
            }
        }
    })?;
    report_with(s, &t, "stops", json!(indices))
}

/// The offset in the middle of the widest gap between `stops`, 0 and 1 counting as ends: where a stop added without
/// an offset goes.
fn widest_gap_middle(stops: &[ColorStop]) -> f64 {
    let mut at: Vec<f64> = stops.iter().map(|s| s.offset).filter(|o| o.is_finite()).map(|o| o.clamp(0.0, 1.0)).collect();
    at.push(0.0);
    at.push(1.0);
    at.sort_by(f64::total_cmp);
    at.windows(2)
        .filter_map(|w| Some((*w.first()?, *w.get(1)?)))
        .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))
        .map_or(0.5, |(a, b)| (a + b) / 2.0)
}

fn set_gradient_stops(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("attributes.setGradientStops", value)?;
    let stops = stop_list(&p, "stops")?.ok_or_else(|| p.bad("`stops` is required: [{offset, color}], at least two"))?;
    let t = paint_targets(&p, s)?;
    check_rows(&p, s, &t, stops.iter().map(|s| &s.color))?;
    edit_attrs(s, &p, &t, "Set Gradient Stops", |i, a| {
        let g = gradient_mut(&p, i, a)?;
        g.stops.clone_from(&stops);
        Ok(())
    })?;
    report(s, &t)
}

/// The box of each target shape: of a path itself, of a component the outline it draws, as an export takes it.
fn bounds_of(p: &Params, s: &Session, t: &Targets) -> Result<BTreeMap<usize, Rect>> {
    let font = s.font()?;
    let r = t.resolve(font)?;
    let mut out = BTreeMap::new();
    for &i in &t.shapes {
        let bez = match r.parts.shapes.get(i) {
            Some(Shape::Path(path)) => path.to_bez().map_err(|why| p.bad(format!("shape {i}: {why}")))?,
            Some(Shape::Component(c)) => c.affine() * font.outline(&c.glyph, &r.layer.master).map_err(|why| p.bad(format!("shape {i}: {why}")))?,
            _ => continue,
        };
        out.insert(i, if bez.elements().is_empty() { Rect::ZERO } else { bez.bounding_box() });
    }
    Ok(out)
}

fn set_gradient_position(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("attributes.setGradientPosition", value)?;
    let relative = p.bool_or("relative", false)?;
    let limit = if relative { MAX_RELATIVE } else { glyphcraft_model::MAX_COORDINATE };
    let start = point(&p, "start", limit)?.ok_or_else(|| p.bad("`start` is required: [x, y]"))?;
    let end = point(&p, "end", limit)?;
    let t = paint_targets(&p, s)?;
    let boxes = if relative { BTreeMap::new() } else { bounds_of(&p, s, &t)? };
    edit_attrs(s, &p, &t, "Set Gradient Position", |i, a| {
        let to_fraction = if relative {
            None
        } else {
            let bounds = boxes.get(&i).copied().unwrap_or_default();
            if !(bounds.width() > 0.0 && bounds.height() > 0.0) {
                return Err(
                    p.bad(format!("shape {i} has no width or no height, so a position in font units cannot be placed on it: give `relative: true`"))
                );
            }
            Some(bounds)
        };
        let place = |pt: Point| to_fraction.map_or(pt, |b| Point::new((pt.x - b.x0) / b.width(), (pt.y - b.y0) / b.height()));
        let (start, end) = (place(start), end.map(place));
        let g = gradient_mut(&p, i, a)?;
        match &mut g.kind {
            GradientKind::Linear { start: s0, end: e0 } | GradientKind::Radial { start: s0, end: e0, .. } => {
                let moved = start - *s0;
                *e0 = end.unwrap_or(*e0 + moved);
                *s0 = start;
            }
            GradientKind::Conic { center, .. } => {
                if end.is_some() {
                    return Err(p.bad("a conic gradient has one center: give `start` only"));
                }
                *center = start;
            }
        }
        if !g.numbers().all(|n| n.is_finite() && n.abs() <= MAX_RELATIVE) {
            return Err(p.bad(format!("the gradient of shape {i} would lie more than {MAX_RELATIVE} times its size away from the shape")));
        }
        Ok(())
    })?;
    report(s, &t)
}

// ── Gradient geometry ───────────────────────────────────────────────────────────────────────────

/// Largest gradient angle either way, in degrees.
const MAX_ANGLE: f64 = 360.0;

fn set_gradient_geometry(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("attributes.setGradientGeometry", value)?;
    let number = |key: &str, min: f64, max: f64| -> Result<Option<f64>> {
        match p.opt_f64(key)? {
            Some(n) if !(min..=max).contains(&n) => Err(p.bad(format!("`{key}` must be from {min} to {max}, got {n}"))),
            other => Ok(other),
        }
    };
    let start_r = number("startRadius", 0.0, MAX_RELATIVE)?;
    let end_r = number("endRadius", 0.0, MAX_RELATIVE)?;
    let turn = number("angle", -MAX_ANGLE, MAX_ANGLE)?;
    let from = number("startAngle", -MAX_ANGLE, MAX_ANGLE)?;
    let sweep = number("sweep", -MAX_ANGLE, MAX_ANGLE)?;
    let round = p.get("circle").map(|_| p.bool_or("circle", false)).transpose()?;
    let radial = start_r.is_some() || end_r.is_some() || turn.is_some() || round.is_some();
    let conic = from.is_some() || sweep.is_some();
    if !radial && !conic {
        return Err(p.bad("give `startRadius`, `endRadius`, `angle`, `circle`, `startAngle` or `sweep`"));
    }
    let t = paint_targets(&p, s)?;
    edit_attrs(s, &p, &t, "Set Gradient Geometry", |i, a| {
        let g = gradient_mut(&p, i, a)?;
        let found = kind_name(&g.kind);
        match &mut g.kind {
            GradientKind::Radial { start_radius, end_radius, angle, circle, .. } if !conic => {
                *start_radius = start_r.unwrap_or(*start_radius);
                *end_radius = end_r.unwrap_or(*end_radius);
                *angle = turn.unwrap_or(*angle);
                *circle = round.unwrap_or(*circle);
            }
            GradientKind::Conic { start_angle, angle, .. } if !radial => {
                *start_angle = from.unwrap_or(*start_angle);
                *angle = sweep.unwrap_or(*angle);
            }
            _ => {
                return Err(p.bad(format!(
                    "the gradient of shape {i} is {found}: `startRadius`, `endRadius`, `angle` and `circle` belong to a radial gradient, `startAngle` and `sweep` to a conic one"
                )));
            }
        }
        Ok(())
    })?;
    report(s, &t)
}

// ── Remove Attribute ────────────────────────────────────────────────────────────────────────────

/// An added style of a path.
#[derive(Clone, Copy)]
enum Style {
    Gradient,
    Shadow,
    InnerShadow,
    Pattern,
    /// A component's fill and gradient, without which it shows its glyph's colors.
    OwnColor,
}

impl Style {
    /// Whether the path has the style, typed or still kept as the value it was read from.
    fn present(self, a: &ShapeAttrs) -> bool {
        match self {
            Style::Gradient => has_gradient(a),
            Style::Shadow => a.shadow.is_some() || a.extra.get(Family::Glyphs, GLYPHS_SHADOW_KEY).is_some(),
            Style::InnerShadow => a.shadow_in.is_some() || a.extra.get(Family::Glyphs, GLYPHS_INNER_SHADOW_KEY).is_some(),
            Style::Pattern => a.extra.get(Family::Native, PATTERN_IMAGE_KEY).is_some(),
            Style::OwnColor => a.fill_color.is_some() || has_gradient(a),
        }
    }

    /// Refuses to add over a style kept as the file had it: it reads as absent, and a new one in
    /// its place would drop the file's values.
    fn refuse_kept(self, p: &Params, i: usize, a: &ShapeAttrs) -> Result<()> {
        let (typed, name) = match self {
            Style::Gradient => (a.gradient.is_some(), "gradient"),
            Style::Shadow => (a.shadow.is_some(), "shadow"),
            Style::InnerShadow => (a.shadow_in.is_some(), "innerShadow"),
            Style::Pattern | Style::OwnColor => return Ok(()),
        };
        if !typed && self.present(a) {
            return Err(
                p.bad(format!("shape {i} keeps a `{name}` from the file that can't be edited here: remove it first (attributes.removeAttribute)"))
            );
        }
        Ok(())
    }

    fn remove(self, a: &mut ShapeAttrs) {
        match self {
            Style::Gradient => {
                a.gradient = None;
                a.extra.remove(Family::Glyphs, GLYPHS_GRADIENT_KEY);
            }
            Style::Shadow => {
                a.shadow = None;
                a.extra.remove(Family::Glyphs, GLYPHS_SHADOW_KEY);
            }
            Style::InnerShadow => {
                a.shadow_in = None;
                a.extra.remove(Family::Glyphs, GLYPHS_INNER_SHADOW_KEY);
            }
            Style::Pattern => {
                a.extra.remove(Family::Native, PATTERN_IMAGE_KEY);
            }
            Style::OwnColor => {
                a.fill_color = None;
                Style::Gradient.remove(a);
            }
        }
    }
}

fn remove_attribute(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("attributes.removeAttribute", value)?;
    let style = match p.str("attribute")? {
        "gradient" => Style::Gradient,
        "shadow" => Style::Shadow,
        "innerShadow" => Style::InnerShadow,
        "patternImage" => Style::Pattern,
        "color" => Style::OwnColor,
        other => return Err(p.bad(format!("`attribute` must be gradient, shadow, innerShadow, patternImage or color, got \"{other}\""))),
    };
    let mut t = if matches!(style, Style::Gradient | Style::OwnColor) { paint_targets(&p, s)? } else { targets(&p, s)? };
    if matches!(style, Style::OwnColor) {
        let r = t.resolve(s.font()?)?;
        let parts: Vec<usize> = t.shapes.iter().copied().filter(|&i| matches!(r.parts.shapes.get(i), Some(Shape::Component(_)))).collect();
        t.shapes = parts;
    }
    {
        let r = t.resolve(s.font()?)?;
        if !t.shapes.iter().any(|&i| r.parts.shapes.get(i).and_then(attrs_of).is_some_and(|a| style.present(a))) {
            return Err(p.bad("none of the shapes has that attribute"));
        }
    }
    edit_attrs(s, &p, &t, "Remove Attribute", |_, a| {
        style.remove(a);
        Ok(())
    })?;
    report(s, &t)
}

// ── Add Attribute ───────────────────────────────────────────────────────────────────────────────

/// The keys of a shadow that `attributes.addAttribute` sets.
struct ShadowEdit {
    blur: Option<f64>,
    offset: Option<Point>,
    color: Option<Color>,
}

impl ShadowEdit {
    fn read(p: &Params) -> Result<Self> {
        let blur = match p.opt_f64("blur")? {
            Some(b) if !(0.0..=MAX_EFFECT).contains(&b) => return Err(p.bad(format!("`blur` must be from 0 to {MAX_EFFECT}, got {b}"))),
            other => other,
        };
        Ok(Self { blur, offset: point(p, "offset", MAX_EFFECT)?, color: opt_color(p, "color")? })
    }

    fn apply(&self, old: Option<Shadow>) -> Shadow {
        let mut s = old.unwrap_or(DEFAULT_SHADOW);
        if let Some(b) = self.blur {
            s.blur = b;
        }
        if let Some(o) = self.offset {
            s.offset = [o.x, o.y];
        }
        if let Some(c) = self.color {
            s.color = c;
        }
        s
    }
}

fn add_attribute(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("attributes.addAttribute", value)?;
    let attribute = p.str("attribute")?;
    enum Edit {
        Gradient(NewGradient),
        Shadow(ShadowEdit),
        InnerShadow(ShadowEdit),
        Pattern(String),
    }
    let edit = match attribute {
        "gradient" => Edit::Gradient(NewGradient::read(&p)?),
        "shadow" => Edit::Shadow(ShadowEdit::read(&p)?),
        "innerShadow" => Edit::InnerShadow(ShadowEdit::read(&p)?),
        "patternImage" => {
            let image = p.opt_str("image")?.unwrap_or_default();
            super::shared::check_path_text(&p, "image", image)?;
            Edit::Pattern(image.to_string())
        }
        other => return Err(p.bad(format!("`attribute` must be gradient, shadow, innerShadow or patternImage, got \"{other}\""))),
    };
    let t = if matches!(edit, Edit::Gradient(_)) { paint_targets(&p, s)? } else { targets(&p, s)? };
    match &edit {
        Edit::Gradient(g) => check_rows(&p, s, &t, g.colors())?,
        Edit::Shadow(e) | Edit::InnerShadow(e) => check_rows(&p, s, &t, &e.color)?,
        Edit::Pattern(_) => {}
    }
    edit_attrs(s, &p, &t, "Add Attribute", |i, a| {
        match &edit {
            Edit::Gradient(_) => Style::Gradient.refuse_kept(&p, i, a)?,
            Edit::Shadow(_) => Style::Shadow.refuse_kept(&p, i, a)?,
            Edit::InnerShadow(_) => Style::InnerShadow.refuse_kept(&p, i, a)?,
            Edit::Pattern(_) => {}
        }
        match &edit {
            Edit::Gradient(g) => g.apply(a),
            Edit::Shadow(e) => {
                a.shadow = Some(e.apply(a.shadow));
                a.extra.remove(Family::Glyphs, GLYPHS_SHADOW_KEY);
            }
            Edit::InnerShadow(e) => {
                a.shadow_in = Some(e.apply(a.shadow_in));
                a.extra.remove(Family::Glyphs, GLYPHS_INNER_SHADOW_KEY);
            }
            Edit::Pattern(image) => a.extra.insert(Family::Native, PATTERN_IMAGE_KEY, Plist::String(Str::from(image.as_str()))),
        }
        Ok(())
    })?;
    report(s, &t)
}

/// The value at `keys` in `v`, null when absent.
fn at(v: &Value, keys: &[&str]) -> Value {
    keys.iter().try_fold(v, |v, k| v.get(*k)).cloned().unwrap_or(Value::Null)
}

/// What the paths share, field by field: the value when every path has it, `{"mixed": true}` when they differ, with the range of numbers.
fn shared(paths: &[Value]) -> Value {
    let field = |get: &dyn Fn(&Value) -> Value| {
        let mut values = paths.iter().map(get);
        match values.next() {
            Some(first) if values.all(|v| v == first) => first,
            Some(_) => match Several::of(paths.iter().map(get).map(|v| v.as_f64())) {
                Some(range) => json!({"mixed": true, "range": range}),
                None => json!({"mixed": true}),
            },
            None => Value::Null,
        }
    };
    let gradient = |v: &Value| at(v, &["gradient"]);
    json!({
        "fill": field(&|v| at(v, &["fill"])),
        "strokeWidth": field(&|v| at(v, &["stroke", "width"])),
        "strokeAlignment": field(&|v| at(v, &["stroke", "alignment"])),
        "strokeColor": field(&|v| at(v, &["stroke", "color"])),
        "gradient": field(&gradient),
        "gradientType": field(&|v| at(&gradient(v), &["type"])),
        "gradientStops": field(&|v| at(&gradient(v), &["stops"])),
        "strokeTransparent": field(&|v| at(v, &["stroke", "transparent"])),
        "fillTransparent": field(&|v| at(v, &["fillTransparent"])),
        "patternImage": field(&|v| at(v, &["patternImage"])),
        "shadow": field(&|v| at(v, &["shadow"])),
        "innerShadow": field(&|v| at(v, &["innerShadow"])),
    })
}

/// [`shared`] of `all`, in which only `paths` can have a stroke.
fn shared_paints(all: &[Value], paths: &[Value]) -> Value {
    let (mut out, strokes) = (shared(all), shared(paths));
    for key in ["strokeWidth", "strokeAlignment", "strokeColor", "strokeTransparent"] {
        if let (Some(out), Some(value)) = (out.as_object_mut(), strokes.get(key)) {
            out.insert(key.into(), value.clone());
        }
    }
    out
}

fn describe_paths(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("attributes.describe", value)?;
    let t = paint_targets(&p, s)?;
    let font = s.font()?;
    let r = t.resolve(font)?;
    let base = base_palette(font, &r.layer.master);
    let all: Vec<Value> = t.shapes.iter().filter_map(|&i| r.parts.shapes.get(i).and_then(attrs_of).map(|a| describe(i, a, &base))).collect();
    let paths: Vec<Value> = t.shapes.iter().zip(&all).filter(|(i, _)| r.parts.path(**i).is_some()).map(|(_, told)| told.clone()).collect();
    let any_gradient = t.shapes.iter().any(|&i| r.parts.shapes.get(i).and_then(attrs_of).is_some_and(has_gradient));
    Ok(
        json!({"glyph": t.glyph, "layer": t.layer, "shapes": t.shapes, "shared": shared_paints(&all, &paths), "anyGradient": any_gradient, "attributes": all}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_path_on_a_full_colour_layer_gets_the_gray_fill() {
        let mut layer = Layer::new("m01", 500.0);
        let path = Path::rect(0.0, 0.0, 100.0, 100.0);
        assert_eq!(style_new_path(&layer, path.clone()).info.attrs.fill_color, None, "a master layer leaves paths alone");
        layer.id = "color".into();
        layer.info.attrs.full_color = true;
        assert_eq!(style_new_path(&layer, path.clone()).info.attrs.fill_color, Some(DEFAULT_FILL));
        let mut red = path;
        red.info.attrs.fill_color = Some(Color::Rgba([1.0, 0.0, 0.0, 1.0]));
        assert_eq!(style_new_path(&layer, red).info.attrs.fill_color, Some(Color::Rgba([1.0, 0.0, 0.0, 1.0])), "a path with a fill keeps it");
    }

    #[test]
    fn the_colour_between_two_stops_is_mixed() {
        let black = ColorStop { offset: 0.0, color: Color::Rgba([0.0, 0.0, 0.0, 1.0]) };
        let stops = [black, ColorStop { offset: 1.0, color: Color::Rgba([1.0, 1.0, 1.0, 0.0]) }];
        assert_eq!(color_at(&stops, 0.25), Color::Rgba([0.25, 0.25, 0.25, 0.75]));
        let palette = [black, ColorStop { offset: 1.0, color: Color::Palette { index: 2, alpha: 1.0 } }];
        assert_eq!(color_at(&palette, 0.75), Color::Palette { index: 2, alpha: 1.0 });
    }
}
