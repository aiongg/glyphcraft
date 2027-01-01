//! `transform.scale` with `strokes`: where the nodes of the paths go so that the strokes keep their thickness
//! ([`po::medial`]). All places are found from the font as it is, before any layer changes.

use glyphcraft_engine_base::cmd::match_masters::compatible;
use glyphcraft_engine_base::stem_width;
use glyphcraft_geom::{BezPath, Shape as _};
use glyphcraft_model::shown_metrics;

use super::*;

/// How deep components are followed to the letter they draw.
const MOST_NESTED: usize = 16;

/// How the strokes are kept.
pub(super) struct Strokes {
    /// The other master to blend with; `None` along the medial axis.
    blend: Option<Option<String>>,
    shares: po::medial::Shares,
}

/// Most layers [`Originals`] holds; beyond them it begins anew.
const MOST_ORIGINALS: usize = 20_000;

/// The layers a blend with another master changed, as they were before and as that left them, by document, glyph and layer.
/// A later blend with that master takes the drawing from before: two masters made smaller one after the other come out as
/// if both had been blended at once.
#[derive(Default)]
pub(super) struct Originals(HashMap<(u64, String, String), (Layer, Layer)>);

impl Originals {
    /// `layer` as it was before it was blended, where it still is as that left it.
    fn of<'a>(&'a self, doc: u64, glyph: &str, layer: &'a Layer) -> &'a Layer {
        match self.0.get(&(doc, glyph.to_owned(), layer.id.clone())) {
            Some((before, after)) if after == layer => before,
            _ => layer,
        }
    }

    /// Takes note that a blend made `after` of `before`.
    pub(super) fn note(&mut self, doc: u64, glyph: &str, before: Layer, after: Layer) {
        if before == after {
            return;
        }
        let before = self.of(doc, glyph, &before).clone();
        if self.0.len() >= MOST_ORIGINALS {
            self.0.clear();
        }
        self.0.insert((doc, glyph.to_owned(), after.id.clone()), (before, after));
    }
}

/// Where one job puts nodes, as if scaled about (0, 0): (shape, node, place).
pub(super) type Places = Vec<(usize, usize, Point)>;

#[derive(Default)]
pub(super) struct Plan {
    /// By job.
    pub places: Vec<Places>,
    /// By job: the scale of everything else, about (0, 0). An italic keeps its angle: its upright form is scaled, and slanted
    /// again.
    pub scales: Vec<Affine>,
    /// By job: the sides of an italic.
    pub sides: Vec<Option<Sides>>,
    /// By job: how much farther out than scaled the left and the right side of a whole layer are, in a run that changes the
    /// advance widths as well: those of a sans I or a period, whose stroke is all its width.
    pub wider: Vec<(f64, f64)>,
    /// By job: the middle of what it draws, before.
    pub middles: Vec<Point>,
    /// `{glyph, layer, share}` of each layer whose strokes changed less than asked, or it would bend or cross itself.
    pub thinned: Vec<Value>,
    /// `{glyph, reason}` of each layer of a run over `glyphs` that was left alone.
    pub skipped: Vec<Value>,
    /// `{glyph, reason}` of each layer that took its height and kept its width, which the blend can't give.
    pub narrow: Vec<Value>,
}

/// Where the box of an italic begins and ends, before and after its scale about (0, 0).
#[derive(Clone, Copy)]
pub(super) struct Sides {
    before: (f64, f64),
    after: (f64, f64),
}

impl Sides {
    /// Where the place `x` in the box before comes to lie: at the same part of the width.
    pub(super) fn place(&self, x: f64) -> f64 {
        let width = self.before.1 - self.before.0;
        let part = if width > 1e-6 { (x - self.before.0) / width } else { 0.5 };
        self.after.0 + part * (self.after.1 - self.after.0)
    }
}

impl Strokes {
    /// Whether the strokes are taken from another master.
    pub(super) fn blends(&self) -> bool {
        self.blend.is_some()
    }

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
    (originals, doc, glyph): (&Originals, u64, &str),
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
        let original = r.glyph.layer(&master.id).map(|other| originals.of(doc, glyph, other));
        let Some(other) = original.filter(|other| compatible(r.layer, other)) else {
            why = format!("the drawing does not match that of master {}", master.name);
            continue;
        };
        let (drawing, _) = contours(other.parts(side), shapes.iter().copied());
        let cap = font.glyph("H").and_then(|h| {
            let of = |id: &str| Some(outline(originals.of(doc, "H", h.layer(id)?), side));
            Some((of(&r.master.id)?, of(&master.id)?))
        });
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

/// The sides of the letter before and after the scale `m`, which puts the nodes of its paths `own`, `here`, at `points`.
fn sides(
    font: &Font,
    r: &ResolvedTargets<'_>,
    sel: &Selection,
    (own, here, points): (&[usize], &[po::Contour], &[Vec<Point>]),
    m: Affine,
) -> Option<Sides> {
    let chosen: BTreeSet<usize> = whole_paths(r.parts, sel).into_iter().chain(sel.shapes.iter().copied()).collect();
    let curve = |i: usize| match r.parts.shapes.get(i)? {
        Shape::Path(path) => path.to_bez().ok(),
        Shape::Component(c) => font.component_outline(c, &r.master.id).ok(),
        _ => None,
    };
    let some = |i: usize| curve(i).filter(|path| path.segments().next().is_some());
    let others: Vec<BezPath> = chosen.iter().filter(|i| !own.contains(i)).filter_map(|&i| some(i)).collect();
    let drawn: Vec<BezPath> = own.iter().filter_map(|&i| some(i)).collect();
    let before = union(box_of(&drawn, Affine::IDENTITY), box_of(&others, Affine::IDENTITY))?;
    let after = union(box_of(&drawn_at(here, points), Affine::IDENTITY), box_of(&others, m))?;
    Some(Sides { before: (before.x0, before.x1), after: (after.x0, after.x1) })
}

/// Where every job of a scaling by `lin` puts the nodes of its paths. A layer of a run over `glyphs` for which no master
/// can be blended is taken out of `jobs`.
pub(super) fn plan(
    p: &Params,
    font: &Font,
    jobs: &mut Vec<Targets>,
    lin: Affine,
    strokes: &Strokes,
    (originals, doc): (&Originals, u64),
) -> Result<Plan> {
    let [x, b, c, y, ..] = lin.as_coeffs();
    if b != 0.0 || c != 0.0 || !(x > 0.0 && y > 0.0) {
        return Err(p.bad("strokes are kept by a scale above 0 percent, without mirroring"));
    }
    let many = p.get("glyph").is_none();
    let widths = p.bool_or("width", false)?;
    let step = grid(font);
    let mut out = Plan::default();
    let mut kept_jobs = Vec::with_capacity(jobs.len());
    let mut stems: HashMap<&str, Option<f64>> = HashMap::new();
    for t in jobs.iter() {
        let r = t.resolve(font)?;
        crate::check_unlocked(r.glyph)?;
        let sel = movable(t, r.parts, r.master)?;
        let (here, shapes) = contours(r.parts, chosen_paths(p, r.parts, &sel)?);
        let slant = lean(font, &r, &here, t.side);
        let em = f64::from(font.units_per_em);
        let heights = serif_heights(font, r.master);
        let mut kept = None;
        let mut x = x;
        if !here.is_empty() {
            let stem = *stems.entry(r.master.id.as_str()).or_insert_with(|| stem_width::of_master(font, r.master));
            let scaling = po::medial::Scaling { x, y, em, heights, shares: strokes.shares, slant, stem };
            let made = match &strokes.blend {
                None => po::medial::keep(&here, &scaling).map_err(|e| e.to_string()),
                Some(wanted) => {
                    let blend = |scaling: &po::medial::Scaling| {
                        blended(font, &r, t.side, &shapes, &here, wanted.as_deref(), scaling, (originals, doc, &t.glyph))
                    };
                    blend(&scaling).or_else(|why| {
                        // A width the two drawings can't give does not take the height with it.
                        if x == 1.0 || y == 1.0 {
                            return Err(why);
                        }
                        let kept = blend(&po::medial::Scaling { x: 1.0, ..scaling.clone() }).map_err(|_| why.clone())?;
                        out.narrow.push(json!({"glyph": t.glyph, "layer": r.layer.id, "reason": why}));
                        x = 1.0;
                        Ok(kept)
                    })
                }
            };
            match made {
                Ok(made) => kept = Some(made),
                Err(why) if many => {
                    out.skipped.push(json!({"glyph": t.glyph, "layer": r.layer.id, "reason": why}));
                    continue;
                }
                Err(why) => return Err(p.bad(why)),
            }
        }
        let scale = Affine::new([x, 0.0, (y - x) * slant, y, 0.0, 0.0]);
        let points = kept.as_ref().map_or(&[][..], |kept| kept.points.as_slice());
        out.sides.push(if slant == 0.0 { None } else { sides(font, &r, &sel, (&shapes, &here, points), scale) });
        out.scales.push(scale);
        // A mark without a width of its own stays over its place.
        let whole = widths && !t.has_lists() && t.side == LayerSide::Foreground && r.layer.width > 0.0;
        let (left, right) = kept.as_ref().filter(|_| whole).map_or((0.0, 0.0), |kept| kept.wider);
        out.wider.push((round_to_grid(left, step), round_to_grid(right, step)));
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
    type Own = (Affine, Option<Sides>, (f64, f64));
    let mut own: HashMap<(&str, String), Own> = HashMap::new();
    let as_scaled = out.scales.iter().zip(&out.sides).zip(&out.wider);
    for ((t, places), ((scale, sides), wider)) in jobs.iter().zip(&out.places).zip(as_scaled) {
        if !places.is_empty() && t.side == LayerSide::Foreground {
            own.insert((t.glyph.as_str(), t.layer_id(font)?), (*scale, *sides, *wider));
        }
    }
    let as_scaled = out.scales.iter_mut().zip(&mut out.sides).zip(&mut out.wider);
    for ((t, places), ((scale, sides), wider)) in jobs.iter().zip(&out.places).zip(as_scaled) {
        if places.is_empty() {
            let r = t.resolve(font)?;
            let shown = shown_first(font, &r, t.side);
            if let Some(first) = shown.into_iter().find_map(|(glyph, layer)| own.get(&(glyph, layer.id.clone()))) {
                (*scale, *sides) = (first.0, first.1);
                if !t.has_lists() && t.side == LayerSide::Foreground && r.layer.width > 0.0 {
                    *wider = first.2;
                }
            }
        }
    }
    Ok(())
}
