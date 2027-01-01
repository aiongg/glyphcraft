//! Scaled components drawn as outlines whose strokes follow only a share of the scale (`20.2.4`, *Scale Strokes*).
//!
//! A component that states a share under 100 % ([`Component::stated_scale_strokes`]) is drawn along the medial axis
//! ([`glyphcraft_medial`]): no node is added, removed or reordered. One that states none is scaled as a whole.
//! Nested components are drawn once, with the whole scale.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use glyphcraft_geom::{Affine, Point};
use glyphcraft_medial::{self as medial, Contour, Node as OutlineNode, NodeKind as OutlineKind};

use crate::stroke_scale::{pen_of, same_scale};
use crate::{Component, Font, NodeKind, Path, Shape, metric};

/// Drawings remembered in each of the two halves of the cache.
const CACHED: usize = 2048;

impl Component {
    /// What the pen of the outlines of the base glyph is transformed by; an unstated share scales them as a whole.
    pub(crate) fn outline_pen(&self) -> Affine {
        pen_of(self.affine(), self.stated_scale_strokes().unwrap_or(100.0))
    }

    /// Whether the outlines of the base glyph are drawn otherwise than by placing them.
    pub fn keeps_outlines(&self) -> bool {
        !same_scale(self.outline_pen(), self.affine())
    }
}

/// Whether `path` is an outline of its own: closed and without a stroke.
pub(crate) fn is_outline(path: &Path) -> bool {
    path.closed && path.info.attrs.stroke_width.as_ref().is_none_or(|w| w.number().is_some_and(|w| w <= 0.0))
}

/// A scaled drawing: where each node is, and the part of the asked thickness it got.
type Drawn = Arc<(Vec<Vec<Point>>, f64)>;

#[derive(Default)]
struct Cache {
    now: HashMap<Vec<u64>, Drawn>,
    before: HashMap<Vec<u64>, Drawn>,
}

static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Mutex::default);

/// [`medial::keep`], worked out once for each drawing, scale and share.
fn keep(contours: &[Contour], scaling: &medial::Scaling) -> Option<Drawn> {
    let shares = scaling.shares;
    let mut key: Vec<u64> = [scaling.x, scaling.y, scaling.em, shares.upright, shares.level].map(f64::to_bits).to_vec();
    key.push(scaling.heights.len() as u64);
    key.extend(scaling.heights.iter().map(|v| v.to_bits()));
    for c in contours {
        key.push(c.nodes.len() as u64);
        for n in &c.nodes {
            key.extend([n.point.x.to_bits(), n.point.y.to_bits(), n.kind as u64]);
        }
    }
    {
        let cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(found) = cache.now.get(&key).or_else(|| cache.before.get(&key)) {
            return Some(found.clone());
        }
    }
    let kept = medial::keep(contours, scaling).ok()?;
    let drawn = Arc::new((kept.points, kept.share));
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    if cache.now.len() >= CACHED {
        cache.before = std::mem::take(&mut cache.now);
    }
    cache.now.insert(key, drawn.clone());
    Some(drawn)
}

fn contour(path: &Path) -> Contour {
    let nodes = path.nodes.iter().map(|n| OutlineNode {
        point: n.point(),
        kind: match n.kind {
            NodeKind::Line => OutlineKind::Line,
            NodeKind::Curve => OutlineKind::Curve,
            NodeKind::QCurve => OutlineKind::QCurve,
            NodeKind::OffCurve => OutlineKind::OffCurve,
        },
    });
    Contour { closed: true, nodes: nodes.collect() }
}

/// The shapes of one layer of a base glyph with the nodes of its outlines moved so that placing them with `affine` gives
/// strokes drawn with `pen`, and the part of the asked thickness they got. `None` where plain placing does that, or
/// where the strokes cannot be kept.
pub(crate) fn kept_shapes(font: &Font, master: &str, shapes: &[Shape], affine: Affine, pen: Affine) -> Option<(Vec<Shape>, f64)> {
    if same_scale(pen, affine) {
        return None;
    }
    let mut at = Vec::new();
    let mut contours = Vec::new();
    for (i, shape) in shapes.iter().enumerate() {
        let Shape::Path(path) = shape else { continue };
        if !is_outline(path) {
            continue;
        }
        let outline = contour(&path.resolved());
        // A path that makes no outline is scaled only.
        if path.to_bez().is_ok() {
            contours.push(outline);
            at.push(i);
        }
    }
    if contours.is_empty() {
        return None;
    }
    let found = font.master(master).ok()?;
    // The letters of an italic are taken upright, and slanted before the transform.
    let lean = medial::leaning(&contours, crate::shown_metrics::glyph_slant(font, found, None, None));
    let slant = Affine::new([1.0, 0.0, lean, 1.0, 0.0, 0.0]);
    for node in contours.iter_mut().flat_map(|c| &mut c.nodes) {
        node.point = slant.inverse() * node.point;
    }
    // What is left as a turn, mirroring or slant after a scale along the axes.
    let [a, b, c, d, ..] = (affine * slant).as_coeffs();
    let across = a.hypot(b);
    let up = (a * d - b * c).abs() / across;
    if !(across.is_finite() && up.is_finite() && across > 0.0 && up > 0.0) {
        return None;
    }
    let turn = Affine::new([a / across, b / across, c / up, d / up, 0.0, 0.0]);
    let [pa, pb, pc, pd, ..] = pen.as_coeffs();
    let [qa, _, _, qd, ..] = (turn.inverse() * Affine::new([pa, pb, pc, pd, 0.0, 0.0]) * slant).as_coeffs();
    let height = |kind: &str| font.metric(found, kind).map(|m| m.pos);
    let scaling = medial::Scaling {
        x: across,
        y: up,
        em: f64::from(font.units_per_em),
        heights: [Some(0.0), height(metric::X_HEIGHT), height(metric::CAP_HEIGHT)].into_iter().flatten().collect(),
        shares: medial::Shares { upright: qa.abs(), level: qd.abs(), serif_length: qa.abs(), serif_thickness: qd.abs() },
        slant: 0.0,
        stem: None,
    };
    let drawn = keep(&contours, &scaling)?;
    // Placing with `affine` takes these back to `turn` of the drawn places.
    let back = slant * Affine::scale_non_uniform(1.0 / across, 1.0 / up);
    let mut out = shapes.to_vec();
    for (points, &i) in drawn.0.iter().zip(&at) {
        let Some(Shape::Path(path)) = out.get_mut(i) else { continue };
        let mut moved = path.resolved().into_owned();
        for (node, point) in moved.nodes.iter_mut().zip(points) {
            let place = back * *point;
            (node.x, node.y) = (place.x, place.y);
        }
        *path = moved;
    }
    Some((out, drawn.1))
}

/// Whether `c` draws outlines otherwise than by placing them.
pub fn is_kept(font: &Font, c: &Component) -> bool {
    c.keeps_outlines() && crate::stroke_scale::has_outlines(font, &c.glyph)
}

/// The share of its scale the strokes of `c` took on a layer of `master`, where its drawing would cross itself with the
/// share it states; `None` where they got that one.
pub fn share_got(font: &Font, c: &Component, master: &str) -> Option<f64> {
    if !is_kept(font, c) {
        return None;
    }
    let base = font.glyph(&c.glyph)?;
    let layer = c.pinned_layer(base).or_else(|| base.layer(master))?;
    let (_, part) = kept_shapes(font, &layer.master, &layer.shapes, c.affine(), c.outline_pen())?;
    if part >= 1.0 {
        return None;
    }
    let stated = c.stated_scale_strokes()?;
    let [a, b, cc, d, ..] = c.affine().as_coeffs();
    let scales = [a.hypot(b), cc.hypot(d)];
    // The direction that is scaled down the most, which gave up the most.
    let scale = scales.into_iter().fold(f64::INFINITY, f64::min);
    if scale >= 1.0 {
        return None;
    }
    let asked = 1.0 - stated / 100.0 + stated / 100.0 * scale;
    let got = (asked * part).max(scale);
    Some(((1.0 - got) / (1.0 - scale) * 100.0).clamp(0.0, 100.0))
}
