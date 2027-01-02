//! `selection.describe`: everything the Info box and the Stroke section show about the edited glyph and its selection,
//! as one query with explicit targets: the glyph box (metrics with their keys, kerning groups, colour labels, the values
//! automatic alignment derives, the shared values of several glyphs), the selection box and the paths' stroke values.
//! Behaviour notes: `docs/spec/03b` "Info box".

use std::collections::HashMap;

use glyphcraft_geom::{Point, Rect, Several};
use glyphcraft_model::nib::{self, Kind};
use glyphcraft_model::{Dimension, Path, Shape};
use glyphcraft_spacing::Problem;
use glyphcraft_tools::bbox::{BoxPoint, FixedPoint, shown_box};
use glyphcraft_tools::{Scene, Selection};
use serde_json::{Map, Value, json};

use super::component_describe::told_ranges;
use super::stroke::stroke_style;
use super::transform::{Origin, fixed_point, parse_origin};
use super::*;
use crate::params::{Params, Targets};
use crate::spacing_state::SessionSpacingExt as _;

/// The metric fields of a glyph box, in the order the box lists them.
const FIELDS: [&str; 7] = ["left", "right", "width", "top", "bottom", "vertOrigin", "vertWidth"];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "selection.describe",
            "Describe Selection",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", glyphs?: [names] (the glyphs chosen in a text; more than one makes the glyph box show shared values), points?: [[shape, node]], segments?, shapes?: [index], anchors?: [name], guides?: [{scope, index}], annotations?: [index], referencePoint?: as selection.setPosition, frame?: {tool?: tool id (default \"select\"), boundingBox?: bool (View › Show Bounding Box; default true), image?: bool (an image is selected; default false), origin?: as transform.scale (what transformations and the Rotate and Scale tools are about; default the box center)}} what the Info box shows → {glyph, layer, glyphBox: {glyph, unicode: number | null, layer, linked: master name | null, fields: {left|right|width|top|bottom|vertOrigin|vertWidth: {value: number | null, key: text | null, state: \"number\" | \"inSync\" | \"outOfSync\" | \"error\" | \"auto\", message: text | null}}, groups: {left|right|top|bottom: text}, glyphs: [names] (several glyphs only), mixed: [fields that differ between the glyphs], ranges?: {field: {least, most, none?: true (some have no number)}} (the smallest and the largest number of fields that differ), mixedGroups: [sides that differ], colors: {glyph: label | null, layer: label | null}}, selection: null | {kind: \"node\" | \"handle\" | \"box\", referencePoint, x?, y?, width?, height?, dx?, dy?, length?, distance?, selected: points selected, total: points in the layer}, stroke: {paths: [shape indexes of the selected paths], stroked, anyOpen, anyClosed, width?, height?, position? (percent), join?, capStart?, capEnd?, capAxis?, fill?, ranges: {width|height|angle|position: {least, most, none?}} (of numbers that differ)} (a value is null when the paths differ or one has no stroke), frame: {show: bool, box: null | [x0, y0, x1, y1] (the selection's box as measured; drawn a few points outside), knobs: bool, origin: null | {at: [x, y], active: bool (a Rotate or Scale drag turns or scales about it)}} (what the canvas marks around the selection: the box with the Select tool when it is on and more than one item or a whole shape is selected, knobs unless the glyph is locked; the origin with the Rotate and Scale tools; with another tool only when it is a placed point)}",
            has_doc,
            describe
        ).own_text(const { &["text"] })
        .targets(&[TargetKind::Layer, TargetKind::Points, TargetKind::Segments, TargetKind::Shapes, TargetKind::Anchors, TargetKind::Guides, TargetKind::Annotations]),
    ]
}

/// `n` as a field shows it: at most two decimals, no trailing zeros, no negative zero.
fn number_text(n: f64) -> String {
    if !n.is_finite() {
        return String::new();
    }
    let rounded = (n * 100.0).round() / 100.0;
    let rounded = if rounded == 0.0 { 0.0 } else { rounded };
    format!("{rounded:.2}").trim_end_matches('0').trim_end_matches('.').to_string()
}

fn finite(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64).filter(|n| n.is_finite())
}

/// One field of `spacing.getMetrics`'s reply.
fn keyed(reply: &Value, field: &str) -> Value {
    let value = finite(reply, field);
    let Some(entry) = reply.get("keys").and_then(|k| k.get(field)).filter(|e| e.is_object()) else {
        return json!({"value": value, "key": null, "state": "number", "message": null});
    };
    let key = entry.get("key").and_then(Value::as_str);
    let target = entry.get("value").and_then(Value::as_f64);
    let (state, message) = match (entry.get("inSync").and_then(Value::as_bool), entry.get("error").and_then(Value::as_str)) {
        (_, Some(e)) => ("error", Some(e.to_string())),
        (Some(false), None) => ("outOfSync", Some(format!("{} is {}", key.unwrap_or_default(), target.map_or_else(String::new, number_text)))),
        _ => ("inSync", target.map(|t| format!("= {}", number_text(t)))),
    };
    json!({"value": value, "key": key, "state": state, "message": message})
}

/// The left, right and width fields of a layer aligned automatically show the derived values and the offset keys.
fn mark_derived(fields: &mut Map<String, Value>, derived: &Value) {
    if derived.get("aligned").and_then(Value::as_bool) != Some(true) {
        return;
    }
    for name in ["left", "right", "width"] {
        let message = if name == "width" {
            "Automatic alignment: the width comes from the components"
        } else {
            "Automatic alignment: the value comes from the components; type =+N or =-N to add to it or take from it"
        };
        let key = derived.get("offsets").and_then(|o| o.get(name)).and_then(Value::as_str);
        fields.insert(name.into(), json!({"value": finite(derived, name), "key": key, "state": "auto", "message": message}));
    }
}

/// The glyph box of one glyph's layer.
fn one_glyph_box(s: &mut Session, glyph: &str, open: &str) -> Result<Option<Value>> {
    // A color layer shows the spacing of its master.
    let spaced = s.font()?.glyph(glyph).and_then(|g| super::shared::color_layer_master(g, open)).map(str::to_owned);
    let layer = spaced.as_deref().unwrap_or(open);
    let query = json!({"glyph": glyph, "layer": layer});
    let reply = match super::metrics_keys::get_metrics(s, &query) {
        Ok(r) => r,
        Err(_) => return Ok(None),
    };
    // A master that takes its metrics from another shows that master's layer, read only.
    let font = s.font()?;
    let linked_master = reply.get("linkedTo").and_then(Value::as_str).and_then(|id| font.masters.iter().find(|m| m.id == id));
    let (shown_layer, linked) = match linked_master {
        Some(master) => {
            let Some(shown) = font.glyph(glyph).and_then(|g| g.layer(&master.id)).map(|l| l.id.clone()) else { return Ok(None) };
            (shown, Some(master.name.clone()))
        }
        None => (layer.to_string(), None),
    };
    let reply = if linked.is_some() {
        match super::metrics_keys::get_metrics(s, &json!({"glyph": glyph, "layer": shown_layer})) {
            Ok(r) => r,
            Err(_) => return Ok(None),
        }
    } else {
        reply
    };
    let derived = super::spacing::get_derived_metrics(s, &query).unwrap_or(Value::Null);
    let font = s.font()?;
    let Some(g) = font.glyph(glyph) else { return Ok(None) };
    let layer_color = g.layers.iter().find(|l| l.id == open).and_then(|l| l.info.color);
    let groups = json!({
        "left": g.kern_groups.left.clone().unwrap_or_default(),
        "right": g.kern_groups.right.clone().unwrap_or_default(),
        "top": g.kern_groups.top.clone().unwrap_or_default(),
        "bottom": g.kern_groups.bottom.clone().unwrap_or_default(),
    });
    let mut fields: Map<String, Value> = FIELDS.iter().map(|f| (f.to_string(), keyed(&reply, f))).collect();
    mark_derived(&mut fields, &derived);
    Ok(Some(json!({
        "glyph": glyph,
        "unicode": g.unicodes.first().copied(),
        "layer": open,
        "linked": linked,
        "fields": fields,
        "groups": groups,
        "glyphs": [],
        "mixed": [],
        "mixedGroups": [],
        "colors": {"glyph": g.info.color, "layer": layer_color},
    })))
}

/// The values that the keys of `glyphs` in `master` give where the metric is another one, by field.
fn waiting(s: &mut Session, master: &str, glyphs: &[&str]) -> Result<HashMap<&'static str, Vec<f64>>> {
    let sync = s.metrics_sync()?;
    let mut out: HashMap<&'static str, Vec<f64>> = HashMap::new();
    for finding in glyphs.iter().flat_map(|name| sync.glyph(name)).filter(|finding| finding.layer == master) {
        if let Problem::OutOfSync { value, .. } = finding.problem {
            out.entry(finding.field.name()).or_default().push(value);
        }
    }
    Ok(out)
}

/// The glyph box for several glyphs, from `spacing.getSharedMetrics` on the edited layer's master.
fn shared_glyph_box(s: &mut Session, glyph: &str, layer: &str, glyphs: &[String]) -> Result<Option<Value>> {
    let font = s.font()?;
    let Some(master) = font.glyph(glyph).and_then(|g| g.layers.iter().find(|l| l.id == layer)).map(|l| l.master.clone()) else {
        return Ok(None);
    };
    let Ok(reply) = super::spacing_shared::get_shared_fields(s, &json!({"glyphs": glyphs, "layer": master})) else { return Ok(None) };
    let read: Vec<&str> = reply.get("glyphs").and_then(Value::as_array).map(|l| l.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let waiting = waiting(s, &master, &read)?;
    let mut mixed = Vec::new();
    let mut ranges = Map::new();
    let mut fields = Map::new();
    for name in FIELDS {
        let entry = reply.get("fields").and_then(|f| f.get(name));
        if entry.and_then(|e| e.get("mixed")).and_then(Value::as_bool) == Some(true) {
            mixed.push(name);
            if let Some(range) = entry.and_then(|e| e.get("range")) {
                ranges.insert(name.into(), range.clone());
            }
            fields.insert(name.into(), json!({"value": null, "key": null, "state": "number", "message": null}));
            continue;
        }
        let key = entry.and_then(|e| e.get("key")).and_then(Value::as_str);
        let value = entry.and_then(|e| e.get("value")).and_then(Value::as_f64).filter(|v| v.is_finite());
        let (state, message) = match (key, waiting.get(name).map(Vec::as_slice)) {
            (None, _) => ("number", None),
            (Some(_), None | Some([])) => ("inSync", None),
            (Some(key), Some([first, rest @ ..])) if rest.iter().all(|other| other == first) => {
                ("outOfSync", Some(format!("{key} is {}", number_text(*first))))
            }
            (Some(_), Some(several)) => ("outOfSync", Some(format!("{} letters are out of date", several.len()))),
        };
        fields.insert(name.into(), json!({"value": value, "key": key, "state": state, "message": message}));
    }
    let mut groups = Map::new();
    let mut mixed_groups = Vec::new();
    for side in ["left", "right", "top", "bottom"] {
        let entry = reply.get("groups").and_then(|g| g.get(side));
        groups.insert(side.into(), json!(entry.and_then(|e| e.get("value")).and_then(Value::as_str).unwrap_or_default()));
        if entry.and_then(|e| e.get("mixed")).and_then(Value::as_bool) == Some(true) {
            mixed_groups.push(side);
        }
    }
    let shown: Vec<&str> = if read.is_empty() { glyphs.iter().map(String::as_str).collect() } else { read };
    Ok(Some(json!({
        "glyph": glyph,
        "unicode": null,
        "layer": master,
        "linked": null,
        "fields": fields,
        "groups": groups,
        "glyphs": shown,
        "mixed": mixed,
        "ranges": ranges,
        "mixedGroups": mixed_groups,
        "colors": {"glyph": null, "layer": null},
    })))
}

/// One path's stroke, as the Stroke section shows it.
#[derive(Clone, PartialEq)]
struct OneStroke {
    width: f64,
    height: Option<f64>,
    tip: &'static str,
    angle: f64,
    position: f64,
    join: &'static str,
    cap_start: &'static str,
    cap_end: &'static str,
    cap_axis: &'static str,
    fill: bool,
}

fn one_stroke(path: &Path) -> Option<OneStroke> {
    let attrs = &path.info.attrs;
    // A size stored as an expression cannot be shown or edited here.
    let style = stroke_style(attrs).ok()??;
    let height = attrs.stroke_height.as_ref().and_then(Dimension::number);
    Some(OneStroke {
        width: style.width,
        height,
        tip: match Kind::of(attrs) {
            Kind::Oval => "oval",
            Kind::Flat => "flat",
            Kind::Off | Kind::Even => "even",
        },
        angle: nib::stored(attrs).angle,
        position: style.position * 100.0,
        join: style.join.name(),
        cap_start: style.cap_start.name(),
        cap_end: style.cap_end.name(),
        cap_axis: style.cap_axis.name(),
        fill: style.fill,
    })
}

/// What the strokes of `paths` have in common.
fn stroke_values(paths: &[(usize, &Path)]) -> Value {
    let strokes: Vec<Option<OneStroke>> = paths.iter().map(|(_, p)| one_stroke(p)).collect();
    fn common<T: PartialEq + Clone>(strokes: &[Option<OneStroke>], get: impl Fn(&OneStroke) -> T) -> Option<T> {
        let mut values = strokes.iter().map(|s| s.as_ref().map(&get));
        let first = values.next()??;
        values.all(|v| v.as_ref() == Some(&first)).then_some(first)
    }
    let number = |get: fn(&OneStroke) -> Option<f64>| Several::differing(strokes.iter().map(|s| s.as_ref().and_then(get)));
    let ranges = [
        ("width", number(|s| Some(s.width))),
        ("height", number(|s| s.height)),
        ("angle", number(|s| Some(s.angle))),
        ("position", number(|s| Some(s.position))),
    ];
    json!({
        "ranges": told_ranges(ranges),
        "paths": paths.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
        "stroked": strokes.iter().any(Option::is_some),
        "anyOpen": paths.iter().any(|(_, p)| !p.closed),
        "anyClosed": paths.iter().any(|(_, p)| p.closed),
        "width": common(&strokes, |s| s.width),
        "height": common(&strokes, |s| s.height).flatten(),
        "tip": common(&strokes, |s| s.tip),
        "angle": common(&strokes, |s| s.angle),
        "position": common(&strokes, |s| s.position),
        "join": common(&strokes, |s| s.join),
        "capStart": common(&strokes, |s| s.cap_start),
        "capEnd": common(&strokes, |s| s.cap_end),
        "capAxis": common(&strokes, |s| s.cap_axis),
        "fill": common(&strokes, |s| s.fill),
    })
}

fn describe(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("selection.describe", v)?;
    // The target lists are of `glyph`; `glyphs` goes with them here, and is no target.
    let mut query = v.as_object().cloned().unwrap_or_default();
    query.remove("glyphs");
    let query = Value::Object(query);
    let t = Targets::parse(&Params::new("selection.describe", &query)?)?;
    let glyphs: Vec<String> = p.opt_glyphs("glyphs", s.font()?)?.unwrap_or_default();
    let (layer_id, total, paths): (String, usize, Vec<usize>) = {
        let r = t.resolve(s.font()?)?;
        let mut paths: Vec<usize> = t.points.iter().chain(&t.segments).map(|&(i, _)| i).chain(t.shapes.iter().copied()).collect();
        paths.sort_unstable();
        paths.dedup();
        paths.retain(|&i| r.parts.path(i).is_some());
        let total = r.parts.shapes.iter().map(|sh| if let Shape::Path(p) = sh { p.nodes.len() } else { 0 }).sum();
        (r.layer.id.clone(), total, paths)
    };

    let glyph_box = if glyphs.len() > 1 { shared_glyph_box(s, &t.glyph, &layer_id, &glyphs)? } else { one_glyph_box(s, &t.glyph, &layer_id)? };

    let selection = if t.has_lists() {
        let info = super::node::get_info(s, &query)?;
        let (kind, mut out) = if let Some(node) = info.get("node") {
            ("node", json!({"x": finite(node, "x"), "y": finite(node, "y")}))
        } else if let Some(handle) = info.get("handle") {
            let o = json!({"x": finite(handle, "x"), "y": finite(handle, "y"), "dx": finite(handle, "dx"), "dy": finite(handle, "dy"), "length": finite(handle, "length")});
            ("handle", o)
        } else {
            let o = json!({
                "x": finite(&info, "x"), "y": finite(&info, "y"), "width": finite(&info, "width"), "height": finite(&info, "height"),
                "distance": info.get("distance").and_then(|d| finite(d, "length")),
            });
            ("box", o)
        };
        if let Some(map) = out.as_object_mut() {
            map.insert("kind".into(), json!(kind));
            map.insert("referencePoint".into(), info.get("referencePoint").cloned().unwrap_or(Value::Null));
            map.insert("selected".into(), json!(t.points.len()));
            map.insert("total".into(), json!(total));
        }
        out
    } else {
        Value::Null
    };

    let frame_options = FrameOptions::parse(&p)?;
    let selection_set = Selection::from_value(v).map_err(|e| p.bad(e))?;
    let data = s.glyph_data().ok();
    let font = s.font()?;
    let frame_marks = Scene::from_font_side(font, data.as_deref(), &t.glyph, Some(layer_id.as_str()), t.side)
        .map(|scene| frame(&scene, &selection_set, &frame_options, fixed_point(frame_options.origin, font, data.as_deref(), &scene, &selection_set)))
        .unwrap_or_default();
    let r = t.resolve(font)?;
    let selected: Vec<(usize, &Path)> = paths.iter().filter_map(|&i| r.parts.path(i).map(|path| (i, path))).collect();
    let stroke = stroke_values(&selected);
    Ok(json!({"glyph": t.glyph, "layer": layer_id, "glyphBox": glyph_box, "selection": selection, "stroke": stroke, "frame": frame_marks.to_json()}))
}

/// The view state the selection's frame depends on.
struct FrameOptions {
    tool: String,
    bounding_box: bool,
    image: bool,
    origin: Origin,
}

impl FrameOptions {
    fn parse(p: &Params) -> Result<Self> {
        let mut out = FrameOptions { tool: "select".into(), bounding_box: true, image: false, origin: Origin::Box(BoxPoint::Center) };
        let Some(o) = p.opt_object("frame")? else { return Ok(out) };
        let flag = |key: &str, default: bool| match o.get(key) {
            None | Some(Value::Null) => Ok(default),
            Some(Value::Bool(b)) => Ok(*b),
            Some(_) => Err(p.bad(format!("`frame.{key}` must be true or false"))),
        };
        out.bounding_box = flag("boundingBox", true)?;
        out.image = flag("image", false)?;
        match o.get("tool") {
            None | Some(Value::Null) => {}
            Some(Value::String(t)) if t.len() <= 64 => out.tool = t.clone(),
            Some(_) => return Err(p.bad("`frame.tool` must be a tool id")),
        }
        let given = Value::Object(o.clone());
        out.origin = parse_origin(&Params::new("selection.describe", &given)?, out.origin)?;
        Ok(out)
    }
}

/// What the canvas marks around the selection, in font units.
#[derive(Clone, Debug, Default, PartialEq)]
struct Frame {
    rect: Option<Rect>,
    knobs: bool,
    /// The point a transformation is about, and whether a Rotate or Scale drag uses it.
    origin: Option<(Point, bool)>,
}

impl Frame {
    fn to_json(&self) -> Value {
        json!({
            "show": self.rect.is_some(),
            "box": self.rect.map(|r| json!([r.x0, r.y0, r.x1, r.y1])),
            "knobs": self.knobs,
            "origin": self.origin.map(|(at, active)| json!({"at": [at.x, at.y], "active": active})),
        })
    }
}

/// The box, knobs and origin the canvas shows for `selection` (the window keeps the origin where a drag began while
/// the drag runs; that is view state and stays there).
fn frame(scene: &Scene, selection: &Selection, o: &FrameOptions, fixed: FixedPoint) -> Frame {
    let mut out = Frame::default();
    let freehand = matches!(o.tool.as_str(), "rotate" | "scale");
    let boxed = o.bounding_box && o.tool == "select" && !o.image && (selection.len() > 1 || !selection.shapes.is_empty());
    if boxed {
        out.rect = shown_box(scene, selection);
        out.knobs = out.rect.is_some() && !scene.locked;
    }
    // A placed image is no part of the box, so a point of the box is none of it.
    let placed = matches!(o.origin, Origin::Reference(_));
    if placed || (freehand && !o.image) {
        out.origin = fixed.at(scene, selection).map(|at| (at, freehand));
    }
    out
}
