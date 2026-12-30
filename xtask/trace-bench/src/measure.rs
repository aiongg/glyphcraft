//! The numbers of one traced letter beside the true outline.

use std::collections::HashMap;

use glyphcraft_geom::{BezPath, ParamCurve, ParamCurveArclen, PathSeg, Point};

/// Lines at least this long, in units, are the sides of stems.
const SIDE: f64 = 91.0;
/// Widest stem in units.
const WIDEST: f64 = 210.0;
/// How far a line may lie from the true one and count as it.
const NEAR: f64 = 10.0;

#[derive(Clone, Copy, Default)]
pub struct Numbers {
    pub nodes: usize,
    /// Places where the outline turns back without a node.
    pub missing: usize,
    /// Mean distance from the true outline, both ways, in units.
    pub distance: f64,
    /// True upright and level sides that are exactly upright or level in this outline.
    pub exact: usize,
    pub sides: usize,
    /// Mean error of the widths of the stems that were found, and how many of the true ones.
    pub width_error: f64,
    pub stems: usize,
    pub true_stems: usize,
}

impl Numbers {
    pub fn short(&self) -> String {
        format!("{} nodes, {} extremes missing, {:.1} off, sides {}/{}", self.nodes, self.missing, self.distance, self.exact, self.sides)
    }

    pub fn tsv(&self) -> String {
        format!(
            "{} {} {} {} {} {} {} {}",
            self.nodes, self.missing, self.distance, self.exact, self.sides, self.width_error, self.stems, self.true_stems
        )
    }

    fn parse(s: &str) -> Option<Numbers> {
        let v: Vec<f64> = s.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        let [nodes, missing, distance, exact, sides, width_error, stems, true_stems] = v[..] else { return None };
        let n = |x: f64| x as usize;
        Some(Numbers {
            nodes: n(nodes),
            missing: n(missing),
            distance,
            exact: n(exact),
            sides: n(sides),
            width_error,
            stems: n(stems),
            true_stems: n(true_stems),
        })
    }
}

/// Exactly upright or level long lines: (upright, place, from, to, ink on the higher side).
fn sides(paths: &[BezPath], slack: f64) -> Vec<(bool, f64, f64, f64, bool)> {
    let area: f64 = paths.iter().map(glyphcraft_geom::Shape::area).sum();
    let mut out = Vec::new();
    for seg in paths.iter().flat_map(BezPath::segments) {
        let PathSeg::Line(l) = seg else { continue };
        for upright in [true, false] {
            let at = |p: Point| if upright { (p.x, p.y) } else { (p.y, p.x) };
            let ((x0, y0), (x1, y1)) = (at(l.p0), at(l.p1));
            if (x1 - x0).abs() <= slack && (y1 - y0).abs() >= SIDE {
                let mut higher = if upright { y1 < y0 } else { y1 > y0 };
                // TrueType contours run the other way round.
                if area < 0.0 {
                    higher = !higher;
                }
                out.push((upright, (x0 + x1) / 2.0, y0.min(y1), y0.max(y1), higher));
            }
        }
    }
    out
}

/// (upright, width, middle)
fn stems(paths: &[BezPath]) -> Vec<(bool, f64, f64)> {
    let all = sides(paths, 0.01);
    all.iter()
        .filter(|s| s.4)
        .filter_map(|low| {
            let high = all
                .iter()
                .filter(|s| !s.4 && s.0 == low.0 && s.1 > low.1 && s.3.min(low.3) - s.2.max(low.2) > 0.5 * (s.3 - s.2).min(low.3 - low.2))
                .min_by(|a, b| a.1.total_cmp(&b.1))?;
            (high.1 - low.1 <= WIDEST).then_some((low.0, high.1 - low.1, (low.1 + high.1) / 2.0))
        })
        .collect()
}

fn points(paths: &[BezPath]) -> Vec<Point> {
    let mut out = Vec::new();
    for seg in paths.iter().flat_map(BezPath::segments) {
        let n = (seg.arclen(0.1) / 1.5).ceil().max(1.0) as usize;
        out.extend((0..n).map(|i| seg.eval(i as f64 / n as f64)));
    }
    out
}

/// The mean distance from each point of `from` to the nearest of `to`.
fn mean_distance(from: &[Point], to: &[Point]) -> f64 {
    const CELL: f64 = 12.0;
    let key = |p: Point| ((p.x / CELL).floor() as i64, (p.y / CELL).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<Point>> = HashMap::new();
    for &p in to {
        grid.entry(key(p)).or_default().push(p);
    }
    let nearest = |p: Point| {
        let (cx, cy) = key(p);
        let mut best = 100.0f64;
        for r in 0..9 {
            if best <= (r - 1) as f64 * CELL {
                break;
            }
            for x in cx - r..=cx + r {
                for y in cy - r..=cy + r {
                    if (x - cx).abs() != r && (y - cy).abs() != r {
                        continue;
                    }
                    for &q in grid.get(&(x, y)).into_iter().flatten() {
                        best = best.min((p - q).hypot());
                    }
                }
            }
        }
        best
    };
    from.iter().map(|&p| nearest(p)).sum::<f64>() / from.len().max(1) as f64
}

/// Turns of x or y inside a curve that stand out from both of its ends.
fn missing_extremes(paths: &[BezPath]) -> usize {
    let mut n = 0;
    for seg in paths.iter().flat_map(BezPath::segments) {
        if matches!(seg, PathSeg::Line(_)) {
            continue;
        }
        for x in [true, false] {
            let of = |t: f64| {
                let p = seg.eval(t);
                if x { p.x } else { p.y }
            };
            let (a, b) = (of(0.0), of(1.0));
            let values: Vec<f64> = (1..100).map(|i| of(f64::from(i) / 100.0)).collect();
            let high = values.iter().copied().fold(f64::MIN, f64::max);
            let low = values.iter().copied().fold(f64::MAX, f64::min);
            n += usize::from(high - a.max(b) > 1.0) + usize::from(a.min(b) - low > 1.0);
        }
    }
    n
}

pub fn numbers(paths: &[BezPath], truth: &[BezPath]) -> Numbers {
    let mut n = Numbers { nodes: paths.iter().map(|p| p.segments().count()).sum(), missing: missing_extremes(paths), ..Numbers::default() };
    if truth.is_empty() {
        return n;
    }
    let (a, b) = (points(paths), points(truth));
    n.distance = (mean_distance(&a, &b) + mean_distance(&b, &a)) / 2.0;
    let found = sides(paths, 0.01);
    for t in sides(truth, 0.5) {
        n.sides += 1;
        n.exact += usize::from(found.iter().any(|f| f.0 == t.0 && (f.1 - t.1).abs() < NEAR && f.3.min(t.3) - f.2.max(t.2) > 0.4 * (t.3 - t.2)));
    }
    let mine = stems(paths);
    let mut error = 0.0;
    for t in stems(truth) {
        n.true_stems += 1;
        let near =
            mine.iter().filter(|m| m.0 == t.0 && (m.2 - t.2).abs() < NEAR * 1.5).min_by(|a, b| (a.2 - t.2).abs().total_cmp(&(b.2 - t.2).abs()));
        if let Some(m) = near {
            n.stems += 1;
            error += (m.1 - t.1).abs();
        }
    }
    n.width_error = error / n.stems.max(1) as f64;
    n
}

/// One line per step: sums of nodes, extremes and sides, means of distances.
pub fn report(examples: &[(char, &str)], lines: &[String]) {
    println!("step, letters | nodes | extremes missing | distance, units | sides exact | stems found, width error");
    for mode in ["clean", "print", "small", "eight"] {
        let columns: Vec<Vec<Numbers>> = examples
            .iter()
            .zip(lines)
            .filter(|((_, m), _)| *m == mode)
            .map(|(_, line)| line.split('\t').filter_map(Numbers::parse).collect())
            .collect();
        let names: &[&str] = if mode == "eight" { &["one print", "eight averaged", "true"] } else { &["today", "new", "true"] };
        for (k, name) in names.iter().enumerate() {
            let all: Vec<Numbers> = columns.iter().filter_map(|c| c.get(k).copied()).collect();
            let sum = |f: fn(&Numbers) -> usize| all.iter().map(f).sum::<usize>();
            let distance = all.iter().map(|n| n.distance).sum::<f64>() / all.len().max(1) as f64;
            let width = all.iter().map(|n| n.width_error * n.stems as f64).sum::<f64>() / sum(|n| n.stems).max(1) as f64;
            println!(
                "{mode} {name}, {} | {} | {} | {distance:.2} | {}/{} | {}/{}, {width:.1}",
                all.len(),
                sum(|n| n.nodes),
                sum(|n| n.missing),
                sum(|n| n.exact),
                sum(|n| n.sides),
                sum(|n| n.stems),
                sum(|n| n.true_stems),
            );
        }
    }
    println!("per letter, new (nodes/true, distance):");
    let per: Vec<String> = examples
        .iter()
        .zip(lines)
        .filter_map(|((c, mode), line)| {
            let v: Vec<Numbers> = line.split('\t').filter_map(Numbers::parse).collect();
            let (new, truth) = (v.get(1)?, v.get(2)?);
            Some(format!("{c} {mode} {}/{} {:.1}", new.nodes, truth.nodes, new.distance))
        })
        .collect();
    println!("{}", per.join("; "));
}
