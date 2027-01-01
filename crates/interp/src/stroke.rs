//! Stroke values between masters: the second half of [`crate::instance`]'s layer combination
//! (row `stroke.interpolates`, `docs/spec/03a-edit-view-drawing.md` § 17).
//!
//! The width, height and position of matching paths, their nodes' own widths and their width points
//! interpolate.
//! The angle of the nib goes the short way round, since a nib looks the same after a half turn.
//! Joins, caps, fill, the tip of the nib and masks are choices, not numbers, and stay the heaviest master's.

use glyphcraft_geom::Affine;
use glyphcraft_model::nib::{self, Nib, Tip};
use glyphcraft_model::node_width::{self, MAX_ANGLE, MAX_NODE_WIDTH, MAX_RATE, MIN_RATE, Pen};
use glyphcraft_model::stroke_scale::{path_pen, set_path_pen};
use glyphcraft_model::width_points::{self, WidthPoint};
use glyphcraft_model::{Dimension, Family, Layer, Node, Path, Shape, ShapeAttrs};

/// The largest factor between a stroke's width and height the outline builder accepts
/// (`glyphcraft_pathops::MAX_PEN_RATIO`, a layer above this crate).
const MAX_PEN_RATIO: f64 = 100.0;

/// What an instance's report says about one glyph's strokes and anchors.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Issues {
    /// The masters disagree on having a stroke, on a join, cap, fill or mask, or on the number of
    /// width points on a segment.
    pub differ: bool,
    /// A width, height or position is an expression that is not a number.
    pub expression: bool,
    /// Extrapolation took a stroke's width to nothing.
    pub vanished: bool,
    /// A master has two anchors of one name.
    pub doubled_anchors: bool,
}

/// One master's path with the master's horizontal and vertical weight.
type Source<'l> = (&'l Path, f64, f64);

/// A stored size or position: `Ok(None)` when absent, `Err` for an expression that is not a
/// finite number. Numbers beyond the widest stroke are cut to it, so that no sum overflows.
fn value(d: &Option<Dimension>) -> Result<Option<f64>, ()> {
    let Some(d) = d else { return Ok(None) };
    d.number().map(|n| Some(n.clamp(-MAX_NODE_WIDTH, MAX_NODE_WIDTH))).ok_or(())
}

/// Rounds away the noise of a weighted sum (20 · 0.7 + 80 · 0.3 is not exactly 38).
fn snap(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

/// Joins, caps, the forced cap axis and fill: what a stroke looks like apart from its numbers.
fn style(a: &ShapeAttrs) -> (u8, u8, u8, Option<&str>, bool) {
    let axis = a.extra.get(Family::Native, "lineCapAxis").and_then(|v| v.as_str());
    (a.line_join.unwrap_or(0), a.line_cap_start.unwrap_or(0), a.line_cap_end.unwrap_or(0), axis, a.fill)
}

fn mask(shape: &Shape) -> (Option<u8>, Option<&str>) {
    let attrs = match shape {
        Shape::Path(p) => &p.info.attrs,
        Shape::Component(c) => &c.info.attrs,
        Shape::Image(_) | Shape::Raw(_) => return (None, None),
    };
    (attrs.mask, attrs.extra.get(Family::Native, "maskMode").and_then(|v| v.as_str()))
}

/// Writes the interpolated stroke values into `out`, a copy of the heaviest of `layers`, whose
/// shapes correspond. `wx` and `wy` are the layers' weights: x for widths, positions and node
/// widths, y for heights.
///
/// A master without a stroke on a path counts as width 0 there, and takes the position of the
/// heaviest stroked master. A height a master leaves out is its width. A node without its own
/// widths has its path's. A master without width points on a segment has the widths of its stroke
/// at the others' points; where two have different numbers of points, `out` keeps its own. A value
/// that is an expression keeps what `out` has.
pub(crate) fn blend(layers: &[&Layer], wx: &[f64], wy: &[f64], out: &mut Layer, issues: &mut Issues) {
    let active: Vec<(&Layer, f64, f64)> =
        layers.iter().zip(wx).zip(wy).map(|((l, &x), &y)| (*l, x, y)).filter(|(_, x, y)| *x != 0.0 || *y != 0.0).collect();
    for (i, shape) in out.shapes.iter_mut().enumerate() {
        let mut masks = active.iter().filter_map(|(l, ..)| l.shapes.get(i).map(mask));
        if let Some(first) = masks.next() {
            issues.differ |= masks.any(|m| m != first);
        }
        let Shape::Path(path) = shape else { continue };
        let sources: Vec<Source<'_>> = active
            .iter()
            .filter_map(|&(l, x, y)| match l.shapes.get(i) {
                Some(Shape::Path(p)) => Some((p, x, y)),
                _ => None,
            })
            .collect();
        blend_path(&sources, path, issues);
    }
}

fn blend_path(sources: &[Source<'_>], out: &mut Path, issues: &mut Issues) {
    let widths: Vec<Result<Option<f64>, ()>> = sources.iter().map(|(p, ..)| value(&p.info.attrs.stroke_width)).collect();
    // An expression counts as a stroke: it may well be one.
    let stroked: Vec<bool> = widths.iter().map(|w| !matches!(w, Ok(n) if n.is_none_or(|n| n <= 0.0))).collect();
    // The heaviest stroked master: without one the path has no stroke to interpolate.
    let Some((lead, ..)) = sources.iter().zip(&stroked).filter(|(_, s)| **s).map(|(s, _)| *s).max_by(|a, b| a.1.total_cmp(&b.1)) else { return };
    issues.differ |= stroked.iter().any(|s| !s);
    let lead_style = style(&lead.info.attrs);
    issues.differ |= sources.iter().zip(&stroked).any(|((p, ..), s)| *s && style(&p.info.attrs) != lead_style);
    blend_nib(sources, &stroked, lead, out, issues);

    // Position: unstroked masters take the lead's, so they do not pull it towards the centre.
    let lead_position = value(&lead.info.attrs.stroke_pos).map(|p| p.unwrap_or(0.0));
    let positions: Result<Vec<f64>, ()> = sources
        .iter()
        .zip(&stroked)
        .map(|((p, ..), s)| if *s { value(&p.info.attrs.stroke_pos).map(|p| p.unwrap_or(0.0)) } else { lead_position })
        .collect();
    let stated = |of: fn(&ShapeAttrs) -> &Option<Dimension>| sources.iter().zip(&stroked).any(|((p, ..), s)| *s && of(&p.info.attrs).is_some());
    match &positions {
        Ok(positions) => {
            let sum: f64 = sources.iter().zip(positions).map(|((_, x, _), p)| x * p).sum();
            out.info.attrs.stroke_pos = stated(|a| &a.stroke_pos).then(|| Dimension::Number(snap(sum).clamp(-1.0, 1.0)));
        }
        Err(()) => issues.expression = true,
    }

    let Ok(widths) = widths.into_iter().collect::<Result<Vec<_>, ()>>() else {
        issues.expression = true;
        return;
    };
    let widths: Vec<f64> = widths.into_iter().zip(&stroked).map(|(w, s)| if *s { w.unwrap_or(0.0) } else { 0.0 }).collect();
    let sum: f64 = sources.iter().zip(&widths).map(|((_, x, _), w)| x * w).sum();
    let width = snap(sum).clamp(0.0, MAX_NODE_WIDTH);
    issues.vanished |= width == 0.0;
    out.info.attrs.stroke_width = Some(Dimension::Number(width));

    // The pens of strokes that components placed ([`glyphcraft_model::stroke_scale`]).
    let pens: Vec<_> = sources.iter().zip(&stroked).map(|((p, ..), s)| path_pen(if *s { &p.info.attrs } else { &lead.info.attrs })).collect();
    if pens.iter().any(Option::is_some) {
        let mut sum = [0.0; 6];
        for ((_, x, _), pen) in sources.iter().zip(&pens) {
            for (sum, v) in sum.iter_mut().zip(pen.unwrap_or(Affine::IDENTITY).as_coeffs()) {
                *sum += x * v;
            }
        }
        set_path_pen(&mut out.info.attrs, Some(Affine::new(sum)));
    }

    let heights: Result<Vec<f64>, ()> = sources
        .iter()
        .zip(&widths)
        .zip(&stroked)
        .map(|(((p, ..), w), s)| if *s { value(&p.info.attrs.stroke_height).map(|h| h.unwrap_or(*w)) } else { Ok(0.0) })
        .collect();
    match heights {
        Ok(heights) => {
            let sum: f64 = sources.iter().zip(&heights).map(|((_, _, y), h)| y * h).sum();
            // Within what the outline builder accepts; only extrapolation can leave it.
            let height = snap(sum).clamp(width / MAX_PEN_RATIO, (width * MAX_PEN_RATIO).min(MAX_NODE_WIDTH));
            // Written when a master states one, or when the two directions' weights differ.
            let written = width > 0.0 && (stated(|a| &a.stroke_height) || height != width);
            out.info.attrs.stroke_height = written.then_some(Dimension::Number(height));
        }
        Err(()) => issues.expression = true,
    }

    let Ok(positions) = positions else { return };
    // Each master's nodes from its start node on, as the nodes of the paths correspond.
    let nodes: Vec<Vec<&Node>> = sources.iter().map(|(p, ..)| p.from_start().collect()).collect();
    for (j, node) in out.from_start_mut().enumerate() {
        if !node.on_curve() {
            continue;
        }
        let own = nodes.iter().zip(&stroked).any(|(of, s)| *s && of.get(j).copied().and_then(node_width::get).is_some());
        let sides = own.then(|| {
            let mut sum = [0.0; 2];
            for ((((_, x, _), of), (w, position)), s) in sources.iter().zip(&nodes).zip(widths.iter().zip(&positions)).zip(&stroked) {
                let Some(n) = of.get(j).copied().filter(|_| *s) else { continue };
                let [l, r] = node_width::resolved(n, *w, *position);
                sum = [sum[0] + x * l, sum[1] + x * r];
            }
            sum.map(|v| snap(v).clamp(0.0, MAX_NODE_WIDTH))
        });
        // Clamped finite sides are always accepted.
        if node_width::set(node, sides).is_err() {
            issues.expression = true;
        }
        if nodes.iter().zip(&stroked).any(|(of, s)| *s && of.get(j).copied().and_then(node_width::pen).is_some()) {
            let mut sum = Pen { angle: 0.0, rates: [0.0; 2] };
            for ((_, x, _), of) in sources.iter().zip(&nodes) {
                sum = add_pen(sum, *x, of.get(j).copied().and_then(node_width::pen).unwrap_or_default());
            }
            // Clamped values are always accepted.
            let _ = node_width::set_pen(node, kept_pen(sum));
        }
    }
    issues.differ |= !blend_points(sources, out);
}

/// Writes the nib's angle and tip into `out`. A master that draws an even line, or an oval nib as wide as it is thick, has no
/// angle to blend: it takes that of the heaviest master that has one.
fn blend_nib(sources: &[Source<'_>], stroked: &[bool], lead: &Path, out: &mut Path, issues: &mut Issues) {
    let flat = nib::drawn(&lead.info.attrs).is_flat();
    let angled = |attrs: &ShapeAttrs| {
        let number = |d: &Option<Dimension>| d.as_ref().and_then(Dimension::number);
        nib::has_one(attrs) && (nib::stored(attrs).is_flat() || number(&attrs.stroke_width) != number(&attrs.stroke_height))
    };
    let of: Vec<(Option<f64>, f64)> = sources
        .iter()
        .zip(stroked)
        .map(|((p, x, _), s)| {
            let attrs = &p.info.attrs;
            let there = *s && angled(attrs);
            issues.differ |= *s && nib::drawn(attrs).is_flat() != flat;
            (there.then(|| nib::drawn(attrs).angle), *x)
        })
        .collect();
    let heaviest = of.iter().filter_map(|(angle, x)| Some(((*angle)?, *x))).max_by(|a, b| a.1.total_cmp(&b.1));
    let angle = heaviest.map_or(0.0, |(first, _)| {
        let sum: f64 = of.iter().map(|(angle, x)| x * angle.map_or(first, |a| first + nib::half_turn(a - first))).sum();
        // Of a sum of weights that is not exactly 1, or of an extrapolation.
        if sum.is_finite() { nib::half_turn(snap(sum)) } else { first }
    });
    // An oval tip that one of the masters states counts; an even line states none.
    let stated = sources
        .iter()
        .zip(stroked)
        .any(|((p, x, _), s)| *s && *x != 0.0 && nib::has_one(&p.info.attrs) && nib::stored(&p.info.attrs).tip == Tip::Oval);
    let tip = match (flat, stated) {
        (true, _) => Tip::Flat,
        (false, true) => Tip::Oval,
        (false, false) => Tip::Unstated,
    };
    nib::set(&mut out.info.attrs, Nib { angle, tip });
}

fn add_pen(sum: Pen, x: f64, p: Pen) -> Pen {
    Pen { angle: sum.angle + x * p.angle, rates: [sum.rates[0] + x * p.rates[0], sum.rates[1] + x * p.rates[1]] }
}

/// A blended angle and rates, within their limits.
fn kept_pen(p: Pen) -> Pen {
    Pen { angle: snap(p.angle).clamp(-MAX_ANGLE, MAX_ANGLE), rates: p.rates.map(|r| snap(r).clamp(MIN_RATE, MAX_RATE)) }
}

/// Writes the interpolated width points into `out`. `false` when the masters have different numbers
/// of them on a segment.
fn blend_points(sources: &[Source<'_>], out: &mut Path) -> bool {
    let paths: Vec<&Path> = sources.iter().map(|(p, ..)| *p).collect();
    if !paths.iter().any(|p| p.nodes.iter().any(width_points::stated)) {
        return true;
    }
    let made = match width_points::matched(&paths) {
        Ok(made) => made,
        Err(_) => return false,
    };
    let paths = made.as_ref().map_or(paths, |made| made.iter().collect());
    let ends = |path: &Path| -> Vec<usize> { width_points::runs(path).iter().map(|run| run.end).collect() };
    let there: Vec<Vec<usize>> = paths.iter().map(|p| ends(p)).collect();
    for (k, end) in ends(out).into_iter().enumerate() {
        let points_of = |(path, ends): (&&Path, &Vec<usize>)| ends.get(k).and_then(|i| path.nodes.get(*i)).map(width_points::get);
        let lists: Vec<Vec<WidthPoint>> = paths.iter().zip(&there).map(|of| points_of(of).unwrap_or_default()).collect();
        let blank = WidthPoint { at: 0.0, sides: [0.0; 2], pen: Pen { angle: 0.0, rates: [0.0; 2] } };
        let mut points = vec![blank; lists.first().map_or(0, Vec::len)];
        for ((_, x, _), list) in sources.iter().zip(&lists) {
            for (sum, p) in points.iter_mut().zip(list) {
                sum.at += x * p.at;
                sum.sides = [sum.sides[0] + x * p.sides[0], sum.sides[1] + x * p.sides[1]];
                sum.pen = add_pen(sum.pen, *x, p.pen);
            }
        }
        for p in &mut points {
            *p = WidthPoint { at: snap(p.at), sides: p.sides.map(|v| snap(v).clamp(0.0, MAX_NODE_WIDTH)), pen: kept_pen(p.pen) };
        }
        width_points::keep_order(&mut points);
        if let Some(node) = out.nodes.get_mut(end) {
            // Finite widths within the limits, in order, are always accepted.
            let _ = width_points::set(node, &points);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

    use glyphcraft_model::nib::{self, Nib, Tip};
    use glyphcraft_model::node_width;
    use glyphcraft_model::width_points::{self, WidthPoint};
    use glyphcraft_model::{Dimension, Font, Instance, Path, PerAxis, Shape, ShapeAttrs};

    use crate::instance::{InterpOptions, instance_font_with_notes, interpolate_layer};
    use crate::sources::GlyphSources;
    use crate::sources::tests::{font_with, glyph, layer, master};
    use crate::{Designspace, Location};

    /// The path `n` has in the instance at `at`, and the report, of Thin (100) and Black (900)
    /// masters whose line is styled by `thin` and `black`.
    fn at(at: f64, thin: impl FnOnce(&mut Path), black: impl FnOnce(&mut Path)) -> (Path, Vec<String>) {
        let font = font(at, line(thin), line(black));
        let (out, notes) = instance_font_with_notes(&font, 0, &InterpOptions::default()).unwrap();
        let Some(Shape::Path(p)) = out.glyph("n").unwrap().layers[0].shapes.first() else { panic!("no path") };
        (p.clone(), notes.into_iter().filter(|n| !n.contains("extrapolated")).collect())
    }

    fn font(at: f64, thin: Vec<Shape>, black: Vec<Shape>) -> Font {
        font_with(
            &[("Weight", "wght")],
            vec![master("thin", "Thin", &[100.0]), master("black", "Black", &[900.0])],
            vec![Instance { name: "I".into(), location: PerAxis::as_read(vec![at]), ..Instance::default() }],
            vec![glyph("n", vec![layer("thin", "thin", thin), layer("black", "black", black)])],
        )
    }

    fn line(style: impl FnOnce(&mut Path)) -> Vec<Shape> {
        let mut p = Path::rect(0.0, 0.0, 100.0, 700.0);
        style(&mut p);
        vec![Shape::Path(p)]
    }

    fn text(t: &'static str) -> impl FnOnce(&mut Path) {
        move |p| p.info.attrs.stroke_width = Some(Dimension::Expression(t.into()))
    }

    fn width(w: f64) -> impl FnOnce(&mut Path) {
        move |p| p.info.attrs.stroke_width = Some(Dimension::Number(w))
    }

    fn number(d: &Option<Dimension>) -> Option<f64> {
        match d {
            Some(Dimension::Number(n)) => Some(*n),
            _ => None,
        }
    }

    fn sizes(a: &ShapeAttrs) -> (Option<f64>, Option<f64>, Option<f64>) {
        (number(&a.stroke_width), number(&a.stroke_height), number(&a.stroke_pos))
    }

    #[test]
    fn a_width_interpolates_and_writes_nothing_else() {
        let (p, notes) = at(500.0, width(20.0), width(80.0));
        assert_eq!(sizes(&p.info.attrs), (Some(50.0), None, None));
        assert!(notes.is_empty(), "{notes:?}");
        // Re-interpolating a layer goes the same way.
        let font = font(500.0, line(width(20.0)), line(width(80.0)));
        let designspace = Designspace::new(&font).unwrap();
        let sources = GlyphSources::of(&font, &designspace, "n").unwrap();
        let location: Location = designspace.instance_location(&font, 0).unwrap();
        let layer = interpolate_layer(&font, &sources, &location, &InterpOptions::default()).unwrap();
        let Some(Shape::Path(p)) = layer.shapes.first() else { panic!("no path") };
        assert_eq!(number(&p.info.attrs.stroke_width), Some(50.0));
    }

    #[test]
    fn a_height_a_master_leaves_out_is_its_width() {
        let black = |p: &mut Path| {
            p.info.attrs.stroke_width = Some(Dimension::Number(80.0));
            p.info.attrs.stroke_height = Some(Dimension::Number(40.0));
        };
        let (p, notes) = at(500.0, width(20.0), black);
        assert_eq!(sizes(&p.info.attrs), (Some(50.0), Some(30.0), None));
        assert!(notes.is_empty(), "{notes:?}");
    }

    #[test]
    fn the_angle_of_a_nib_blends_the_short_way_round() {
        let with = |angle: f64, tip: Tip| {
            move |p: &mut Path| {
                (p.info.attrs.stroke_width, p.info.attrs.stroke_height) = (Some(Dimension::Number(80.0)), Some(Dimension::Number(20.0)));
                nib::set(&mut p.info.attrs, Nib { angle, tip });
            }
        };
        for (a, b, want) in [(20.0, 40.0, 30.0), (80.0, -80.0, 90.0), (-70.0, 80.0, -85.0)] {
            let (p, notes) = at(500.0, with(a, Tip::Flat), with(b, Tip::Flat));
            let made = nib::stored(&p.info.attrs);
            assert!((made.angle - want).abs() < 1e-9 && made.is_flat() && notes.is_empty(), "{a} {b}: {made:?} {notes:?}");
        }
        let (p, notes) = at(500.0, width(20.0), with(30.0, Tip::Oval));
        assert_eq!((nib::stored(&p.info.attrs), notes.len()), (Nib { angle: 30.0, tip: Tip::Oval }, 0), "an even stroke has no angle of its own");
        assert_eq!(at(500.0, with(30.0, Tip::Oval), with(30.0, Tip::Flat)).1.len(), 1, "other tips are told");
    }

    #[test]
    fn positions_interpolate_and_the_join_is_the_heaviest_masters() {
        let thin = |p: &mut Path| {
            width(20.0)(p);
            p.info.attrs.stroke_pos = Some(Dimension::Number(-1.0));
            p.info.attrs.line_join = Some(1);
        };
        let black = |p: &mut Path| {
            width(80.0)(p);
            p.info.attrs.stroke_pos = Some(Dimension::Number(1.0));
            p.info.attrs.line_join = Some(2);
        };
        let (p, notes) = at(300.0, thin, black);
        assert_eq!(sizes(&p.info.attrs), (Some(35.0), None, Some(-0.5)));
        assert_eq!(p.info.attrs.line_join, Some(1));
        assert!(notes.len() == 1 && notes[0].contains("disagree") && notes[0].contains("`n`"), "{notes:?}");
    }

    #[test]
    fn a_master_without_a_stroke_counts_as_width_zero_and_is_reported() {
        let black = |p: &mut Path| {
            width(80.0)(p);
            p.info.attrs.stroke_pos = Some(Dimension::Number(1.0));
        };
        let (p, notes) = at(500.0, |_| {}, black);
        assert_eq!(sizes(&p.info.attrs), (Some(40.0), None, Some(1.0)), "the position is the stroked master's");
        assert!(notes.len() == 1 && notes[0].contains("disagree"), "{notes:?}");
    }

    #[test]
    fn a_node_without_its_own_widths_has_its_paths() {
        let thin = |p: &mut Path| {
            width(20.0)(p);
            node_width::set(&mut p.nodes[1], Some([0.0, 30.0])).unwrap();
        };
        let (p, _) = at(500.0, thin, width(80.0));
        assert_eq!(node_width::get(&p.nodes[1]), Some([20.0, 35.0]));
        assert_eq!(node_width::get(&p.nodes[0]), None, "no master gives this node widths");
    }

    #[test]
    fn width_points_interpolate_and_a_master_without_any_has_its_strokes_widths() {
        let points = |p: &Path| width_points::get(&p.nodes[2]).iter().map(|p| (p.at, p.sides)).collect::<Vec<_>>();
        let with = |stroke: f64, list: &'static [(f64, [f64; 2])]| {
            move |p: &mut Path| {
                width(stroke)(p);
                let list: Vec<WidthPoint> = list.iter().map(|&(at, sides)| WidthPoint::new(at, sides)).collect();
                width_points::set(&mut p.nodes[2], &list).unwrap();
            }
        };
        let (p, notes) = at(300.0, with(20.0, &[(0.2, [30.0, 10.0])]), with(80.0, &[(0.6, [70.0, 50.0])]));
        assert_eq!((points(&p), notes.len()), (vec![(0.3, [40.0, 20.0])], 0), "{notes:?}");
        let (p, notes) = at(500.0, with(20.0, &[(0.2, [30.0, 10.0])]), width(80.0));
        assert_eq!((points(&p), notes.len()), (vec![(0.2, [35.0, 25.0])], 0), "{notes:?}");
        let (p, notes) = at(300.0, with(20.0, &[(0.2, [30.0, 10.0])]), with(80.0, &[(0.3, [1.0, 1.0]), (0.6, [1.0, 1.0])]));
        assert_eq!(points(&p), [(0.2, [30.0, 10.0])]);
        assert!(notes.len() == 1 && notes[0].contains("width points"), "{notes:?}");
    }

    #[test]
    fn a_number_as_text_counts_and_an_expression_keeps_the_heaviest_masters_value() {
        let (p, notes) = at(500.0, text(" 20 "), width(80.0));
        assert_eq!(number(&p.info.attrs.stroke_width), Some(50.0));
        assert!(notes.is_empty(), "{notes:?}");
        let (p, notes) = at(300.0, text("w * 2"), width(80.0));
        assert_eq!(p.info.attrs.stroke_width, Some(Dimension::Expression("w * 2".into())));
        assert!(notes.len() == 1 && notes[0].contains("expression"), "{notes:?}");
    }

    #[test]
    fn extrapolation_stops_at_width_zero() {
        let (p, notes) = at(-300.0, width(20.0), width(80.0));
        assert_eq!(number(&p.info.attrs.stroke_width), Some(0.0));
        assert!(notes.len() == 1 && notes[0].contains("comes out as 0"), "{notes:?}");
    }

    #[test]
    fn huge_widths_stay_within_the_widest_stroke() {
        let (p, _) = at(1700.0, width(1e308), width(1e308));
        assert_eq!(number(&p.info.attrs.stroke_width), Some(10_000.0));
    }

    #[test]
    fn a_path_no_master_strokes_is_untouched() {
        let (p, notes) = at(500.0, |_| {}, |_| {});
        assert_eq!(p.info.attrs, ShapeAttrs::default());
        assert!(notes.is_empty(), "{notes:?}");
    }
}
