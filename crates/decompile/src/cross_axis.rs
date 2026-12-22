//! The variation store of an `avar` table, version 2, as cross-axis mappings: where the location
//! reaches `input`, the axes in `output` take the values given there.
//! Oracle: fontTools `varLib.avar.unbuild`.
//!
//! Ported from fontTools 4.66 `varLib/avar/unbuild.py` (MIT, Copyright (c) 2017 Just van Rossum,
//! Behdad Esfahbod and the fontTools authors; see `NOTICE`): `mappings_from_avar` and
//! `_pruneLocations`.
//!
//! The input locations are the peaks and corners of the store's regions; the ones the variation
//! model does not need are pruned. Each location kept gives a mapping with the axes the store
//! moves there. The mapping at the default location is left out when it moves nothing.
//!
//! Input is untrusted. At most [`MAX_INPUT_LOCATIONS`] locations and [`MAX_REGIONS`] regions are
//! considered, and [`MAX_REGION_REFERENCES`] region numbers read. Each region is read once, and
//! its scalar is worked out once per location, however often the store names it.

use std::collections::{BTreeMap, BTreeSet};

use glyphcraft_geom::variation::{MAX_MASTERS, VariationError, VariationModel};
use skrifa::raw::ReadError;
use skrifa::raw::tables::avar::Avar;
use skrifa::raw::tables::variations::{DeltaSetIndex, ItemVariationStore};
use skrifa::raw::types::F2Dot14;

/// Most input locations the mappings consider (the variation model's master limit).
pub const MAX_INPUT_LOCATIONS: usize = MAX_MASTERS;
/// Most different regions the store names; a store built from mappings has one per location.
pub const MAX_REGIONS: usize = 4_096;
/// Most region numbers read, over every part of the store.
pub const MAX_REGION_REFERENCES: usize = 1_000_000;

/// F2Dot14's one.
const ONE: f64 = 16_384.0;
const LOCATIONS: &str = "the input locations of the avar version 2 mappings";

/// A normalized location: `(axis index, value)` pairs in axis order.
pub type Location = Vec<(usize, f64)>;
/// One axis of a region or of a master's support: axis index, start, peak and end.
type Tent = (usize, f64, f64, f64);

/// Why the mappings could not be read.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum CrossAxisError {
    #[error("{what} are more than the limit of {limit}")]
    TooLarge { what: &'static str, limit: usize },
    #[error("{0}")]
    Invalid(String),
}

/// One mapping, in normalized coordinates after the axes' own maps. `input` leaves out the axes
/// at their default. `output` names only the axes that move; their values are not rounded and
/// can lie beyond −1 and 1.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NormalizedMapping {
    pub input: Location,
    pub output: Location,
}

/// The mappings of an `avar` table.
#[derive(Clone, Debug, PartialEq)]
pub struct CrossAxisMappings {
    pub mappings: Vec<NormalizedMapping>,
    /// Whether a store built from the mappings has the regions of this one. Regions that no set
    /// of mappings makes give mappings that agree with the font at their inputs only.
    pub exact: bool,
}

fn bad(e: ReadError) -> CrossAxisError {
    CrossAxisError::Invalid(format!("the avar version 2 data cannot be read: {e}"))
}

fn f2(v: F2Dot14) -> f64 {
    f64::from(v.to_bits()) / ONE
}

/// The cross-axis mappings of `avar` in a font with `axis_count` axes; none without a variation
/// store.
pub fn read(avar: &Avar, axis_count: usize) -> Result<CrossAxisMappings, CrossAxisError> {
    let Some(store) = avar.var_store().transpose().map_err(bad)? else { return Ok(CrossAxisMappings { mappings: Vec::new(), exact: true }) };
    let index_map = avar.axis_index_map().transpose().map_err(bad)?;

    // The regions the store names, in the order it names them, and the place of each.
    let mut named: Vec<u16> = Vec::new();
    let mut places: BTreeMap<u16, usize> = BTreeMap::new();
    let mut left = MAX_REGION_REFERENCES;
    for data in store.item_variation_data().iter() {
        let Some(data) = data else { continue };
        let data = data.map_err(bad)?;
        let indexes = data.region_indexes();
        left = left
            .checked_sub(indexes.len().saturating_add(1))
            .ok_or(CrossAxisError::TooLarge { what: "the region numbers of the avar variation store", limit: MAX_REGION_REFERENCES })?;
        for index in indexes {
            if places.contains_key(&index.get()) {
                continue;
            }
            if named.len() >= MAX_REGIONS {
                return Err(CrossAxisError::TooLarge { what: "the regions of the avar variation store", limit: MAX_REGIONS });
            }
            places.insert(index.get(), named.len());
            named.push(index.get());
        }
    }

    let mut regions: Vec<Vec<Tent>> = Vec::with_capacity(named.len());
    let mut poles: Vec<Location> = vec![Vec::new()];
    let mut inputs: Vec<Location> = vec![Vec::new()];
    let region_list = store.variation_region_list().map_err(bad)?;
    let all_regions = region_list.variation_regions();
    for index in named {
        let region = all_regions.get(usize::from(index)).map_err(bad)?;
        let mut tents: Vec<Tent> = Vec::new();
        for (a, axis) in region.region_axes().iter().enumerate() {
            if axis.peak_coord().to_bits() == 0 {
                continue;
            }
            if a >= axis_count {
                return Err(CrossAxisError::Invalid("an avar variation region has more axes than the fvar table".into()));
            }
            tents.push((a, f2(axis.start_coord()), f2(axis.peak_coord()), f2(axis.end_coord())));
        }
        let peak = peak_of(&tents);
        let corners: Vec<Vec<(usize, f64)>> =
            tents.iter().map(|&(a, start, _, end)| [start, end].into_iter().filter(|c| *c != 0.0).map(|c| (a, c)).collect()).collect();
        if !poles.contains(&peak) {
            poles.push(peak.clone());
        }
        add_input(&mut inputs, peak)?;
        for corner in product(&corners)? {
            add_input(&mut inputs, corner)?;
        }
        regions.push(tents);
    }
    inputs.sort_by(|a, b| {
        a.len()
            .cmp(&b.len())
            .then_with(|| a.iter().map(|p| p.0).cmp(b.iter().map(|p| p.0)))
            .then_with(|| a.iter().zip(b).map(|(x, y)| x.1.total_cmp(&y.1)).find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal))
    });
    let kept = prune(&inputs, &poles, axis_count)?;

    // Each axis's deltas, by the region's place in `regions`.
    let mut rows: Vec<Vec<(usize, f64)>> = Vec::with_capacity(axis_count);
    for a in 0..axis_count {
        let index = match &index_map {
            Some(map) => map.get(u32::try_from(a).unwrap_or(u32::MAX)).map_err(bad)?,
            None => DeltaSetIndex { outer: 0, inner: u16::try_from(a).unwrap_or(u16::MAX) },
        };
        rows.push(deltas(&store, index, &places)?);
    }
    let mut mappings = Vec::with_capacity(kept.len());
    for input in &kept {
        let at = dense(input, axis_count);
        let scalars: Vec<f64> = regions.iter().map(|tents| scalar(tents, &at)).collect();
        let mut output = Vec::new();
        for (a, (row, &v)) in rows.iter().zip(&at).enumerate() {
            let mut delta = 0.0;
            for &(region, d) in row {
                let weight = scalars.get(region).copied().unwrap_or(0.0);
                if weight != 0.0 {
                    delta += d * weight;
                }
            }
            if delta != 0.0 {
                output.push((a, v + delta / ONE));
            }
        }
        mappings.push(NormalizedMapping { input: input.clone(), output });
    }
    if mappings.first().is_some_and(|m| m.input.is_empty() && m.output.is_empty()) {
        mappings.remove(0);
    }

    let used: BTreeSet<usize> = rows.iter().flatten().filter(|(_, d)| *d != 0.0).map(|(region, _)| *region).collect();
    let rebuilt: BTreeSet<Vec<(usize, [u64; 3])>> = supports(&kept, axis_count)?.iter().map(|s| tent_key(s)).collect();
    // A region without a peak moves the default location, which a store built from mappings never does.
    let exact =
        used.iter().filter_map(|region| regions.get(*region)).all(|tents: &Vec<Tent>| !tents.is_empty() && rebuilt.contains(&tent_key(tents)));
    Ok(CrossAxisMappings { mappings, exact })
}

/// The deltas of one store item with the place of each one's region, one per region it names; none
/// for an index outside the store.
fn deltas(store: &ItemVariationStore<'_>, index: DeltaSetIndex, places: &BTreeMap<u16, usize>) -> Result<Vec<(usize, f64)>, CrossAxisError> {
    if index.outer >= store.item_variation_data_count() {
        return Ok(Vec::new());
    }
    let Some(data) = store.item_variation_data().get(usize::from(index.outer)) else { return Ok(Vec::new()) };
    let data = data.map_err(bad)?;
    if index.inner >= data.item_count() {
        return Ok(Vec::new());
    }
    let mut out: Vec<(usize, f64)> = Vec::new();
    let mut slots: BTreeMap<usize, usize> = BTreeMap::new();
    for (region, d) in data.region_indexes().iter().zip(data.delta_set(index.inner)) {
        // Every region the store names has a place.
        let Some(&region) = places.get(&region.get()) else { continue };
        let at = *slots.entry(region).or_insert(out.len());
        match out.get_mut(at) {
            Some(slot) => slot.1 += f64::from(d),
            None => out.push((region, f64::from(d))),
        }
    }
    Ok(out)
}

/// fontTools' `supportScalar` with OpenType's rules.
fn scalar(tents: &[Tent], location: &[f64]) -> f64 {
    let mut scalar = 1.0;
    for &(axis, lower, peak, upper) in tents {
        if peak == 0.0 || lower > peak || peak > upper || (lower < 0.0 && upper > 0.0) {
            continue;
        }
        let v = location.get(axis).copied().unwrap_or(0.0);
        if v == peak {
            continue;
        }
        if v <= lower || upper <= v {
            return 0.0;
        }
        scalar *= if v < peak { (v - lower) / (peak - lower) } else { (v - upper) / (peak - upper) };
    }
    scalar
}

/// `location` with a value for every axis.
fn dense(location: &[(usize, f64)], axis_count: usize) -> Vec<f64> {
    let mut out = vec![0.0; axis_count];
    for &(a, v) in location {
        if let Some(slot) = out.get_mut(a) {
            *slot = v;
        }
    }
    out
}

/// The peak location of a region or support.
fn peak_of(tents: &[Tent]) -> Location {
    tents.iter().map(|&(a, _, peak, _)| (a, peak)).collect()
}

fn location_key(location: &[(usize, f64)]) -> Vec<(usize, u64)> {
    location.iter().map(|&(a, v)| (a, v.to_bits())).collect()
}

fn tent_key(tents: &[Tent]) -> Vec<(usize, [u64; 3])> {
    // Adding 0 makes −0 and 0 one value.
    tents.iter().map(|&(a, start, peak, end)| (a, [start, peak, end].map(|v| (v + 0.0).to_bits()))).collect()
}

/// Adds `location` to the input set unless it is there, within [`MAX_INPUT_LOCATIONS`].
fn add_input(inputs: &mut Vec<Location>, location: Location) -> Result<(), CrossAxisError> {
    if inputs.contains(&location) {
        return Ok(());
    }
    if inputs.len() >= MAX_INPUT_LOCATIONS {
        return Err(CrossAxisError::TooLarge { what: LOCATIONS, limit: MAX_INPUT_LOCATIONS });
    }
    inputs.push(location);
    Ok(())
}

/// Every location that takes one corner value per axis (`itertools.product`), at most
/// [`MAX_INPUT_LOCATIONS`] of them.
fn product(corners: &[Vec<(usize, f64)>]) -> Result<Vec<Location>, CrossAxisError> {
    let mut count: usize = 1;
    for c in corners {
        count = count
            .checked_mul(c.len())
            .filter(|n| *n <= MAX_INPUT_LOCATIONS)
            .ok_or(CrossAxisError::TooLarge { what: LOCATIONS, limit: MAX_INPUT_LOCATIONS })?;
    }
    let mut out: Vec<Location> = vec![Vec::new()];
    for c in corners {
        let mut next = Vec::with_capacity(out.len().saturating_mul(c.len()));
        for partial in &out {
            for &p in c {
                let mut l = partial.clone();
                l.push(p);
                next.push(l);
            }
        }
        out = next;
    }
    Ok(out)
}

/// The supports of the variation model of masters at `locations`, in the model's order, as the
/// axes away from 0.
fn supports(locations: &[Location], axis_count: usize) -> Result<Vec<Vec<Tent>>, CrossAxisError> {
    let locations: Vec<Vec<f64>> = locations.iter().map(|l| dense(l, axis_count)).collect();
    let model = VariationModel::new(&locations, false).map_err(|e| match e {
        VariationError::Size => CrossAxisError::TooLarge { what: LOCATIONS, limit: MAX_INPUT_LOCATIONS },
        other => CrossAxisError::Invalid(format!("the avar version 2 regions make no variation model: {other}")),
    })?;
    Ok(model
        .regions()
        .iter()
        .map(|r| r.0.iter().enumerate().filter(|(_, a)| a.peak != 0.0).map(|(i, a)| (i, a.start, a.peak, a.end)).collect())
        .collect())
}

/// The masters `_pruneLocations` keeps, as positions in the model's order.
#[derive(Default)]
struct Pins {
    list: Vec<usize>,
    seen: BTreeSet<usize>,
    /// `(axes, axis, value)` of every pin on each of its axes; `axes` numbers its set of axes.
    values: BTreeSet<(usize, usize, u64)>,
}

impl Pins {
    fn add(&mut self, at: usize, axes: usize, support: &[Tent]) {
        if self.seen.insert(at) {
            self.list.push(at);
            self.values.extend(support.iter().map(|&(a, _, peak, _)| (axes, a, peak.to_bits())));
        }
    }
}

/// `_pruneLocations`: the poles, and for each support edge of a pole that is not −1, 0 or 1 a
/// location pinning it, found among the pins so far or the earlier masters of the model.
fn prune(inputs: &[Location], poles: &[Location], axis_count: usize) -> Result<Vec<Location>, CrossAxisError> {
    let supports = supports(inputs, axis_count)?;
    let by_peak: BTreeMap<Vec<(usize, u64)>, usize> = supports.iter().enumerate().map(|(i, s)| (location_key(&peak_of(s)), i)).collect();
    // The set of axes of each master, numbered, and the masters by set, axis and peak value.
    let mut sets: BTreeMap<Vec<usize>, usize> = BTreeMap::new();
    let mut masters: Vec<(usize, &[Tent])> = Vec::with_capacity(supports.len());
    let mut at_value: BTreeMap<(usize, usize, u64), Vec<usize>> = BTreeMap::new();
    for (i, support) in supports.iter().enumerate() {
        let next = sets.len();
        let axes = *sets.entry(support.iter().map(|t| t.0).collect()).or_insert(next);
        for &(a, _, peak, _) in support {
            at_value.entry((axes, a, peak.to_bits())).or_default().push(i);
        }
        masters.push((axes, support.as_slice()));
    }

    let mut pins = Pins::default();
    let mut pole_masters = Vec::with_capacity(poles.len());
    for pole in poles {
        let found = by_peak.get(&location_key(pole)).and_then(|&i| Some((i, *masters.get(i)?)));
        let Some((i, (axes, support))) = found else {
            return Err(CrossAxisError::Invalid("an avar version 2 region matches no master of the model".into()));
        };
        pins.add(i, axes, support);
        pole_masters.push((i, axes, support));
    }
    for (i, axes, support) in pole_masters {
        for &(axis, start, _, end) in support {
            for v in [start, end] {
                if v == -1.0 || v == 0.0 || v == 1.0 || pins.values.contains(&(axes, axis, v.to_bits())) {
                    continue;
                }
                let earlier = at_value.get(&(axes, axis, v.to_bits())).and_then(|at| at.iter().rev().find(|j| **j < i).copied());
                let Some((j, (axes, support))) = earlier.and_then(|j| Some((j, *masters.get(j)?))) else {
                    return Err(CrossAxisError::Invalid("the avar version 2 regions leave a support edge with no master to pin it".into()));
                };
                pins.add(j, axes, support);
            }
        }
    }
    Ok(pins.list.iter().filter_map(|&i| supports.get(i)).map(|s| peak_of(s)).collect())
}
