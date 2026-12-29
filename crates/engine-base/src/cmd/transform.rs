//! Part of `cmd::transform`: what more than one area uses of it.

pub use glyphcraft_tools::bbox::BoxPoint;

use std::collections::{BTreeSet, HashSet};
use std::fmt::Write as _;

use glyphcraft_geom::{Affine, Point, Rect, Shape as _, Vec2};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::guide_follow::{Holder, placed_x};
use glyphcraft_model::{Font, Guide, LayerParts, MAX_COORDINATE, MAX_GLYPHS, Master, Metrics, Node, Path, Shape, metric};
use glyphcraft_pathops as po;
use glyphcraft_spacing::{SIDEBEARING_RANGE, WIDTH_RANGE};
use glyphcraft_tools::Scene;
use glyphcraft_tools::bbox::{FixedPoint, NamedOrigin};
use serde_json::{Map, Value};

use super::common::{in_range, master_metrics};
use super::transform_metrics::{self as tm, Shift};
use super::*;
use crate::params::{GuideScope, Params, Targets, kind};

/// Largest scale, in percent (a factor of 10,000).
pub const MAX_PERCENT: f64 = 1_000_000.0;

/// Longest export-filter string read, in bytes.
const MAX_FILTER_STRING: usize = 1 << 20;

// ── Origins ─────────────────────────────────────────────────────────────────────────────────────

/// A height taken from the master's metrics. The order of the first five is the export string's `Origin` code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetricPoint {
    CapHeight,
    HalfCapHeight,
    XHeight,
    HalfXHeight,
    Baseline,
    Ascender,
    Descender,
}

/// How many of the heights the export string can name.
const CODES: u8 = 5;

impl MetricPoint {
    const ALL: [(&'static str, MetricPoint); 7] = [
        ("capHeight", MetricPoint::CapHeight),
        ("halfCapHeight", MetricPoint::HalfCapHeight),
        ("xHeight", MetricPoint::XHeight),
        ("halfXHeight", MetricPoint::HalfXHeight),
        ("baseline", MetricPoint::Baseline),
        ("ascender", MetricPoint::Ascender),
        ("descender", MetricPoint::Descender),
    ];

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.iter().find(|(n, _)| *n == s).map(|(_, m)| *m)
    }

    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|(_, m)| *m == self).map_or("baseline", |(n, _)| n)
    }

    /// The export string's `Origin` value: 0 cap height … 4 baseline; none for the ascender and the descender.
    pub fn code(self) -> Option<u8> {
        (0..CODES).find(|code| Self::from_code(*code) == Some(self))
    }

    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.get(usize::from(code)).filter(|_| code < CODES).map(|(_, m)| *m)
    }

    /// Where this height is in `master`, in font units.
    pub fn height(self, font: &Font, master: &Master) -> f64 {
        self.y(&master_metrics(font, master), font.metric_pos(master, metric::BASELINE, 0.0))
    }

    fn y(self, m: &Metrics, baseline: f64) -> f64 {
        match self {
            MetricPoint::CapHeight => m.cap_height,
            MetricPoint::HalfCapHeight => m.cap_height / 2.0,
            MetricPoint::XHeight => m.x_height,
            MetricPoint::HalfXHeight => m.x_height / 2.0,
            MetricPoint::Baseline => baseline,
            MetricPoint::Ascender => m.ascender,
            MetricPoint::Descender => m.descender,
        }
    }
}

/// The fixed point of a transformation (`transform.setOrigin` keeps the shell's choice).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Origin {
    /// A point of the box around what is transformed.
    Box(BoxPoint),
    /// A point the user placed (the Rotate and Scale tools' click).
    Reference(Point),
    /// A metric height of the layer's master, at half the advance width.
    Metric(MetricPoint),
    /// The centre of the layer: half the width, midway between ascender and descender.
    Layer,
    /// A metric height of the layer's master, at x = 0 (the export string's origin).
    MetricLeft(MetricPoint),
}

/// Reads `origin`; `default` when it is absent.
pub fn parse_origin(p: &Params, default: Origin) -> Result<Origin> {
    let Some(v) = p.get("origin") else { return Ok(default) };
    match v {
        Value::String(s) => MetricPoint::parse(s).map(Origin::Metric).ok_or_else(|| {
            p.bad(format!("`origin`: \"{s}\" is not ascender, capHeight, halfCapHeight, xHeight, halfXHeight, baseline or descender"))
        }),
        Value::Array(_) => point(p, "origin", v).map(Origin::Reference),
        Value::Object(o) => {
            let field = |key: &str| o.get(key).filter(|v| !v.is_null());
            let text = |key: &str| match field(key) {
                None => Ok(None),
                Some(Value::String(s)) => Ok(Some(s.as_str())),
                Some(other) => Err(p.bad(format!("`origin.{key}` must be a string, got {}", kind(other)))),
            };
            match text("mode")?.unwrap_or("box") {
                "box" => match text("boxPoint")? {
                    None => Ok(Origin::Box(BoxPoint::Center)),
                    Some(s) => BoxPoint::parse(s).map(Origin::Box).ok_or_else(|| {
                        p.bad(format!(
                            "`origin.boxPoint`: \"{s}\" is not topLeft, top, topRight, left, center, right, bottomLeft, bottom or bottomRight"
                        ))
                    }),
                },
                "reference" => {
                    let v = field("point").ok_or_else(|| p.bad("`origin`: mode \"reference\" needs `point: [x, y]`"))?;
                    point(p, "origin.point", v).map(Origin::Reference)
                }
                "metrics" => match text("metric")? {
                    None => Ok(Origin::Metric(MetricPoint::Baseline)),
                    Some(s) => MetricPoint::parse(s).map(Origin::Metric).ok_or_else(|| {
                        p.bad(format!(
                            "`origin.metric`: \"{s}\" is not ascender, capHeight, halfCapHeight, xHeight, halfXHeight, baseline or descender"
                        ))
                    }),
                },
                "layer" => Ok(Origin::Layer),
                other => Err(p.bad(format!("`origin.mode` must be box, reference, metrics or layer, got \"{other}\""))),
            }
        }
        other => Err(p.bad(format!("`origin` must be an object {{mode, boxPoint?, metric?, point?}}, a metric name or [x, y], got {}", kind(other)))),
    }
}

/// An `[x, y]` point within the coordinate limits.
fn point(p: &Params, key: &str, v: &Value) -> Result<Point> {
    if let Value::Array(a) = v
        && let [x, y] = a.as_slice()
        && let (Some(x), Some(y)) = (x.as_f64(), y.as_f64())
        && in_range(x)
        && in_range(y)
    {
        return Ok(Point::new(x, y));
    }
    Err(p.bad(format!("`{key}` must be [x, y], two numbers within ±{MAX_COORDINATE}")))
}

/// `origin` for a layer of `glyph`: a metrics origin is the layer centre for a CJK glyph.
pub fn origin_for(origin: Origin, font: &Font, data: Option<&GlyphData>, glyph: &str) -> Origin {
    match origin {
        Origin::Metric(_) if super::widths::is_cjk(font, data, glyph) => Origin::Layer,
        other => other,
    }
}

/// Where `origin` is for one layer. `bounds` is the box of what is transformed (used by a box
/// origin; with nothing to transform the origin does not matter).
pub fn origin_point(origin: Origin, bounds: Option<Rect>, font: &Font, master: &Master, width: f64) -> Point {
    match origin {
        Origin::Box(b) => bounds.map_or(Point::ZERO, |r| b.point_in(r)),
        Origin::Reference(p) => p,
        Origin::Metric(m) => Point::new(width / 2.0, m.height(font, master)),
        Origin::MetricLeft(m) => Point::new(0.0, m.height(font, master)),
        Origin::Layer => {
            let m = master_metrics(font, master);
            Point::new(width / 2.0, (m.ascender + m.descender) / 2.0)
        }
    }
}

/// `origin` for the Rotate and Scale tools with `chosen` on the layer of `scene`: the point the transform commands go about when
/// they are given the same origin and `chosen` as their targets.
pub fn fixed_point(origin: Origin, font: &Font, data: Option<&GlyphData>, scene: &Scene<'_>, chosen: &glyphcraft_tools::Selection) -> FixedPoint {
    let named = match origin {
        Origin::Reference(at) => return FixedPoint::At(at),
        Origin::Box(point) => NamedOrigin::Box(point),
        Origin::Metric(m) | Origin::MetricLeft(m) => NamedOrigin::Metric(m.name()),
        Origin::Layer => NamedOrigin::Layer,
    };
    FixedPoint::Found(place_of(origin_for(origin, font, data, &scene.glyph), font, scene, chosen), named)
}

/// Where `origin` is for `chosen`; `None` with nothing to transform.
fn place_of(origin: Origin, font: &Font, scene: &Scene<'_>, chosen: &glyphcraft_tools::Selection) -> Option<Point> {
    let targets = Value::Object(chosen.targets(scene));
    let t = Targets::parse(&Params::new("transform.scale", &targets).ok()?).ok()?;
    // Hints alone are no targets, and without targets a command takes the whole layer.
    if !chosen.is_empty() && !t.has_lists() {
        return None;
    }
    let r = t.resolve(font).ok()?;
    let bounds = if matches!(origin, Origin::Box(_)) {
        // What is locked refuses the command; its box still shows where the point would be.
        let sel = movable(&t, r.parts, r.master).unwrap_or_else(|_| selection(&t, r.parts));
        Some(selection_box(font, r.master, r.parts, &sel)?)
    } else {
        None
    };
    Some(origin_point(origin, bounds, font, r.master, r.layer.width))
}

// ── What is transformed ────────────────────────────────────────────────────────────────────────

/// What a transformation moves in one side of a layer. Every index was checked by
/// [`Targets::resolve`].
#[derive(Clone, Debug, Default)]
pub struct Selection {
    /// The addressed nodes and handles (the selection's box is measured from these).
    pub named_points: BTreeSet<(usize, usize)>,
    /// Every point moved: the addressed ones, the handles of addressed on-curve nodes and the
    /// handles of addressed segments.
    pub points: BTreeSet<(usize, usize)>,
    /// Whole shapes: every node of a path, the placement of a component or image.
    pub shapes: BTreeSet<usize>,
    pub anchors: BTreeSet<usize>,
    pub local_guides: BTreeSet<usize>,
    pub global_guides: BTreeSet<usize>,
    pub annotations: BTreeSet<usize>,
    /// The hints stored as positions, which nobody can name: they go along with the whole outline
    /// ([`takes_hints`]).
    pub stored_hints: bool,
    /// No target lists: the whole layer (shapes and anchors).
    pub whole_layer: bool,
}

/// What `t` moves in `parts`: its lists, or the whole layer when it has none.
pub fn selection(t: &Targets, parts: LayerParts) -> Selection {
    let mut sel = Selection::default();
    if !t.has_lists() {
        sel.shapes = (0..parts.shapes.len()).collect();
        sel.anchors = (0..parts.anchors.len()).collect();
        sel.whole_layer = true;
        return sel;
    }
    sel.shapes = t.shapes.iter().copied().collect();
    sel.named_points.extend(t.points.iter().copied());
    for &(s, n) in &t.segments {
        if let Some(seg) = parts.path(s).and_then(|p| p.segment_ending_at(n)) {
            sel.named_points.insert((s, seg.start));
            sel.named_points.insert((s, seg.end));
            sel.points.extend(seg.handles.iter().map(|h| (s, *h)));
        }
    }
    // The points of a whole shape move with it.
    sel.named_points.retain(|(s, _)| !sel.shapes.contains(s));
    sel.points.retain(|(s, _)| !sel.shapes.contains(s));
    for &(s, n) in &sel.named_points {
        sel.points.insert((s, n));
        sel.points.extend(handles_of(parts, s, n));
    }
    sel.anchors = t.anchors.iter().filter_map(|name| parts.anchor(name).map(|(i, _)| i)).collect();
    for g in &t.guides {
        match g.scope {
            GuideScope::Local => sel.local_guides.insert(g.index),
            GuideScope::Global => sel.global_guides.insert(g.index),
        };
    }
    sel.annotations = t.annotations.iter().copied().collect();
    sel
}

/// What a transformation of `t` moves in `parts`. A locked path, component, anchor or guide that `t`
/// names refuses it (`path.lockPath`, `components.lockedCannotMove`, `guide.lock`); in a whole layer
/// the locked paths, components and anchors stay where they are.
pub fn movable(t: &Targets, parts: LayerParts, master: &Master) -> Result<Selection> {
    let mut sel = selection(t, parts);
    let component = |i: &usize| matches!(parts.shapes.get(*i), Some(Shape::Component(c)) if c.info.locked);
    let path = |i: &usize| parts.path(*i).is_some_and(|path| path.info.locked);
    let anchor = |i: &usize| parts.anchors.get(*i).is_some_and(|a| a.info.locked);
    if sel.whole_layer {
        sel.shapes.retain(|i| !component(i) && !path(i));
        sel.anchors.retain(|i| !anchor(i));
        return Ok(sel);
    }
    if let Some(i) = sel.shapes.iter().find(|i| component(i)) {
        return Err(t.bad(format!("component {i} is locked: unlock it to move it")));
    }
    if let Some(i) = sel.shapes.iter().chain(sel.points.iter().map(|(i, _)| i)).find(|i| path(i)) {
        return Err(t.bad(format!("path {i} is locked: unlock it to change it")));
    }
    if let Some(a) = sel.anchors.iter().filter(|i| anchor(i)).find_map(|i| parts.anchors.get(*i)) {
        return Err(t.bad(format!("anchor `{}` is locked: unlock it to change it", a.name)));
    }
    let locked = |guides: &[Guide], list: &BTreeSet<usize>| list.iter().copied().find(|i| guides.get(*i).is_some_and(|g| g.locked));
    for (scope, found) in [("local", locked(parts.guides, &sel.local_guides)), ("global", locked(&master.guides, &sel.global_guides))] {
        if let Some(i) = found {
            return Err(t.bad(format!("{scope} guide {i} is locked: unlock it to change it")));
        }
    }
    Ok(sel)
}

/// The off-curve neighbours of on-curve node `n`: the handles that belong to it. A lone
/// off-curve node has none.
pub fn handles_of(parts: LayerParts, s: usize, n: usize) -> Vec<(usize, usize)> {
    let Some(path) = parts.path(s) else { return Vec::new() };
    if !path.nodes.get(n).is_some_and(Node::on_curve) {
        return Vec::new();
    }
    let len = path.nodes.len();
    let next = if n + 1 < len {
        Some(n + 1)
    } else if path.closed {
        Some(0)
    } else {
        None
    };
    let prev = if n > 0 {
        Some(n - 1)
    } else if path.closed {
        len.checked_sub(1)
    } else {
        None
    };
    [prev, next].into_iter().flatten().filter(|&i| i != n && path.nodes.get(i).is_some_and(|x| !x.on_curve())).map(|i| (s, i)).collect()
}

/// The box of a path's curve, or of its nodes when it has no segment.
pub fn path_box(path: &Path) -> Option<Rect> {
    match path.to_bez() {
        // A path of one node has no segment, and the box of none is one at the origin.
        Ok(b) if b.segments().next().is_some() => Some(b.bounding_box()),
        _ => glyphcraft_geom::bounds(path.nodes.iter().map(Node::point)),
    }
}

/// The box of one shape: a path's curve, a component's outline, an image's placement point.
pub fn shape_box(font: &Font, master: &str, shape: &Shape) -> Option<Rect> {
    match shape {
        Shape::Path(p) => path_box(p),
        Shape::Component(c) => match font.component_outline(c, master) {
            Ok(b) if !b.elements().is_empty() => Some(b.bounding_box()),
            _ => Some(dot(c.affine() * Point::ZERO)),
        },
        Shape::Image(img) => Some(dot(img.transform.affine() * Point::ZERO)),
        Shape::Raw(_) => None,
    }
}

pub fn dot(p: Point) -> Rect {
    Rect::from_points(p, p)
}

pub fn union(a: Option<Rect>, b: Option<Rect>) -> Option<Rect> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.union(b)),
        (a, b) => a.or(b),
    }
}

/// The box of a selection, the one a box origin and the bounding-box knobs use: addressed
/// points and whole shapes, then anchors, guides and annotations. For a whole layer, the shapes
/// alone, or the anchors when it has no shapes.
pub fn selection_box(font: &Font, master: &Master, parts: LayerParts, sel: &Selection) -> Option<Rect> {
    let points = glyphcraft_geom::bounds(sel.named_points.iter().filter_map(|(s, n)| parts.node(*s, *n)).map(Node::point));
    let shapes = sel.shapes.iter().filter_map(|i| parts.shapes.get(*i)).filter_map(|s| shape_box(font, &master.id, s)).reduce(|a, b| a.union(b));
    let anchors = glyphcraft_geom::bounds(sel.anchors.iter().filter_map(|i| parts.anchors.get(*i)).map(|a| Point::new(a.x, a.y)));
    let main = union(points, shapes);
    if sel.whole_layer {
        return main.or(anchors);
    }
    let guides = glyphcraft_geom::bounds(
        sel.local_guides
            .iter()
            .filter_map(|i| Some((Holder::Layer, parts.guides.get(*i)?)))
            .chain(sel.global_guides.iter().filter_map(|i| Some((Holder::Master, master.guides.get(*i)?))))
            .map(|(holder, g)| Point::new(placed_x(g, holder, parts.width), g.y)),
    );
    let notes = glyphcraft_geom::bounds(sel.annotations.iter().filter_map(|i| parts.annotations.get(*i)).map(|a| Point::new(a.x, a.y)));
    union(union(main, anchors), union(guides, notes))
}

// ── Applying a map ─────────────────────────────────────────────────────────────────────────────

/// `lin` about `o`: the map that keeps `o` where it is.
pub fn about(o: Point, lin: Affine) -> Affine {
    Affine::translate(o.to_vec2()) * lin * Affine::translate(-o.to_vec2())
}

// ── Path › Transformations and its export string ───────────────────────────────────────────────

/// The settings of Path › Transformations, which the `Transformations` export filter also
/// carries.
#[derive(Clone, Debug, PartialEq)]
pub struct Transformations {
    /// Font units.
    pub translate: (f64, f64),
    /// Percent per axis.
    pub scale: (f64, f64),
    /// Degrees; a plain shear by the tangent.
    pub slant: f64,
    /// The slant with optical correction (`SlantCorrection` in the string).
    pub cursivy: bool,
    pub origin: Origin,
    /// Changes of the sidebearings or the width, which only the export string carries.
    pub lsb: Option<Shift>,
    pub rsb: Option<Shift>,
    pub width: Option<Shift>,
    /// Glyph scoping of the export string: only these glyphs, or every glyph but these.
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    /// Read from an export string: the moved points stay unrounded (the compiler rounds once, at the
    /// end), and the advance is scaled with the outline.
    pub exact: bool,
}

impl Default for Transformations {
    fn default() -> Self {
        Self {
            translate: (0.0, 0.0),
            scale: (100.0, 100.0),
            slant: 0.0,
            cursivy: false,
            origin: Origin::Metric(MetricPoint::Baseline),
            lsb: None,
            rsb: None,
            width: None,
            include: Vec::new(),
            exclude: Vec::new(),
            exact: false,
        }
    }
}

impl Transformations {
    /// The linear part, about the origin: scale, then slant.
    pub fn linear(&self) -> Affine {
        let (sx, sy) = (self.scale.0 / 100.0, self.scale.1 / 100.0);
        let shear = self.slant.to_radians().tan();
        Affine::new([1.0, 0.0, shear, 1.0, 0.0, 0.0]) * Affine::scale_non_uniform(sx, sy)
    }

    /// The linear part of the export filter: slant, then scale (the reference compiler's filter
    /// builds its matrix in that order).
    pub fn linear_export(&self) -> Affine {
        let (sx, sy) = (self.scale.0 / 100.0, self.scale.1 / 100.0);
        let shear = self.slant.to_radians().tan();
        Affine::scale_non_uniform(sx, sy) * Affine::new([1.0, 0.0, shear, 1.0, 0.0, 0.0])
    }

    /// The change of metrics, as Transform Metrics makes it.
    pub fn metrics_mode(&self) -> Option<tm::Mode> {
        match (self.width, self.lsb, self.rsb) {
            (Some(width), _, _) => Some(tm::Mode::Width { width, difference: tm::Difference::Right }),
            (None, None, None) => None,
            (None, lsb, rsb) => Some(tm::Mode::Sides { lsb, rsb }),
        }
    }

    /// The correction of this slant in a layer of `master`; `None` without stems. The outline's
    /// stems are scaled with it.
    pub fn cursivy_options(&self, font: &Font, master: &Master) -> Option<po::CursivyOptions> {
        let (vertical, horizontal) = primary_stems(font, master)?;
        let (sx, sy) = (self.scale.0 / 100.0, self.scale.1 / 100.0);
        Some(po::CursivyOptions { shear: self.slant.to_radians().tan(), vertical_stem: vertical * sx.abs(), horizontal_stem: horizontal * sy.abs() })
    }

    /// Whether the export string's glyph scoping lets `glyph` through.
    pub fn includes(&self, glyph: &str) -> bool {
        (self.include.is_empty() || self.include.iter().any(|g| g == glyph)) && !self.exclude.iter().any(|g| g == glyph)
    }

    fn check(&self) -> std::result::Result<(), String> {
        let (sx, sy) = self.scale;
        if !(sx.is_finite() && sy.is_finite() && sx.abs() <= MAX_PERCENT && sy.abs() <= MAX_PERCENT) {
            return Err(format!("scale percentages must be within ±{MAX_PERCENT}"));
        }
        if !(self.slant.is_finite() && self.slant.abs() < 90.0) {
            return Err(format!("the slant must be between -90 and 90 degrees, got {}", self.slant));
        }
        if !(in_range(self.translate.0) && in_range(self.translate.1)) {
            return Err(format!("the offset must be within ±{MAX_COORDINATE}"));
        }
        if self.width.is_some() && (self.lsb.is_some() || self.rsb.is_some()) {
            return Err("give `Width`, or `LSB` and `RSB`, not both".into());
        }
        for (key, side) in [("LSB", self.lsb), ("RSB", self.rsb)] {
            if side.is_some_and(|s| !SIDEBEARING_RANGE.contains(&s.value)) {
                return Err(format!("`{key}` must be between -32768 and 32767"));
            }
        }
        if self.width.is_some_and(|w| !WIDTH_RANGE.contains(&w.value.abs())) {
            return Err("`Width` must be between 0 and 65535, or change it by at most that".into());
        }
        Ok(())
    }
}

/// Reads the settings of `path.transformations` and its copy commands from parameters.
pub fn transformations_from_params(p: &Params) -> Result<Transformations> {
    let num = |o: &Map<String, Value>, key: &str, name: &str| -> Result<Option<f64>> {
        match o.get(key).filter(|v| !v.is_null()) {
            None => Ok(None),
            Some(v) => v
                .as_f64()
                .filter(|n| n.is_finite())
                .map(Some)
                .ok_or_else(|| p.bad(format!("`{name}.{key}` must be a finite number, got {}", kind(v)))),
        }
    };
    let mut out = Transformations::default();
    if let Some(o) = p.opt_object("translate")? {
        out.translate = (num(o, "x", "translate")?.unwrap_or(0.0), num(o, "y", "translate")?.unwrap_or(0.0));
    }
    if let Some(o) = p.opt_object("scale")? {
        let x = num(o, "x", "scale")?.ok_or_else(|| p.bad("`scale.x` is required"))?;
        out.scale = (x, num(o, "y", "scale")?.unwrap_or(x));
    }
    out.slant = p.opt_f64("slant")?.unwrap_or(0.0);
    out.cursivy = p.bool_or("cursivy", false)?;
    out.origin = parse_origin(p, Origin::Metric(MetricPoint::Baseline))?;
    out.check().map_err(|e| p.bad(e))?;
    Ok(out)
}

/// Reads a `Transformations` export-filter string: `Transformations;Key:value;…`, spaces
/// allowed around items, keys and values. A `LSB`, `RSB` or `Width` value with a sign is added to
/// the metric; one without replaces it.
pub fn parse_transformations(text: &str) -> std::result::Result<Transformations, String> {
    if text.len() > MAX_FILTER_STRING {
        return Err(format!("the string is longer than {MAX_FILTER_STRING} bytes"));
    }
    let mut items = text.split(';').map(str::trim).filter(|s| !s.is_empty());
    match items.next() {
        Some("Transformations") => {}
        Some(other) => return Err(format!("the string names the filter \"{other}\", not Transformations")),
        None => return Err("the string is empty".into()),
    }
    let number = |key: &str, value: &str| -> std::result::Result<f64, String> {
        value.parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| format!("`{key}` must be a number, got \"{value}\""))
    };
    let shift = |key: &str, value: &str| -> std::result::Result<Shift, String> {
        Ok(Shift { value: number(key, value)?, relative: value.starts_with(['+', '-']) })
    };
    let names = |key: &str, value: &str| -> std::result::Result<Vec<String>, String> {
        let list: Vec<String> = value.split([' ', ',']).filter(|n| !n.is_empty()).map(str::to_string).collect();
        if list.len() > MAX_GLYPHS {
            return Err(format!("`{key}` names more than {MAX_GLYPHS} glyphs"));
        }
        Ok(list)
    };
    let mut out = Transformations::default();
    let mut seen = HashSet::new();
    for item in items {
        let (key, value) = item.split_once(':').ok_or_else(|| format!("\"{item}\" is not a Key:value item"))?;
        let (key, value) = (key.trim(), value.trim());
        if !seen.insert(key) {
            return Err(format!("`{key}` is given twice"));
        }
        match key {
            "ScaleX" => out.scale.0 = number(key, value)?,
            "ScaleY" => out.scale.1 = number(key, value)?,
            "Slant" => out.slant = number(key, value)?,
            "SlantCorrection" => {
                out.cursivy = match value {
                    "1" | "true" => true,
                    "0" | "false" => false,
                    _ => return Err(format!("`SlantCorrection` must be 1 or 0, got \"{value}\"")),
                }
            }
            "OffsetX" => out.translate.0 = number(key, value)?,
            "OffsetY" => out.translate.1 = number(key, value)?,
            "Origin" => {
                out.origin = value.parse::<u8>().ok().and_then(MetricPoint::from_code).map(Origin::Metric).ok_or_else(|| {
                    format!("`Origin` must be 0 (cap height), 1 (half cap height), 2 (x-height), 3 (half x-height) or 4 (baseline), got \"{value}\"")
                })?
            }
            "LSB" => out.lsb = Some(shift(key, value)?),
            "RSB" => out.rsb = Some(shift(key, value)?),
            "Width" => out.width = Some(shift(key, value)?),
            "include" => out.include = names(key, value)?,
            "exclude" => out.exclude = names(key, value)?,
            other => return Err(format!("unknown key `{other}`")),
        }
    }
    if !out.include.is_empty() && !out.exclude.is_empty() {
        return Err("give `include` or `exclude`, not both".into());
    }
    out.check()?;
    Ok(out)
}

/// Writes settings as a `Transformations` export-filter string: no spaces, a semicolon after
/// every item, settings at their neutral value left out, the origin always written. Only a
/// metric origin can be written.
pub fn write_transformations(t: &Transformations) -> std::result::Result<String, String> {
    let code = match t.origin {
        Origin::Metric(height) => height.code(),
        _ => None,
    };
    let Some(code) = code else {
        return Err("the export string holds only one of these origins: capHeight, halfCapHeight, xHeight, halfXHeight or baseline".into());
    };
    let mut out = String::from("Transformations;");
    let mut item = |key: &str, value: &dyn std::fmt::Display| {
        let _ = write!(out, "{key}:{value};");
    };
    for (key, shift) in [("LSB", t.lsb), ("RSB", t.rsb), ("Width", t.width)] {
        match shift {
            Some(Shift { value, relative: true }) => item(key, &format_args!("{value:+}")),
            Some(Shift { value, relative: false }) => item(key, &value),
            None => {}
        }
    }
    if t.scale.0 != 100.0 {
        item("ScaleX", &t.scale.0);
    }
    if t.scale.1 != 100.0 {
        item("ScaleY", &t.scale.1);
    }
    if t.slant != 0.0 || t.cursivy {
        item("Slant", &t.slant);
        item("SlantCorrection", &u8::from(t.cursivy));
    }
    if t.translate.0 != 0.0 {
        item("OffsetX", &t.translate.0);
    }
    if t.translate.1 != 0.0 {
        item("OffsetY", &t.translate.1);
    }
    item("Origin", &code);
    if !t.include.is_empty() {
        item("include", &t.include.join(","));
    }
    if !t.exclude.is_empty() {
        item("exclude", &t.exclude.join(","));
    }
    Ok(out)
}

/// The first vertical and the first horizontal stem value of `master` that are above zero, which
/// Cursivy needs.
fn primary_stems(font: &Font, master: &Master) -> Option<(f64, f64)> {
    Some((font.first_stem(master, false)?, font.first_stem(master, true)?))
}

const WIDTHS_DIFFER: &str = "the export scales each glyph about x = 0 and scales its advance; Transformations scales it about half the advance and keeps the advance. The exported glyphs have different advances, so no one offset makes the two agree: the export places the outlines elsewhere than Transformations does";
const ORIGINS_DIFFER: &str = "Transformations uses the layer center as the origin of ideographic glyphs, the export the metric height for every glyph, so the export places the outlines of some glyphs elsewhere than Transformations does";
const ORDER_DIFFERS: &str = "the export slants before it scales, Transformations scales before it slants; with a different horizontal and vertical scale the export gives another slant, and another position, than Transformations does";

/// The settings whose export string gives what `t` gives as parameters of `path.transformations`.
///
/// The two forms differ in the origin (x = 0 against half the advance, and for a CJK glyph the
/// layer centre), in the advance (scaled against kept) and in the order of scale and slant. A
/// filter parameter runs on every exported glyph, so one string can make up for the origin and
/// the advance only when the correction is the same on each of their layers. When it is not, `t`
/// comes back as it is, with the reason. `only`: the glyphs the string is limited to.
pub fn matching_export(s: &Session, t: &Transformations, only: Option<&HashSet<&str>>) -> (Transformations, Option<&'static str>) {
    let as_is = |why| (t.clone(), why);
    let Origin::Metric(height) = t.origin else { return as_is(None) };
    let (shown, exported) = (t.linear(), t.linear_export());
    if shown.as_coeffs().iter().zip(exported.as_coeffs()).any(|(a, b)| (a - b).abs() > 1e-9) {
        return as_is(Some(ORDER_DIFFERS));
    }
    if shown == Affine::IDENTITY {
        return as_is(None);
    }
    let scales_advance = t.scale.0 != 100.0;
    let Ok(font) = s.font() else { return as_is(scales_advance.then_some(WIDTHS_DIFFER)) };
    let data = s.glyph_data().ok();
    let (mut advance, mut offset): (Option<f64>, Option<Vec2>) = (None, None);
    for g in font.glyphs.as_arcs().iter().filter(|g| g.export && only.is_none_or(|only| only.contains(g.name.as_str()))) {
        let origin = origin_for(t.origin, font, data.as_deref(), &g.name);
        for l in g.layers.iter().filter(|l| l.is_master_layer() || crate::export_steps::is_special(l)) {
            if scales_advance && (*advance.get_or_insert(l.width) - l.width).abs() > 1e-6 {
                return as_is(Some(WIDTHS_DIFFER));
            }
            if l.shapes.is_empty() && l.anchors.is_empty() {
                continue;
            }
            let Some(master) = font.masters.iter().find(|m| m.id == l.master) else { continue };
            let map = |origin, lin| about(origin_point(origin, None, font, master, l.width), lin).translation();
            let d = map(origin, shown) - map(Origin::MetricLeft(height), exported);
            if (*offset.get_or_insert(d) - d).hypot() > 1e-6 {
                return as_is(Some(ORIGINS_DIFFER));
            }
        }
    }
    // Nothing drawn: there is no outline whose place could differ, only the advance to keep.
    let Some(offset) = offset.or(advance.map(|_| Vec2::ZERO)) else { return as_is(None) };
    let micro = |v: f64| (v * 1e6).round() / 1e6;
    let mut out = t.clone();
    out.translate = (micro(t.translate.0 + offset.x), micro(t.translate.1 + offset.y));
    out.width = advance.map(|value| Shift { value, relative: false });
    match out.check() {
        Ok(()) => (out, None),
        Err(_) => as_is(Some(WIDTHS_DIFFER)),
    }
}
