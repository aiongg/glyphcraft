//! Outline matching: where a pattern outline occurs in another outline, up to translation and,
//! when asked, flips, rotation and uniform scale (M13.15; M13.28 uses it for Find and Replace
//! Outline).
//!
//! Method: a hash of each contour's point structure (node kinds and counts) finds candidates;
//! each candidate is compared exactly after the best translation (and flip), within a tolerance.
//! A closed pattern matches whole contours (Detect Composites: the outline of a base glyph found
//! in a composite's paths). An open pattern matches a run of consecutive nodes inside a contour
//! (Find Outline: a serif found in several glyphs); its end nodes match position and on-curve
//! status only, since the segment kind of an open contour's first node means nothing.
//!
//! A flipped match is the pattern mirrored and drawn the other way round (or turned half a turn,
//! which keeps the direction): the outline a mirrored component draws once decomposed.
//!
//! With rotation or scale, the exact translations are tried first. Then each candidate's transform
//! comes from two far-apart pattern nodes (the second is the farthest from the first), every node
//! is checked roughly against it, and the least-squares fit over all matched nodes decides, within
//! the tolerance.
//!
//! Work is bounded: every node comparison, every start position and every target contour tried
//! costs one unit of a budget ([`MAX_MATCH_WORK`] for [`match_outline`]), and each call pays
//! [`MATCH_CALL_WORK`] plus one unit per pattern and target node for its setup; when the budget
//! runs out the matches found so far are returned.

use std::collections::{HashMap, HashSet};

use glyphcraft_geom::{Affine, BezPath, ParamCurve, ParamCurveNearest, PathSeg, Point, Rect, Shape, Vec2};

use crate::{Contour, NodeKind};

/// Most nodes in a pattern.
pub const MAX_PATTERN_NODES: usize = 1_024;
/// Most matches one call returns.
pub const MAX_MATCHES: usize = 100_000;
/// Node comparisons one [`match_outline`] call may make.
pub const MAX_MATCH_WORK: usize = 50_000_000;
/// What one call's setup costs beyond its nodes, in work units: indexing the target and
/// preparing the pattern allocate, which costs about as much as this many node comparisons.
pub const MATCH_CALL_WORK: usize = 64;
/// Slack added to every distance comparison, for floating-point noise.
const EPSILON: f64 = 1e-9;
/// The smallest scale a match may have when scaling is allowed.
pub const MIN_MATCH_SCALE: f64 = 0.1;
/// The largest scale a match may have when scaling is allowed.
pub const MAX_MATCH_SCALE: f64 = 10.0;

/// How to match.
#[derive(Clone, Debug, PartialEq)]
pub struct MatchOptions {
    /// Largest distance between a pattern node, moved by the match's transform, and its target
    /// node, in font units.
    pub tolerance: f64,
    /// Also try the pattern flipped horizontally, vertically and both.
    pub flips: bool,
    /// Also find the pattern turned by any angle.
    pub rotated: bool,
    /// Also find the pattern scaled evenly, from [`MIN_MATCH_SCALE`] to [`MAX_MATCH_SCALE`].
    pub scaled: bool,
    /// Stop after this many matches (at most [`MAX_MATCHES`]).
    pub max_matches: usize,
}

impl Default for MatchOptions {
    fn default() -> Self {
        Self { tolerance: 0.5, flips: false, rotated: false, scaled: false, max_matches: MAX_MATCHES }
    }
}

/// The target nodes one pattern contour matched: `len` consecutive nodes of contour `contour`
/// starting at `start` (wrapping around a closed contour). A whole-contour match covers every node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MatchedRun {
    pub contour: usize,
    pub start: usize,
    pub len: usize,
}

/// One occurrence of the pattern.
#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    /// One run per pattern contour, in pattern order.
    pub runs: Vec<MatchedRun>,
    /// Maps the pattern onto the target: a translation, with the flip, rotation and scale the
    /// options allowed.
    pub transform: Affine,
    /// The largest node distance after the transform.
    pub error: f64,
}

/// A contour's point structure, the same for every start node and every translation: the
/// candidate key for whole-contour matching.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Signature {
    pub closed: bool,
    pub nodes: usize,
    /// Nodes of each kind: line, curve, quadratic curve, off-curve.
    pub kinds: [usize; 4],
}

/// The signature of `contour`.
pub fn signature(contour: &Contour) -> Signature {
    let mut kinds = [0usize; 4];
    for n in &contour.nodes {
        if let Some(slot) = kinds.get_mut(kind_slot(n.kind)) {
            *slot += 1;
        }
    }
    Signature { closed: contour.closed, nodes: contour.nodes.len(), kinds }
}

fn kind_slot(k: NodeKind) -> usize {
    match k {
        NodeKind::Line => 0,
        NodeKind::Curve => 1,
        NodeKind::QCurve => 2,
        NodeKind::OffCurve => 3,
    }
}

/// Every occurrence of `pattern` in `target`, matches not overlapping, in target order. A pattern
/// over [`MAX_PATTERN_NODES`] nodes, or empty, finds nothing.
pub fn match_outline(pattern: &[Contour], target: &[Contour], options: &MatchOptions) -> Vec<Match> {
    let mut work = MAX_MATCH_WORK;
    match_outline_within(pattern, target, options, &mut work)
}

/// [`match_outline`] with a caller's work budget, which it lowers by the work done. A budget of
/// zero afterwards means the search stopped early and more matches may exist.
pub fn match_outline_within(pattern: &[Contour], target: &[Contour], options: &MatchOptions, work: &mut usize) -> Vec<Match> {
    match_outline_where(pattern, target, options, work, &mut |_| true)
}

/// [`match_outline_within`] for the matches `keep` accepts. A match it refuses takes no nodes, so
/// one that shares nodes with it can still be found.
pub fn match_outline_where(
    pattern: &[Contour],
    target: &[Contour],
    options: &MatchOptions,
    work: &mut usize,
    keep: &mut dyn FnMut(&Match) -> bool,
) -> Vec<Match> {
    let total: usize = pattern.iter().map(|c| c.nodes.len()).sum();
    if pattern.is_empty() || total > MAX_PATTERN_NODES || pattern.iter().any(|c| c.nodes.is_empty()) {
        return Vec::new();
    }
    if !options.tolerance.is_finite() || pattern.iter().flat_map(|c| &c.nodes).any(|n| !n.point.x.is_finite() || !n.point.y.is_finite()) {
        return Vec::new();
    }
    let tol = options.tolerance.max(0.0);
    let max = options.max_matches.min(MAX_MATCHES);
    if max == 0 {
        return Vec::new();
    }
    let target_nodes = target.iter().fold(target.len(), |n, c| n.saturating_add(c.nodes.len()));
    let setup = MATCH_CALL_WORK.saturating_add(total).saturating_add(target_nodes);
    match work.checked_sub(setup) {
        Some(left) => *work = left,
        None => {
            *work = 0;
            return Vec::new();
        }
    }
    let index = TargetIndex::new(target);
    let mut search =
        Search { target, index: &index, tol, used: target.iter().map(|c| vec![false; c.nodes.len()]).collect(), out: Vec::new(), max, work, keep };
    let freedom = Freedom { rotate: options.rotated, scale: options.scaled };
    for (flip, reversed, similar) in passes(options.flips, freedom) {
        let Some(prepared) = prepare(pattern, flip, reversed) else { continue };
        search.run(&prepared, flip, similar.then_some(freedom));
        if search.out.len() >= search.max || *search.work == 0 {
            break;
        }
    }
    let mut out = search.out;
    out.sort_by_key(|m| m.runs.iter().map(|r| (r.contour, r.start)).min());
    out
}

/// What a fitted transform may do besides moving the pattern.
#[derive(Clone, Copy)]
struct Freedom {
    rotate: bool,
    scale: bool,
}

/// The passes to make, exact ones first: the flip applied to the pattern, whether its node order
/// is reversed, and whether rotation or scale is fitted.
fn passes(flips: bool, freedom: Freedom) -> Vec<(Affine, bool, bool)> {
    let similar = freedom.rotate || freedom.scale;
    let mirrors = [(Affine::FLIP_X, true), (Affine::FLIP_Y, true), (Affine::FLIP_X * Affine::FLIP_Y, false)];
    let mut v = vec![(Affine::IDENTITY, false, false)];
    if similar {
        v.push((Affine::IDENTITY, false, true));
    }
    if flips {
        v.extend(mirrors.iter().map(|&(f, reversed)| (f, reversed, false)));
        if similar {
            // With rotation, one mirror stands for all of them.
            let count = if freedom.rotate { 1 } else { mirrors.len() };
            v.extend(mirrors.iter().take(count).map(|&(f, reversed)| (f, reversed, true)));
        }
    }
    v
}

/// A pattern contour after its flip: positions, kinds, and what the candidate filters need.
struct Prepared {
    closed: bool,
    points: Vec<Point>,
    kinds: Vec<NodeKind>,
    sig: Signature,
    /// Width and height of the box around every node.
    size: (f64, f64),
}

fn prepare(pattern: &[Contour], flip: Affine, reversed: bool) -> Option<Vec<Prepared>> {
    let mut out = Vec::with_capacity(pattern.len());
    for c in pattern {
        let c = if reversed { c.reversed().ok()? } else { c.clone() };
        let points: Vec<Point> = c.nodes.iter().map(|n| flip * n.point).collect();
        out.push(Prepared {
            closed: c.closed,
            kinds: c.nodes.iter().map(|n| n.kind).collect(),
            sig: signature(&c),
            size: size(points.iter().copied())?,
            points,
        });
    }
    Some(out)
}

fn size(points: impl Iterator<Item = Point>) -> Option<(f64, f64)> {
    let mut b: Option<(f64, f64, f64, f64)> = None;
    for p in points {
        b = Some(match b {
            None => (p.x, p.y, p.x, p.y),
            Some((x0, y0, x1, y1)) => (x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)),
        });
    }
    b.map(|(x0, y0, x1, y1)| (x1 - x0, y1 - y0))
}

/// The target's closed contours by signature, and every contour's signature and size.
struct TargetIndex {
    closed: HashMap<Signature, Vec<usize>>,
    sigs: Vec<Signature>,
    sizes: Vec<Option<(f64, f64)>>,
}

impl TargetIndex {
    fn new(target: &[Contour]) -> Self {
        let sigs: Vec<Signature> = target.iter().map(signature).collect();
        let mut closed: HashMap<Signature, Vec<usize>> = HashMap::new();
        for (i, sig) in sigs.iter().enumerate() {
            if sig.closed {
                closed.entry(*sig).or_default().push(i);
            }
        }
        Self { closed, sigs, sizes: target.iter().map(|c| size(c.nodes.iter().map(|n| n.point))).collect() }
    }
}

struct Search<'a, 'w> {
    target: &'a [Contour],
    index: &'a TargetIndex,
    tol: f64,
    /// Target nodes an earlier match took.
    used: Vec<Vec<bool>>,
    out: Vec<Match>,
    max: usize,
    work: &'w mut usize,
    /// Whether a match is wanted.
    keep: &'w mut dyn FnMut(&Match) -> bool,
}

impl Search<'_, '_> {
    fn charge(&mut self, units: usize) -> bool {
        if *self.work < units {
            *self.work = 0;
            return false;
        }
        *self.work -= units;
        true
    }

    /// Finds the matches of one pattern variant. The pattern contour with the most nodes is
    /// placed first; every position it fits gives the transform the other contours must share.
    /// `similar` fits rotation or scale as well as translation.
    fn run(&mut self, pattern: &[Prepared], flip: Affine, similar: Option<Freedom>) {
        let Some((a, anchor)) = pattern.iter().enumerate().max_by_key(|(i, p)| (p.points.len(), std::cmp::Reverse(*i))) else { return };
        let base = match similar {
            // Nodes all in one place give no angle and no size.
            Some(freedom) => match Base::new(pattern, anchor, freedom) {
                Some(base) => Some(base),
                None => return,
            },
            None => None,
        };
        let target = self.target;
        for (ci, tc) in target.iter().enumerate() {
            if self.out.len() >= self.max || !self.charge(1) {
                return;
            }
            let len = tc.nodes.len();
            let starts = if anchor.closed {
                let fits = tc.closed && self.index.sigs.get(ci) == Some(&anchor.sig) && (similar.is_some() || self.size_fits(anchor, ci));
                if fits { len } else { 0 }
            } else if len < anchor.points.len() {
                0
            } else if tc.closed {
                len
            } else {
                len - anchor.points.len() + 1
            };
            // A closed contour matches once. With rotation or scale a symmetric one fits at
            // several starts, and the one that turns and scales least is taken.
            let mut best: Option<Candidate> = None;
            for start in 0..starts {
                if self.out.len() >= self.max || !self.charge(1) {
                    break;
                }
                let anchor_run = MatchedRun { contour: ci, start, len: anchor.points.len() };
                let Some(found) = self.try_start(pattern, a, anchor_run, base.as_ref()) else { continue };
                if !anchor.closed {
                    self.accept(found, flip);
                    continue;
                }
                if best.as_ref().is_none_or(|b| found.better_than(b)) {
                    best = Some(found);
                }
                if similar.is_none() {
                    break;
                }
            }
            if let Some(found) = best {
                self.accept(found, flip);
            }
        }
    }

    /// The match that puts the anchor contour (pattern contour `a`) on `anchor_run`, if every
    /// pattern contour fits.
    fn try_start(&mut self, pattern: &[Prepared], a: usize, anchor_run: MatchedRun, base: Option<&Base>) -> Option<Candidate> {
        let target = self.target;
        let anchor = pattern.get(a)?;
        let tc = target.get(anchor_run.contour)?;
        let len = tc.nodes.len();
        let guess = match base {
            None => Affine::translate(tc.nodes.get(anchor_run.start)?.point - *anchor.points.first()?),
            Some(base) => base.guess(anchor, tc, anchor_run.start, self.tol)?,
        };
        // The best transform is at most the tolerance from any node's target; a guess taken from
        // one node is twice that off, and one taken from two nodes six times.
        let limit = self.tol * if base.is_some() { 6.0 } else { 2.0 };
        let mut claimed: HashSet<(usize, usize)> = HashSet::new();
        self.fits(anchor, anchor_run, guess, limit, &claimed)?;
        claim(&mut claimed, anchor_run, len);
        // The other contours are placed by the fit over the whole anchor, whose error grows with
        // the distance from it when it turns or scales.
        let (place, limit) = match base {
            Some(base) if pattern.len() > 1 => {
                let (at, _) = similar_fit(std::slice::from_ref(anchor), target, &[anchor_run], base.freedom)?;
                (at, limit * (1.0 + base.reach))
            }
            _ => (guess, limit),
        };
        let mut runs: Vec<Option<MatchedRun>> = vec![None; pattern.len()];
        *runs.get_mut(a)? = Some(anchor_run);
        for (j, pc) in pattern.iter().enumerate() {
            if j == a {
                continue;
            }
            let run = self.find_run(pc, place, limit, base.is_some(), &claimed)?;
            claim(&mut claimed, run, target.get(run.contour).map_or(0, |c| c.nodes.len()));
            *runs.get_mut(j)? = Some(run);
        }
        let runs: Vec<MatchedRun> = runs.into_iter().flatten().collect();
        let (transform, error) = match base {
            None => {
                let (t, error) = best_translation(pattern, target, &runs)?;
                (Affine::translate(t), error)
            }
            Some(base) => similar_fit(pattern, target, &runs, base.freedom)?,
        };
        (error <= self.tol + EPSILON).then_some(Candidate { runs, claimed, transform, error })
    }

    fn accept(&mut self, found: Candidate, flip: Affine) {
        let Candidate { runs, claimed, transform, error } = found;
        let found = Match { runs, transform: transform * flip, error };
        if !(self.keep)(&found) {
            return;
        }
        for &(c, n) in &claimed {
            if let Some(u) = self.used.get_mut(c).and_then(|v| v.get_mut(n)) {
                *u = true;
            }
        }
        self.out.push(found);
    }

    /// Whether the pattern contour's box and the target contour's box have sizes a match allows.
    fn size_fits(&self, p: &Prepared, ci: usize) -> bool {
        let Some(Some((w, h))) = self.index.sizes.get(ci) else { return false };
        let slack = 2.0 * self.tol + EPSILON;
        (w - p.size.0).abs() <= slack && (h - p.size.1).abs() <= slack
    }

    /// A free run of the target that `pc` moved by `at` lands on within `limit`. `similar` says
    /// `at` may turn or scale: then box sizes rule nothing out, and of the runs within `limit`,
    /// which can be far wider than the tolerance, the nearest one is taken.
    fn find_run(&mut self, pc: &Prepared, at: Affine, limit: f64, similar: bool, claimed: &HashSet<(usize, usize)>) -> Option<MatchedRun> {
        let target = self.target;
        let index = self.index;
        let first = at * *pc.points.first()?;
        let same_sig: &[usize] = if pc.closed { index.closed.get(&pc.sig).map_or(&[], Vec::as_slice) } else { &[] };
        let count = if pc.closed { same_sig.len() } else { target.len() };
        let mut nearest: Option<(f64, MatchedRun)> = None;
        for k in 0..count {
            if !self.charge(1) {
                return None;
            }
            let ci = if pc.closed { *same_sig.get(k)? } else { k };
            if pc.closed && !similar && !self.size_fits(pc, ci) {
                continue;
            }
            let tc = target.get(ci)?;
            let len = tc.nodes.len();
            let starts = if pc.closed {
                len
            } else if len < pc.points.len() {
                0
            } else if tc.closed {
                len
            } else {
                len - pc.points.len() + 1
            };
            for start in 0..starts {
                if !self.charge(1) {
                    return None;
                }
                let near = tc.nodes.get(start).is_some_and(|n| (n.point - first).hypot() <= limit + EPSILON);
                let run = MatchedRun { contour: ci, start, len: pc.points.len() };
                if !near {
                    continue;
                }
                let Some(off) = self.fits(pc, run, at, limit, claimed) else { continue };
                if !similar {
                    return Some(run);
                }
                if nearest.is_none_or(|(least, _)| off < least) {
                    nearest = Some((off, run));
                }
            }
        }
        nearest.map(|(_, run)| run)
    }

    /// The largest distance of a node of `pc` moved by `to` from its node in `run`; `None` unless
    /// each is within `limit`, of the same kind and free.
    fn fits(&mut self, pc: &Prepared, run: MatchedRun, to: Affine, limit: f64, claimed: &HashSet<(usize, usize)>) -> Option<f64> {
        let tc = self.target.get(run.contour)?;
        let len = tc.nodes.len();
        let m = pc.points.len();
        if pc.closed && (!tc.closed || len != m) {
            return None;
        }
        if m == 0 || m > len {
            return None;
        }
        let mut largest = 0.0f64;
        for (i, (p, k)) in pc.points.iter().zip(&pc.kinds).enumerate() {
            if !self.charge(1) {
                return None;
            }
            let at = node_at(tc, run.start, i)?;
            if self.used.get(run.contour).and_then(|u| u.get(at)).copied().unwrap_or(true) || claimed.contains(&(run.contour, at)) {
                return None;
            }
            let node = tc.nodes.get(at)?;
            let end = !pc.closed && (i == 0 || i + 1 == m);
            let kind_ok = if end { node.on_curve() == (*k != NodeKind::OffCurve) } else { node.kind == *k };
            let off = (node.point - to * *p).hypot();
            if !kind_ok || off > limit + EPSILON {
                return None;
            }
            largest = largest.max(off);
        }
        Some(largest)
    }
}

/// The index of the `i`th node of a run starting at `start` in `tc`.
fn node_at(tc: &Contour, start: usize, i: usize) -> Option<usize> {
    let len = tc.nodes.len();
    let at = start.checked_add(i)?;
    if tc.closed { at.checked_rem(len) } else { (at < len).then_some(at) }
}

fn claim(claimed: &mut HashSet<(usize, usize)>, run: MatchedRun, len: usize) {
    for i in 0..run.len {
        let at = run.start.checked_add(i).and_then(|v| v.checked_rem(len));
        if let Some(at) = at {
            claimed.insert((run.contour, at));
        }
    }
}

/// A pattern contour that fits, before it is accepted.
struct Candidate {
    runs: Vec<MatchedRun>,
    claimed: HashSet<(usize, usize)>,
    /// From the flipped pattern onto the target.
    transform: Affine,
    error: f64,
}

impl Candidate {
    /// How far the transform turns and scales.
    fn change(&self) -> f64 {
        let [a, b, ..] = self.transform.as_coeffs();
        b.atan2(a).abs() + a.hypot(b).ln().abs()
    }

    fn better_than(&self, other: &Self) -> bool {
        let (mine, theirs) = (self.change(), other.change());
        mine < theirs - EPSILON || (mine <= theirs + EPSILON && self.error < other.error)
    }
}

/// The two far-apart anchor nodes a rotated or scaled match is first placed by.
struct Base {
    freedom: Freedom,
    from: usize,
    to: usize,
    /// The farthest any pattern node is from node `from`, in units of the two nodes' distance.
    reach: f64,
}

impl Base {
    fn new(pattern: &[Prepared], anchor: &Prepared, freedom: Freedom) -> Option<Self> {
        let farthest = |from: Point| anchor.points.iter().enumerate().max_by(|a, b| a.1.distance(from).total_cmp(&b.1.distance(from)));
        let (from, &p) = farthest(*anchor.points.first()?)?;
        let (to, &q) = farthest(p)?;
        let span = p.distance(q);
        if !(span.is_finite() && span > EPSILON) {
            return None;
        }
        let reach = pattern.iter().flat_map(|c| &c.points).map(|r| r.distance(p)).fold(0.0, f64::max) / span;
        reach.is_finite().then_some(Self { freedom, from, to, reach })
    }

    /// The transform that takes the two nodes to their places in `tc` when the run starts at
    /// `start`; `None` when their distance or direction rules the start out.
    fn guess(&self, anchor: &Prepared, tc: &Contour, start: usize, tol: f64) -> Option<Affine> {
        let (p, q) = (*anchor.points.get(self.from)?, *anchor.points.get(self.to)?);
        let tp = tc.nodes.get(node_at(tc, start, self.from)?)?.point;
        let tq = tc.nodes.get(node_at(tc, start, self.to)?)?.point;
        let (d, e) = (q - p, tq - tp);
        if !self.freedom.scale && (e.hypot() - d.hypot()).abs() > 2.0 * tol + EPSILON {
            return None;
        }
        let (re, im) = constrain(d.dot(e) / d.hypot2(), d.cross(e) / d.hypot2(), self.freedom)?;
        let t = tp - Point::new(re * p.x - im * p.y, im * p.x + re * p.y);
        Some(Affine::new([re, im, -im, re, t.x, t.y]))
    }
}

/// The rotation and scale `re + i·im` cut down to what `freedom` allows; `None` when nothing
/// sensible is left (a half turn when rotation is not allowed, or no size).
fn constrain(re: f64, im: f64, freedom: Freedom) -> Option<(f64, f64)> {
    let (re, im) = if freedom.rotate { (re, im) } else { (re, 0.0) };
    let size = re.hypot(im);
    if !(size.is_finite() && size > EPSILON) || (!freedom.rotate && re <= 0.0) {
        return None;
    }
    Some(if freedom.scale { (re, im) } else { (re / size, im / size) })
}

/// `v`, or the whole number it differs from only by floating-point noise.
fn snap(v: f64) -> f64 {
    let whole = v.round();
    if (v - whole).abs() <= EPSILON { whole } else { v }
}

/// The rotation, scale and translation that bring the pattern's nodes closest to the runs' nodes
/// (least squares, then the middle of the spread of what is left), and the largest node distance
/// after it. `None` when the scale is out of range.
fn similar_fit(pattern: &[Prepared], target: &[Contour], runs: &[MatchedRun], freedom: Freedom) -> Option<(Affine, f64)> {
    let mut pairs = Vec::new();
    for (pc, run) in pattern.iter().zip(runs) {
        let tc = target.get(run.contour)?;
        for (i, p) in pc.points.iter().enumerate() {
            pairs.push((*p, tc.nodes.get(node_at(tc, run.start, i)?)?.point));
        }
    }
    let n = pairs.len() as f64;
    let (ps, qs) = pairs.iter().fold((Vec2::ZERO, Vec2::ZERO), |(a, b), (p, q)| (a + p.to_vec2(), b + q.to_vec2()));
    let (pm, qm) = (ps / n, qs / n);
    let (mut re, mut im, mut norm) = (0.0, 0.0, 0.0);
    for (p, q) in &pairs {
        let (d, e) = (p.to_vec2() - pm, q.to_vec2() - qm);
        re += d.dot(e);
        im += d.cross(e);
        norm += d.hypot2();
    }
    let (re, im) = constrain(re / norm, im / norm, freedom)?;
    let (re, im) = (snap(re), snap(im));
    let size = re.hypot(im);
    if !(MIN_MATCH_SCALE - EPSILON..=MAX_MATCH_SCALE + EPSILON).contains(&size) {
        return None;
    }
    let linear = Affine::new([re, im, -im, re, 0.0, 0.0]);
    let offsets: Vec<Vec2> = pairs.iter().map(|(p, q)| *q - linear * *p).collect();
    let (t, error) = middle(&offsets)?;
    Some((Affine::new([re, im, -im, re, snap(t.x), snap(t.y)]), error))
}

/// The translation that brings the runs' nodes closest to the pattern's (the middle of the
/// spread of node offsets on each axis), and the largest node distance after it.
fn best_translation(pattern: &[Prepared], target: &[Contour], runs: &[MatchedRun]) -> Option<(Vec2, f64)> {
    let mut offsets = Vec::new();
    for (pc, run) in pattern.iter().zip(runs) {
        let tc = target.get(run.contour)?;
        for (i, p) in pc.points.iter().enumerate() {
            let node = tc.nodes.get(node_at(tc, run.start, i)?)?;
            offsets.push(node.point - *p);
        }
    }
    middle(&offsets)
}

/// The middle of the spread of `offsets` on each axis, and the largest distance from it.
fn middle(offsets: &[Vec2]) -> Option<(Vec2, f64)> {
    let first = *offsets.first()?;
    let (mut x0, mut y0, mut x1, mut y1) = (first.x, first.y, first.x, first.y);
    for d in offsets {
        (x0, y0, x1, y1) = (x0.min(d.x), y0.min(d.y), x1.max(d.x), y1.max(d.y));
    }
    let t = Vec2::new((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let error = offsets.iter().map(|d| (*d - t).hypot()).fold(0.0, f64::max);
    error.is_finite().then_some((t, error))
}

// ── Fused outlines ──────────────────────────────────────────────────────────────────────────────
//
// Overlap removal fuses an attachment into the outline it touches (an ogonek into the foot of
// an `A`, a bar across the stem of an `h`), so neither part's contours survive whole. The nodes
// away from the join keep their places, though, and the join adds only intersection nodes,
// which lie on both parts' outlines. [`partial_offset`] finds a part from the nodes that kept
// their places; [`fused_fits`] decides whether two placed parts, filled together, draw the
// target.

/// How far an intersection node may lie from the outlines it joins, beyond the tolerance: an
/// exported outline rounds the computed crossing to the grid.
pub const JOIN_SLACK: f64 = 1.0;

/// Whether every node of `contours` has finite coordinates.
fn finite(contours: &[Contour]) -> bool {
    contours.iter().flat_map(|c| &c.nodes).all(|n| n.point.x.is_finite() && n.point.y.is_finite())
}

/// The on-curve nodes of `contours` moved by `offset`.
fn on_curve(contours: &[Contour], offset: Vec2) -> Vec<Point> {
    contours.iter().flat_map(|c| &c.nodes).filter(|n| n.on_curve()).map(|n| n.point + offset).collect()
}

/// A grid of points for "is there one within `cell / 2`" lookups.
struct PointGrid {
    cell: f64,
    cells: HashMap<(i64, i64), Vec<usize>>,
    points: Vec<Point>,
}

impl PointGrid {
    fn new(points: Vec<Point>, tolerance: f64) -> Self {
        let cell = (2.0 * tolerance).max(1.0);
        let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (i, p) in points.iter().enumerate() {
            cells.entry(Self::key(*p, cell)).or_default().push(i);
        }
        Self { cell, cells, points }
    }

    /// Coordinates are finite and within the model's limits, so the casts saturate at worst.
    fn key(p: Point, cell: f64) -> (i64, i64) {
        ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64)
    }

    /// The point nearest to `p` within `tolerance`.
    fn near(&self, p: Point, tolerance: f64) -> Option<Point> {
        let (cx, cy) = Self::key(p, self.cell);
        let mut best: Option<(f64, Point)> = None;
        for dx in -1..=1i64 {
            for dy in -1..=1i64 {
                let Some(list) = self.cells.get(&(cx.saturating_add(dx), cy.saturating_add(dy))) else { continue };
                for &i in list {
                    let Some(&q) = self.points.get(i) else { continue };
                    let d = (q - p).hypot();
                    if d <= tolerance + EPSILON && best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, q));
                    }
                }
            }
        }
        best.map(|(_, q)| q)
    }
}

/// Where `part` lies in `target` when another outline may have been fused into it: the
/// translation that puts the most on-curve nodes of `part` within `tolerance` of an on-curve
/// node of `target`, refined to the middle of those nodes' offsets, and how
/// many nodes it puts there. `None` when no translation puts two nodes there or the work runs
/// out. Node kinds are not compared: they change where a contour is drawn the other way round.
/// Costs one unit per pair of on-curve nodes compared.
pub fn partial_offset(part: &[Contour], target: &[Contour], tolerance: f64, work: &mut usize) -> Option<(Vec2, usize)> {
    if !tolerance.is_finite() || tolerance < 0.0 || !finite(part) || !finite(target) {
        return None;
    }
    let pts = on_curve(part, Vec2::ZERO);
    let grid = PointGrid::new(on_curve(target, Vec2::ZERO), tolerance);
    let pairs = pts.len().saturating_mul(grid.points.len()).saturating_add(MATCH_CALL_WORK);
    *work = work.checked_sub(pairs)?;
    let cell = grid.cell;
    // Votes per offset cell: count and sum of the offsets in it.
    let mut votes: HashMap<(i64, i64), (usize, Vec2)> = HashMap::new();
    for &p in &pts {
        for &q in &grid.points {
            let d = q - p;
            let slot = votes.entry(PointGrid::key(d.to_point(), cell)).or_insert((0, Vec2::ZERO));
            slot.0 += 1;
            slot.1 += d;
        }
    }
    let mut top: Vec<(usize, Vec2)> = votes.into_values().filter(|(n, _)| *n >= 2).collect();
    // Most votes first; the offset breaks ties so the order does not depend on the hash.
    top.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.x.total_cmp(&b.1.x)).then(a.1.y.total_cmp(&b.1.y)));
    let mut best: Option<(Vec2, usize)> = None;
    for &(n, sum) in top.iter().take(4) {
        let mut offset = sum / n as f64;
        let mut count = 0;
        // Twice: count at the cell's mean, then at the mean of the nodes that agreed.
        for _ in 0..2 {
            *work = work.checked_sub(pts.len())?;
            let (mut agreed, mut total) = (0usize, Vec2::ZERO);
            for &p in &pts {
                if let Some(q) = grid.near(p + offset, 2.0 * tolerance) {
                    agreed += 1;
                    total += q - p;
                }
            }
            if agreed == 0 {
                break;
            }
            offset = total / agreed as f64;
            count = pts.iter().filter(|&&p| grid.near(p + offset, tolerance).is_some()).count();
        }
        if count >= 2 && best.is_none_or(|(_, c)| count > c) {
            best = Some((offset, count));
        }
    }
    best
}

/// How many on-curve nodes of `part`, moved by `offset`, lie within `tolerance` of an on-curve
/// node of `target`. Costs one unit per node of either.
pub fn coinciding(part: &[Contour], offset: Vec2, target: &[Contour], tolerance: f64, work: &mut usize) -> usize {
    let pts = on_curve(part, offset);
    let grid = PointGrid::new(on_curve(target, Vec2::ZERO), tolerance);
    let Some(left) = work.checked_sub(pts.len().saturating_add(grid.points.len())) else {
        *work = 0;
        return 0;
    };
    *work = left;
    pts.iter().filter(|&&p| grid.near(p, tolerance).is_some()).count()
}

/// An outline's segments with their boxes, for distance and inside tests.
struct Outline {
    path: BezPath,
    segs: Vec<(PathSeg, Rect)>,
}

impl Outline {
    fn new(contours: &[Contour], offset: Vec2) -> Option<Self> {
        let mut path = BezPath::new();
        for c in contours {
            let mut c = c.clone();
            for n in &mut c.nodes {
                n.point += offset;
            }
            path.extend(c.to_bez().ok()?.elements().iter().copied());
        }
        let segs = path.segments().map(|s| (s, s.bounding_box())).collect();
        Some(Self { path, segs })
    }

    /// Whether some segment passes within `limit` of `p`.
    fn near(&self, p: Point, limit: f64) -> bool {
        self.segs.iter().any(|(s, b)| b.inflate(limit, limit).contains(p) && s.nearest(p, 1e-3).distance_sq <= (limit + EPSILON) * (limit + EPSILON))
    }

    /// Whether `p` is filled (nonzero rule) and more than `limit` from the outline.
    fn inside(&self, p: Point, limit: f64) -> bool {
        self.path.winding(p) != 0 && !self.near(p, limit)
    }

    fn area(&self) -> f64 {
        self.path.area().abs()
    }
}

/// Whether `a` moved by `offset_a` and `b` moved by `offset_b`, filled together with the nonzero
/// rule, draw the closed contours `target` within `tolerance`:
/// - every on-curve node of `target`, and the middle of every segment, lies on the outline of
///   one part, outside the other or on its outline too (a join), within the tolerance plus
///   [`JOIN_SLACK`];
/// - every on-curve node of either part that the other does not cover lies within the tolerance
///   of an on-curve node of `target`, or on the other part's outline (a join), and the middle of
///   every uncovered segment lies on the target's outline; each part shows at least one node;
/// - the target's area is at least the larger part's and at most both parts' together.
///
/// Costs one unit per point tested times the segments of the outline it is tested against.
pub fn fused_fits(a: &[Contour], offset_a: Vec2, b: &[Contour], offset_b: Vec2, target: &[Contour], tolerance: f64, work: &mut usize) -> bool {
    let offsets_ok = [offset_a, offset_b].iter().all(|o| o.x.is_finite() && o.y.is_finite());
    if !tolerance.is_finite() || tolerance < 0.0 || !offsets_ok || target.iter().any(|c| !c.closed) || !finite(a) || !finite(b) || !finite(target) {
        return false;
    }
    let (Some(oa), Some(ob), Some(ot)) = (Outline::new(a, offset_a), Outline::new(b, offset_b), Outline::new(target, Vec2::ZERO)) else {
        return false;
    };
    let nodes = |cs: &[Contour]| cs.iter().map(|c| c.nodes.len()).sum::<usize>();
    let tests = nodes(a).saturating_add(nodes(b)).saturating_add(nodes(target)).saturating_mul(2);
    let segs = oa.segs.len().saturating_add(ob.segs.len()).saturating_add(ot.segs.len());
    let Some(left) = work.checked_sub(tests.saturating_mul(segs)) else {
        *work = 0;
        return false;
    };
    *work = left;
    let join = tolerance + JOIN_SLACK;
    // A point of the filled union's outline: on one part's outline and not inside the other.
    let on_union = |p: Point| (oa.near(p, join) && !ob.inside(p, join)) || (ob.near(p, join) && !oa.inside(p, join));
    let mids = |o: &Outline| o.segs.iter().map(|(s, _)| s.eval(0.5)).collect::<Vec<_>>();
    if !on_curve(target, Vec2::ZERO).iter().all(|&p| on_union(p)) || !mids(&ot).iter().all(|&p| on_union(p)) {
        return false;
    }
    let targets = PointGrid::new(on_curve(target, Vec2::ZERO), tolerance);
    // Every uncovered node and segment middle of `part` is on the target; returns how many nodes show.
    let shows = |part: &[Contour], offset: Vec2, this: &Outline, other: &Outline| -> Option<usize> {
        let mut shown = 0usize;
        for p in on_curve(part, offset) {
            if other.inside(p, join) {
                continue;
            }
            if targets.near(p, tolerance).is_none() && !(other.near(p, join) && ot.near(p, join)) {
                return None;
            }
            shown += 1;
        }
        mids(this).into_iter().filter(|&p| !other.inside(p, join)).all(|p| ot.near(p, join)).then_some(shown)
    };
    let (Some(sa), Some(sb)) = (shows(a, offset_a, &oa, &ob), shows(b, offset_b, &ob, &oa)) else { return false };
    if sa == 0 || sb == 0 {
        return false;
    }
    let slack = join * ot.path.perimeter(1e-3);
    let (area_a, area_b, area_t) = (oa.area(), ob.area(), ot.area());
    area_t + slack >= area_a.max(area_b) && area_t <= area_a + area_b + slack
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use crate::Node;

    fn poly(points: &[(f64, f64)]) -> Contour {
        Contour::new(true, points.iter().map(|&(x, y)| Node::new(Point::new(x, y), NodeKind::Line)).collect())
    }

    fn moved(c: &Contour, a: Affine) -> Contour {
        let mut c = c.clone();
        for n in &mut c.nodes {
            n.point = a * n.point;
        }
        c
    }

    /// An L shape with no symmetry.
    fn ell() -> Contour {
        poly(&[(0.0, 0.0), (100.0, 0.0), (100.0, 20.0), (20.0, 20.0), (20.0, 150.0), (0.0, 150.0)])
    }

    #[test]
    fn finds_a_translated_two_contour_pattern_whatever_the_start_node() {
        let square = poly(&[(200.0, 0.0), (240.0, 0.0), (240.0, 40.0), (200.0, 40.0)]);
        let pattern = [ell(), square.clone()];
        let shift = Affine::translate((300.0, 50.0));
        let mut rotated = moved(&square, shift);
        rotated.nodes.rotate_left(2);
        let other = poly(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)]);
        let target = [other, moved(&ell(), shift), rotated];
        let found = match_outline(&pattern, &target, &MatchOptions::default());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].runs, vec![MatchedRun { contour: 1, start: 0, len: 6 }, MatchedRun { contour: 2, start: 2, len: 4 }]);
        assert_eq!(found[0].transform, shift);
    }

    #[test]
    fn a_mirrored_copy_is_found_only_with_flips() {
        let mirrored = moved(&ell(), Affine::translate((500.0, 0.0)) * Affine::FLIP_X).reversed().unwrap();
        let target = [mirrored];
        assert!(match_outline(&[ell()], &target, &MatchOptions::default()).is_empty());
        let found = match_outline(&[ell()], &target, &MatchOptions { flips: true, ..MatchOptions::default() });
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].transform, Affine::translate((500.0, 0.0)) * Affine::FLIP_X);
    }

    fn turned(degrees: f64) -> Affine {
        Affine::translate((500.0, 200.0)) * Affine::rotate(degrees.to_radians())
    }

    /// `c` moved by `a` and rounded to whole units, as a font stores it.
    fn rounded(c: &Contour, a: Affine) -> Contour {
        let mut c = moved(c, a);
        for n in &mut c.nodes {
            n.point = Point::new(n.point.x.round(), n.point.y.round());
        }
        c
    }

    fn close(a: Affine, b: Affine, slack: f64) -> bool {
        a.as_coeffs().iter().zip(b.as_coeffs()).all(|(x, y)| (x - y).abs() <= slack)
    }

    #[test]
    fn turned_and_scaled_copies_are_found_only_when_allowed() {
        let rotated = MatchOptions { rotated: true, tolerance: 1.0, ..MatchOptions::default() };
        let scaled = MatchOptions { scaled: true, tolerance: 1.0, ..MatchOptions::default() };
        let both = MatchOptions { rotated: true, scaled: true, tolerance: 1.0, ..MatchOptions::default() };
        for degrees in [90.0, 37.0, 180.0, -120.0] {
            let target = [rounded(&ell(), turned(degrees))];
            assert!(match_outline(&[ell()], &target, &MatchOptions::default()).is_empty(), "{degrees}");
            assert!(match_outline(&[ell()], &target, &scaled).is_empty(), "scale alone does not turn: {degrees}");
            let found = match_outline(&[ell()], &target, &rotated);
            assert_eq!(found.len(), 1, "{degrees}");
            assert!(close(found[0].transform, turned(degrees), 1.0), "{degrees}: {:?}", found[0].transform);
        }
        let bigger = Affine::translate((40.0, -30.0)) * Affine::scale(1.5);
        let target = [moved(&ell(), bigger)];
        assert!(match_outline(&[ell()], &target, &rotated).is_empty(), "rotation alone does not scale");
        let found = match_outline(&[ell()], &target, &scaled);
        assert_eq!(found.len(), 1);
        assert!(close(found[0].transform, bigger, 1e-6), "{:?}", found[0].transform);
        let target = [rounded(&ell(), turned(37.0) * Affine::scale(1.5))];
        assert!(match_outline(&[ell()], &target, &rotated).is_empty());
        assert!(match_outline(&[ell()], &target, &scaled).is_empty());
        assert_eq!(match_outline(&[ell()], &target, &both).len(), 1);
    }

    #[test]
    fn scale_stops_at_its_limits() {
        let options = MatchOptions { scaled: true, tolerance: 0.01, ..MatchOptions::default() };
        for (scale, count) in [(0.1, 1), (10.0, 1), (0.09, 0), (10.5, 0)] {
            let target = [moved(&ell(), Affine::scale(scale))];
            assert_eq!(match_outline(&[ell()], &target, &options).len(), count, "{scale}");
        }
    }

    #[test]
    fn a_turned_mirror_image_needs_flips() {
        let mirrored = moved(&ell(), turned(37.0) * Affine::FLIP_X).reversed().unwrap();
        let rotated = MatchOptions { rotated: true, ..MatchOptions::default() };
        assert!(match_outline(&[ell()], std::slice::from_ref(&mirrored), &rotated).is_empty());
        let found = match_outline(&[ell()], &[mirrored], &MatchOptions { flips: true, ..rotated });
        assert_eq!(found.len(), 1);
        assert!(close(found[0].transform, turned(37.0) * Affine::FLIP_X, 1e-6), "{:?}", found[0].transform);
    }

    #[test]
    fn a_symmetric_pattern_matches_each_place_once_with_the_least_turn() {
        let square = poly(&[(0.0, 0.0), (40.0, 0.0), (40.0, 40.0), (0.0, 40.0)]);
        let target = [moved(&square, turned(37.0)), moved(&square, Affine::translate((100.0, 0.0)))];
        let options = MatchOptions { rotated: true, scaled: true, flips: true, ..MatchOptions::default() };
        let found = match_outline(std::slice::from_ref(&square), &target, &options);
        assert_eq!(found.len(), 2);
        assert!(close(found[0].transform, turned(37.0), 1e-6), "{:?}", found[0].transform);
        assert_eq!(found[1].transform, Affine::translate((100.0, 0.0)), "an exact copy is not turned");
    }

    #[test]
    fn the_contours_of_a_pattern_share_one_turn_and_scale() {
        let square = poly(&[(300.0, 0.0), (340.0, 0.0), (340.0, 40.0), (300.0, 40.0)]);
        let pattern = [ell(), square.clone()];
        let to = turned(37.0) * Affine::scale(2.0);
        let options = MatchOptions { rotated: true, scaled: true, tolerance: 1.0, ..MatchOptions::default() };
        let target = [rounded(&square, to), rounded(&ell(), to)];
        let found = match_outline(&pattern, &target, &options);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].runs[0].contour, found[0].runs[1].contour), (1, 0));
        // The square turned with the rest but left unscaled is not part of the match.
        let target = [rounded(&square, turned(37.0)), rounded(&ell(), to)];
        assert!(match_outline(&pattern, &target, &options).is_empty());
    }

    /// A small contour places a far one roughly: of the runs in reach the nearest is right, not the first.
    #[test]
    fn a_far_contour_of_a_turned_pattern_is_the_nearest_one() {
        let blob = poly(&[(0.0, 0.0), (10.0, 0.0), (10.0, 4.0), (4.0, 4.0), (4.0, 12.0), (0.0, 12.0)]);
        let bar = poly(&[(300.0, 0.0), (320.0, 0.0), (320.0, 60.0), (300.0, 60.0)]);
        let to = turned(90.0);
        let mut turned_bar = moved(&bar, to);
        turned_bar.nodes.rotate_left(2);
        // Another bar beside it comes first in the outline.
        let decoy = moved(&bar, to * Affine::translate((0.0, 70.0)));
        let options = MatchOptions { rotated: true, tolerance: 1.0, ..MatchOptions::default() };
        let found = match_outline(&[blob.clone(), bar], &[decoy, turned_bar, moved(&blob, to)], &options);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].runs[1].contour, found[0].runs[1].start), (1, 2));
        assert!(close(found[0].transform, to, 1e-6), "{:?}", found[0].transform);
    }

    #[test]
    fn a_refused_match_leaves_its_nodes_to_others() {
        let run = Contour::new(false, [0.0, 10.0].iter().map(|&x| Node::new(Point::new(x, 0.0), NodeKind::Line)).collect());
        let options = MatchOptions { rotated: true, scaled: true, ..MatchOptions::default() };
        let mut work = MAX_MATCH_WORK;
        let found = match_outline_where(&[run], &[ell()], &options, &mut work, &mut |m| m.runs[0].start == 1);
        assert_eq!(found.iter().map(|m| m.runs[0].start).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn rotation_keeps_to_the_work_budget_and_needs_two_places() {
        let options = MatchOptions { rotated: true, ..MatchOptions::default() };
        let target: Vec<Contour> = (0..50).map(|_| moved(&ell(), turned(37.0))).collect();
        let mut work = 1_000;
        let found = match_outline_within(&[ell()], &target, &options, &mut work);
        assert_eq!(work, 0);
        assert!(!found.is_empty() && found.len() < 50, "{}", found.len());
        let dot = poly(&[(5.0, 5.0); 3]);
        assert!(match_outline(&[dot], &[poly(&[(0.0, 0.0), (10.0, 0.0), (0.0, 10.0)])], &options).is_empty());
    }

    #[test]
    fn tolerance_and_overlap_limit_the_matches() {
        let target = [moved(&ell(), Affine::translate((0.3, 0.0))), ell()];
        let found = match_outline(&[ell()], &target, &MatchOptions::default());
        assert_eq!(found.len(), 2);
        let strict = match_outline(&[ell()], &target, &MatchOptions { tolerance: 0.1, ..MatchOptions::default() });
        assert_eq!(strict.len(), 2, "each node is within 0.1 of a translated copy: the offset is uniform");
        let mut bent = ell();
        bent.nodes[3].point.x += 2.0;
        assert!(match_outline(&[ell()], &[bent], &MatchOptions::default()).is_empty());
        let one = match_outline(&[ell()], &target, &MatchOptions { max_matches: 1, ..MatchOptions::default() });
        assert_eq!(one.len(), 1);
    }

    #[test]
    fn an_open_pattern_matches_a_run_inside_closed_contours() {
        // A notch: down, across, up.
        let notch = Contour::new(
            false,
            [(0.0, 0.0), (0.0, -10.0), (10.0, -10.0), (10.0, 0.0)].iter().map(|&(x, y)| Node::new(Point::new(x, y), NodeKind::Line)).collect(),
        );
        let shape = poly(&[(0.0, 0.0), (0.0, 100.0), (40.0, 100.0), (40.0, 90.0), (50.0, 90.0), (50.0, 100.0), (100.0, 100.0), (100.0, 0.0)]);
        let found = match_outline(&[notch], &[shape], &MatchOptions::default());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].runs[0], MatchedRun { contour: 0, start: 2, len: 4 });
        assert_eq!(found[0].transform, Affine::translate((40.0, 100.0)));
    }

    #[test]
    fn every_call_and_every_target_contour_costs_work() {
        // Triangles: none has the pattern's signature, so no start position is ever tried.
        let target: Vec<Contour> = (0..1000).map(|i: i32| poly(&[(0.0, 0.0), (10.0 + f64::from(i), 0.0), (0.0, 10.0)])).collect();
        let mut work = MAX_MATCH_WORK;
        assert!(match_outline_within(&[ell()], &target, &MatchOptions::default(), &mut work).is_empty());
        let spent = MAX_MATCH_WORK - work;
        assert!(spent >= MATCH_CALL_WORK + 6 + 4000 + 1000, "{spent}");
        let mut work = MATCH_CALL_WORK;
        assert!(match_outline_within(&[ell()], &target, &MatchOptions::default(), &mut work).is_empty());
        assert_eq!(work, 0, "a call that cannot pay for its setup does nothing");
    }

    #[test]
    fn work_is_bounded_and_bad_patterns_find_nothing() {
        let target: Vec<Contour> = (0..50).map(|_| ell()).collect();
        let mut work = 30;
        let found = match_outline_within(&[ell()], &target, &MatchOptions::default(), &mut work);
        assert_eq!(work, 0);
        assert!(found.len() < 50);
        assert!(match_outline(&[], &target, &MatchOptions::default()).is_empty());
        let mut nan = ell();
        nan.nodes[0].point.x = f64::NAN;
        assert!(match_outline(&[nan], &target, &MatchOptions::default()).is_empty());
        let huge = poly(&[(0.0, 0.0); MAX_PATTERN_NODES + 1]);
        assert!(match_outline(&[huge], &target, &MatchOptions::default()).is_empty());
    }
}

#[cfg(test)]
mod fused_tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use crate::Node;

    fn poly(points: &[(f64, f64)]) -> Contour {
        Contour::new(true, points.iter().map(|&(x, y)| Node::new(Point::new(x, y), NodeKind::Line)).collect())
    }

    fn moved(cs: &[Contour], d: Vec2) -> Vec<Contour> {
        cs.iter()
            .map(|c| {
                let mut c = c.clone();
                for n in &mut c.nodes {
                    n.point += d;
                }
                c
            })
            .collect()
    }

    /// The overlap-removed outline of `parts`, as an export draws it.
    fn fused(parts: &[Vec<Contour>]) -> Vec<Contour> {
        let paths: Vec<BezPath> = parts.iter().flatten().map(|c| c.to_bez().unwrap()).collect();
        crate::union(&paths).unwrap().iter().flat_map(contours_from_bez).collect()
    }

    use crate::contours_from_bez;

    /// An `L` with a slash across its stem.
    fn ell() -> Vec<Contour> {
        vec![poly(&[(0.0, 0.0), (300.0, 0.0), (300.0, 60.0), (70.0, 60.0), (70.0, 700.0), (0.0, 700.0)])]
    }

    fn slash() -> Vec<Contour> {
        vec![poly(&[(0.0, 0.0), (40.0, 0.0), (180.0, 120.0), (140.0, 120.0)])]
    }

    #[test]
    fn a_slash_fused_into_a_stem_is_found_from_the_nodes_that_kept_their_places() {
        let shift = Vec2::new(-50.0, 300.0);
        let target = fused(&[ell(), moved(&slash(), shift)]);
        assert_eq!(target.len(), 1, "one fused contour");
        let mut work = MAX_MATCH_WORK;
        let (offset, count) = partial_offset(&ell(), &target, 0.5, &mut work).unwrap();
        assert!(offset.hypot() < 1e-6, "{offset:?}");
        assert_eq!(count, 6);
        assert!(fused_fits(&ell(), Vec2::ZERO, &slash(), shift, &target, 0.5, &mut work));
        // The slash placed a little off, or a different slash, does not draw the target.
        assert!(!fused_fits(&ell(), Vec2::ZERO, &slash(), shift + Vec2::new(3.0, 0.0), &target, 0.5, &mut work));
        let longer = vec![poly(&[(0.0, 0.0), (40.0, 0.0), (200.0, 120.0), (160.0, 120.0)])];
        assert!(!fused_fits(&ell(), Vec2::ZERO, &longer, shift, &target, 0.5, &mut work));
        // Nor does the `L` alone with a part the target does not show.
        assert!(!fused_fits(&ell(), Vec2::ZERO, &slash(), Vec2::new(500.0, 0.0), &target, 0.5, &mut work));
    }

    #[test]
    fn fused_checks_spend_work_and_stop_at_zero() {
        let target = fused(&[ell(), moved(&slash(), Vec2::new(-50.0, 300.0))]);
        let mut work = 3;
        assert!(partial_offset(&ell(), &target, 0.5, &mut work).is_none());
        let mut work = 3;
        assert!(!fused_fits(&ell(), Vec2::ZERO, &slash(), Vec2::new(-50.0, 300.0), &target, 0.5, &mut work));
        assert_eq!(work, 0);
    }
}
