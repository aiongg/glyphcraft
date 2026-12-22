//! Contour order and start points after overlap removal: the contours an operation gives back are
//! put in the order of the contours it was given, and each takes the start point of the contour it
//! is matched to when that point survives.
//!
//! [`OrderRule::Reference`] is the auditor's matching, ported from AFDKO 5.0.1 (Apache License 2.0,
//! Copyright 2015 Adobe): `restore_contour_order`, `sort_contours` and `set_max_p` in
//! `checkoutlinesufo.py`. [`OrderRule::Unchanged`] is the editor's: it first gives each contour
//! that came back unchanged the place of the contour it was.
//!
//! The functions see contours as point lists, so the editor's paths and the compiled fonts'
//! contours share them; the caller applies the returned order and rotations to its own type.

use std::collections::HashMap;

/// How many point comparisons [`OrderRule::Unchanged`] may make on one glyph before it gives up
/// looking for unchanged contours (a contour of many equal points costs its length squared).
pub const MAX_ORDER_WORK: usize = 1 << 22;

/// A contour as the matching sees it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OrderContour {
    pub closed: bool,
    /// Each point's coordinates and whether it lies on the curve.
    pub points: Vec<(f64, f64, bool)>,
}

/// Which matching puts the contours back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderRule {
    /// The reference's: contours sorted by their top point and point count, each matched to the
    /// first earlier contour with as many points, else to the first earlier contour with an
    /// on-curve point on its top point (taking that contour's start point); the rest last. Its
    /// quirks are kept so the order matches its output: the count match ignores coordinates, and
    /// the top point compares x with y on a tie.
    Reference,
    /// A contour whose points are those of an earlier contour, maybe from another start point,
    /// takes that contour's place and start point (each earlier contour once); the others are
    /// matched by their top point as in the reference, and the rest go last.
    Unchanged,
}

/// Where the new contours go: for each place in the result, the index into `new` and how many
/// points to rotate that contour left so it starts where its match started. Every new contour
/// appears once.
pub fn contour_order(new: &[OrderContour], old: &[OrderContour], rule: OrderRule) -> Vec<(usize, usize)> {
    let len = |i: usize| new.get(i).map_or(0, |c| c.points.len());
    let mut sorted: Vec<(usize, (f64, f64))> = new.iter().enumerate().map(|(i, c)| (i, max_point(c))).collect();
    sorted.sort_by(|(a, am), (b, bm)| am.1.total_cmp(&bm.1).then(am.0.total_cmp(&bm.0)).then(len(*a).cmp(&len(*b))));

    // (earlier contour, place in `sorted`)
    let mut order: Vec<(usize, usize)> = Vec::with_capacity(sorted.len());
    let mut matched = vec![false; sorted.len()];
    let mut rotation = vec![0usize; sorted.len()];
    let mark = |v: &mut Vec<bool>, s: usize| {
        if let Some(m) = v.get_mut(s) {
            *m = true;
        }
    };

    match rule {
        OrderRule::Reference => {
            let mut by_count: HashMap<usize, usize> = HashMap::new();
            for (j, o) in old.iter().enumerate() {
                by_count.entry(o.points.len()).or_insert(j);
            }
            for (s, &(i, _)) in sorted.iter().enumerate() {
                if let Some(&j) = by_count.get(&len(i)) {
                    order.push((j, s));
                    mark(&mut matched, s);
                }
            }
        }
        OrderRule::Unchanged => {
            let mut by_len: HashMap<usize, Vec<usize>> = HashMap::new();
            for (j, o) in old.iter().enumerate() {
                by_len.entry(o.points.len()).or_default().push(j);
            }
            let mut used = vec![false; old.len()];
            let mut work = MAX_ORDER_WORK;
            'next: for (s, &(i, _)) in sorted.iter().enumerate() {
                let Some(c) = new.get(i) else { continue };
                let Some(candidates) = by_len.get(&c.points.len()) else { continue };
                for &j in candidates {
                    if used.get(j).copied().unwrap_or(true) {
                        continue;
                    }
                    let Some(o) = old.get(j) else { continue };
                    if let Some(k) = rotation_onto(c, o, &mut work) {
                        mark(&mut used, j);
                        mark(&mut matched, s);
                        if let Some(r) = rotation.get_mut(s) {
                            *r = k;
                        }
                        order.push((j, s));
                        continue 'next;
                    }
                    if work == 0 {
                        break 'next;
                    }
                }
            }
        }
    }

    // The first earlier contour with an on-curve point at each point, looked up in constant time
    // so a glyph of many contours stays linear.
    let mut by_point: HashMap<(u64, u64), usize> = HashMap::new();
    for (j, o) in old.iter().enumerate() {
        for &(x, y, _) in o.points.iter().filter(|p| p.2) {
            if let Some(key) = point_key(x, y) {
                by_point.entry(key).or_insert(j);
            }
        }
    }
    for (s, &(i, max)) in sorted.iter().enumerate() {
        if matched.get(s).copied().unwrap_or(true) {
            continue;
        }
        let Some(&j) = point_key(max.0, max.1).and_then(|key| by_point.get(&key)) else { continue };
        order.push((j, s));
        mark(&mut matched, s);
        let (Some(c), Some(o)) = (new.get(i), old.get(j)) else { continue };
        let (Some(&(ox, oy, _)), Some(&(nx, ny, _))) = (o.points.first(), c.points.first()) else { continue };
        if c.closed
            && !(ox == nx && oy == ny)
            && let Some(at) = c.points.iter().position(|&(x, y, on)| on && x == ox && y == oy)
            && let Some(r) = rotation.get_mut(s)
        {
            *r = at;
        }
    }
    let end = old.len();
    for (s, done) in matched.iter().enumerate() {
        if !done {
            order.push((end, s));
        }
    }
    order.sort_unstable();
    order.into_iter().filter_map(|(_, s)| Some((sorted.get(s)?.0, rotation.get(s).copied().unwrap_or(0)))).collect()
}

/// How far `new` must rotate left to equal `old` point for point; `None` when it cannot. An
/// open contour does not rotate.
fn rotation_onto(new: &OrderContour, old: &OrderContour, work: &mut usize) -> Option<usize> {
    if new.closed != old.closed || new.points.len() != old.points.len() {
        return None;
    }
    let n = new.points.len();
    let first = old.points.first()?;
    let starts = if new.closed { n } else { 1 };
    for k in 0..starts {
        *work = work.checked_sub(1)?;
        if new.points.get(k) != Some(first) {
            continue;
        }
        let mut same = true;
        for (i, p) in old.points.iter().enumerate() {
            *work = work.checked_sub(1)?;
            if new.points.get((k + i) % n) != Some(p) {
                same = false;
                break;
            }
        }
        if same {
            return Some(k);
        }
    }
    None
}

/// The reference's top point of a contour. It starts from the first point and compares the x of
/// the best point with the y of the next on a tie, as the reference does; kept so the order
/// matches its output.
fn max_point(c: &OrderContour) -> (f64, f64) {
    let Some(&(x, y, _)) = c.points.first() else { return (0.0, 0.0) };
    let mut max = (x, y);
    for &(x, y, _) in c.points.iter().filter(|p| p.2) {
        if max.1 < y || (max.1 == y && max.0 < y) {
            max = (x, y);
        }
    }
    max
}

/// A point as a map key that matches as `==` on its coordinates does: zero and negative zero are
/// one key, and a point with a NaN coordinate has none.
fn point_key(x: f64, y: f64) -> Option<(u64, u64)> {
    (!x.is_nan() && !y.is_nan()).then(|| ((x + 0.0).to_bits(), (y + 0.0).to_bits()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: f64, y: f64, size: f64) -> OrderContour {
        OrderContour { closed: true, points: vec![(x, y, true), (x + size, y, true), (x + size, y + size, true), (x, y + size, true)] }
    }

    fn rotated(c: &OrderContour, k: usize) -> OrderContour {
        let mut c = c.clone();
        c.points.rotate_left(k);
        c
    }

    /// Two contours with the same point count: the reference matches by count alone and puts the
    /// lower one first; the editor's rule gives the unchanged one its old place and start point.
    #[test]
    fn unchanged_contours_keep_their_place_and_start() {
        let outer = square(0.0, 0.0, 500.0);
        let counter = square(100.0, 100.0, 300.0);
        let old = [outer.clone(), counter.clone()];
        let merged = OrderContour {
            closed: true,
            points: vec![(0.0, 0.0, true), (600.0, 0.0, true), (600.0, 200.0, true), (500.0, 200.0, true), (500.0, 500.0, true), (0.0, 500.0, true)],
        };
        let new = [rotated(&counter, 2), rotated(&merged, 3)];
        assert_eq!(contour_order(&new, &old, OrderRule::Unchanged), [(1, 3), (0, 2)]);
        let reference = contour_order(&new, &old, OrderRule::Reference);
        assert_eq!(reference.len(), 2);
        assert_eq!(reference.first().map(|p| p.0), Some(0), "the reference's count match puts the counter first");
    }

    #[test]
    fn unmatched_contours_go_last_and_nothing_is_lost() {
        let old = [square(0.0, 0.0, 10.0)];
        let new = [square(500.0, 500.0, 10.0), square(0.0, 0.0, 10.0), square(900.0, 900.0, 7.0)];
        let order = contour_order(&new, &old, OrderRule::Unchanged);
        assert_eq!(order.first(), Some(&(1, 0)));
        let mut seen: Vec<usize> = order.iter().map(|p| p.0).collect();
        seen.sort_unstable();
        assert_eq!(seen, [0, 1, 2]);
    }

    #[test]
    fn open_contours_never_rotate() {
        let open = OrderContour { closed: false, points: vec![(0.0, 0.0, true), (10.0, 0.0, true)] };
        let backwards = OrderContour { closed: false, points: vec![(10.0, 0.0, true), (0.0, 0.0, true)] };
        assert_eq!(rotation_onto(&backwards, &open, &mut 100), None);
        assert_eq!(rotation_onto(&open, &open, &mut 100), Some(0));
        assert_eq!(rotation_onto(&open, &open, &mut 0), None, "no work left");
    }
}
