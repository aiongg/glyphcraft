//! The clean-up `audit.checkOutlines` runs on each layer its fix changed: every point rounded
//! (to integers, or to three decimals with `decimal`), segments shorter than one unit merged into
//! the point before them, and the original contour order and start points restored unless
//! `keepContourOrder` is false.
//!
//! Ported from AFDKO 5.0.1 (Apache License 2.0, Copyright 2015 Adobe): `run` in
//! `checkoutlinesufo.py` (its `restore_contour_order` lives in `glyphcraft_pathops::contour_order`), and
//! `thresholdAttrGlyph` in `ufotools.py`, which draws through fontPens' `ThresholdPen`
//! (BSD 3-Clause, Copyright 2005-2026 Erik van Blokland, Tal Leming, Just van Rossum) and
//! fontTools' point-to-segment conversion.

use glyphcraft_model::{Layer, Node, NodeKind, Path, Shape};
use glyphcraft_pathops::OrderRule;

use super::super::contour_order;
use super::super::keep_marks::Marks;

/// A segment whose end lies closer than this to the point before it is dropped.
const MERGE_DISTANCE: f64 = 1.0;

/// Cleans up `layer` after the fix; `original` is the same layer before it. Only paths take
/// part: components keep their places in the shape list. Returns how many on-curve points were
/// merged away.
pub(super) fn clean_up(layer: &mut Layer, original: Option<&Layer>, decimal: bool, keep_order: bool) -> usize {
    let slots: Vec<usize> = layer.shapes.iter().enumerate().filter(|(_, s)| matches!(s, Shape::Path(_))).map(|(i, _)| i).collect();
    let mut paths: Vec<Path> = layer
        .shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Path(p) => Some(p.clone()),
            _ => None,
        })
        .collect();
    let mut merged = 0;
    for path in &mut paths {
        for node in &mut path.nodes {
            node.x = round(node.x, decimal);
            node.y = round(node.y, decimal);
        }
        if !path.has_super_smooth() {
            merged += merge_short_segments(path);
            continue;
        }
        let settled = path.settled().into_owned();
        let mut whole = settled.clone();
        merged += merge_short_segments(&mut whole);
        if whole != settled {
            Marks::of([&*path]).put(&mut whole, if decimal { 0.001 } else { 1.0 });
            *path = whole;
        }
    }
    if keep_order && let Some(original) = original {
        let old: Vec<&Path> = original
            .shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Path(p) => Some(p),
                _ => None,
            })
            .collect();
        paths = restore_order(paths, &old);
    }
    let mut paths = paths.into_iter();
    for &slot in &slots {
        if let (Some(shape), Some(path)) = (layer.shapes.get_mut(slot), paths.next()) {
            *shape = Shape::Path(path);
        }
    }
    merged
}

/// The reference's rounding: half to even, to an integer or to three decimals. Negative zero
/// becomes zero, as the reference's `int(round(x))` gives.
fn round(v: f64, decimal: bool) -> f64 {
    if !v.is_finite() {
        return v;
    }
    let r = if decimal {
        // Formatting rounds the exact binary value half to even, as the reference's round(x, 3).
        format!("{v:.3}").parse::<f64>().unwrap_or(v)
    } else {
        v.round_ties_even()
    };
    r + 0.0
}

/// Drops each segment whose end point lies closer than [`MERGE_DISTANCE`] to the end of the last
/// segment kept, as the reference's threshold pen does. A closed path is drawn from its first
/// on-curve node; its closing segment is dropped only when it is a curve, since a straight
/// closing segment is implied. A closed path made only of off-curve nodes is left alone.
/// Returns the number of on-curve nodes removed.
fn merge_short_segments(path: &mut Path) -> usize {
    let Some(first_on) = path.nodes.iter().position(Node::on_curve) else { return 0 };
    if !path.closed && first_on != 0 {
        return 0;
    }
    let mut nodes = path.nodes.clone();
    nodes.rotate_left(first_on);
    let mut rest = nodes.into_iter();
    let Some(start) = rest.next() else { return 0 };
    let mut out = vec![start.clone()];
    let mut last = (start.x, start.y);
    let mut pending: Vec<Node> = Vec::new();
    let mut removed = 0;
    for node in rest {
        if !node.on_curve() {
            pending.push(node);
            continue;
        }
        if distance(last, (node.x, node.y)) >= MERGE_DISTANCE {
            last = (node.x, node.y);
            out.append(&mut pending);
            out.push(node);
        } else {
            pending.clear();
            removed += 1;
        }
    }
    if !path.closed {
        out.append(&mut pending);
    } else {
        // `pending` holds the off-curve nodes of the closing segment, which ends at `start`. A
        // straight closing segment is implied and never dropped.
        if start.kind == NodeKind::Line || distance(last, (start.x, start.y)) >= MERGE_DISTANCE {
            out.append(&mut pending);
        } else {
            pending.clear();
            if let Some(first) = out.first_mut() {
                first.kind = NodeKind::Line;
            }
        }
        // A last node on the start point merges with it, as the point pen does on closing.
        if out.len() > 1
            && let Some(end) = out.last()
            && end.on_curve()
            && out.first().is_some_and(|f| f.x == end.x && f.y == end.y)
            && let Some(end) = out.pop()
        {
            removed += 1;
            let tail = out.iter().rposition(Node::on_curve).map_or(0, |i| i + 1);
            let offs: Vec<Node> = out.drain(tail..).collect();
            if let Some(first) = out.first_mut() {
                *first = end;
            }
            out.extend(offs);
        }
    }
    path.nodes = out;
    removed
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The reference's contour matching ([`OrderRule::Reference`]).
fn restore_order(paths: Vec<Path>, original: &[&Path]) -> Vec<Path> {
    contour_order::restore_order(paths, original, OrderRule::Reference)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closed(points: &[(f64, f64)]) -> Path {
        Path::new(true, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect())
    }

    fn xy(path: &Path) -> Vec<(f64, f64)> {
        path.nodes.iter().map(|n| (n.x, n.y)).collect()
    }

    /// Rounding is half to even, short segments merge into the point before them, and the
    /// contour order follows the reference's matching (checked against AFDKO 5.0.1's
    /// checkoutlinesufo on the same outlines).
    #[test]
    fn rounds_merges_and_restores_the_reference_order() {
        assert_eq!(round(60.5, false), 60.0);
        assert_eq!(round(61.5, false), 62.0);
        assert_eq!(round(-0.4, false).to_bits(), 0.0f64.to_bits());
        assert_eq!(round(300.2504, true), 300.25);

        let mut p = closed(&[(0.0, 0.0), (100.0, 0.0), (100.4, 0.5), (100.0, 100.0), (0.0, 100.0)]);
        assert_eq!(merge_short_segments(&mut p), 1);
        assert_eq!(xy(&p), [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);

        let top = closed(&[(400.0, 600.0), (500.0, 600.0), (500.0, 701.0), (400.0, 701.0)]);
        let low = closed(&[(10.0, 10.0), (60.0, 10.0), (60.0, 60.0), (10.0, 60.0)]);
        let a = closed(&[(100.0, 100.0), (300.0, 100.0), (300.0, 300.0), (100.0, 300.0)]);
        let b = closed(&[(201.0, 200.0), (350.0, 200.0), (350.0, 400.0), (201.0, 400.0)]);
        let union =
            closed(&[(100.0, 100.0), (300.0, 100.0), (300.0, 200.0), (350.0, 200.0), (350.0, 400.0), (201.0, 400.0), (201.0, 300.0), (100.0, 300.0)]);
        let original = [&top, &a, &b, &low];
        let fixed = restore_order(vec![top.clone(), union.clone(), low.clone()], &original);
        assert_eq!(fixed.iter().map(xy).collect::<Vec<_>>(), [xy(&low), xy(&top), xy(&union)]);
    }

    /// A closed path whose list begins with handles starts at its first node after the clean-up, and a closing curve shorter than
    /// a unit goes, though neither counts as a merged node; with a super-smooth node as without.
    #[test]
    fn what_the_clean_up_changes_without_merging_stays_changed() {
        let node = |&(x, y, kind): &(f64, f64, NodeKind)| Node::new(x, y, kind);
        let (off, on, line) = (NodeKind::OffCurve, NodeKind::Curve, NodeKind::Line);
        let bowl = [(0.0, 0.0, on), (250.0, 0.0, off), (400.0, 150.0, off), (400.0, 400.0, on), (-300.0, 400.0, line)];
        let turned: Vec<Node> = [(-300.0, 120.0, off), (-100.0, 0.0, off)].iter().chain(&bowl).map(node).collect();
        let closing = [(0.0, 0.5, line), (0.1, 0.4, off), (0.1, 0.2, off)];
        let short: Vec<Node> = bowl.iter().chain(&closing).map(node).collect();
        for (nodes, first, count) in [(turned, (0.0, 0.0, on), 7), (short, (0.0, 0.0, line), 6)] {
            for marked in [false, true] {
                let mut path = Path::new(true, nodes.clone());
                if marked {
                    path.nodes.iter_mut().filter(|n| n.on_curve()).for_each(|n| n.set_super_smooth(true));
                }
                let mut layer = Layer::new("m01", 600.0);
                layer.shapes = vec![Shape::Path(path)];
                assert_eq!(clean_up(&mut layer, None, true, true), 0);
                let Some(Shape::Path(path)) = layer.shapes.first() else { panic!("a path") };
                let start = path.nodes.first().map(|n| (n.x, n.y, n.kind));
                assert_eq!((start, path.nodes.len()), (Some(first), count), "marked: {marked}");
            }
        }
    }

    /// Contours whose node count matches no original contour fall back to the top-point match;
    /// on a layer of many of them that lookup stays linear (it compared every pair of contours
    /// once, which hung on a crafted layer).
    #[test]
    fn many_contours_are_matched_in_linear_time() {
        const N: usize = 60_000;
        let original: Vec<Path> = (0..N)
            .map(|k| {
                let x = k as f64 * 10.0;
                closed(&[(x, 0.0), (x + 5.0, 0.0), (x + 5.0, 5.0), (x, 5.0)])
            })
            .collect();
        let fixed: Vec<Path> = (0..N)
            .rev()
            .map(|k| {
                let x = k as f64 * 10.0;
                closed(&[(x, 0.0), (x + 2.0, 0.0), (x + 5.0, 0.0), (x + 5.0, 5.0), (x, 5.0)])
            })
            .collect();
        let refs: Vec<&Path> = original.iter().collect();
        let out = restore_order(fixed, &refs);
        assert_eq!(out.len(), N);
        for (k, path) in out.iter().enumerate() {
            assert_eq!(path.nodes.first().map(|n| n.x), Some(k as f64 * 10.0), "contour {k}");
        }
    }
}
