//! 1.2.10 How tight the curves of the open letter are: fine strokes away from the inside of each curve, the longer the tighter
//! it is, their ends joined by a line. A step or a dent in that line is an uneven join.

use egui::{Painter, Pos2, Shape, Stroke, pos2};
use glyphcraft_geom::curvature::curvature;
use glyphcraft_geom::curvature::tangent;
use glyphcraft_geom::{Piece, segments};
use glyphcraft_kit::engine::model;

use crate::open::Open;

/// The spaces between the strokes on one curve.
const SPACES: u32 = 28;
/// The steps of the line that joins the ends, from one stroke to the next: at a tight bend the ends lie far apart.
const STEPS: u32 = 5;
/// How long a stroke is on the screen, in points, where the radius of the curve is one em: the same at every zoom at which the
/// em is `FULL` points or larger, and shorter in a smaller letter, which the strokes would cover otherwise.
const LENGTH: f64 = 3.4;
const FULL: f64 = 300.0;
/// The longest stroke: the curvature at the tip of a cusp has no limit.
const LONGEST: f64 = 160.0;
/// The most curves that get strokes in one letter.
const MOST: usize = 4_000;
const FINE: f32 = 0.7;
const JOINED: f32 = 1.1;

pub(crate) fn paint(painter: &Painter, open: &Open<'_>) {
    let ink = open.page.look.hold;
    let (fine, joined) = (Stroke::new(FINE, ink.gamma_multiply(0.55)), Stroke::new(JOINED, ink));
    let seen = painter.clip_rect().expand(LONGEST as f32);
    let em = f64::from(open.doc.font.units_per_em);
    let length = LENGTH * em * (em * open.scale / FULL).min(1.0).sqrt();
    let paths = open.layer.shapes.iter().filter_map(|shape| match shape {
        model::Shape::Path(path) => Some(segments(&path.resolved().node_points(), path.closed)),
        _ => None,
    });
    let curves = paths.flatten().flat_map(|segment| segment.pieces).filter(|piece| !matches!(piece, Piece::Line(_)));
    let mut shapes = Vec::new();
    for piece in curves.take(MOST) {
        let strokes = |many: u32| (0..=many).filter_map(move |at| stroke(open, &piece, f64::from(at) / f64::from(many), length));
        let line = strokes(SPACES * STEPS).map(|[_, tip]| tip);
        let strokes: Vec<[Pos2; 2]> = strokes(SPACES).collect();
        if !strokes.iter().any(|[on, tip]| seen.contains(*on) || seen.contains(*tip)) {
            continue;
        }
        shapes.extend(strokes.iter().map(|ends| Shape::line_segment(*ends, fine)));
        shapes.push(Shape::line(line.collect(), joined));
    }
    painter.extend(shapes);
}

/// The stroke at `t`: on the curve, and its end. `None` where the curve stands still, as at a handle that lies on its node.
fn stroke(open: &Open<'_>, piece: &Piece, t: f64, length: f64) -> Option<[Pos2; 2]> {
    let (bend, along) = (curvature(piece, t)?, tangent(piece, t)?);
    let on = piece.eval(t);
    let on = open.at(on.x, on.y);
    let long = (bend * length).clamp(-LONGEST, LONGEST);
    // To the right of the way the curve runs when it bends to the left; the screen counts downwards.
    let tip = pos2(on.x + (along.y * long) as f32, on.y + (along.x * long) as f32);
    (on.is_finite() && tip.is_finite()).then_some([on, tip])
}
