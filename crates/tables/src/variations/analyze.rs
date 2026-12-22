//! The prepared form of an `avar` table that the inverse, reachability, structure and plot tools
//! share, and the structure and contour reports (rows `variations.analyzeAvar`,
//! `variations.checkReachable`). Ported from fontTools 4.69.1 `varLib.avar.analyze`,
//! `varLib.avar.reachability` and the segment helpers of `varLib.avar.reverse` (MIT; see
//! `NOTICE`).

use std::cell::Cell;

use read_fonts::tables::variations::DeltaSetIndex;

use super::*;

/// Most `fvar` axes a font may have for the search and structure tools.
pub const MAX_SEARCH_AXES: usize = 32;
/// Most distinct variation regions those tools take.
pub const MAX_SEARCH_REGIONS: usize = 4_096;
/// Most (output axis, region) deltas those tools take.
pub const MAX_SEARCH_TERMS: usize = 65_536;
/// Most samples along one axis of a contour or plot grid.
pub const MAX_SAMPLES: usize = 257;
/// Most points of a contour or plot grid.
pub const MAX_GRID_POINTS: usize = 65_536;
/// Most outline points (feature boundaries) one structure report lists.
pub const MAX_BOUNDARIES: usize = 65_536;

/// Work after which the structure and contour reports give up.
const MAX_REPORT_WORK: u64 = 500_000_000;

const HIDDEN_AXIS: u16 = 0x0001;

/// [`piecewise`] over a map as [`as_map`] sorts it, found by bisection.
pub(super) fn value_at(v: f64, map: &[(f64, f64)]) -> f64 {
    let (Some(&(first, first_to)), Some(&(last, last_to))) = (map.first(), map.last()) else { return v };
    let next = map.partition_point(|p| p.0 < v);
    match map.get(next) {
        Some(&(k, to)) if k == v => to,
        _ if v < first => v + first_to - first,
        _ if v > last => v + last_to - last,
        Some(&(b, vb)) => next.checked_sub(1).and_then(|i| map.get(i)).map_or(v, |&(a, va)| va + (vb - va) * (v - a) / (b - a)),
        None => v,
    }
}

/// One axis of one variation region, normalised: start, peak and end of its tent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Factor {
    pub axis: usize,
    pub lower: f64,
    pub peak: f64,
    pub upper: f64,
}

impl Factor {
    pub fn scalar(&self, v: f64) -> f64 {
        if v == self.peak {
            1.0
        } else if v <= self.lower || self.upper <= v {
            0.0
        } else if v < self.peak {
            (v - self.lower) / (self.peak - self.lower)
        } else {
            (v - self.upper) / (self.peak - self.upper)
        }
    }

    fn slope(&self, v: f64) -> f64 {
        if v <= self.lower || self.upper <= v {
            0.0
        } else if v < self.peak {
            1.0 / (self.peak - self.lower)
        } else if v > self.peak {
            1.0 / (self.peak - self.upper)
        } else {
            0.0
        }
    }

    fn edges(&self) -> [(f64, &'static str); 3] {
        [(self.lower, "start"), (self.peak, "peak"), (self.upper, "end")]
    }
}

/// `avar` and `fvar` read once: `x` is one normalised input per axis (before `avar`), `z` the
/// same after the segment maps.
pub(super) struct Model {
    pub axes: Vec<FvarAxis>,
    pub hidden: Vec<bool>,
    pub version: u16,
    pub has_store: bool,
    pub segments: Vec<Vec<(f64, f64)>>,
    /// The factors that take part in each region's scalar.
    pub regions: Vec<Vec<Factor>>,
    /// The store's number of each region in `regions`.
    pub region_ids: Vec<u16>,
    /// Per output axis, `(delta in F2Dot14 units, region)`, zero deltas left out.
    pub rows: Vec<Vec<(f64, usize)>>,
    /// Evaluation work done, in terms and factors.
    pub work: Cell<u64>,
}

fn hidden_flags(font: &SfntFont) -> Result<Vec<bool>> {
    let data = font.get(FVAR).ok_or_else(|| TablesError::MissingTable("fvar".into()))?;
    let fvar = Fvar::read(FontData::new(data)).map_err(|e| TablesError::invalid(format!("the fvar table cannot be read: {e}")))?;
    let records = fvar.axes().map_err(|e| TablesError::invalid(format!("the fvar axes cannot be read: {e}")))?;
    Ok(records.iter().map(|r| r.flags() & HIDDEN_AXIS != 0).collect())
}

impl Model {
    pub fn read(font: &SfntFont) -> Result<Model> {
        let axes = fvar_axes(font)?;
        if axes.len() > MAX_SEARCH_AXES {
            return Err(TablesError::TooLarge { what: "the fvar axis count of an avar search", limit: MAX_SEARCH_AXES });
        }
        let n = axes.len();
        let mut model = Model {
            hidden: hidden_flags(font)?,
            version: 1,
            has_store: false,
            segments: vec![Vec::new(); n],
            regions: Vec::new(),
            region_ids: Vec::new(),
            rows: vec![Vec::new(); n],
            work: Cell::new(0),
            axes,
        };
        let Some(avar) = read_avar(font, &model.axes)? else { return Ok(model) };
        model.version = avar.major;
        if avar.segments.iter().any(|s| s.len() > MAX_MAP_POINTS) {
            return Err(TablesError::TooLarge { what: "the points of one axis map", limit: MAX_MAP_POINTS });
        }
        for (slot, segments) in model.segments.iter_mut().zip(&avar.segments) {
            slot.clone_from(segments);
        }
        if avar.major < 2 {
            return Ok(model);
        }
        let bad = |e: read_fonts::ReadError| TablesError::invalid(format!("the avar version 2 data cannot be read: {e}"));
        let Some(store) = avar.table.var_store().transpose().map_err(bad)? else { return Ok(model) };
        model.has_store = true;
        let index_map = avar.table.axis_index_map().transpose().map_err(bad)?;
        let list = store.variation_region_list().map_err(bad)?;
        let mut terms = 0usize;
        for i in 0..n {
            let index = match &index_map {
                Some(map) => map.get(u32::try_from(i).unwrap_or(u32::MAX)).map_err(bad)?,
                None => DeltaSetIndex { outer: 0, inner: u16::try_from(i).unwrap_or(u16::MAX) },
            };
            if usize::from(index.outer) >= usize::from(store.item_variation_data_count()) {
                continue;
            }
            let Some(data) = store.item_variation_data().get(usize::from(index.outer)) else { continue };
            let data = data.map_err(bad)?;
            if index.inner >= data.item_count() {
                continue;
            }
            for (region, delta) in data.region_indexes().iter().zip(data.delta_set(index.inner)) {
                if delta == 0 {
                    continue;
                }
                terms += 1;
                if terms > MAX_SEARCH_TERMS {
                    return Err(TablesError::TooLarge { what: "the avar deltas of an avar search", limit: MAX_SEARCH_TERMS });
                }
                let id = region.get();
                let slot = match model.region_ids.iter().position(|r| *r == id) {
                    Some(slot) => slot,
                    None => {
                        if model.regions.len() >= MAX_SEARCH_REGIONS {
                            return Err(TablesError::TooLarge { what: "the avar regions of an avar search", limit: MAX_SEARCH_REGIONS });
                        }
                        let record = list.variation_regions().get(usize::from(id)).map_err(bad)?;
                        let factors = record
                            .region_axes()
                            .iter()
                            .enumerate()
                            .filter_map(|(axis, c)| {
                                let (lower, peak, upper) = (f2(c.start_coord()), f2(c.peak_coord()), f2(c.end_coord()));
                                let ignored = peak == 0.0 || lower > peak || peak > upper || (lower < 0.0 && upper > 0.0);
                                (!ignored).then_some(Factor { axis, lower, peak, upper })
                            })
                            .collect();
                        model.regions.push(factors);
                        model.region_ids.push(id);
                        model.regions.len() - 1
                    }
                };
                if let Some(row) = model.rows.get_mut(i) {
                    row.push((f64::from(delta), slot));
                }
            }
        }
        Ok(model)
    }

    pub fn len(&self) -> usize {
        self.axes.len()
    }

    pub fn index_of(&self, tag: Tag) -> Option<usize> {
        self.axes.iter().position(|a| a.tag == tag)
    }

    pub fn tagged(&self, values: &[f64]) -> Vec<(Tag, f64)> {
        self.axes.iter().zip(values).map(|(a, &v)| (a.tag, v)).collect()
    }

    /// The normalised values axis `i`'s input can take.
    pub fn domain(&self, i: usize) -> (f64, f64) {
        self.axes.get(i).map_or((0.0, 0.0), |a| (if a.minimum < a.default { -1.0 } else { 0.0 }, if a.default < a.maximum { 1.0 } else { 0.0 }))
    }

    pub fn segment(&self, i: usize) -> &[(f64, f64)] {
        self.segments.get(i).map_or(&[], Vec::as_slice)
    }

    pub fn user(&self, i: usize, v: f64) -> f64 {
        self.axes.get(i).map_or(v, |a| denormalize_value(v, a))
    }

    pub fn intermediate(&self, x: &[f64]) -> Vec<f64> {
        x.iter().enumerate().map(|(i, &v)| value_at(v, self.segment(i))).collect()
    }

    pub fn charge(&self, cost: usize) {
        self.work.set(self.work.get().saturating_add(cost as u64));
    }

    /// What one forward evaluation costs.
    fn cost(&self) -> usize {
        self.len() + self.rows.iter().map(Vec::len).sum::<usize>() + 1
    }

    fn scalar(&self, region: usize, z: &[f64]) -> f64 {
        let mut scalar = 1.0;
        for f in self.regions.get(region).into_iter().flatten() {
            scalar *= f.scalar(z.get(f.axis).copied().unwrap_or(0.0));
            if scalar == 0.0 {
                break;
            }
        }
        scalar
    }

    fn delta(&self, output: usize, z: &[f64]) -> f64 {
        self.rows.get(output).into_iter().flatten().map(|&(d, r)| d * self.scalar(r, z)).sum()
    }

    /// The font's own forward map: with version 2 quantised and clamped.
    pub fn exact(&self, x: &[f64]) -> Vec<f64> {
        self.charge(self.cost());
        let z = self.intermediate(x);
        if self.version < 2 {
            return z;
        }
        z.iter()
            .enumerate()
            .map(|(i, &v)| {
                let mut coord = ot_round(v * ONE);
                if self.has_store {
                    coord += ot_round(self.delta(i, &z));
                }
                coord.clamp(-ONE, ONE) / ONE
            })
            .collect()
    }

    /// The forward map before rounding and clamping.
    pub fn continuous(&self, x: &[f64]) -> Vec<f64> {
        self.charge(self.cost());
        let z = self.intermediate(x);
        z.iter().enumerate().map(|(i, &v)| v + self.delta(i, &z) / ONE).collect()
    }

    /// [`Model::continuous`] and its derivatives by the inputs `columns`: one row per output.
    pub fn jacobian(&self, x: &[f64], columns: &[usize]) -> (Vec<f64>, Vec<Vec<f64>>) {
        let values = self.continuous(x);
        self.charge(self.cost().saturating_mul(columns.len()));
        let z = self.intermediate(x);
        let slopes: Vec<f64> = x.iter().enumerate().map(|(i, &v)| segment_slope(v, self.segment(i))).collect();
        let rows = (0..self.len())
            .map(|output| {
                columns
                    .iter()
                    .map(|&c| {
                        let mut d = if c == output { 1.0 } else { 0.0 };
                        for &(delta, r) in self.rows.get(output).into_iter().flatten() {
                            let factors = self.regions.get(r).map_or(&[][..], Vec::as_slice);
                            let Some(own) = factors.iter().find(|f| f.axis == c) else { continue };
                            let mut part = delta / ONE * own.slope(z.get(c).copied().unwrap_or(0.0));
                            for f in factors.iter().filter(|f| f.axis != c) {
                                part *= f.scalar(z.get(f.axis).copied().unwrap_or(0.0));
                            }
                            d += part;
                        }
                        d * slopes.get(c).copied().unwrap_or(1.0)
                    })
                    .collect()
            })
            .collect();
        (values, rows)
    }
}

/// The slope of the piecewise-linear map at `v`; 1 outside it.
pub(super) fn segment_slope(v: f64, map: &[(f64, f64)]) -> f64 {
    for w in map.windows(2) {
        if let [(a, va), (b, vb)] = *w
            && a <= v
            && v < b
        {
            return (vb - va) / (b - a);
        }
    }
    match map {
        [.., (a, va), (b, vb)] if v == *b => (vb - va) / (b - a),
        _ => 1.0,
    }
}

pub(super) fn sorted_unique(mut values: Vec<f64>) -> Vec<f64> {
    values.sort_by(f64::total_cmp);
    values.dedup();
    values
}

/// `lower`, `upper` and the map's points between them.
pub(super) fn segment_points(map: &[(f64, f64)], lower: f64, upper: f64) -> Vec<f64> {
    let mut points = vec![lower, upper];
    points.extend(map.iter().map(|p| p.0).filter(|k| lower < *k && *k < upper));
    sorted_unique(points)
}

/// Every isolated preimage of `value`, and both ends of every interval mapping to it.
pub(super) fn preimages(value: f64, map: &[(f64, f64)], lower: f64, upper: f64) -> Vec<f64> {
    let points = segment_points(map, lower, upper);
    let mut out = Vec::new();
    if let [only] = points.as_slice()
        && value_at(*only, map) == value
    {
        out.push(*only);
    }
    for w in points.windows(2) {
        let [a, b] = *w else { continue };
        let (va, vb) = (value_at(a, map), value_at(b, map));
        if va.min(vb) <= value && value <= va.max(vb) {
            if va == vb {
                out.extend([a, b, 0f64.max(a).min(b)]);
            } else {
                out.push(a + (value - va) * (b - a) / (vb - va));
            }
        }
    }
    sorted_unique(out)
}

/// The preimage of `value` nearest the default, or the point whose image is nearest `value`.
pub(super) fn inverse_segment(value: f64, map: &[(f64, f64)], lower: f64, upper: f64) -> f64 {
    preimages(value, map, lower, upper).into_iter().min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or_else(|| {
        segment_points(map, lower, upper)
            .into_iter()
            .min_by(|a, b| (value_at(*a, map) - value).abs().total_cmp(&(value_at(*b, map) - value).abs()))
            .unwrap_or(0.0)
    })
}

/// Where a tent with a collapsed edge jumps, pulled back through the segment map.
fn jump_preimages(f: &Factor, map: &[(f64, f64)], lower: f64, upper: f64) -> Vec<f64> {
    let (at_start, at_end) = (f.lower == f.peak, f.upper == f.peak);
    if !at_start && !at_end {
        return Vec::new();
    }
    let roots = preimages(f.peak, map, lower, upper);
    let mut points = segment_points(map, lower, upper);
    points.extend(&roots);
    let points = sorted_unique(points);
    roots
        .into_iter()
        .filter(|&root| {
            let index = points.iter().position(|p| *p >= root).unwrap_or(points.len());
            let before = index.checked_sub(1).and_then(|i| points.get(i));
            let after = points.get(index + 1);
            [before, after].into_iter().flatten().any(|&p| {
                let value = value_at((p + root) / 2.0, map);
                (at_start && value < f.peak) || (at_end && value > f.peak)
            })
        })
        .collect()
}

fn merge_intervals(mut intervals: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (a, b) in intervals {
        match merged.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    merged
}

/// Where the tent of `f`, seen through `map`, is not zero, as closed intervals of the input.
fn support_ranges(f: &Factor, map: &[(f64, f64)], lower: f64, upper: f64) -> Vec<(f64, f64)> {
    let mut points = segment_points(map, lower, upper);
    for (edge, _) in f.edges() {
        points.extend(preimages(edge, map, lower, upper));
    }
    let points = sorted_unique(points);
    let on = |v: f64| f.scalar(value_at(v, map)) != 0.0;
    let mut intervals: Vec<(f64, f64)> = points.iter().filter(|p| on(**p)).map(|&p| (p, p)).collect();
    intervals.extend(points.windows(2).filter_map(|w| match *w {
        [a, b] if on((a + b) / 2.0) => Some((a, b)),
        _ => None,
    }));
    merge_intervals(intervals)
}

/// One region that reaches an output on the slice with hidden inputs at their defaults.
struct SliceRegion {
    region: usize,
    /// Per free factor axis, where the factor is not zero.
    ranges: Vec<(usize, Vec<(f64, f64)>)>,
    /// Per output axis, the delta in normalised units.
    deltas: Vec<(usize, f64)>,
}

/// The public input space: hidden and one-value axes stay at their defaults.
pub(super) struct Slice<'a> {
    model: &'a Model,
    pub free: Vec<bool>,
    knots: Vec<Vec<f64>>,
    zranges: Vec<(f64, f64)>,
    regions: Vec<SliceRegion>,
}

impl<'a> Slice<'a> {
    pub fn new(model: &'a Model) -> Result<Self> {
        let free: Vec<bool> = model.axes.iter().zip(&model.hidden).map(|(a, &h)| !h && a.minimum < a.maximum).collect();
        let domain = |i: usize| if free.get(i).copied().unwrap_or(false) { model.domain(i) } else { (0.0, 0.0) };
        let mut knots = Vec::with_capacity(model.len());
        let mut zranges = Vec::with_capacity(model.len());
        for i in 0..model.len() {
            let (lo, hi) = domain(i);
            let mut points = segment_points(model.segment(i), lo, hi);
            points.push(0.0);
            let points = sorted_unique(points);
            let mapped: Vec<f64> = points.iter().map(|&p| piecewise(p, model.segment(i))).collect();
            zranges.push((mapped.iter().copied().fold(f64::INFINITY, f64::min), mapped.iter().copied().fold(f64::NEG_INFINITY, f64::max)));
            knots.push(points);
        }
        let mut regions = Vec::new();
        'region: for (r, factors) in model.regions.iter().enumerate() {
            let mut ranges = Vec::new();
            for f in factors {
                if free.get(f.axis).copied().unwrap_or(false) {
                    let (lo, hi) = domain(f.axis);
                    model.charge(model.segment(f.axis).len().saturating_mul(64) + 64);
                    if model.work.get() > MAX_REPORT_WORK {
                        return Err(TablesError::TooLarge { what: "the work of an avar structure report", limit: MAX_REPORT_WORK as usize });
                    }
                    let on = support_ranges(f, model.segment(f.axis), lo, hi);
                    if on.is_empty() {
                        continue 'region;
                    }
                    ranges.push((f.axis, on));
                } else if f.scalar(zranges.get(f.axis).map_or(0.0, |z| z.0)) == 0.0 {
                    continue 'region;
                }
            }
            for f in factors.iter().filter(|f| free.get(f.axis).copied().unwrap_or(false)) {
                let (lo, hi) = domain(f.axis);
                if let Some(k) = knots.get_mut(f.axis) {
                    for (edge, _) in f.edges() {
                        k.extend(preimages(edge, model.segment(f.axis), lo, hi));
                    }
                }
            }
            let deltas: Vec<(usize, f64)> = model
                .rows
                .iter()
                .enumerate()
                .filter_map(|(output, row)| {
                    let sum: f64 = row.iter().filter(|(_, i)| *i == r).map(|(d, _)| d).sum();
                    (sum != 0.0).then_some((output, sum / ONE))
                })
                .collect();
            if !deltas.is_empty() {
                regions.push(SliceRegion { region: r, ranges, deltas });
            }
        }
        let knots = knots.into_iter().map(sorted_unique).collect();
        Ok(Slice { model, free, knots, zranges, regions })
    }

    /// Per output axis, bounds that no input of the slice leaves. They bound each axis alone,
    /// not what the axes reach together.
    pub fn bounds(&self) -> Vec<(f64, f64)> {
        let model = self.model;
        let fixed_off =
            |f: &Factor| !self.free.get(f.axis).copied().unwrap_or(false) && f.scalar(self.zranges.get(f.axis).map_or(0.0, |z| z.0)) == 0.0;
        self.zranges
            .iter()
            .enumerate()
            .map(|(i, &(lo, hi))| {
                if model.version < 2 {
                    return (lo, hi);
                }
                let (mut down, mut up) = (0.0, 0.0);
                for &(delta, r) in model.rows.get(i).into_iter().flatten() {
                    let factors = model.regions.get(r).map_or(&[][..], Vec::as_slice);
                    if factors.iter().any(fixed_off) {
                        continue;
                    }
                    if factors.is_empty() {
                        down += delta;
                        up += delta;
                    } else {
                        down += delta.min(0.0);
                        up += delta.max(0.0);
                    }
                }
                let lo = (ot_round(lo * ONE) + ot_round(down)) / ONE;
                let hi = (ot_round(hi * ONE) + ot_round(up)) / ONE;
                if model.has_store { (lo.clamp(-1.0, 1.0), hi.clamp(-1.0, 1.0)) } else { (lo, hi) }
            })
            .collect()
    }
}

/// One public input axis, in user coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct AxisReport {
    pub tag: Tag,
    pub minimum: f64,
    pub default: f64,
    pub maximum: f64,
    /// Where the mapping of this axis may bend or jump.
    pub knots: Vec<f64>,
}

/// Where the mapping may bend or jump.
#[derive(Clone, Debug, PartialEq)]
pub enum Boundary {
    /// A bend of an axis's segment map.
    Segment { axis: Tag, value: f64 },
    /// A start, peak or end of a region, on the input values of the other axes in `ranges`.
    Region { region: u16, axis: Tag, value: f64, roles: Vec<&'static str>, ranges: Vec<(Tag, Vec<(f64, f64)>)>, outputs: Vec<Tag> },
}

/// One region: where it applies and what it adds.
#[derive(Clone, Debug, PartialEq)]
pub struct RegionReport {
    pub index: u16,
    /// Per input axis, the user values where the region applies.
    pub ranges: Vec<(Tag, Vec<(f64, f64)>)>,
    /// Per output axis, the delta in normalised units.
    pub outputs: Vec<(Tag, f64)>,
    /// Two or more axes that can vary take part.
    pub interaction: bool,
}

/// The structure of an `avar` mapping.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AvarAnalysis {
    pub axes: Vec<AxisReport>,
    /// Hidden and one-value inputs, at their defaults.
    pub fixed: Vec<(Tag, f64)>,
    /// The normalised output at the default location.
    pub default_output: Vec<(Tag, f64)>,
    /// Per output axis, bounds on the normalised output.
    pub output_bounds: Vec<(Tag, f64, f64)>,
    pub boundaries: Vec<Boundary>,
    pub regions: Vec<RegionReport>,
}

/// The structural features of the font's `avar` mapping. They are candidates: overlapping
/// regions may cancel, and rounding steps are not listed.
pub fn analyze_avar(font: &SfntFont) -> Result<AvarAnalysis> {
    let model = Model::read(font)?;
    let slice = Slice::new(&model)?;
    analysis(&slice)
}

pub(super) fn analysis(slice: &Slice<'_>) -> Result<AvarAnalysis> {
    let model = slice.model;
    let tag = |i: usize| model.axes.get(i).map_or(*b"    ", |a| a.tag);
    let is_free = |i: usize| slice.free.get(i).copied().unwrap_or(false);
    let varies = |i: usize| is_free(i) && slice.zranges.get(i).is_some_and(|z| z.0 != z.1);
    let user_ranges = |ranges: &[(usize, Vec<(f64, f64)>)]| -> Vec<(Tag, Vec<(f64, f64)>)> {
        ranges.iter().map(|(i, r)| (tag(*i), r.iter().map(|&(a, b)| (model.user(*i, a), model.user(*i, b))).collect())).collect()
    };
    let too_many = || TablesError::TooLarge { what: "the avar boundaries", limit: MAX_BOUNDARIES };
    let mut out = AvarAnalysis::default();
    for i in 0..model.len() {
        let Some(a) = model.axes.get(i) else { continue };
        if !is_free(i) {
            out.fixed.push((a.tag, a.default));
            continue;
        }
        let knots = slice.knots.get(i).into_iter().flatten().map(|&v| model.user(i, v)).collect();
        out.axes.push(AxisReport { tag: a.tag, minimum: a.minimum, default: a.default, maximum: a.maximum, knots });
        let (lo, hi) = model.domain(i);
        let map = model.segment(i);
        for w in segment_points(map, lo, hi).windows(3) {
            let [a_, k, b] = *w else { continue };
            let (va, vk, vb) = (piecewise(a_, map), piecewise(k, map), piecewise(b, map));
            if (vk - va) / (k - a_) != (vb - vk) / (b - k) {
                out.boundaries.push(Boundary::Segment { axis: a.tag, value: model.user(i, k) });
            }
        }
    }
    let zero = vec![0.0; model.len()];
    out.default_output = model.tagged(&model.exact(&zero));
    out.output_bounds = model.axes.iter().zip(slice.bounds()).map(|(a, (lo, hi))| (a.tag, lo, hi)).collect();
    for r in &slice.regions {
        let id = model.region_ids.get(r.region).copied().unwrap_or(0);
        let outputs: Vec<(Tag, f64)> = r.deltas.iter().map(|&(i, d)| (tag(i), d)).collect();
        out.regions.push(RegionReport {
            index: id,
            ranges: user_ranges(&r.ranges),
            outputs: outputs.clone(),
            interaction: r.ranges.iter().filter(|(i, _)| varies(*i)).count() > 1,
        });
        for f in model.regions.get(r.region).into_iter().flatten().filter(|f| varies(f.axis)) {
            let (lo, hi) = model.domain(f.axis);
            let others: Vec<(usize, Vec<(f64, f64)>)> = r.ranges.iter().filter(|(i, _)| *i != f.axis).cloned().collect();
            // Edges are in order; equal ones share one boundary.
            let mut edges: Vec<(f64, Vec<&'static str>)> = Vec::with_capacity(3);
            for (edge, role) in f.edges() {
                match edges.last_mut() {
                    Some(last) if last.0 == edge => last.1.push(role),
                    _ => edges.push((edge, vec![role])),
                }
            }
            for (edge, roles) in edges {
                for value in preimages(edge, model.segment(f.axis), lo, hi) {
                    if out.boundaries.len() >= MAX_BOUNDARIES {
                        return Err(too_many());
                    }
                    out.boundaries.push(Boundary::Region {
                        region: id,
                        axis: tag(f.axis),
                        value: model.user(f.axis, value),
                        roles: roles.clone(),
                        ranges: user_ranges(&others),
                        outputs: outputs.iter().map(|o| o.0).collect(),
                    });
                }
            }
        }
    }
    Ok(out)
}

/// Which level set of which output to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct ContourQuery {
    /// One or two input axes.
    pub axes: Vec<Tag>,
    pub output: Tag,
    /// The normalised output value.
    pub level: f64,
    /// Other inputs, user coordinates; not named ones are at their default.
    pub at: Vec<(Tag, f64)>,
    pub samples: usize,
}

/// A level set of one output on a one- or two-axis slice, in user coordinates of the inputs.
/// Points and segment ends have one value per axis of the query.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contour {
    pub fixed: Vec<(Tag, f64)>,
    pub points: Vec<Vec<f64>>,
    pub lines: Vec<[Vec<f64>; 2]>,
    /// Grid cells that are at the level all over: `[x0, y0, x1, y1]`.
    pub boxes: Vec<[f64; 4]>,
}

/// The validated slice of a contour or plot: axis indices, the fixed inputs as a normalised
/// location, and the sample grid of each axis in user coordinates.
pub(super) struct Grid {
    pub axes: Vec<usize>,
    pub base: Vec<f64>,
    pub values: Vec<Vec<f64>>,
}

impl Slice<'_> {
    pub fn grid(&self, axes: &[Tag], at: &[(Tag, f64)], samples: usize) -> Result<Grid> {
        let model = self.model;
        let bad = |message: String| TablesError::BadOptions(message);
        if !(1..=2).contains(&axes.len()) || (axes.len() == 2 && axes.first() == axes.last()) {
            return Err(bad("choose one or two different input axes".into()));
        }
        if !(2..=MAX_SAMPLES).contains(&samples) {
            return Err(bad(format!("samples must be from 2 to {MAX_SAMPLES}")));
        }
        let mut indices = Vec::with_capacity(axes.len());
        for &tag in axes {
            let i = model.index_of(tag).ok_or_else(|| bad(format!("unknown axis tag: {}", tag_str(tag))))?;
            if !self.free.get(i).copied().unwrap_or(false) {
                return Err(bad(format!("the axis `{}` is hidden or has one value: it cannot be an axis of the slice", tag_str(tag))));
            }
            indices.push(i);
        }
        let mut base = vec![0.0; model.len()];
        for (n, &(tag, v)) in at.iter().enumerate() {
            let i = model.index_of(tag).ok_or_else(|| bad(format!("unknown axis tag: {}", tag_str(tag))))?;
            let Some(axis) = model.axes.get(i) else { continue };
            if at.iter().skip(n + 1).any(|(t, _)| *t == tag) {
                return Err(bad(format!("the axis `{}` is given twice", tag_str(tag))));
            }
            if !v.is_finite() || v < axis.minimum || v > axis.maximum {
                return Err(bad(format!("the value of `{}` must be from {} to {}", tag_str(tag), axis.minimum, axis.maximum)));
            }
            if indices.contains(&i) {
                return Err(bad(format!("`{}` is an axis of the slice: it cannot be fixed too", tag_str(tag))));
            }
            if !self.free.get(i).copied().unwrap_or(false) && v != axis.default {
                return Err(bad(format!("the hidden or one-value input `{}` stays at its default", tag_str(tag))));
            }
            if let Some(slot) = base.get_mut(i) {
                *slot = normalize_value(v, axis);
            }
        }
        let values: Vec<Vec<f64>> = indices
            .iter()
            .map(|&i| {
                let (lo, hi) = model.domain(i);
                let mut grid = self.knots.get(i).cloned().unwrap_or_default();
                grid.extend((0..samples).map(|s| lo + (hi - lo) * s as f64 / (samples - 1) as f64));
                sorted_unique(grid.into_iter().map(|v| model.user(i, v)).collect())
            })
            .collect();
        let points = values.iter().map(Vec::len).try_fold(1usize, usize::checked_mul);
        if points.is_some_and(|n| n <= MAX_GRID_POINTS && n.saturating_mul(model.cost()) as u64 > MAX_REPORT_WORK) {
            return Err(TablesError::TooLarge { what: "the work of a slice grid (lower samples)", limit: MAX_REPORT_WORK as usize });
        }
        if points.is_none_or(|n| n > MAX_GRID_POINTS) {
            return Err(TablesError::TooLarge { what: "the points of the slice grid", limit: MAX_GRID_POINTS });
        }
        Ok(Grid { axes: indices, base, values })
    }

    /// The normalised location of a grid point given in user coordinates.
    pub fn location(&self, grid: &Grid, point: &[f64]) -> Vec<f64> {
        let mut x = grid.base.clone();
        for (&i, &v) in grid.axes.iter().zip(point) {
            if let (Some(slot), Some(axis)) = (x.get_mut(i), self.model.axes.get(i)) {
                *slot = normalize_value(v, axis);
            }
        }
        x
    }

    /// Refuses a slice on which `output` jumps: a grid would draw across the jump.
    fn check_jumps(&self, grid: &Grid, output: usize) -> Result<()> {
        let model = self.model;
        let z = model.intermediate(&grid.base);
        for r in &self.regions {
            if !r.deltas.iter().any(|d| d.0 == output) {
                continue;
            }
            let factors = model.regions.get(r.region).map_or(&[][..], Vec::as_slice);
            if factors.iter().any(|f| !grid.axes.contains(&f.axis) && f.scalar(z.get(f.axis).copied().unwrap_or(0.0)) == 0.0) {
                continue;
            }
            for f in factors.iter().filter(|f| grid.axes.contains(&f.axis)) {
                let (lo, hi) = model.domain(f.axis);
                if !jump_preimages(f, model.segment(f.axis), lo, hi).is_empty() {
                    return Err(TablesError::Unsupported("contours of a slice on which the mapping jumps (see the analysis boundaries)".into()));
                }
            }
        }
        Ok(())
    }

    pub fn contour(&self, query: &ContourQuery) -> Result<Contour> {
        let model = self.model;
        if !query.level.is_finite() {
            return Err(TablesError::BadOptions("the contour level must be a finite number".into()));
        }
        let output =
            model.index_of(query.output).ok_or_else(|| TablesError::BadOptions(format!("unknown output axis: {}", tag_str(query.output))))?;
        let grid = self.grid(&query.axes, &query.at, query.samples)?;
        self.check_jumps(&grid, output)?;
        let fixed = model
            .axes
            .iter()
            .enumerate()
            .filter(|(i, _)| !grid.axes.contains(i))
            .map(|(i, a)| (a.tag, model.user(i, grid.base.get(i).copied().unwrap_or(0.0))))
            .collect();
        let mut out = Contour { fixed, ..Contour::default() };
        let eval = |p: &[f64]| model.continuous(&self.location(&grid, p)).get(output).copied().unwrap_or(0.0) - query.level;
        match grid.values.as_slice() {
            [xs] => contour_line(xs, &eval, &mut out),
            [xs, ys] => contour_plane(xs, ys, &eval, &mut out),
            _ => {}
        }
        Ok(out)
    }
}

/// The level set of the font's `avar` mapping that `query` asks for, traced on the map before
/// rounding and clamping (levels 1 and −1 show where it saturates).
pub fn avar_contour(font: &SfntFont, query: &ContourQuery) -> Result<Contour> {
    let model = Model::read(font)?;
    Slice::new(&model)?.contour(query)
}

fn contour_line(xs: &[f64], eval: &dyn Fn(&[f64]) -> f64, out: &mut Contour) {
    let values: Vec<f64> = xs.iter().map(|&x| eval(&[x])).collect();
    let mut flat = Vec::new();
    let mut points: Vec<f64> = xs.iter().zip(&values).filter(|(_, v)| **v == 0.0).map(|(x, _)| *x).collect();
    for (x, v) in xs.windows(2).zip(values.windows(2)) {
        let ([a, b], [va, vb]) = (x, v) else { continue };
        if *va == 0.0 && *vb == 0.0 {
            flat.push((*a, *b));
        } else if va * vb < 0.0 {
            let (mut lo, mut hi, sign) = (*a, *b, va.signum());
            for _ in 0..80 {
                let mid = (lo + hi) / 2.0;
                if eval(&[mid]) * sign > 0.0 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            points.push((lo + hi) / 2.0);
        }
    }
    let flat = merge_intervals(flat);
    out.points = sorted_unique(points).into_iter().filter(|p| !flat.iter().any(|(a, b)| a <= p && p <= b)).map(|p| vec![p]).collect();
    out.lines = flat.into_iter().map(|(a, b)| [vec![a], vec![b]]).collect();
}

/// Marching squares. `xs` and `ys` are increasing.
fn contour_plane(xs: &[f64], ys: &[f64], eval: &dyn Fn(&[f64]) -> f64, out: &mut Contour) {
    let z: Vec<Vec<f64>> = ys.iter().map(|&y| xs.iter().map(|&x| eval(&[x, y])).collect()).collect();
    let at = |i: usize, j: usize| z.get(j).and_then(|row| row.get(i)).copied();
    let pos = |i: usize, j: usize| Some([*xs.get(i)?, *ys.get(j)?]);
    let flat_cell = |i: usize, j: usize| [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)].iter().all(|&(a, b)| at(a, b) == Some(0.0));
    for j in 0..ys.len().saturating_sub(1) {
        for i in 0..xs.len().saturating_sub(1) {
            if flat_cell(i, j) {
                if let (Some([x0, y0]), Some([x1, y1])) = (pos(i, j), pos(i + 1, j + 1)) {
                    out.boxes.push([x0, y0, x1, y1]);
                }
                continue;
            }
            let corners = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
            let mut crossings: Vec<Vec<f64>> = Vec::with_capacity(4);
            for k in 0..4 {
                let (Some(&(a, b)), Some(&(c, d))) = (corners.get(k), corners.get((k + 1) % 4)) else { continue };
                let (Some(va), Some(vb), Some(p), Some(q)) = (at(a, b), at(c, d), pos(a, b), pos(c, d)) else { continue };
                if (va > 0.0) != (vb > 0.0) {
                    let t = va / (va - vb);
                    crossings.push(vec![p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
                }
            }
            // A saddle has four crossings: the sign at the middle tells which ones join.
            if crossings.len() == 4 {
                let middle: f64 = corners.iter().filter_map(|&(a, b)| at(a, b)).sum::<f64>() / 4.0;
                if (middle > 0.0) == at(i, j).is_some_and(|v| v > 0.0) {
                    crossings.rotate_left(1);
                }
            }
            for pair in crossings.chunks_exact(2) {
                if let [a, b] = pair
                    && a != b
                {
                    out.lines.push([a.clone(), b.clone()]);
                }
            }
        }
    }
    // A level reached along a grid edge without a change of sign has no crossing.
    let key = |line: &[Vec<f64>; 2]| line.iter().flatten().map(|v| v.to_bits()).collect::<Vec<_>>();
    let mut traced: std::collections::HashSet<Vec<u64>> = out.lines.iter().map(key).collect();
    for j in 0..ys.len() {
        for i in 0..xs.len() {
            if at(i, j) != Some(0.0) {
                continue;
            }
            for (a, b) in [(i + 1, j), (i, j + 1)] {
                let beside_flat = flat_cell(i, j) || (a == i && i > 0 && flat_cell(i - 1, j)) || (b == j && j > 0 && flat_cell(i, j - 1));
                if at(a, b) == Some(0.0)
                    && !beside_flat
                    && let (Some(p), Some(q)) = (pos(i, j), pos(a, b))
                {
                    let line = [p.to_vec(), q.to_vec()];
                    let back = [line[1].clone(), line[0].clone()];
                    if !traced.contains(&key(&back)) && traced.insert(key(&line)) {
                        out.lines.push(line);
                    }
                }
            }
        }
    }
}

/// Whether a location can be reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The witness maps to the target within the tolerance.
    Reachable,
    /// The output bounds exclude the target.
    Unreachable,
    /// The bounds allow it, and the search found no witness. This proves nothing.
    Undetermined,
}

impl Reach {
    pub fn name(self) -> &'static str {
        match self {
            Reach::Reachable => "reachable",
            Reach::Unreachable => "unreachable",
            Reach::Undetermined => "undetermined",
        }
    }
}

/// The answer of [`check_reachable`].
#[derive(Clone, Debug, PartialEq)]
pub struct Reachability {
    pub status: Reach,
    /// The targets asked for, normalised.
    pub target: Vec<(Tag, f64)>,
    pub tolerance: f64,
    /// The distance from the target to the output bounds: no input comes nearer.
    pub error_lower_bound: f64,
    /// The witness's inputs away from their defaults, user coordinates; absent when unreachable.
    pub input: Option<Vec<(Tag, f64)>>,
    pub output: Option<Vec<(Tag, f64)>>,
    pub error: Option<f64>,
}

/// fontTools' `normalizeValue` with `extrapolate`: not clamped to the axis range.
fn normalize_extrapolated(v: f64, a: &FvarAxis) -> f64 {
    if a.minimum == a.maximum || v == a.default {
        return 0.0;
    }
    let below = (v < a.default && a.minimum != a.default) || (v > a.default && a.maximum == a.default);
    let span = if below { a.default - a.minimum } else { a.maximum - a.default };
    (v - a.default) / span
}

/// Whether some input, hidden axes at their defaults, maps to `target` (post-`avar`; user or
/// normalised units). Axes the target does not name may end anywhere.
pub fn check_reachable(font: &SfntFont, target: &[(Tag, f64)], units: Space, tolerance: f64) -> Result<Reachability> {
    if !tolerance.is_finite() || tolerance < 0.0 {
        return Err(TablesError::BadOptions("the tolerance must be a finite number, 0 or more".into()));
    }
    if units == Space::Mapped {
        return Err(TablesError::BadOptions("targets are user or normalised values".into()));
    }
    let model = Model::read(font)?;
    let mut wanted: Vec<Option<f64>> = vec![None; model.len()];
    for &(tag, v) in target {
        let i = model.index_of(tag).ok_or_else(|| TablesError::BadOptions(format!("unknown axis tag: {}", tag_str(tag))))?;
        let (Some(axis), Some(slot)) = (model.axes.get(i), wanted.get_mut(i)) else { continue };
        if !v.is_finite() {
            return Err(TablesError::BadOptions(format!("the target of `{}` is not a finite number", tag_str(tag))));
        }
        if units == Space::User && axis.minimum == axis.maximum && v != axis.default {
            return Err(TablesError::BadOptions(format!("the axis `{}` has one value: it has no user scale beyond its default", tag_str(tag))));
        }
        if slot.is_some() {
            return Err(TablesError::BadOptions(format!("the axis `{}` is given twice", tag_str(tag))));
        }
        *slot = Some(if units == Space::User { normalize_extrapolated(v, axis) } else { v });
    }
    let slice = Slice::new(&model)?;
    let distance = |values: &[f64]| wanted.iter().zip(values).filter_map(|(w, v)| w.map(|w| (v - w) * (v - w))).sum::<f64>().sqrt();
    let lower_bound =
        wanted.iter().zip(slice.bounds()).filter_map(|(w, (lo, hi))| w.map(|w| (lo - w).max(w - hi).max(0.0).powi(2))).sum::<f64>().sqrt();
    let mut out = Reachability {
        status: Reach::Unreachable,
        target: model.axes.iter().zip(&wanted).filter_map(|(a, w)| w.map(|w| (a.tag, w))).collect(),
        tolerance,
        error_lower_bound: lower_bound,
        input: None,
        output: None,
        error: None,
    };
    if !lower_bound.is_finite() || lower_bound > tolerance {
        return Ok(out);
    }
    let mut witness = vec![0.0; model.len()];
    let mut actual = model.exact(&witness);
    if distance(&actual) > tolerance {
        // A target just past the ends can still be met within the tolerance: aim at the end.
        let clamped: Vec<(Tag, f64)> = out.target.iter().map(|&(t, v)| (t, v.clamp(-1.0, 1.0))).collect();
        let options = ReverseOptions { tolerance: 0.0, ..ReverseOptions::default() };
        let found = reverse::solve(&model, &clamped, Space::Normalized, &options, true)?;
        witness = found.normalized.iter().map(|p| p.1).collect();
        actual = model.exact(&witness);
    }
    let error = distance(&actual);
    out.status = if error <= tolerance { Reach::Reachable } else { Reach::Undetermined };
    out.input =
        Some(model.axes.iter().zip(&witness).enumerate().filter(|(_, (_, v))| **v != 0.0).map(|(i, (a, &v))| (a.tag, model.user(i, v))).collect());
    out.output = Some(model.tagged(&actual));
    out.error = Some(error);
    Ok(out)
}
