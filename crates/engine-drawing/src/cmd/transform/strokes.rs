//! `transform.scale` with `strokes`: where the nodes of the paths go so that the strokes keep their thickness
//! ([`po::medial`]). All places are found from the font as it is, before any layer changes.

use glyphcraft_engine_base::cmd::match_masters::compatible;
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

/// Where one job puts nodes, as if scaled about (0, 0): (shape, node, place).
pub(super) type Places = Vec<(usize, usize, Point)>;

#[derive(Default)]
pub(super) struct Plan {
    /// By job.
    pub places: Vec<Places>,
    /// By job: the scale of everything else. An italic keeps its angle.
    pub scales: Vec<Affine>,
    /// `{glyph, layer, share}` of each layer whose strokes are thinner than asked, or it would cross itself.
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

/// How far the letter leans to the side for one unit up: as its font does, unless its strokes are upright. One of
/// components alone leans as the first of them.
fn lean(font: &Font, r: &ResolvedTargets<'_>, here: &[po::Contour], side: LayerSide) -> f64 {
    let slant = shown_metrics::glyph_slant(font, r.master, Some(r.glyph), None);
    if slant == 0.0 || !here.is_empty() {
        return po::medial::leaning(here, slant);
    }
    let mut parts = r.parts;
    for _ in 0..MOST_NESTED {
        let base = parts.shapes.iter().find_map(|shape| if let Shape::Component(c) = shape { font.glyph(&c.glyph) } else { None });
        let Some(layer) = base.and_then(|base| base.layer(&r.master.id)) else { break };
        let own = outline(layer, side);
        if !own.is_empty() {
            return po::medial::leaning(&own, slant);
        }
        parts = layer.parts(side);
    }
    slant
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
        out.scales.push(Affine::new([x, 0.0, (y - x) * slant, y, 0.0, 0.0]));
        if here.is_empty() {
            out.places.push(Vec::new());
            kept_jobs.push(t.clone());
            continue;
        }
        let em = f64::from(font.units_per_em);
        let scaling = po::medial::Scaling { x, y, em, heights: serif_heights(font, r.master), shares: strokes.shares, slant };
        let kept = match &strokes.blend {
            None => po::medial::keep(&here, &scaling).map_err(|e| e.to_string()),
            Some(wanted) => blended(font, &r, t.side, &shapes, &here, wanted.as_deref(), &scaling),
        };
        let kept = match kept {
            Ok(kept) => kept,
            Err(why) if many => {
                out.scales.pop();
                out.skipped.push(json!({"glyph": t.glyph, "layer": r.layer.id, "reason": why}));
                continue;
            }
            Err(why) => return Err(p.bad(why)),
        };
        if kept.share < 1.0 {
            out.thinned.push(json!({"glyph": t.glyph, "layer": r.layer.id, "share": (kept.share * 100.0).round() / 100.0}));
        }
        let nodes = kept.points.iter().zip(&shapes).flat_map(|(points, &s)| points.iter().enumerate().map(move |(n, &at)| (s, n, at)));
        out.places.push(nodes.collect());
        kept_jobs.push(t.clone());
    }
    *jobs = kept_jobs;
    Ok(out)
}
