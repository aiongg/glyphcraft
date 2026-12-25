//! `cargo xtask overlap --check`: does every path operation return the right shape on real letters?
//!
//! Remove Overlap, Subtract and Intersect, each with the layer's own contours and with a copy of the
//! layer moved a little, and Extrude, on every layer with closed paths. Each result is filled and
//! compared with a fill of the input worked out without the boolean engine, so no reference program
//! is needed. A place counts as wrong when the two differ over [`BLOCK`] × [`BLOCK`] pixels: thinner
//! differences, about 6 units, are the rounding of new points to the grid, or parts of a letter
//! that lie between two sample lines. A result that reaches outside the area it can cover is wrong
//! however thin that part is.
//!
//! The run fails when a result is wrong or an operation fails, and also when a font it should read
//! is missing, does not load or has nothing to check ([`Sources::failures`]). A drawing too large to
//! compare is listed and does not fail it.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use glyphcraft_geom::{Affine, PathEl, Point, Rect, Vec2};
use glyphcraft_oracle::corpus::SET;
use glyphcraft_pathops::{BoolOp, Contour, OverlapOptions, PathOpError, boolean, contours_from_bez, filters, remove_overlap};

use crate::overlap::{Stopped, TIMEOUT, timed};

/// Real families beside the comparison set, relative to the corpus folder. Only `--check` reads
/// them: the timed measures take each layer many times.
pub const FAMILIES: &[&str] = &[
    "inter/src/Inter-Italic.glyphspackage",
    "inter/src/Inter-Roman.glyphspackage",
    "newsreader/sources/NewsreaderVF-italics.designspace",
    "newsreader/sources/NewsreaderVF-upright.designspace",
];

/// The part of the comparison set made of compiler test cases, some of them damaged on purpose…
const TEST_CASES: &str = "fontc/resources/testdata";
/// …and how many of them our readers refuse (`docs/plans/M3.md`, "Overlap removal, alone").
const REFUSED: usize = 6;

/// Side of a pixel, in units.
const PIXEL: f64 = 2.0;
/// Side of the smallest wrong place, in pixels.
const BLOCK: usize = 3;
/// How far a result may reach outside the area it can cover, in units: the rounding of its points.
/// Less than [`MARGIN`], so that everything nearer is compared.
const REACH: f64 = 4.0;
/// How far the pixels reach outside that area, in units.
const MARGIN: f64 = 8.0;
/// Most pixels compared per result; a larger drawing is listed as not checked.
const MAX_PIXELS: f64 = 16_000_000.0;
/// Flattening tolerance of both fills, in units.
const TOLERANCE: f64 = 0.05;
/// The grid results are rounded to, as in the editor.
const GRID: f64 = 1.0;
/// How far the copy is moved, right and up.
const MOVED: (f64, f64) = (26.0, 15.0);
/// Offset and angle of Extrude.
const EXTRUDE: (f64, f64) = (30.0, 30.0);
/// Pieces of an edge that are swept, or not, one by one.
const PIECES: u32 = 4;
/// How far beside an edge its ink is looked for, in units.
const BESIDE: f64 = 0.001;
/// Most threads, so that a run leaves room for other work on the machine.
const MAX_THREADS: usize = 5;
/// Operations without a result in time after which the run stops: their threads go on and slow down the others.
const MAX_HANGS: usize = 20;
/// Layers between two lines about the progress.
const PROGRESS: usize = 1000;
/// Most characters of the text of `--match` in the name of the report file.
const MAX_NAME: usize = 100;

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
    /// Where and how much.
    Wrong(String),
    Failed(String),
    TooLarge,
}

/// The verdict on an operation on the case with this index.
type Found = (Op, usize, Verdict);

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

/// Whether `p` is inside `polygons` with the nonzero rule.
fn has_ink(polygons: &[Polygon], p: Point) -> bool {
    let edges = polygons.iter().flat_map(|q| q.iter().zip(q.iter().cycle().skip(1)));
    let crossed = edges.filter(|(a, b)| (a.y <= p.y) != (b.y <= p.y) && a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y) > p.x);
    crossed.map(|(a, b)| if b.y > a.y { 1 } else { -1 }).sum::<i32>() != 0
}

/// The area the edges cover on their way along `sweep`, all drawn the same way round. Together with
/// the letter this is all the letter covers on that way, however thin its tips are. An edge without
/// ink on either side, as of a line drawn there and back, covers nothing.
fn swept_edges(polygons: &[Polygon], sweep: Vec2) -> Vec<Polygon> {
    let mut out = Vec::new();
    for (a, b) in polygons.iter().flat_map(|p| p.iter().zip(p.iter().cycle().skip(1))) {
        let (a, b) = if (*b - *a).cross(sweep) < 0.0 { (*b, *a) } else { (*a, *b) };
        let length = (b - a).hypot();
        if length == 0.0 {
            continue;
        }
        let beside = Vec2::new(a.y - b.y, b.x - a.x) * (BESIDE / length);
        let at = |piece: u32| a.lerp(b, f64::from(piece) / f64::from(PIECES));
        for piece in 0..PIECES {
            let (from, to) = (at(piece), at(piece + 1));
            let middle = from.midpoint(to);
            if has_ink(polygons, middle + beside) || has_ink(polygons, middle - beside) {
                out.push(vec![from, to, to + sweep, from + sweep]);
            }
        }
    }
    out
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
        let r = area.inflate(MARGIN, MARGIN);
        let (width, height) = ((r.width() / PIXEL).ceil() + 1.0, (r.height() / PIXEL).ceil() + 1.0);
        (width * height <= MAX_PIXELS).then_some(Self { x0: r.x0, y0: r.y0, width: width as usize, height: height as usize })
    }

    /// The pixels whose centres are inside `polygons`, with the nonzero rule.
    fn fill(&self, polygons: &[Polygon]) -> Vec<bool> {
        let stride = self.width + 1;
        let first = |v: f64, origin: f64, len: usize| ((v - origin) / PIXEL - 0.5).ceil().clamp(0.0, len as f64) as usize;
        let mut turns = vec![0i32; stride * self.height];
        for p in polygons {
            for (i, a) in p.iter().enumerate() {
                let b = p[(i + 1) % p.len()];
                let turn = if b.y > a.y { 1 } else { -1 };
                let rows = first(a.y.min(b.y), self.y0, self.height)..first(a.y.max(b.y), self.y0, self.height);
                for row in rows {
                    let y = self.y0 + (row as f64 + 0.5) * PIXEL;
                    let x = a.x + (y - a.y) * (b.x - a.x) / (b.y - a.y);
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

    /// The places where a whole block of pixels differs; `None` when there is none.
    fn difference(&self, a: &[bool], b: &[bool]) -> Option<String> {
        let differs: Vec<bool> = a.iter().zip(b).map(|(x, y)| x != y).collect();
        let pixels = differs.iter().filter(|d| **d).count();
        if pixels < BLOCK * BLOCK {
            return None;
        }
        let block = |x: usize, y: usize| (y..y + BLOCK).all(|row| differs[row * self.width + x..][..BLOCK].iter().all(|d| *d));
        let rows = 0..=self.height.saturating_sub(BLOCK);
        let corners = rows.flat_map(|y| (0..=self.width.saturating_sub(BLOCK)).map(move |x| (x, y)));
        let mut places = corners.filter(|(x, y)| block(*x, *y));
        let (x, y) = places.next()?;
        let middle = |origin: f64, corner: usize| (origin + (corner as f64 + BLOCK as f64 / 2.0) * PIXEL).round() as i64;
        let (x, y) = (middle(self.x0, x), middle(self.y0, y));
        Some(format!("wrong in {} places, the first at {x}, {y}; {pixels} pixels differ", places.count() + 1))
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
    // `polygons` leaves such contours out.
    if let Some(broken) = out.iter().find(|c| !c.closed || c.to_bez().is_err()) {
        let why = broken.to_bez().err().map_or("it is open".to_string(), |e| e.to_string());
        return Verdict::Wrong(format!("wrong: a contour of the result makes no shape: {why}"));
    }
    let (pa, pb, result) = (polygons(a), polygons(b), polygons(out));
    let (sin, cos) = EXTRUDE.1.to_radians().sin_cos();
    let sweep = if op == Op::Extrude { Vec2::new(EXTRUDE.0 * cos, EXTRUDE.0 * sin) } else { Vec2::ZERO };
    let Some(input) = [bounds(&pa), bounds(&pb)].into_iter().flatten().reduce(|x, y| x.union(y)) else {
        return if result.is_empty() { Verdict::Right } else { Verdict::Wrong("wrong: a shape out of nothing".into()) };
    };
    let area = input.union(input + sweep);
    let reach = area.inflate(REACH, REACH);
    if let Some(p) = result.iter().flatten().find(|p| !reach.contains(**p)) {
        return Verdict::Wrong(format!("wrong: reaches {:.0}, {:.0}, outside the area it can cover", p.x, p.y));
    }
    let Some(raster) = Raster::new(area) else { return Verdict::TooLarge };
    let first = raster.fill(&pa);
    let want: Vec<bool> = match op {
        Op::Union | Op::UnionMoved => raster.fill(&[pa, pb].concat()),
        Op::Subtract | Op::SubtractMoved => first.iter().zip(raster.fill(&pb)).map(|(x, y)| *x && !y).collect(),
        Op::Intersect | Op::IntersectMoved => first.iter().zip(raster.fill(&pb)).map(|(x, y)| *x && y).collect(),
        Op::Extrude => {
            let swept = raster.fill(&swept_edges(&pa, sweep));
            swept.iter().zip(&first).map(|(s, letter)| *s && !letter).collect()
        }
    };
    raster.difference(&want, &raster.fill(&result)).map_or(Verdict::Right, Verdict::Wrong)
}

/// Runs `op` on a layer and judges its result; `None` where the layer has too few contours for it.
fn check(op: Op, contours: &[Contour]) -> Option<Verdict> {
    let (a, b) = sides(op, contours)?;
    let given = (a.clone(), b.clone());
    Some(match timed(move || result(op, &given.0, &given.1)) {
        Ok(Ok(out)) => verdict(op, &a, &b, &out),
        Ok(Err(e)) => Verdict::Failed(e.to_string()),
        Err(Stopped::Panic(message)) => Verdict::Failed(format!("panicked: {message}")),
        Err(Stopped::Hang) => hung(),
    })
}

fn hung() -> Verdict {
    Verdict::Failed(format!("no result after {} seconds", TIMEOUT.as_secs()))
}

/// [`check`], with a panic of the check itself as a failure, so that it doesn't end the run.
fn guarded(op: Op, contours: &[Contour]) -> Option<Verdict> {
    catch_unwind(AssertUnwindSafe(|| check(op, contours))).unwrap_or_else(|panic| {
        let message = glyphcraft_engine::guard::panic_message(panic.as_ref());
        Some(Verdict::Failed(format!("the check panicked: {message}")))
    })
}

/// What became of the fonts of a run. A source is named by its path in the corpus folder.
#[derive(Default)]
pub struct Sources {
    /// What [`missing`] found.
    pub missing: Vec<String>,
    /// Sources that did not load, and why.
    pub unread: Vec<(String, String)>,
    /// Sources that loaded and have no layer to check.
    pub empty: Vec<String>,
    /// What the readers left out or changed.
    pub warnings: Vec<String>,
    /// Layers in all, with and without closed paths.
    pub layers: usize,
    /// Closed paths left out of their layer: they make no outline, or [`is_damaged_test_case`].
    pub unreadable_paths: usize,
}

/// The parts of the comparison set and the families that `filter` selects and `sources` has
/// nothing of. A filter for single test cases selects no part.
pub fn missing(corpus: &Path, sources: &[PathBuf], filter: Option<&str>) -> Vec<String> {
    let selected = SET.iter().chain(FAMILIES).filter(|part| filter.is_none_or(|f| part.contains(f)));
    let absent = selected.filter(|part| {
        let path = corpus.join(part);
        !sources.iter().any(|s| s.starts_with(&path))
    });
    absent.map(|part| part.to_string()).collect()
}

fn is_test_case(source: &str) -> bool {
    Path::new(source).starts_with(TEST_CASES)
}

/// Whether `contour` is a path of a compiler test case that no operation can read, damaged on
/// purpose. In a real font the operations get such a path, and their failure fails the run.
pub fn is_damaged_test_case(source: &str, contour: &Contour) -> bool {
    is_test_case(source) && contour.to_bez().is_err()
}

impl Sources {
    /// Why the run fails whatever the results are. Of the compiler test cases, [`REFUSED`] may stay
    /// unread, and any may have nothing to check.
    fn failures(&self) -> Vec<String> {
        let mut out: Vec<String> = self.missing.iter().map(|f| format!("{f} is missing (`cargo xtask corpus --fetch`)")).collect();
        let refused = self.unread.iter().filter(|(source, _)| is_test_case(source)).count();
        if refused > REFUSED {
            out.push(format!("{refused} compiler test cases did not load, {REFUSED} are known"));
        }
        out.extend(self.unread.iter().filter(|(source, _)| !is_test_case(source)).map(|(source, _)| format!("{source} did not load")));
        out.extend(self.empty.iter().filter(|source| !is_test_case(source)).map(|source| format!("{source} has no layer to check")));
        out
    }
}

pub struct Report {
    /// Headings, each with its lines.
    sections: Vec<(String, Vec<String>)>,
    /// Why the run fails; empty when it passes.
    pub failures: Vec<String>,
}

impl Report {
    /// The report with at most `most` lines under each heading.
    pub fn text(&self, most: usize) -> String {
        let mut out = String::new();
        for (heading, lines) in &self.sections {
            writeln!(out, "{heading}").ok();
            for line in lines.iter().take(most) {
                writeln!(out, "  {line}").ok();
            }
            if lines.len() > most {
                writeln!(out, "  and {} more", lines.len() - most).ok();
            }
        }
        out
    }
}

/// Counts and lists what was found, and decides whether the run passes.
fn report(sources: &Sources, cases: &[Case], found: &[Found]) -> Report {
    let mut by_op: BTreeMap<Op, [usize; 4]> = BTreeMap::new();
    let mut lines = Vec::new();
    for (op, i, verdict) in found {
        let [right, wrong, failed, large] = by_op.entry(*op).or_default();
        let (count, what) = match verdict {
            Verdict::Right => (right, None),
            Verdict::Wrong(what) => (wrong, Some(what.clone())),
            Verdict::Failed(e) => (failed, Some(format!("failed: {e}"))),
            Verdict::TooLarge => (large, Some("too large to check".to_string())),
        };
        *count += 1;
        let name = cases.get(*i).map_or("?", |c| c.name.as_str());
        lines.extend(what.map(|what| format!("{op:?}, {name}: {what}")));
    }

    let mut sections =
        vec![(format!("checked {} layers of {}, unreadable paths {}", cases.len(), sources.layers, sources.unreadable_paths), Vec::new())];
    let unread: Vec<String> = sources.unread.iter().map(|(source, why)| format!("{source}: {why}")).collect();
    let lists = [("missing", &sources.missing), ("not loaded", &unread), ("warnings while loading", &sources.warnings)];
    sections.extend(lists.into_iter().filter(|(_, list)| !list.is_empty()).map(|(what, list)| (format!("{what}: {}", list.len()), list.clone())));
    for (op, [right, wrong, failed, large]) in &by_op {
        let op = format!("{op:?}");
        sections.push((format!("{op:<15} right {right}, wrong {wrong}, failed {failed}, too large to check {large}"), Vec::new()));
    }
    if !lines.is_empty() {
        sections.push((format!("results that are not right: {}", lines.len()), lines));
    }

    let mut failures = sources.failures();
    if found.is_empty() {
        failures.push("no layer to check".into());
    }
    let (wrong, failed) = by_op.values().fold((0usize, 0usize), |sum, [_, wrong, failed, _]| (sum.0 + wrong, sum.1 + failed));
    if wrong + failed > 0 {
        failures.push(format!("{wrong} results are wrong, {failed} operations failed"));
    }
    Report { sections, failures }
}

/// Checks every operation on every case.
pub fn run(sources: &Sources, cases: &[Case]) -> Report {
    for failure in sources.failures() {
        eprintln!("overlap: this run will fail: {failure}");
    }
    eprintln!("overlap: checking {} layers", cases.len());
    let (next, done, hangs) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
    let found: Mutex<Vec<Found>> = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(1, usize::from).min(MAX_THREADS);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while hangs.load(Ordering::Relaxed) < MAX_HANGS {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(case) = cases.get(i) else { break };
                    let verdicts: Vec<Found> = OPS.iter().filter_map(|op| Some((*op, i, guarded(*op, &case.contours)?))).collect();
                    // Also at once: a run that is killed writes no report.
                    for (op, _, verdict) in verdicts.iter().filter(|(_, _, verdict)| *verdict != Verdict::Right) {
                        eprintln!("overlap: {op:?}, {}: {verdict:?}", case.name);
                    }
                    hangs.fetch_add(verdicts.iter().filter(|(_, _, verdict)| *verdict == hung()).count(), Ordering::Relaxed);
                    found.lock().unwrap_or_else(PoisonError::into_inner).extend(verdicts);
                    let done = done.fetch_add(1, Ordering::Relaxed) + 1;
                    if done.is_multiple_of(PROGRESS) {
                        eprintln!("overlap: {done} of {} layers", cases.len());
                    }
                }
            });
        }
    });
    let mut found = found.into_inner().unwrap_or_else(PoisonError::into_inner);
    found.sort();
    let mut report = report(sources, cases, &found);
    if hangs.into_inner() >= MAX_HANGS {
        report.failures.push(format!("stopped after {} layers: too many operations gave no result in time", done.into_inner()));
    }
    report
}

/// The name of the report file, one for each text of `--match`, so that runs side by side keep
/// their reports.
pub fn file_name(filter: Option<&str>) -> String {
    let safe = |c: char| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' };
    filter.map_or("check.txt".into(), |f| format!("check-{}.txt", f.chars().take(MAX_NAME).map(safe).collect::<String>()))
}

#[cfg(test)]
mod tests {
    use glyphcraft_geom::BezPath;
    use glyphcraft_pathops::NodeKind;

    use super::*;

    fn contours(svg: &str) -> Vec<Contour> {
        contours_from_bez(&BezPath::from_svg(svg).unwrap())
    }

    fn case(name: &str, svg: &str) -> Case {
        Case { name: name.into(), contours: contours(svg) }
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
    fn thin_tips_and_counters_extrude_right_whichever_way_they_are_drawn() {
        let tip = "M1000,0 L1000,50 L1010,0 Z";
        let long_tips = "M100,0 L200,8000 L300,-4000 Z";
        let frame = "M0,0 L0,300 L300,300 L300,0 Z M100,100 L200,100 L200,200 L100,200 Z";
        for svg in [tip, long_tips, frame] {
            let drawn = contours(svg);
            let reversed: Vec<Contour> = drawn.iter().map(|c| c.reversed().unwrap()).collect();
            assert_eq!(check(Op::Extrude, &drawn), Some(Verdict::Right), "{svg}");
            assert_eq!(check(Op::Extrude, &reversed), Some(Verdict::Right), "{svg}, reversed");
        }
    }

    #[test]
    fn an_edge_without_ink_casts_no_shadow() {
        let line = contours("M0,0 L0,300 Z");
        assert_eq!(verdict(Op::Extrude, &line, &[], &[]), Verdict::Right);
        assert_eq!(check(Op::Extrude, &line), Some(Verdict::Right));
        let shadow = contours("M0,0 L26,15 L26,315 L0,300 Z");
        assert!(matches!(verdict(Op::Extrude, &line, &[], &shadow), Verdict::Wrong(_)));
        // The lower edge goes on to the right of the square and comes back.
        let square = contours("M0,0 L0,200 L200,200 L200,0 Z");
        let spur = contours("M0,0 L0,200 L200,200 L200,0 L400,0 Z");
        let shadow = result(Op::Extrude, &square, &[]).unwrap();
        assert_eq!(verdict(Op::Extrude, &spur, &[], &shadow), Verdict::Right);
    }

    #[test]
    fn a_damaged_path_is_left_out_of_compiler_test_cases_only() {
        let whole = contours(CROSS).remove(1);
        let mut damaged = whole.clone();
        // A line node after off-curve nodes.
        let curve = damaged.nodes.iter_mut().find(|n| n.kind == NodeKind::Curve).unwrap();
        curve.kind = NodeKind::Line;
        let test_case = "fontc/resources/testdata/glyphs3/a.glyphs";
        assert!(is_damaged_test_case(test_case, &damaged));
        assert!(!is_damaged_test_case(test_case, &whole));
        assert!(!is_damaged_test_case(FAMILIES[0], &damaged));
        assert!(matches!(check(Op::Union, &[damaged]), Some(Verdict::Failed(_))));
    }

    #[test]
    fn a_wrong_result_says_where_and_only_a_large_input_is_too_large() {
        let cross = contours(CROSS);
        let with = |svg: &str| [cross.clone(), contours(svg)].concat();
        let square = with("M300,20 L340,20 L340,60 L300,60 Z");
        let what = "wrong in 324 places, the first at 303, 23; 400 pixels differ";
        assert_eq!(verdict(Op::Union, &cross, &[], &square), Verdict::Wrong(what.into()));
        // Too thin to cover a pixel, and farther out than any raster reaches.
        let spike = with("M400,150 L900000,150 L400,151 Z");
        for op in OPS {
            let (a, b) = sides(op, &cross).unwrap();
            let Verdict::Wrong(what) = verdict(op, &a, &b, &spike) else { panic!("{op:?}: the spike passes") };
            assert!(what.contains("reaches 900000, 150"), "{op:?}: {what}");
        }
        // Contours that make no shape: beyond the largest coordinate, and open.
        let mut open = square.clone();
        open[0].closed = false;
        for broken in [with("M400,150 L2000000,150 L400,151 Z"), open] {
            let Verdict::Wrong(what) = verdict(Op::Union, &cross, &[], &broken) else { panic!("a broken contour passes") };
            assert!(what.contains("makes no shape"), "{what}");
        }
        assert!(matches!(verdict(Op::Union, &[], &[], &cross), Verdict::Wrong(_)));
        assert_eq!(verdict(Op::Union, &[], &[], &[]), Verdict::Right);
        let far = contours("M0,0 L900000,0 L900000,900000 Z");
        assert_eq!(verdict(Op::Union, &far, &[], &far), Verdict::TooLarge);
    }

    #[test]
    fn a_wrong_or_failed_result_or_a_lost_font_fails_the_run() {
        let cases = [case("cross", CROSS), case("bar", CROSS)];
        let right = [(Op::Union, 0, Verdict::Right)];
        let fails = |sources: &Sources, found: &[Found]| report(sources, &cases, found).failures.join("; ");
        let fine = Sources::default();
        assert_eq!(fails(&fine, &right), "");
        assert_eq!(fails(&fine, &[]), "no layer to check");
        for (verdict, line, passes) in [
            (Verdict::Wrong("wrong in 2 places".into()), "Subtract, bar: wrong in 2 places", false),
            (Verdict::Failed("no".into()), "Subtract, bar: failed: no", false),
            (Verdict::TooLarge, "Subtract, bar: too large to check", true),
        ] {
            let report = report(&fine, &cases, &[(Op::Union, 0, Verdict::Right), (Op::Subtract, 1, verdict)]);
            assert_eq!(report.failures.is_empty(), passes, "{line}");
            assert!(report.text(25).contains(line), "{}", report.text(25));
        }

        let gone = Sources { missing: vec![FAMILIES[0].into()], ..Sources::default() };
        assert!(fails(&gone, &right).contains("Inter-Italic.glyphspackage is missing"));
        let unread = |source: &str, count: usize| Sources { unread: vec![(source.into(), "no".into()); count], ..Sources::default() };
        assert_eq!(fails(&unread("fontc/resources/testdata/a.glyphs", REFUSED), &right), "");
        assert_ne!(fails(&unread("fontc/resources/testdata/a.glyphs", REFUSED + 1), &right), "");
        assert_ne!(fails(&unread(FAMILIES[0], 1), &right), "");
        let empty = |source: &str| Sources { empty: vec![source.into()], ..Sources::default() };
        assert_eq!(fails(&empty("fontc/resources/testdata/a.glyphs"), &right), "");
        assert_ne!(fails(&empty(FAMILIES[0]), &right), "");

        let report = run(&fine, &cases);
        assert!(report.failures.is_empty() && report.text(25).contains("Extrude         right 2, wrong 0, failed 0"), "{}", report.text(25));
    }

    #[test]
    fn a_selected_part_without_a_source_is_missing() {
        let corpus = Path::new("corpus");
        let oswald = "oswald/sources/Oswald.glyphs";
        let there = |parts: &[&str]| parts.iter().map(|p| corpus.join(p)).collect::<Vec<_>>();
        let with_families = |parts: &[&str]| [there(parts), there(FAMILIES)].concat();
        let test_case = "fontc/resources/testdata/glyphs3/a.glyphs";
        assert_eq!(missing(corpus, &with_families(&[test_case, oswald]), None), Vec::<String>::new());
        assert_eq!(missing(corpus, &with_families(&[oswald]), None), [TEST_CASES]);
        assert_eq!(missing(corpus, &there(&[test_case]), Some("oswald")), [oswald]);
        assert_eq!(missing(corpus, &[], Some("newsreader")).len(), 2);
        assert_eq!(missing(corpus, &there(&[test_case]), Some("glyphs3/a")), Vec::<String>::new());
    }

    #[test]
    fn the_screen_is_short_and_the_file_has_every_line() {
        let sources = Sources { warnings: (0..30).map(|i| format!("warning {i}")).collect(), ..Sources::default() };
        let report = report(&sources, &[], &[]);
        assert!(report.text(25).contains("warning 24\n  and 5 more") && !report.text(25).contains("warning 25"));
        assert!(report.text(usize::MAX).contains("warning 29") && !report.text(usize::MAX).contains("more"));
        assert_eq!(file_name(None), "check.txt");
        assert_eq!(file_name(Some("../inter Roman")), "check-___inter_Roman.txt");
    }
}
