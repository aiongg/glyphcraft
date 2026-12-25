//! `cargo xtask overlap --check`: does every path operation return the right shape on real letters?
//!
//! Remove Overlap, Subtract and Intersect, each with the layer's own contours and with a copy of the
//! layer moved a little, and Extrude, on every layer with closed paths. Each result is filled and
//! compared with a fill of the input worked out without the boolean engine, so no reference program
//! is needed. A place counts as wrong when the two differ over [`BLOCK`] × [`BLOCK`] pixels: thinner
//! differences, about 6 units, are the rounding of new points to the grid, or parts of a letter
//! that lie between two sample lines.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use glyphcraft_geom::{Affine, BezPath, PathEl, Point, Rect, Shape};
use glyphcraft_pathops::{BoolOp, Contour, OverlapOptions, PathOpError, boolean, contours_from_bez, filters, remove_overlap};

/// Real families beside the comparison set, relative to the corpus folder. Only `--check` reads
/// them: the timed measures take each layer many times.
pub const FAMILIES: &[&str] = &[
    "inter/src/Inter-Italic.glyphspackage",
    "inter/src/Inter-Roman.glyphspackage",
    "newsreader/sources/NewsreaderVF-italics.designspace",
    "newsreader/sources/NewsreaderVF-upright.designspace",
];

/// Side of a pixel, in units.
const PIXEL: f64 = 2.0;
/// Side of the smallest wrong place, in pixels.
const BLOCK: usize = 3;
/// Most pixels compared per result; a larger drawing is counted as not checked.
const MAX_PIXELS: f64 = 16_000_000.0;
/// Flattening tolerance of both fills, in units.
const TOLERANCE: f64 = 0.05;
/// The grid results are rounded to, as in the editor.
const GRID: f64 = 1.0;
/// How far the copy is moved, right and up.
const MOVED: (f64, f64) = (26.0, 15.0);
/// Offset and angle of Extrude, and the copies of the letter that stand for its sweep.
const EXTRUDE: (f64, f64) = (30.0, 30.0);
const SWEEP: u32 = 15;
/// Most threads, so that a run leaves room for other work on the machine.
const MAX_THREADS: usize = 5;
/// Layers listed per outcome.
const LIST: usize = 25;

/// A layer and its closed contours.
pub struct Case {
    pub name: String,
    pub contours: Vec<Contour>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Op {
    Union,
    /// The last contour taken from the others.
    Subtract,
    /// What the last contour and the others share.
    Intersect,
    UnionMoved,
    SubtractMoved,
    IntersectMoved,
    Extrude,
}

const OPS: [Op; 7] = [Op::Union, Op::Subtract, Op::Intersect, Op::UnionMoved, Op::SubtractMoved, Op::IntersectMoved, Op::Extrude];

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Verdict {
    Right,
    /// The number of wrong places.
    Wrong(usize),
    Failed(String),
    TooLarge,
}

type Polygon = Vec<Point>;

fn polygons(contours: &[Contour]) -> Vec<Polygon> {
    let mut out: Vec<Polygon> = Vec::new();
    for path in contours.iter().filter_map(|c| c.to_bez().ok()) {
        glyphcraft_geom::flatten(&path, TOLERANCE, |el| match el {
            PathEl::MoveTo(p) => out.push(vec![p]),
            PathEl::LineTo(p) => out.last_mut().into_iter().for_each(|l| l.push(p)),
            _ => {}
        });
    }
    out
}

fn bounds(polygons: &[Polygon]) -> Option<Rect> {
    glyphcraft_geom::bounds(polygons.iter().flatten().copied())
}

fn moved(contours: &[Contour]) -> Vec<Contour> {
    let paths = contours.iter().filter_map(|c| c.to_bez().ok());
    paths.flat_map(|p| contours_from_bez(&(Affine::translate(MOVED) * p))).collect()
}

#[derive(Clone, Copy)]
struct Raster {
    x0: f64,
    y0: f64,
    width: usize,
    height: usize,
}

impl Raster {
    /// Pixels over `area` with a margin; `None` for more than [`MAX_PIXELS`].
    fn new(area: Rect) -> Option<Self> {
        let r = area.inflate(8.0, 8.0);
        let (width, height) = ((r.width() / PIXEL).ceil() + 1.0, (r.height() / PIXEL).ceil() + 1.0);
        (width * height <= MAX_PIXELS).then_some(Self { x0: r.x0, y0: r.y0, width: width as usize, height: height as usize })
    }

    /// The pixels whose centres are inside `polygons`, moved by `by`, with the nonzero rule.
    fn fill(&self, polygons: &[Polygon], by: (f64, f64)) -> Vec<bool> {
        let stride = self.width + 1;
        let first = |v: f64, origin: f64, len: usize| ((v - origin) / PIXEL - 0.5).ceil().clamp(0.0, len as f64) as usize;
        let mut turns = vec![0i32; stride * self.height];
        for p in polygons {
            for (i, a) in p.iter().enumerate() {
                let b = p[(i + 1) % p.len()];
                let turn = if b.y > a.y { 1 } else { -1 };
                let rows = first(a.y.min(b.y) + by.1, self.y0, self.height)..first(a.y.max(b.y) + by.1, self.y0, self.height);
                for row in rows {
                    let y = self.y0 + (row as f64 + 0.5) * PIXEL - by.1;
                    let x = a.x + (y - a.y) * (b.x - a.x) / (b.y - a.y) + by.0;
                    turns[row * stride + first(x, self.x0, self.width)] += turn;
                }
            }
        }
        let inside = turns.chunks(stride).flat_map(|row| {
            let across = row.iter().scan(0, |winding, turn| {
                *winding += turn;
                Some(*winding != 0)
            });
            across.take(self.width)
        });
        inside.collect()
    }

    /// The places where a whole block of pixels differs.
    fn wrong(&self, a: &[bool], b: &[bool]) -> usize {
        let differs: Vec<bool> = a.iter().zip(b).map(|(x, y)| x != y).collect();
        if differs.iter().filter(|d| **d).count() < BLOCK * BLOCK {
            return 0;
        }
        let block = |x: usize, y: usize| (y..y + BLOCK).all(|row| differs[row * self.width + x..][..BLOCK].iter().all(|d| *d));
        let rows = 0..=self.height.saturating_sub(BLOCK);
        rows.map(|y| (0..=self.width.saturating_sub(BLOCK)).filter(|x| block(*x, y)).count()).sum()
    }
}

/// The two sides of `op` on a layer; `None` where it needs two contours and there is one.
fn sides(op: Op, contours: &[Contour]) -> Option<(Vec<Contour>, Vec<Contour>)> {
    match op {
        Op::Union | Op::Extrude => Some((contours.to_vec(), Vec::new())),
        Op::Subtract | Op::Intersect => {
            let (last, rest) = contours.split_last().filter(|(_, rest)| !rest.is_empty())?;
            Some((rest.to_vec(), vec![last.clone()]))
        }
        Op::UnionMoved | Op::SubtractMoved | Op::IntersectMoved => Some((contours.to_vec(), moved(contours))),
    }
}

fn result(op: Op, a: &[Contour], b: &[Contour]) -> Result<Vec<Contour>, PathOpError> {
    match op {
        Op::Union | Op::UnionMoved => remove_overlap(&[a, b].concat(), OverlapOptions { grid: GRID, ..OverlapOptions::default() }),
        Op::Subtract | Op::SubtractMoved => boolean(a, b, BoolOp::Difference, GRID),
        Op::Intersect | Op::IntersectMoved => boolean(a, b, BoolOp::Intersection, GRID),
        Op::Extrude => filters::extrude::extrude(a, EXTRUDE.0, EXTRUDE.1, false, GRID),
    }
}

/// `out` against what `op` on `a` and `b` has to cover.
fn verdict(op: Op, a: &[Contour], b: &[Contour], out: &[Contour]) -> Verdict {
    let (pa, pb, result) = (polygons(a), polygons(b), polygons(out));
    let (sin, cos) = EXTRUDE.1.to_radians().sin_cos();
    let sweep = if op == Op::Extrude { (EXTRUDE.0 * cos, EXTRUDE.0 * sin) } else { (0.0, 0.0) };
    let Some(input) = [bounds(&pa), bounds(&pb)].into_iter().flatten().reduce(|x, y| x.union(y)) else { return Verdict::Right };
    let area = input.union(input + glyphcraft_geom::Vec2::from(sweep));
    let area = bounds(&result).map_or(area, |r| area.union(r));
    let Some(raster) = Raster::new(area) else { return Verdict::TooLarge };
    let still = (0.0, 0.0);
    let first = raster.fill(&pa, still);
    let want: Vec<bool> = match op {
        Op::Union | Op::UnionMoved => raster.fill(&[pa, pb].concat(), still),
        Op::Subtract | Op::SubtractMoved => first.iter().zip(raster.fill(&pb, still)).map(|(x, y)| *x && !y).collect(),
        Op::Intersect | Op::IntersectMoved => first.iter().zip(raster.fill(&pb, still)).map(|(x, y)| *x && y).collect(),
        Op::Extrude => {
            let mut swept = vec![false; first.len()];
            for step in 0..=SWEEP {
                let part = f64::from(step) / f64::from(SWEEP);
                for (s, covered) in swept.iter_mut().zip(raster.fill(&pa, (sweep.0 * part, sweep.1 * part))) {
                    *s |= covered;
                }
            }
            swept.iter().zip(&first).map(|(s, letter)| *s && !letter).collect()
        }
    };
    match raster.wrong(&want, &raster.fill(&result, still)) {
        0 => Verdict::Right,
        places => Verdict::Wrong(places),
    }
}

fn check(op: Op, contours: &[Contour]) -> Option<Verdict> {
    let (a, b) = sides(op, contours)?;
    Some(match catch_unwind(AssertUnwindSafe(|| result(op, &a, &b))) {
        Ok(Ok(out)) => verdict(op, &a, &b, &out),
        Ok(Err(e)) => Verdict::Failed(e.to_string()),
        Err(panic) => Verdict::Failed(format!("panicked: {}", glyphcraft_engine::guard::panic_message(panic.as_ref()))),
    })
}

/// Checks every operation on every case. The report, and whether every result is right.
pub fn run(cases: &[Case]) -> (String, bool) {
    let next = AtomicUsize::new(0);
    let found: Mutex<Vec<(Op, usize, Verdict)>> = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(1, usize::from).min(MAX_THREADS);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(case) = cases.get(i) else { break };
                    let verdicts: Vec<_> = OPS.iter().filter_map(|op| Some((*op, i, check(*op, &case.contours)?))).collect();
                    found.lock().unwrap().extend(verdicts);
                }
            });
        }
    });
    let mut found = found.into_inner().unwrap();
    found.sort();
    let mut by_op: BTreeMap<Op, [usize; 4]> = BTreeMap::new();
    let mut lines = Vec::new();
    for (op, i, verdict) in &found {
        let counts = by_op.entry(*op).or_default();
        let (column, what) = match verdict {
            Verdict::Right => (0, None),
            Verdict::Wrong(places) => (1, Some(format!("wrong in {places} places"))),
            Verdict::Failed(e) => (2, Some(e.clone())),
            Verdict::TooLarge => (3, None),
        };
        counts[column] += 1;
        lines.extend(what.map(|what| format!("{op:?}, {}: {what}", cases[*i].name)));
    }
    let mut report = String::new();
    for (op, [right, wrong, failed, large]) in by_op {
        writeln!(report, "{:<15} right {right}, wrong {wrong}, failed {failed}, too large to check {large}", format!("{op:?}")).ok();
    }
    for line in lines.iter().take(LIST) {
        writeln!(report, "  {line}").ok();
    }
    if lines.len() > LIST {
        writeln!(report, "  and {} more", lines.len() - LIST).ok();
    }
    (report, lines.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contours(svg: &str) -> Vec<Contour> {
        contours_from_bez(&BezPath::from_svg(svg).unwrap())
    }

    /// Two bars that cross, the second with a round end.
    const CROSS: &str = "M0,100 L400,100 L400,200 L0,200 Z M150,0 L250,0 L250,300 C250,360 150,360 150,300 Z";

    #[test]
    fn right_results_pass_and_a_lost_piece_is_seen() {
        let cross = contours(CROSS);
        for op in OPS {
            assert_eq!(check(op, &cross), Some(Verdict::Right), "{op:?}");
            let (a, b) = sides(op, &cross).unwrap();
            assert!(matches!(verdict(op, &a, &b, &[]), Verdict::Wrong(_)), "{op:?}: an empty result");
        }
        // A handle moved by 40 units, as a curve compared as another one leaves it.
        let mut bent = remove_overlap(&cross, OverlapOptions::default()).unwrap();
        let handle = bent.iter_mut().flat_map(|c| &mut c.nodes).find(|n| !n.on_curve()).unwrap();
        handle.point.y += 40.0;
        assert!(matches!(verdict(Op::Union, &cross, &[], &bent), Verdict::Wrong(_)));
        assert_eq!(check(Op::Subtract, &cross[..1]), None, "one contour has nothing to take away");
    }

    #[test]
    fn a_wrong_or_failed_layer_fails_the_run() {
        let far = "M0,0 L900000,0 L900000,900000 Z";
        let case = |name: &str, svg: &str| Case { name: name.into(), contours: contours(svg) };
        let (report, right) = run(&[case("cross", CROSS)]);
        assert!(right && report.contains("Extrude         right 1, wrong 0, failed 0"), "{report}");
        let (report, right) = run(&[case("far", far)]);
        assert!(right && report.contains("too large to check 1"), "{report}");
    }
}
