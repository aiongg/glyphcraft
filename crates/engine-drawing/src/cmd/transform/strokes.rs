//! `transform.scale` with `strokes`: where the nodes of the paths go so that the strokes keep their thickness
//! ([`po::medial`]). All places are found from the font as it is, before any layer changes.

use glyphcraft_engine_base::cmd::match_masters::compatible;
use glyphcraft_geom::{BezPath, Shape as _};
use glyphcraft_model::shown_metrics;

use super::*;

/// How deep components are followed to the letter they draw.
const MOST_NESTED: usize = 16;
/// The least and the most a leaning letter is scaled across, as in [`po::medial`].
const LEAST: f64 = po::medial::SCALES.0;
const MOST: f64 = po::medial::SCALES.1;
/// Most steps to the factor that gives the width asked for.
const TRIES: usize = 24;
/// Most times the strokes are kept again, as their thickness changes the width.
const CORRECTIONS: usize = 6;

/// How the strokes are kept.
pub(super) struct Strokes {
    /// The other master to blend with; `None` along the medial axis.
    blend: Option<Option<String>>,
    shares: po::medial::Shares,
}

/// Where one job puts nodes, as if scaled about (0, 0): (shape, node, place).
pub(super) type Places = Vec<(usize, usize, Point)>;

#[derive(Default)]
pub(super) struct Plan {
    /// By job.
    pub places: Vec<Places>,
    /// By job: the scale of everything else, about (0, 0). An italic keeps its angle, and its box is where the scale asked
    /// for puts it.
    pub scales: Vec<Affine>,
    /// By job: the middle of what it draws, before.
    pub middles: Vec<Point>,
    /// `{glyph, layer, share}` of each layer whose strokes are thinner than asked, or it would bend or cross itself.
    pub thinned: Vec<Value>,
    /// `{glyph, reason}` of each layer of a run over `glyphs` that was left alone.
    pub skipped: Vec<Value>,
}

impl Strokes {
    pub(super) fn parse(p: &Params) -> Result<Option<Self>> {
        let Some(given) = p.get("strokes") else { return Ok(None) };
        let map = given.as_object().ok_or_else(|| p.bad("`strokes` must be an object"))?;
        let share = |key: &str| match map.get(key) {
            None => Ok(1.0),
            Some(v) => v.as_f64().filter(|v| v.is_finite()).ok_or_else(|| p.bad(format!("`strokes.{key}` must be a number"))),
        };
        let master = match map.get("master") {
            None => None,
            Some(v) => Some(v.as_str().ok_or_else(|| p.bad("`strokes.master` must be a master id"))?.to_string()),
        };
        let blend = match map.get("method").and_then(Value::as_str) {
            Some("medialAxis") => None,
            Some("master") => Some(master),
            _ => return Err(p.bad("`strokes.method` must be \"medialAxis\" or \"master\"")),
        };
        let shares = po::medial::Shares {
            upright: share("upright")?,
            level: share("level")?,
            serif_length: share("serifLength")?,
            serif_thickness: share("serifThickness")?,
        };
        Ok(Some(Self { blend, shares }))
    }
}

/// The closed paths among `shapes` of `parts` as contours, with their shape indexes.
fn contours(parts: LayerParts, shapes: impl IntoIterator<Item = usize>) -> (Vec<po::Contour>, Vec<usize>) {
    let (mut out, mut at) = (Vec::new(), Vec::new());
    for i in shapes {
        let Some(path) = parts.path(i).filter(|path| path.closed) else { continue };
        let nodes = path.nodes.iter().map(|n| po::Node {
            point: n.point(),
            kind: match n.kind {
                NodeKind::Line => po::NodeKind::Line,
                NodeKind::Curve => po::NodeKind::Curve,
                NodeKind::QCurve => po::NodeKind::QCurve,
                NodeKind::OffCurve => po::NodeKind::OffCurve,
            },
            smooth: n.smooth,
            tag: None,
        });
        let contour = po::Contour::new(true, nodes.collect());
        // A path that makes no outline is scaled only.
        if contour.to_bez().is_ok() {
            out.push(contour);
            at.push(i);
        }
    }
    (out, at)
}

/// How thick the strokes of the layer `layer` of `glyph` are, and its serifs.
pub fn stroke_facts(font: &Font, glyph: &str, layer: &str, side: LayerSide) -> po::medial::Measured {
    let Some(glyph) = font.glyph(glyph) else { return Default::default() };
    let Some(layer) = glyph.layer(layer) else { return Default::default() };
    let Some(master) = font.masters.iter().find(|m| m.id == layer.master) else { return Default::default() };
    let heights = serif_heights(font, master);
    po::medial::measured(&outline(layer, side), f64::from(font.units_per_em), &heights)
}

/// Where serifs stand: the baseline, the x-height and the cap height.
fn serif_heights(font: &Font, master: &Master) -> Vec<f64> {
    let height = |kind: &str| font.metric(master, kind).map(|m| m.pos);
    [Some(0.0), height(metric::X_HEIGHT), height(metric::CAP_HEIGHT)].into_iter().flatten().collect()
}

/// The whole outline of `layer`.
fn outline(layer: &Layer, side: LayerSide) -> Vec<po::Contour> {
    let parts = layer.parts(side);
    contours(parts, 0..parts.shapes.len()).0
}

/// The paths of `parts` that `sel` moves, all of them whole.
fn chosen_paths(p: &Params, parts: LayerParts, sel: &Selection) -> Result<BTreeSet<usize>> {
    let mut paths = whole_paths(parts, sel);
    paths.extend(sel.shapes.iter().copied().filter(|&i| parts.path(i).is_some()));
    if sel.points.iter().any(|(s, _)| !paths.contains(s)) {
        return Err(p.bad("strokes are kept in whole paths: select all of a path, or leave out `strokes`"));
    }
    Ok(paths)
}

/// The blend of job `r` with the first of the wanted masters that gives one, or why none does.
fn blended(
    font: &Font,
    r: &ResolvedTargets<'_>,
    side: LayerSide,
    shapes: &[usize],
    here: &[po::Contour],
    wanted: Option<&str>,
    scaling: &po::medial::Scaling,
) -> std::result::Result<po::medial::Kept, String> {
    if let Some(id) = wanted
        && !font.masters.iter().any(|m| m.id == id)
    {
        return Err(format!("there is no master `{id}`"));
    }
    let mut why = "there is no other master to blend with".to_string();
    // The wanted master, or any other where this layer is of the wanted one or none is wanted.
    let wanted = wanted.filter(|id| *id != r.master.id);
    for master in font.masters.iter().filter(|m| m.id != r.master.id && wanted.is_none_or(|id| id == m.id)) {
        let Some(other) = r.glyph.layer(&master.id).filter(|other| compatible(r.layer, other)) else {
            why = format!("the drawing does not match that of master {}", master.name);
            continue;
        };
        let (drawing, _) = contours(other.parts(side), shapes.iter().copied());
        let cap = font.glyph("H").and_then(|h| Some((outline(h.layer(&r.master.id)?, side), outline(h.layer(&master.id)?, side))));
        let height = cap.as_ref().filter(|(a, _)| !a.is_empty()).map(|(a, b)| (a.as_slice(), b.as_slice()));
        match po::medial::blend(here, &po::medial::Second { drawing: &drawing, height }, scaling) {
            Ok(kept) => return Ok(kept),
            Err(e) => why = e.to_string(),
        }
    }
    Err(why)
}

/// The layers the first component of the layer shows, one inside the other, each with the name of its glyph.
fn shown_first<'f>(font: &'f Font, r: &ResolvedTargets<'f>, side: LayerSide) -> Vec<(&'f str, &'f Layer)> {
    let (mut parts, mut out) = (r.parts, Vec::new());
    for _ in 0..MOST_NESTED {
        let base = parts.shapes.iter().find_map(|shape| if let Shape::Component(c) = shape { font.glyph(&c.glyph) } else { None });
        let Some((base, layer)) = base.and_then(|base| Some((base, base.layer(&r.master.id)?))) else { break };
        out.push((base.name.as_str(), layer));
        parts = layer.parts(side);
    }
    out
}

/// How far the letter leans to the side for one unit up: as its font does, unless its strokes are upright. One of
/// components alone leans as the first of them.
fn lean(font: &Font, r: &ResolvedTargets<'_>, here: &[po::Contour], side: LayerSide) -> f64 {
    let slant = shown_metrics::glyph_slant(font, r.master, Some(r.glyph), None);
    if slant == 0.0 || !here.is_empty() {
        return po::medial::leaning(here, slant);
    }
    let own = shown_first(font, r, side).into_iter().map(|(_, layer)| outline(layer, side)).find(|own| !own.is_empty());
    own.map_or(slant, |own| po::medial::leaning(&own, slant))
}

/// A leaning letter scaled so that it keeps its angle and its box gets the size asked for: with the height its top moves to
/// the side by another share than its width has, so the letter itself is scaled by a little more or less.
struct Leaning {
    /// The scale asked for.
    x: f64,
    y: f64,
    slant: f64,
    /// What is scaled plainly.
    others: Vec<BezPath>,
    /// All that is drawn, before.
    all: Vec<BezPath>,
    before: Rect,
    /// The width of the letter set upright.
    upright: f64,
}

fn box_of(drawn: &[BezPath], m: Affine) -> Option<Rect> {
    drawn.iter().map(|path| (m * path.clone()).bounding_box()).reduce(|a, b| a.union(b))
}

/// The curves of `contours`, with their nodes at `points`.
fn drawn_at(contours: &[po::Contour], points: &[Vec<Point>]) -> Vec<BezPath> {
    let moved = contours.iter().zip(points).map(|(contour, points)| {
        let mut contour = contour.clone();
        contour.nodes.iter_mut().zip(points).for_each(|(node, at)| node.point = *at);
        contour
    });
    moved.filter_map(|contour| contour.to_bez().ok()).collect()
}

impl Leaning {
    /// `None` where nothing leans or nothing is wide enough to measure.
    fn new(font: &Font, r: &ResolvedTargets<'_>, sel: &Selection, own: &[usize], (x, y): (f64, f64), slant: f64) -> Option<Self> {
        if slant == 0.0 || (x - y).abs() < 1e-9 || !(LEAST..=MOST).contains(&x) {
            return None;
        }
        let whole = whole_paths(r.parts, sel);
        let curve = |i: usize| match r.parts.shapes.get(i)? {
            Shape::Path(path) => path.to_bez().ok(),
            Shape::Component(c) => font.component_outline(c, &r.master.id).ok(),
            _ => None,
        };
        let some = |i: usize| curve(i).filter(|path| path.segments().next().is_some());
        let chosen: BTreeSet<usize> = whole.into_iter().chain(sel.shapes.iter().copied()).collect();
        let others: Vec<BezPath> = chosen.iter().filter(|i| !own.contains(i)).filter_map(|&i| some(i)).collect();
        let all: Vec<BezPath> = own.iter().filter_map(|&i| some(i)).chain(others.iter().cloned()).collect();
        let before = box_of(&all, Affine::IDENTITY)?;
        let upright = box_of(&all, Affine::new([1.0, 0.0, -slant, 1.0, 0.0, 0.0]))?.width();
        (upright > 1e-6).then_some(Self { x, y, slant, others, all, before, upright })
    }

    fn map(&self, across: f64) -> Affine {
        Affine::new([across, 0.0, (self.y - across) * self.slant, self.y, 0.0, 0.0])
    }

    /// The factor to try after `across`, which gave a box `width` wide, and `last`, the factor and width before it. With
    /// strokes that stay thick, the width changes by less than the letter does. No box is made narrower than the slant allows.
    fn next(&self, across: f64, width: f64, last: Option<(f64, f64)>) -> f64 {
        let slope = last.map(|(at, was)| (width - was) / (across - at)).filter(|slope| slope.is_finite());
        let slope = slope.map_or(self.upright, |slope| slope.clamp(0.2 * self.upright, 2.0 * self.upright));
        (across + (self.x * self.before.width() - width) / slope).clamp(LEAST, MOST)
    }

    /// The factor for the letter itself, as far as it can be told without its strokes.
    fn across(&self) -> f64 {
        let mut across = self.x;
        for _ in 0..TRIES {
            let Some(now) = box_of(&self.all, self.map(across)) else { break };
            let next = self.next(across, now.width(), None);
            if (next - across).abs() < 1e-6 {
                break;
            }
            across = next;
        }
        across
    }

    /// The box, with the nodes of `here` at `points`.
    fn result(&self, across: f64, here: &[po::Contour], points: &[Vec<Point>]) -> Option<Rect> {
        let own = box_of(&drawn_at(here, points), Affine::IDENTITY);
        union(own, box_of(&self.others, self.map(across)))
    }
}

/// Where every job of a scaling by `lin` puts the nodes of its paths. A layer of a run over `glyphs` for which no master
/// can be blended is taken out of `jobs`.
pub(super) fn plan(p: &Params, font: &Font, jobs: &mut Vec<Targets>, lin: Affine, strokes: &Strokes) -> Result<Plan> {
    let [x, b, c, y, ..] = lin.as_coeffs();
    if b != 0.0 || c != 0.0 || !(x > 0.0 && y > 0.0) {
        return Err(p.bad("strokes are kept by a scale above 0 percent, without mirroring"));
    }
    let many = p.get("glyph").is_none();
    let mut out = Plan::default();
    let mut kept_jobs = Vec::with_capacity(jobs.len());
    for t in jobs.iter() {
        let r = t.resolve(font)?;
        crate::check_unlocked(r.glyph)?;
        let sel = movable(t, r.parts, r.master)?;
        let (here, shapes) = contours(r.parts, chosen_paths(p, r.parts, &sel)?);
        let slant = lean(font, &r, &here, t.side);
        let leaning = Leaning::new(font, &r, &sel, &shapes, (x, y), slant);
        let em = f64::from(font.units_per_em);
        let heights = serif_heights(font, r.master);
        let keep = |across: f64| {
            let scaling = po::medial::Scaling { x: across, y, em, heights: heights.clone(), shares: strokes.shares, slant };
            match &strokes.blend {
                None => po::medial::keep(&here, &scaling).map_err(|e| e.to_string()),
                Some(wanted) => blended(font, &r, t.side, &shapes, &here, wanted.as_deref(), &scaling),
            }
        };
        let mut across = leaning.as_ref().map_or(x, Leaning::across);
        let mut kept = None;
        if !here.is_empty() {
            let mut now = match keep(across) {
                Ok(now) => now,
                Err(why) if many => {
                    out.skipped.push(json!({"glyph": t.glyph, "layer": r.layer.id, "reason": why}));
                    continue;
                }
                Err(why) => return Err(p.bad(why)),
            };
            // The strokes that stay thick can be what the box ends at.
            if let Some(l) = &leaning {
                let asked = x * l.before.width();
                let mut last: Option<(f64, f64)> = None;
                let mut best = f64::INFINITY;
                let (mut at, mut tried) = (across, now.clone());
                for _ in 0..CORRECTIONS {
                    let Some(width) = l.result(at, &here, &tried.points).map(|b| b.width()) else { break };
                    if (width - asked).abs() < best {
                        best = (width - asked).abs();
                        (across, now) = (at, tried);
                    }
                    let next = l.next(at, width, last);
                    last = Some((at, width));
                    if best < 0.25 || next == at {
                        break;
                    }
                    let Ok(kept) = keep(next) else { break };
                    (at, tried) = (next, kept);
                }
            }
            kept = Some(now);
        }
        let mut scale = Affine::new([across, 0.0, (y - across) * slant, y, 0.0, 0.0]);
        if let Some(l) = &leaning {
            let points = kept.as_ref().map_or(&[][..], |kept| kept.points.as_slice());
            if let Some(now) = l.result(across, &here, points) {
                scale = Affine::translate((x * l.before.x0 - now.x0, 0.0)) * scale;
            }
        }
        out.scales.push(scale);
        out.middles.push(selection_box(font, r.master, r.parts, &sel).map_or(Point::ZERO, |b| b.center()));
        let mut places = Places::new();
        if let Some(kept) = kept {
            if kept.share < 1.0 {
                out.thinned.push(json!({"glyph": t.glyph, "layer": r.layer.id, "share": (kept.share * 100.0).round() / 100.0}));
            }
            places.extend(kept.points.iter().zip(&shapes).flat_map(|(points, &s)| points.iter().enumerate().map(move |(n, &at)| (s, n, at))));
        }
        out.places.push(places);
        kept_jobs.push(t.clone());
    }
    follow_first(font, &kept_jobs, &mut out)?;
    *jobs = kept_jobs;
    Ok(out)
}

/// A letter of components alone goes as the letter it shows first, where that one is scaled as well: `é` as `e`.
fn follow_first(font: &Font, jobs: &[Targets], out: &mut Plan) -> Result<()> {
    if jobs.len() < 2 {
        return Ok(());
    }
    let mut own: HashMap<(&str, String), Affine> = HashMap::new();
    for ((t, places), scale) in jobs.iter().zip(&out.places).zip(&out.scales) {
        if !places.is_empty() && t.side == LayerSide::Foreground {
            own.insert((t.glyph.as_str(), t.layer_id(font)?), *scale);
        }
    }
    for ((t, places), scale) in jobs.iter().zip(&out.places).zip(&mut out.scales) {
        if places.is_empty() {
            let shown = shown_first(font, &t.resolve(font)?, t.side);
            if let Some(first) = shown.into_iter().find_map(|(glyph, layer)| own.get(&(glyph, layer.id.clone()))) {
                *scale = *first;
            }
        }
    }
    Ok(())
}
