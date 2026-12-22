//! Inputs before `avar` that reach a location after it (the `reverse` and `roundtrip` modes of
//! `variations.mapCoordinates`). Ported from fontTools 4.69.1 `varLib.avar.reverse` and
//! `varLib.avar.roundtrip` (MIT; see `NOTICE`): the candidates, their ranking by the font's own
//! forward map, the sparsity pass and the final stencil. Where fontTools calls SciPy's bounded
//! least squares, a small projected Levenberg–Marquardt stands here, and a last pass along each
//! axis replaces its interval searches around jumps.

use super::analyze::{Model, inverse_segment, preimages, segment_slope, sorted_unique};
use super::*;

/// The default sparsity budget of [`ReverseOptions::tolerance`].
pub const DEFAULT_REVERSE_TOLERANCE: f64 = 1.0 / 16384.0;
/// Evaluation work after which the search keeps the best it has ([`Reversed::complete`]).
const MAX_SEARCH_WORK: u64 = 100_000_000;
/// Most least-squares steps from one start.
const MAX_STEPS: usize = 200;
/// Most region peaks and jump planes tried as starts.
const MAX_PEAK_SEEDS: usize = 256;
const MAX_JUMP_SEEDS: usize = 64;

/// What the search may move and how it ranks.
#[derive(Clone, Debug, PartialEq)]
pub struct ReverseOptions {
    /// Inputs fixed at a user value, or (`None`) at the axis default.
    pub pins: Vec<(Tag, Option<f64>)>,
    /// The only inputs that may move; this overrides the hidden flags.
    pub vary: Option<Vec<Tag>>,
    /// Among candidates this close to the smallest error, fewer inputs away from default win.
    pub tolerance: f64,
}

impl Default for ReverseOptions {
    fn default() -> Self {
        ReverseOptions { pins: Vec::new(), vary: None, tolerance: DEFAULT_REVERSE_TOLERANCE }
    }
}

/// The inputs found, per `fvar` axis in table order.
#[derive(Clone, Debug, PartialEq)]
pub struct Reversed {
    pub user: Vec<(Tag, f64)>,
    pub normalized: Vec<(Tag, f64)>,
    /// What the font maps the inputs to, normalised.
    pub mapped: Vec<(Tag, f64)>,
    /// The Euclidean distance from the target over the scored axes, normalised.
    pub error: f64,
    /// False when the search stopped at its work limit.
    pub complete: bool,
}

/// Finds inputs for the post-`avar` `target` (user or normalised units). A free axis the target
/// does not name aims at its default; a pinned or hidden one it does not name may end anywhere.
/// The search is numerical: a large error does not prove the target cannot be reached.
pub fn reverse_coordinates(font: &SfntFont, target: &[(Tag, f64)], units: Space, options: &ReverseOptions) -> Result<Reversed> {
    let model = Model::read(font)?;
    solve(&model, target, units, options, false)
}

/// Maps `source` (user or normalised) through `avar` and reverses the result: every output axis
/// is scored, so the inputs found may differ from the source and map to the same place.
pub fn roundtrip_coordinates(font: &SfntFont, source: &[(Tag, f64)], units: Space, options: &ReverseOptions) -> Result<Reversed> {
    if units == Space::Mapped {
        return Err(TablesError::BadOptions("a round trip starts from user or normalised inputs".into()));
    }
    let forward = map_coordinates(font, &[source.to_vec()], units)?;
    let Some(location) = forward.first() else { return Err(TablesError::invalid("no location was mapped")) };
    // fontTools maps a location with every axis named, so avar 1 maps the omitted ones too.
    let full: Vec<(Tag, f64)> = location.normalized.clone();
    let target = map_coordinates(font, &[full], Space::Normalized)?;
    let Some(target) = target.first() else { return Err(TablesError::invalid("no location was mapped")) };
    let model = Model::read(font)?;
    let target: Vec<(Tag, f64)> = target.mapped.iter().map(|&(tag, v)| (tag, v.clamp(-1.0, 1.0))).collect();
    solve(&model, &target, Space::Normalized, options, false)
}

struct Candidate {
    error: f64,
    moved: usize,
    size: f64,
    x: Vec<f64>,
}

struct Search<'a> {
    model: &'a Model,
    target: Vec<f64>,
    scored: Vec<bool>,
    lower: Vec<f64>,
    upper: Vec<f64>,
    fixed: Vec<f64>,
    free: Vec<usize>,
    tolerance: f64,
    smallest: f64,
    /// The candidates no other one beats on error, inputs moved and size at once.
    kept: Vec<Candidate>,
    stopped: bool,
}

fn at(v: &[f64], i: usize) -> f64 {
    v.get(i).copied().unwrap_or(0.0)
}

fn put(v: &mut [f64], i: usize, value: f64) {
    if let Some(slot) = v.get_mut(i) {
        *slot = value;
    }
}

/// Solves the square system `a · d = b` by elimination with partial pivoting.
fn linear_solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for c in 0..n {
        let pivot = (c..n).max_by(|&i, &j| {
            let v = |r: usize| a.get(r).map_or(0.0, |row| at(row, c).abs());
            v(i).total_cmp(&v(j))
        })?;
        a.swap(c, pivot);
        b.swap(c, pivot);
        let head = a.get(c)?.clone();
        let p = at(&head, c);
        if p == 0.0 || !p.is_finite() {
            return None;
        }
        let rhs = at(&b, c);
        for (row, value) in a.iter_mut().zip(b.iter_mut()).skip(c + 1) {
            let factor = at(row, c) / p;
            for (x, h) in row.iter_mut().zip(&head).skip(c) {
                *x -= factor * h;
            }
            *value -= factor * rhs;
        }
    }
    let mut d = vec![0.0; n];
    for c in (0..n).rev() {
        let row = a.get(c)?;
        let known: f64 = row.iter().zip(&d).skip(c + 1).map(|(x, v)| x * v).sum();
        let value = (at(&b, c) - known) / at(row, c);
        put(&mut d, c, value);
    }
    d.iter().all(|v| v.is_finite()).then_some(d)
}

impl Search<'_> {
    fn distance(&self, values: &[f64]) -> f64 {
        values.iter().zip(&self.target).zip(&self.scored).filter(|(_, s)| **s).map(|((v, t), _)| (v - t) * (v - t)).sum::<f64>().sqrt()
    }

    fn out_of_work(&mut self) -> bool {
        if self.model.work.get() >= MAX_SEARCH_WORK {
            self.stopped = true;
        }
        self.stopped
    }

    fn add(&mut self, mut x: Vec<f64>) {
        for &i in &self.free {
            if at(&x, i).abs() < 1e-10 {
                put(&mut x, i, 0.0);
            }
        }
        let error = self.distance(&self.model.exact(&x));
        if !self.kept.is_empty() && error > self.smallest + self.tolerance {
            return;
        }
        let c = Candidate { error, moved: x.iter().filter(|v| **v != 0.0).count(), size: x.iter().map(|v| v * v).sum(), x };
        if self.kept.iter().any(|k| k.error <= c.error && k.moved <= c.moved && k.size <= c.size) {
            return;
        }
        self.kept.retain(|k| !(c.error <= k.error && c.moved <= k.moved && c.size <= k.size));
        if error < self.smallest {
            self.smallest = error;
            let limit = error + self.tolerance;
            self.kept.retain(|k| k.error <= limit);
        }
        self.kept.push(c);
    }

    /// The candidate ranked first: accuracy up to the tolerance, then fewer inputs moved.
    fn best(&self) -> (f64, Vec<f64>) {
        self.kept
            .iter()
            .filter(|c| c.error <= self.smallest + self.tolerance)
            .min_by(|a, b| a.moved.cmp(&b.moved).then(a.error.total_cmp(&b.error)).then(a.size.total_cmp(&b.size)))
            .map_or_else(|| (f64::INFINITY, self.fixed.clone()), |c| (c.error, c.x.clone()))
    }

    /// The residual and its derivatives at `x`. Unclamped, a target of ±1 is met by anything
    /// past it, which avoids the flat ground clamping makes.
    fn residual(&self, x: &[f64], varying: &[usize], clamped: bool) -> (Vec<f64>, Vec<Vec<f64>>) {
        let (raw, mut jacobian) = self.model.jacobian(x, varying);
        let mut residual = vec![0.0; raw.len()];
        for (i, ((r, row), &v)) in residual.iter_mut().zip(jacobian.iter_mut()).zip(&raw).enumerate() {
            let target = at(&self.target, i);
            let scored = self.scored.get(i).copied().unwrap_or(false);
            let (value, live) = if clamped {
                (v.clamp(-1.0, 1.0) - target, (-1.0..=1.0).contains(&v))
            } else {
                let met = (target == 1.0 && v > 1.0) || (target == -1.0 && v < -1.0);
                (if met { 0.0 } else { v - target }, !met)
            };
            if scored {
                *r = value;
            }
            if !(scored && live) {
                row.iter_mut().for_each(|d| *d = 0.0);
            }
        }
        (residual, jacobian)
    }

    /// Bounded least squares over the inputs `varying`, from `x`.
    fn least_squares(&mut self, mut x: Vec<f64>, varying: &[usize], clamped: bool) -> Vec<f64> {
        let cost = |r: &[f64]| r.iter().map(|v| v * v).sum::<f64>();
        let (mut residual, mut jacobian) = self.residual(&x, varying, clamped);
        let mut current = cost(&residual);
        let mut damping = 1e-3;
        for _ in 0..MAX_STEPS {
            if self.out_of_work() || current < 1e-24 {
                break;
            }
            let gradient: Vec<f64> = (0..varying.len()).map(|c| jacobian.iter().zip(&residual).map(|(row, r)| at(row, c) * r).sum()).collect();
            // An input at a bound that the gradient pushes outward stays there.
            let active: Vec<usize> = (0..varying.len())
                .filter(|&c| {
                    let Some(&i) = varying.get(c) else { return false };
                    let (v, g) = (at(&x, i), at(&gradient, c));
                    !(v <= at(&self.lower, i) && g > 0.0) && !(v >= at(&self.upper, i) && g < 0.0)
                })
                .collect();
            if active.iter().all(|&c| at(&gradient, c).abs() < 1e-14) {
                break;
            }
            let matrix: Vec<Vec<f64>> = active
                .iter()
                .map(|&a| {
                    active
                        .iter()
                        .map(|&b| {
                            let v: f64 = jacobian.iter().map(|row| at(row, a) * at(row, b)).sum();
                            if a == b { v + damping * (v + 1e-6) } else { v }
                        })
                        .collect()
                })
                .collect();
            let Some(step) = linear_solve(matrix, active.iter().map(|&c| -at(&gradient, c)).collect()) else { break };
            let mut next = x.clone();
            for (&c, d) in active.iter().zip(&step) {
                if let Some(&i) = varying.get(c) {
                    put(&mut next, i, (at(&x, i) + d).max(at(&self.lower, i)).min(at(&self.upper, i)));
                }
            }
            let (r, j) = self.residual(&next, varying, clamped);
            let value = cost(&r);
            if value < current {
                let moved = next.iter().zip(&x).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
                (x, residual, jacobian, current) = (next, r, j, value);
                damping = (damping * 0.3).max(1e-9);
                if moved < 1e-12 {
                    break;
                }
            } else {
                damping *= 8.0;
                if damping > 1e10 {
                    break;
                }
            }
        }
        x
    }

    /// With every other input fixed the outputs are affine in input `i` between the knots:
    /// the least-squares point of each piece, and the knots.
    fn along_axis(&mut self, seed: &[f64], i: usize) {
        let model = self.model;
        let (lo, hi) = (at(&self.lower, i), at(&self.upper, i));
        let map = model.segment(i);
        let mut points = super::analyze::segment_points(map, lo, hi);
        let mut edges: Vec<f64> = model.regions.iter().flatten().filter(|f| f.axis == i).flat_map(|f| [f.lower, f.peak, f.upper]).collect();
        edges = sorted_unique(edges);
        for edge in edges {
            if self.out_of_work() {
                return;
            }
            model.charge(map.len() + 2);
            points.extend(preimages(edge, map, lo, hi));
        }
        let points = sorted_unique(points);
        let clamps = model.version == 2 && model.has_store;
        let mut candidates = points.clone();
        if lo <= 0.0 && 0.0 <= hi {
            candidates.push(0.0);
        }
        for w in points.windows(2) {
            if self.out_of_work() {
                return;
            }
            let [left, right] = *w else { continue };
            let middle = (left + right) / 2.0;
            let mut x = seed.to_vec();
            put(&mut x, i, middle);
            let (raw, jacobian) = model.jacobian(&x, &[i]);
            let slope: Vec<f64> = jacobian.iter().map(|row| at(row, 0)).collect();
            let mut cuts = vec![left, right];
            if clamps {
                for (&v, &d) in raw.iter().zip(&slope) {
                    if d != 0.0 {
                        cuts.extend([-1.0, 1.0].map(|edge| middle + (edge - v) / d).into_iter().filter(|r| left < *r && *r < right));
                    }
                }
            }
            for c in sorted_unique(cuts).windows(2) {
                let [a, b] = *c else { continue };
                let center = (a + b) / 2.0;
                let (mut dot, mut norm) = (0.0, 0.0);
                for (j, (&v, &d)) in raw.iter().zip(&slope).enumerate() {
                    let value = v + d * (center - middle);
                    if self.scored.get(j).copied().unwrap_or(false) && (!clamps || (value > -1.0 && value < 1.0)) {
                        dot += d * (value - at(&self.target, j));
                        norm += d * d;
                    }
                }
                let optimum = if norm > 0.0 { center - dot / norm } else { 0.0 };
                // Just inside the ends: a tent with a collapsed edge differs at its knot.
                let (inner_low, inner_high) = (a + 1e-9, b - 1e-9);
                if inner_low <= inner_high {
                    candidates.push(optimum.clamp(inner_low, inner_high));
                    candidates.push(0f64.clamp(inner_low, inner_high));
                }
            }
        }
        for value in sorted_unique(candidates) {
            if self.out_of_work() {
                return;
            }
            let mut x = seed.to_vec();
            put(&mut x, i, value);
            self.add(x);
        }
    }

    fn solve(&mut self, seed: &[f64], varying: &[usize], separable: bool) {
        let mut x = seed.to_vec();
        self.add(x.clone());
        if varying.is_empty() || self.out_of_work() {
            return;
        }
        if separable {
            // No delta depends on an input: the axes invert one by one.
            for &i in varying {
                let offset: f64 = self.model.rows.get(i).into_iter().flatten().map(|d| d.0).sum::<f64>() / 16384.0;
                let value = inverse_segment(at(&self.target, i) - offset, self.model.segment(i), at(&self.lower, i), at(&self.upper, i));
                put(&mut x, i, value);
            }
            self.add(x);
            return;
        }
        if let [only] = varying {
            self.along_axis(&x, *only);
            return;
        }
        for clamped in [false, true] {
            x = self.least_squares(x, varying, clamped);
            self.add(x.clone());
        }
    }

    fn run(&mut self) {
        let model = self.model;
        let n = model.len();
        let separable = model.regions.iter().all(Vec::is_empty);
        let free = self.free.clone();
        let inverse: Vec<f64> =
            (0..n).map(|i| inverse_segment(at(&self.target, i), model.segment(i), at(&self.lower, i), at(&self.upper, i))).collect();
        let clipped: Vec<f64> = (0..n).map(|i| at(&self.target, i).max(at(&self.lower, i)).min(at(&self.upper, i))).collect();
        let mut seeds = vec![self.fixed.clone(), inverse, clipped];
        if !separable && free.len() > 1 {
            let mut peaks: Vec<(f64, Vec<f64>)> = Vec::new();
            let mut jumps: Vec<(Vec<f64>, Vec<usize>)> = Vec::new();
            for factors in model.regions.iter().take(MAX_PEAK_SEEDS) {
                let mut x = self.fixed.clone();
                let mut locked = Vec::new();
                for f in factors.iter().filter(|f| free.contains(&f.axis)) {
                    let (lo, hi) = (at(&self.lower, f.axis), at(&self.upper, f.axis));
                    put(&mut x, f.axis, inverse_segment(f.peak, model.segment(f.axis), lo, hi));
                    if f.lower == f.peak || f.peak == f.upper {
                        locked.push(f.axis);
                    }
                }
                peaks.push((self.distance(&model.exact(&x)), x.clone()));
                if !locked.is_empty() && jumps.len() < MAX_JUMP_SEEDS {
                    jumps.push((x, locked));
                }
            }
            peaks.sort_by(|a, b| a.0.total_cmp(&b.0));
            seeds.extend(peaks.into_iter().take(8).map(|p| p.1));
            // Fixed pseudo-random starts: the same font and target give the same answer.
            let mut state = 0x9E37_79B9_7F4A_7C15u64;
            for _ in 0..4 {
                let seed = (0..n)
                    .map(|i| {
                        state ^= state << 13;
                        state ^= state >> 7;
                        state ^= state << 17;
                        let unit = (state >> 11) as f64 / (1u64 << 53) as f64;
                        at(&self.lower, i) + unit * (at(&self.upper, i) - at(&self.lower, i))
                    })
                    .collect();
                seeds.push(seed);
            }
            for (seed, locked) in jumps {
                let varying: Vec<usize> = free.iter().copied().filter(|i| !locked.contains(i)).collect();
                self.solve(&seed, &varying, false);
            }
        } else {
            seeds.truncate(1);
        }
        let mut seen: Vec<Vec<f64>> = Vec::new();
        for mut seed in seeds {
            for i in 0..n {
                if !free.contains(&i) {
                    put(&mut seed, i, at(&self.fixed, i));
                }
            }
            if !seen.contains(&seed) {
                self.solve(&seed, &free, separable);
                seen.push(seed);
            }
        }
        // A gradient cannot find a region of no width: walk each axis from the best so far.
        if !separable && free.len() > 1 {
            for _ in 0..2 {
                let before = self.best().1;
                for &i in &free {
                    let seed = self.best().1;
                    self.along_axis(&seed, i);
                }
                if self.best().1 == before {
                    break;
                }
            }
        }
        // Drop each moved input in turn and refit the rest, while that moves fewer of them.
        loop {
            let x = self.best().1;
            let moved: Vec<usize> = free.iter().copied().filter(|&i| at(&x, i) != 0.0).collect();
            for &i in &moved {
                let mut seed = x.clone();
                put(&mut seed, i, 0.0);
                let rest: Vec<usize> = moved.iter().copied().filter(|&j| j != i).collect();
                self.solve(&seed, &rest, separable);
            }
            let count = |v: &[f64]| v.iter().filter(|v| **v != 0.0).count();
            if count(&self.best().1) >= count(&x) {
                break;
            }
        }
    }

    /// Nearby inputs ranked by the rounded map, one output step apart.
    fn stencil(&mut self, floor: f64) {
        for _ in 0..3 {
            let (error, x) = self.best();
            if error <= floor {
                break;
            }
            for i in self.free.clone() {
                let slope = segment_slope(at(&x, i), self.model.segment(i)).abs();
                if slope == 0.0 {
                    continue;
                }
                let step = 1.0 / (16384.0 * slope);
                for offset in [-1.0, -0.5, 0.5, 1.0] {
                    let mut trial = x.clone();
                    put(&mut trial, i, (at(&x, i) + offset * step).max(at(&self.lower, i)).min(at(&self.upper, i)));
                    self.add(trial);
                }
            }
            if self.best().1 == x {
                break;
            }
        }
    }
}

/// `partial` scores only the axes the target names.
pub(super) fn solve(model: &Model, target: &[(Tag, f64)], units: Space, options: &ReverseOptions, partial: bool) -> Result<Reversed> {
    let bad = |message: String| TablesError::BadOptions(message);
    let n = model.len();
    if !options.tolerance.is_finite() || options.tolerance < 0.0 {
        return Err(bad("the tolerance must be a finite number, 0 or more".into()));
    }
    if units == Space::Mapped {
        return Err(bad("targets are user or normalised values".into()));
    }
    let index = |tag: Tag| model.index_of(tag).ok_or_else(|| bad(format!("unknown axis tag: {}", tag_str(tag))));
    let mut vary: Option<Vec<usize>> = None;
    if let Some(tags) = &options.vary {
        vary = Some(tags.iter().map(|&t| index(t)).collect::<Result<Vec<_>>>()?);
    }
    let mut pins: Vec<Option<f64>> = vec![None; n];
    for &(tag, value) in &options.pins {
        let i = index(tag)?;
        let Some(axis) = model.axes.get(i) else { continue };
        let value = value.unwrap_or(axis.default);
        if !value.is_finite() || value < axis.minimum || value > axis.maximum {
            return Err(bad(format!("the pinned value of `{}` must be from {} to {}", tag_str(tag), axis.minimum, axis.maximum)));
        }
        if vary.as_ref().is_some_and(|v| v.contains(&i)) {
            return Err(bad(format!("the axis `{}` cannot be both varied and pinned", tag_str(tag))));
        }
        if let Some(slot) = pins.get_mut(i) {
            if slot.is_some() {
                return Err(bad(format!("the axis `{}` is pinned twice", tag_str(tag))));
            }
            *slot = Some(value);
        }
    }
    for (i, (slot, axis)) in pins.iter_mut().zip(&model.axes).enumerate() {
        match &vary {
            None => {
                if model.hidden.get(i).copied().unwrap_or(false) {
                    if slot.is_some_and(|v| v != axis.default) {
                        return Err(bad(format!("the hidden axis `{}` stays at its default", tag_str(axis.tag))));
                    }
                    *slot = Some(axis.default);
                }
            }
            Some(vary) => {
                if !vary.contains(&i) && slot.is_none() {
                    *slot = Some(axis.default);
                }
            }
        }
    }
    let mut wanted: Vec<Option<f64>> = vec![None; n];
    for &(tag, v) in target {
        let i = index(tag)?;
        if !v.is_finite() || (units == Space::Normalized && !(-1.0..=1.0).contains(&v)) {
            return Err(bad(format!("the target of `{}` must be a finite number, from -1 to 1 when normalised", tag_str(tag))));
        }
        let (Some(axis), Some(slot)) = (model.axes.get(i), wanted.get_mut(i)) else { continue };
        if slot.is_some() {
            return Err(bad(format!("the axis `{}` is given twice", tag_str(tag))));
        }
        *slot = Some(if units == Space::User { normalize_value(v, axis) } else { v });
    }
    let domains: Vec<(f64, f64)> = (0..n).map(|i| model.domain(i)).collect();
    let free: Vec<usize> = pins.iter().zip(&domains).enumerate().filter(|(_, (p, d))| p.is_none() && d.0 < d.1).map(|(i, _)| i).collect();
    let mut search = Search {
        model,
        target: wanted.iter().map(|w| w.unwrap_or(0.0)).collect(),
        scored: wanted.iter().enumerate().map(|(i, w)| w.is_some() || (!partial && free.contains(&i))).collect(),
        lower: domains.iter().map(|d| d.0).collect(),
        upper: domains.iter().map(|d| d.1).collect(),
        fixed: pins.iter().zip(&model.axes).map(|(p, a)| normalize_value(p.unwrap_or(a.default), a)).collect(),
        free,
        tolerance: options.tolerance,
        smallest: f64::INFINITY,
        kept: Vec::new(),
        stopped: false,
    };
    // An output with no delta on a fixed input cannot move: its miss is the floor of the error.
    // Defaults that reach that floor on every axis need no search.
    let default_output = model.exact(&search.fixed);
    let mut floor = 0.0;
    let mut settled = true;
    for i in 0..n {
        let target = at(&search.target, i);
        let constant = model.rows.get(i).is_some_and(Vec::is_empty) && !search.free.contains(&i);
        let nearest = if constant {
            at(&default_output, i)
        } else if model.version == 2 {
            (target * 16384.0 + 0.5).floor() / 16384.0
        } else {
            target
        };
        let miss = (nearest - target).abs();
        if search.scored.get(i).copied().unwrap_or(false) {
            floor += miss * miss;
        }
        if search.scored.get(i).copied().unwrap_or(false) && !constant && (at(&default_output, i) - target).abs() != miss {
            settled = false;
        }
    }
    let (error, x) = if settled {
        (search.distance(&default_output), search.fixed.clone())
    } else {
        search.run();
        search.stencil(floor.sqrt());
        search.best()
    };
    let user: Vec<f64> = x.iter().zip(&pins).enumerate().map(|(i, (&v, p))| p.unwrap_or_else(|| model.user(i, v))).collect();
    Ok(Reversed { user: model.tagged(&user), normalized: model.tagged(&x), mapped: model.tagged(&model.exact(&x)), error, complete: !search.stopped })
}
