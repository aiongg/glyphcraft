//! Where the values of an item variation store peak. A variable font may give a value a region
//! that peaks between the masters the document gets; read at the masters only, the value is
//! then wrong there.

use std::collections::HashSet;

use skrifa::raw::tables::variations::{DeltaSetIndex, ItemVariationStore};
use skrifa::raw::types::F2Dot14;

/// Two locations this close (in 1/16384 steps per axis) are one: a master's design coordinates
/// come back to normalized ones with a rounding step.
const NEAR: i32 = 2;

/// The start of the warning about kerning values that peak between the masters; the feature code
/// importer takes it back when the kerning stays feature code, which holds those values.
pub(crate) const KERNING_BETWEEN: &str = "kerning that also changes between the masters was read at the masters only";

/// Most regions gone through for the deltas one reader works out.
const MAX_DELTA_WORK: usize = 1_000_000_000;

/// The work left for the deltas of one reader. Any number of values may name one row of a store,
/// and a row may have thousands of regions, so a delta costs what its row does.
pub(crate) struct DeltaWork {
    left: usize,
    /// A delta was not worked out because the work ran out.
    pub cut: bool,
}

impl Default for DeltaWork {
    fn default() -> Self {
        DeltaWork { left: MAX_DELTA_WORK, cut: false }
    }
}

impl DeltaWork {
    /// The delta of `index` at `coords`; `None` when it cannot be worked out.
    pub fn delta(&mut self, store: &ItemVariationStore<'_>, index: DeltaSetIndex, coords: &[F2Dot14]) -> Option<f64> {
        let Some(left) = self.left.checked_sub(work(store, index).saturating_add(1)).filter(|_| !self.cut) else {
            self.cut = true;
            return None;
        };
        self.left = left;
        store.compute_delta(index, coords).map(|d| d.to_f64())
    }
}

/// How many regions [`between`] goes through for `index`.
pub(crate) fn work(store: &ItemVariationStore<'_>, index: DeltaSetIndex) -> usize {
    match store.item_variation_data().get(usize::from(index.outer)) {
        Some(Ok(data)) => data.region_indexes().len(),
        _ => 0,
    }
}

/// The peaks of the regions value `index` changes in that are at none of `locations` nor at the
/// default location, each once; a coordinate a location lacks is 0.
pub(crate) fn between<'l>(
    store: &ItemVariationStore<'_>,
    index: DeltaSetIndex,
    locations: impl Iterator<Item = &'l [F2Dot14]> + Clone,
) -> Vec<Vec<F2Dot14>> {
    let mut out: Vec<Vec<F2Dot14>> = Vec::new();
    let mut seen: HashSet<Vec<F2Dot14>> = HashSet::new();
    let Some(Ok(data)) = store.item_variation_data().get(usize::from(index.outer)) else { return out };
    if index.inner >= data.item_count() {
        return out;
    }
    let Ok(list) = store.variation_region_list() else { return out };
    let regions = list.variation_regions();
    for (region, delta) in data.region_indexes().iter().zip(data.delta_set(index.inner)) {
        if delta == 0 {
            continue;
        }
        let Ok(region) = regions.get(usize::from(region.get())) else { continue };
        let peak: Vec<F2Dot14> = region.region_axes().iter().map(|a| a.peak_coord()).collect();
        let at = |l: &[F2Dot14]| {
            let bits = |c: Option<&F2Dot14>| c.map_or(0, |c| i32::from(c.to_bits()));
            (0..peak.len().max(l.len())).all(|i| (bits(peak.get(i)) - bits(l.get(i))).abs() <= NEAR)
        };
        if !seen.contains(&peak) && !at(&[]) && !locations.clone().any(at) {
            seen.insert(peak.clone());
            out.push(peak);
        }
    }
    out
}
