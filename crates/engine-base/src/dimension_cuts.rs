//! Dimension cuts: a place on each of the two edges of a stroke, on a reference glyph. A master's cut is kept as those two points in
//! the glyph's user data, so that it is found again in the drawing after opening, whatever order the paths have and wherever they
//! start. While the font is open every edit moves the points along with the nodes of the two edges ([`follow`]).
//!
//! The thickness is measured from the first point, at right angles to its edge, to where that line leaves the stroke.

use std::sync::Arc;

use glyphcraft_geom::{Affine, Line, NodePoint, NodeType, ParamCurve as _, PathEl, PathSeg, Piece, Point, Rect, Segment, Vec2, segments};
use glyphcraft_hinting::{Renumbered, changed_from};
use glyphcraft_model::plist::{Array, Dict, Number, Str, Value as PValue};
use glyphcraft_model::{Font, Glyph, Kept, Layer, LayerSide, MAX_COORDINATE, NodeKind, Shape};

/// The user-data key, of a glyph (its cuts) and of the font (the reference glyphs of each script).
pub const KEY: &str = "com.glyphcraft.dimensionCuts";
/// Most cuts one glyph keeps.
pub const MAX_CUTS: usize = 64;
/// Most segments of a drawing that cuts are looked for in; a larger one has none.
const MAX_SEGMENTS: usize = 20_000;
/// How far to the side of a line it is read, so that it does not run exactly through a node.
const BESIDE: f64 = 0.0071;
/// The largest cosine between the measuring line and the tangent of an edge it measures from.
const ACROSS_EDGE: f64 = 0.6;

/// The two places of a cut: on one edge of the stroke and on the other.
pub type Places = [Point; 2];

/// A segment of a drawing: of the path or component `shape`, ending at its node `seg.end`.
#[derive(Debug)]
struct Edge {
    shape: usize,
    seg: Segment,
}

/// The segments of the closed contours of a layer, components resolved.
#[derive(Debug, Default)]
pub struct Outline {
    edges: Vec<Edge>,
}

/// A place on an edge of an [`Outline`].
#[derive(Clone, Copy, Debug)]
struct Place {
    edge: usize,
    t: f64,
    at: Point,
}

fn node_type(kind: NodeKind) -> NodeType {
    match kind {
        NodeKind::Line => NodeType::Line,
        NodeKind::Curve => NodeType::Curve,
        NodeKind::QCurve => NodeType::QCurve,
        NodeKind::OffCurve => NodeType::OffCurve,
    }
}

fn usable(p: Point) -> bool {
    p.x.is_finite() && p.y.is_finite() && p.x.abs() <= MAX_COORDINATE && p.y.abs() <= MAX_COORDINATE
}

impl Outline {
    pub fn of(font: &Font, layer: &Layer) -> Outline {
        let mut edges: Vec<Edge> = Vec::new();
        for (shape, s) in layer.shapes.iter().enumerate() {
            match s {
                Shape::Path(path) if path.closed => {
                    let nodes: Vec<NodePoint> = path.nodes.iter().map(|n| NodePoint::new(n.point(), node_type(n.kind))).collect();
                    edges.extend(segments(&nodes, true).into_iter().map(|seg| Edge { shape, seg }));
                }
                Shape::Component(c) => {
                    if font.glyph(&c.glyph).is_none() || c.transform.numbers().iter().any(|v| !v.is_finite()) {
                        continue;
                    }
                    let Ok(path) = font.component_outline(c, &layer.master) else { continue };
                    let (mut start, mut last, mut n) = (Point::ZERO, Point::ZERO, 0);
                    for el in path.elements() {
                        let (piece, to) = match *el {
                            PathEl::MoveTo(p) => {
                                (start, last) = (p, p);
                                continue;
                            }
                            PathEl::LineTo(p) => (Piece::Line(Line::new(last, p)), p),
                            PathEl::QuadTo(a, p) => (Piece::Quad(glyphcraft_geom::QuadBez::new(last, a, p)), p),
                            PathEl::CurveTo(a, b, p) => (Piece::Cubic(glyphcraft_geom::CubicBez::new(last, a, b, p)), p),
                            PathEl::ClosePath if last != start => (Piece::Line(Line::new(last, start)), start),
                            PathEl::ClosePath => continue,
                        };
                        edges.push(Edge { shape, seg: Segment { start: n, end: n, handles: Vec::new(), pieces: vec![piece] } });
                        n += 1;
                        last = to;
                    }
                }
                _ => {}
            }
            if edges.len() > MAX_SEGMENTS {
                return Outline::default();
            }
        }
        Outline { edges }
    }

    pub fn is_empty(&self) -> bool {
        self.edges.is_empty()
    }

    /// The box around the drawing set upright, when it leans `lean` sideways for one unit up.
    pub fn upright_bounds(&self, lean: f64) -> Option<Rect> {
        let upright = Affine::new([1.0, 0.0, -lean, 1.0, 0.0, 0.0]);
        let set = |piece: &Piece| match *piece {
            Piece::Line(l) => Piece::Line(upright * l),
            Piece::Quad(q) => Piece::Quad(upright * q),
            Piece::Cubic(c) => Piece::Cubic(upright * c),
        };
        self.edges.iter().flat_map(|e| e.seg.pieces.iter().filter_map(|p| set(p).bounds())).reduce(|a, b| a.union(b))
    }

    /// The stretches of the endless line through `origin` along the unit vector `dir` that are inside the drawing, overlaps
    /// merged, as distances from `origin`.
    pub fn spans(&self, origin: Point, dir: Vec2) -> Vec<(f64, f64)> {
        let beside = origin + Vec2::new(-dir.y, dir.x) * BESIDE;
        let reach = 4.0 * MAX_COORDINATE.min(100_000.0);
        let line = Line::new(beside - dir * reach, beside + dir * reach);
        let mut hits: Vec<(f64, i32)> = Vec::new();
        for piece in self.edges.iter().flat_map(|e| &e.seg.pieces) {
            let seg = match *piece {
                Piece::Line(l) => PathSeg::Line(l),
                Piece::Quad(q) => PathSeg::Quad(q),
                Piece::Cubic(c) => PathSeg::Cubic(c),
            };
            for hit in seg.intersect_line(line) {
                let t = hit.segment_t;
                if !(0.0..1.0).contains(&t) {
                    continue;
                }
                let along = seg.eval((t + 1e-5).min(1.0)) - seg.eval((t - 1e-5).max(0.0));
                let turn = dir.cross(along);
                let at = (seg.eval(t) - beside).dot(dir);
                if turn != 0.0 && at.is_finite() {
                    hits.push((at, if turn > 0.0 { 1 } else { -1 }));
                }
            }
        }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut out, mut winding, mut from) = (Vec::new(), 0i32, 0.0);
        for (at, sign) in hits {
            let was = winding;
            winding = winding.saturating_add(sign);
            if was == 0 {
                from = at;
            } else if winding == 0 && at - from > 1e-6 {
                out.push((from, at));
            }
        }
        out
    }

    fn tangent(&self, place: &Place) -> Option<Vec2> {
        let seg = &self.edges.get(place.edge)?.seg;
        let d = seg.eval((place.t + 1e-4).min(1.0))? - seg.eval((place.t - 1e-4).max(0.0))?;
        (d.hypot() > 1e-12).then(|| d.normalize())
    }

    /// The nearest place to `p`, at most `within` away, on an edge that a line along `n` goes across.
    fn locate(&self, p: Point, n: Vec2, within: f64) -> Option<Place> {
        let mut best: Option<(f64, Place)> = None;
        for (edge, e) in self.edges.iter().enumerate() {
            let Some(near) = e.seg.nearest(p) else { continue };
            let place = Place { edge, t: near.t, at: near.point };
            if near.distance <= within
                && best.is_none_or(|(d, _)| near.distance < d)
                && self.tangent(&place).is_some_and(|t| t.dot(n).abs() < ACROSS_EDGE)
            {
                best = Some((near.distance, place));
            }
        }
        best.map(|(_, place)| place)
    }

    /// Across the stroke from `from`, at right angles to its edge and on the side `toward` points to if it can: the other side.
    fn across(&self, from: &Place, toward: Vec2) -> Option<Point> {
        let t = self.tangent(from)?;
        let mut n = Vec2::new(-t.y, t.x);
        if n.dot(toward) < 0.0 {
            n = -n;
        }
        [n, -n].into_iter().find_map(|n| {
            let spans = self.spans(from.at, n);
            let span = spans.iter().find(|(a, b)| *a <= 0.5 && *b > 0.5)?;
            Some(from.at + n * span.1)
        })
    }

    /// The cut of this drawing at `places`, if the stroke is still there.
    pub fn measure(&self, places: &Places) -> Option<Places> {
        let [a, b] = *places;
        let d = b - a;
        let length = d.hypot();
        if !(usable(a) && usable(b)) || length < 0.01 {
            return None;
        }
        let within = (length * 0.5).max(2.0);
        let place = self.locate(a, d / length, within)?;
        let other = self.across(&place, d)?;
        (other.distance(b) <= within).then_some([place.at, other])
    }

    /// The cut whose first place is at `a`, on an edge that a line along `dir` goes across.
    pub fn cut_at(&self, a: Point, dir: Vec2) -> Option<Places> {
        let place = self.locate(a, dir, 1.0)?;
        let other = self.across(&place, dir)?;
        let places = [place.at, other];
        self.measure(&places)
    }

    /// The cut of `places`, measured here, on the same edges of `to`, the drawing of a compatible layer.
    pub fn carry(&self, places: &Places, to: &Outline) -> Option<Places> {
        let [a, b] = self.measure(places)?;
        let d = b - a;
        let from = self.locate(a, d / d.hypot(), 1.0)?;
        let (shape, start, end) = self.key(from.edge)?;
        let edge = to.find(shape, start, end)?;
        let at = to.edges.get(edge)?.seg.eval(from.t)?;
        let other = to.across(&Place { edge, t: from.t, at }, d)?;
        to.measure(&[at, other])
    }

    fn key(&self, edge: usize) -> Option<(usize, usize, usize)> {
        self.edges.get(edge).map(|e| (e.shape, e.seg.start, e.seg.end))
    }

    fn find(&self, shape: usize, start: usize, end: usize) -> Option<usize> {
        self.edges.iter().position(|e| e.shape == shape && e.seg.start == start && e.seg.end == end)
    }
}

/// Where the place `from` of the drawing `old` is on the drawing `new` of the same layer, by the nodes of its edge. `None` when
/// nodes came or went there.
fn carried(old: &Outline, new: &Outline, from: &Place, layer: &Layer, kept: &Kept<'_>) -> Option<Place> {
    let (shape, start, end) = old.key(from.edge)?;
    let (edge, t) = if matches!(layer.shapes.get(shape), Some(Shape::Component(_))) {
        let (_, now) = kept.shape(LayerSide::Foreground, shape)?;
        let count = |o: &Outline, shape: usize| o.edges.iter().filter(|e| e.shape == shape).count();
        if count(old, shape) != count(new, now) {
            return None;
        }
        (new.find(now, start, end)?, from.t)
    } else {
        let (_, shape_a, a) = kept.node(LayerSide::Foreground, shape, start)?;
        let (_, shape_b, b) = kept.node(LayerSide::Foreground, shape, end)?;
        if shape_a != shape_b {
            return None;
        }
        match new.find(shape_a, a, b) {
            Some(edge) => (edge, from.t),
            // The path was turned round.
            None => (new.find(shape_a, b, a)?, 1.0 - from.t),
        }
    };
    let at = new.edges.get(edge)?.seg.eval(t)?;
    Some(Place { edge, t, at })
}

/// The places of a cut after an edit that led from the layer `was` to `now`. `None` when the stroke cannot be told any more.
fn moved(old: &Outline, new: &Outline, was: &Layer, now: &Layer, places: &Places) -> Option<Places> {
    let [a, b] = old.measure(places)?;
    let d = b - a;
    let n = d / d.hypot();
    let within = (d.hypot() * 0.5).max(2.0);
    let kept = Kept::numbered(was, now);
    let place_a = old.locate(a, n, within)?;
    let first = carried(old, new, &place_a, was, &kept).or_else(|| new.locate(a, n, within))?;
    let other = new.across(&first, d)?;
    let followed = old.locate(b, n, 1.0).and_then(|place| carried(old, new, &place, was, &kept));
    (followed.is_some() || other.distance(b) <= within).then_some([first.at, other])
}

/// What a glyph keeps of one cut.
#[derive(Clone, Debug, Default)]
pub struct Cut {
    /// Its number in the glyph.
    pub id: u32,
    /// The field of the reference app whose number is the target.
    pub key: Option<String>,
    /// The places, per master id.
    pub places: Vec<(String, Places)>,
    /// The targets of a cut without a field, per master id.
    pub targets: Vec<(String, f64)>,
}

impl Cut {
    pub fn places_of(&self, master: &str) -> Option<Places> {
        self.places.iter().find(|(m, _)| m == master).map(|(_, p)| *p)
    }

    pub fn target_of(&self, master: &str) -> Option<f64> {
        self.targets.iter().find(|(m, _)| m == master).map(|(_, v)| *v)
    }
}

/// A number as files keep it, to a thousandth.
fn number(v: f64) -> Option<PValue> {
    let v = (v * 1000.0).round() / 1000.0;
    if v.fract() == 0.0 && v.abs() <= MAX_COORDINATE {
        return Some(PValue::Number(Number::int(v as i64)));
    }
    Number::float(v).map(PValue::Number)
}

/// A number read from user data, whichever form a file gave it.
pub fn read_number(v: &PValue) -> Option<f64> {
    let n = match v {
        PValue::Number(n) => n.value().as_f64(),
        PValue::String(s) => s.as_str().trim().parse::<f64>().ok()?,
        _ => return None,
    };
    (n.is_finite() && n.abs() <= MAX_COORDINATE).then_some(n)
}

fn list(items: Vec<PValue>) -> PValue {
    PValue::Array(Array { items, ..Array::default() })
}

/// The cuts `glyph` keeps; `None` when it keeps none of its own yet. Entries that can't be read are left out.
pub fn cuts_of(glyph: &Glyph) -> Option<Vec<Cut>> {
    let stored = glyph.info.user_data.get(KEY)?.as_array()?;
    let one = |v: &PValue| {
        let d = v.as_dict()?;
        let id = d.get("id").and_then(read_number).filter(|n| n.fract() == 0.0 && *n >= 0.0 && *n <= f64::from(u32::MAX))? as u32;
        let key = d.get("key").and_then(PValue::as_str).map(str::to_string);
        let places = d.get("masters").and_then(PValue::as_dict).map(|m| {
            let read = |(master, v): &(Str, PValue)| {
                let n: Vec<f64> = v.as_array()?.items.iter().filter_map(read_number).collect();
                let [ax, ay, bx, by] = n.as_slice() else { return None };
                Some((master.as_str().to_string(), [Point::new(*ax, *ay), Point::new(*bx, *by)]))
            };
            m.entries.iter().filter_map(read).collect()
        });
        let targets = d
            .get("targets")
            .and_then(PValue::as_dict)
            .map(|m| m.entries.iter().filter_map(|(master, v)| Some((master.as_str().to_string(), read_number(v)?))).collect());
        Some(Cut { id, key, places: places.unwrap_or_default(), targets: targets.unwrap_or_default() })
    };
    Some(stored.items.iter().take(MAX_CUTS).filter_map(one).collect())
}

/// Stores `cuts` in `glyph`. An empty list stays, so that the glyph has no cuts rather than the first ones again.
pub fn set_cuts(glyph: &mut Glyph, cuts: &[Cut]) {
    let entry = |cut: &Cut| {
        let mut d = Dict::new();
        d.insert("id", PValue::Number(Number::int(i64::from(cut.id))));
        if let Some(key) = &cut.key {
            d.insert("key", PValue::String(Str::new(key.as_str())));
        }
        let mut masters = Dict::new();
        for (master, [a, b]) in &cut.places {
            let numbers: Vec<PValue> = [a.x, a.y, b.x, b.y].into_iter().filter_map(number).collect();
            masters.insert(master.as_str(), list(numbers));
        }
        d.insert("masters", PValue::Dict(masters));
        if !cut.targets.is_empty() {
            let mut targets = Dict::new();
            for (master, v) in &cut.targets {
                if let Some(v) = number(*v) {
                    targets.insert(master.as_str(), v);
                }
            }
            d.insert("targets", PValue::Dict(targets));
        }
        PValue::Dict(d)
    };
    glyph.info.user_data.0.insert(KEY, list(cuts.iter().map(entry).collect()));
}

/// Whether the two are the same letter apart from their cuts, which say where it is measured and change nothing in it.
pub fn same_but_cuts(a: &Glyph, b: &Glyph) -> bool {
    if a == b {
        return true;
    }
    if a.info.user_data.get(KEY) == b.info.user_data.get(KEY) {
        return false;
    }
    let without = |glyph: &Glyph| {
        let mut glyph = glyph.clone();
        glyph.info.user_data.0.entries.retain(|(key, _)| key.as_str() != KEY);
        glyph
    };
    without(a) == without(b)
}

/// The reference glyphs of `script`, when the font has a list of its own.
pub fn glyph_list(font: &Font, script: &str) -> Option<Vec<String>> {
    let all = font.info.user_data.get(KEY)?.as_dict()?;
    let names = all.get(script)?.as_array()?;
    Some(names.items.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
}

pub fn set_glyph_list(font: &mut Font, script: &str, names: &[String]) {
    let root = &mut Arc::make_mut(&mut font.info).user_data.0;
    let mut all = root.get(KEY).and_then(PValue::as_dict).cloned().unwrap_or_else(Dict::new);
    all.insert(script, list(names.iter().map(|n| PValue::String(Str::new(n.as_str()))).collect()));
    root.insert(KEY, PValue::Dict(all));
}

/// The reference glyph lists keep naming a glyph that was renamed.
fn follow_names(old: &Font, next: &mut Font, done: &Renumbered) {
    let Some(all) = next.info.user_data.get(KEY).and_then(PValue::as_dict) else { return };
    let glyphs = next.glyphs.as_arcs().iter().enumerate();
    let renamed: Vec<(String, String)> = glyphs
        .filter_map(|(i, g)| changed_from(old, i, g, done).filter(|was| was.name != g.name).map(|was| (was.name.clone(), g.name.clone())))
        .collect();
    if renamed.is_empty() {
        return;
    }
    let scripts: Vec<String> = all.entries.iter().map(|(k, _)| k.as_str().to_string()).collect();
    for script in scripts {
        let Some(names) = glyph_list(next, &script) else { continue };
        let new: Vec<String> = names.iter().map(|n| renamed.iter().find(|(was, _)| was == n).map_or(n, |(_, now)| now).clone()).collect();
        if new != names {
            set_glyph_list(next, &script, &new);
        }
    }
}

/// Keeps the cuts of `next`, which an edit made of `old`, on their strokes. A cut whose stroke is gone keeps its last places.
pub(crate) fn follow(old: &Font, next: &mut Font, done: &Renumbered) {
    if std::ptr::eq(old.glyphs.as_arcs(), next.glyphs.as_arcs()) {
        return;
    }
    follow_names(old, next, done);
    let mut edits: Vec<(String, Vec<Cut>)> = Vec::new();
    for (i, glyph) in next.glyphs.as_arcs().iter().enumerate() {
        if glyph.info.user_data.get(KEY).is_none() || done.is_put_back(&glyph.name, "") {
            continue;
        }
        let changed = changed_from(old, i, glyph, done);
        // A component draws its base glyph, which may have changed alone.
        let base_changed = || {
            glyph.layers.iter().flat_map(|l| &l.shapes).any(|s| match s {
                Shape::Component(c) => match (old.glyph(&c.glyph), next.glyph(&c.glyph)) {
                    (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
                    _ => false,
                },
                _ => false,
            })
        };
        let was = match changed {
            Some(was) => was,
            None if base_changed() => match old.glyph(&glyph.name) {
                Some(was) => was,
                None => continue,
            },
            None => continue,
        };
        let Some(mut cuts) = cuts_of(glyph) else { continue };
        let mut any = false;
        for layer in glyph.layers.iter().filter(|l| l.is_master_layer() && !done.is_put_back(&glyph.name, &l.id)) {
            if !cuts.iter().any(|c| c.places_of(&layer.id).is_some()) {
                continue;
            }
            let Some(before) = was.layer(&layer.id) else { continue };
            let (from, to) = (Outline::of(old, before), Outline::of(next, layer));
            for (_, places) in cuts.iter_mut().flat_map(|c| &mut c.places).filter(|(m, _)| *m == layer.id) {
                if let Some(now) = moved(&from, &to, before, layer, places)
                    && now.iter().zip(places.iter()).any(|(a, b)| a.distance(*b) > 0.001)
                {
                    *places = now;
                    any = true;
                }
            }
        }
        if any {
            edits.push((glyph.name.clone(), cuts));
        }
    }
    for (name, cuts) in edits {
        if let Ok(mut glyph) = next.glyph_mut(&name) {
            set_cuts(&mut glyph, &cuts);
        }
    }
}
