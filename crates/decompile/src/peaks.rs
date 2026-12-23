//! Where the values of an item variation store peak. A variable font may give a value a region
//! that peaks between the masters the document gets; read at the masters only, the value is
//! then wrong there.

use std::collections::{HashMap, HashSet};

use skrifa::raw::tables::variations::{DeltaSetIndex, ItemVariationData, ItemVariationStore};
use skrifa::raw::types::{F2Dot14, F48Dot16, Fixed};

/// Two locations this close (in 1/16384 steps per axis) are one: a master's design coordinates
/// come back to normalized ones with a rounding step.
const NEAR: i32 = 2;

/// The start of the warning about kerning values that peak between the masters; the feature code
/// importer takes it back when the kerning stays feature code, which holds those values.
pub(crate) const KERNING_BETWEEN: &str = "kerning that also changes between the masters was read at the masters only";

/// Most steps one reader spends on deltas; a step is about one value of a row. Of 24 public fonts,
/// Roboto Serif Italic (64,000 kerning values at 80 locations) and Google Sans Flex (10,000 at 389)
/// need the most, about 55 million by count, so this leaves room for more than three times as much.
const MAX_DELTA_WORK: usize = 200_000_000;

/// Steps a delta costs besides the values it adds up: finding what is kept for its location.
const DELTA_STEPS: usize = 8;

/// Steps the scalar of one region costs per [`AXES_PER_STEP`] axes.
const SCALAR_STEPS: usize = 8;

/// Most scalars and places kept, 16 bytes each at most; past it all are worked out again.
const MAX_KEPT: usize = 4_000_000;

/// What a kept location or row counts for in [`MAX_KEPT`] besides its scalars.
const KEPT_ENTRY: usize = 8;

/// The work left for the deltas of one reader, all from one store. Any number of values may name
/// one row of a store, and a row may have thousands of regions, so a delta costs what its row does.
/// The scalars of the regions are worked out once per location, and so are the places of a row whose
/// scalar is not 0: at most locations that is a small part of it.
pub(crate) struct DeltaWork {
    left: usize,
    /// A delta was not worked out because the work ran out.
    pub cut: bool,
    at: Vec<At>,
    /// The place in `at` of each location.
    places: HashMap<Vec<F2Dot14>, usize>,
    /// The place in `at` of the location asked for last.
    last: usize,
    /// How much `at` holds, as [`MAX_KEPT`] counts it.
    kept: usize,
}

/// What is kept for one location.
struct At {
    coords: Vec<F2Dot14>,
    /// The scalar of each region of the store.
    scalars: Vec<Fixed>,
    /// By item variation data: the places in its rows whose region has a scalar other than 0, with
    /// the scalar. `None` when the rows name a region the store does not have.
    rows: HashMap<u16, Option<Vec<(u16, Fixed)>>>,
}

impl Default for DeltaWork {
    fn default() -> Self {
        DeltaWork { left: MAX_DELTA_WORK, cut: false, at: Vec::new(), places: HashMap::new(), last: 0, kept: 0 }
    }
}

impl DeltaWork {
    /// The delta of `index` at `coords`, as [`ItemVariationStore::compute_delta`] gives it; `None`
    /// when it cannot be worked out.
    pub fn delta(&mut self, store: &ItemVariationStore<'_>, index: DeltaSetIndex, coords: &[F2Dot14]) -> Option<f64> {
        if self.cut {
            return None;
        }
        self.spend(DELTA_STEPS)?;
        if coords.is_empty() || index == DeltaSetIndex::NO_VARIATION_INDEX {
            return Some(0.0);
        }
        let data = match store.item_variation_data().get(usize::from(index.outer)) {
            Some(data) => data.ok()?,
            None => return Some(0.0),
        };
        if self.kept > MAX_KEPT {
            self.at.clear();
            self.places.clear();
            self.kept = 0;
        }
        let at = self.location(store, coords)?;
        self.keep_row(at, index.outer, &data)?;
        let places = self.at.get(at)?.rows.get(&index.outer)?.as_ref()?;
        let Some(left) = self.left.checked_sub(places.len()) else {
            self.cut = true;
            return None;
        };
        self.left = left;
        let start = data.get_delta_row_len().saturating_mul(usize::from(index.inner));
        let row = data.delta_sets().get(start..).unwrap_or_default();
        let words = data.word_delta_count();
        let mut sum = F48Dot16::ZERO;
        for (place, scalar) in places {
            // A row the data ends in gives the values it has.
            let Some(value) = row_value(row, words, usize::from(*place)) else { break };
            sum += scalar.mul_i32(value);
        }
        Some(sum.to_f64())
    }

    fn spend(&mut self, steps: usize) -> Option<()> {
        match self.left.checked_sub(steps) {
            Some(left) => {
                self.left = left;
                Some(())
            }
            None => {
                self.cut = true;
                None
            }
        }
    }

    /// The place in `at` of the location `coords`, with the scalars of every region there.
    fn location(&mut self, store: &ItemVariationStore<'_>, coords: &[F2Dot14]) -> Option<usize> {
        if self.at.get(self.last).is_some_and(|at| at.coords == coords) {
            return Some(self.last);
        }
        if let Some(at) = self.places.get(coords) {
            self.last = *at;
            return Some(*at);
        }
        let list = store.variation_region_list().ok()?;
        let count = usize::from(list.region_count());
        let axes = usize::from(list.axis_count()).div_ceil(AXES_PER_STEP).max(1);
        self.spend(count.saturating_mul(axes).saturating_mul(SCALAR_STEPS))?;
        let mut scalars = vec![Fixed::ZERO; count];
        let read = store.compute_scalars(coords, &mut scalars);
        scalars.truncate(read);
        self.kept = self.kept.saturating_add(count).saturating_add(coords.len()).saturating_add(KEPT_ENTRY);
        self.last = self.at.len();
        self.places.insert(coords.to_vec(), self.last);
        self.at.push(At { coords: coords.to_vec(), scalars, rows: HashMap::new() });
        Some(self.last)
    }

    /// Keeps the places of the rows of `data`, item variation data `outer`, that count at location
    /// `at`. `None` when the work runs out.
    fn keep_row(&mut self, at: usize, outer: u16, data: &ItemVariationData<'_>) -> Option<()> {
        if self.at.get(at)?.rows.contains_key(&outer) {
            return Some(());
        }
        let regions = data.region_indexes();
        self.spend(regions.len())?;
        let at = self.at.get_mut(at)?;
        let mut places = Some(Vec::new());
        for (place, region) in (0..=u16::MAX).zip(regions) {
            match at.scalars.get(usize::from(region.get())) {
                Some(scalar) if *scalar == Fixed::ZERO => {}
                Some(scalar) => {
                    if let Some(places) = &mut places {
                        places.push((place, *scalar));
                    }
                }
                None => {
                    places = None;
                    break;
                }
            }
        }
        self.kept = self.kept.saturating_add(places.as_ref().map_or(0, Vec::len)).saturating_add(KEPT_ENTRY);
        at.rows.insert(outer, places);
        Some(())
    }
}

/// Value `place` of `row`, a delta set of item variation data whose word delta count is `words`:
/// the first values are twice as wide as the rest, and the top bit doubles every width.
fn row_value(row: &[u8], words: u16, place: usize) -> Option<i32> {
    let wide = usize::from(words & 0x7FFF);
    let small = if words & 0x8000 != 0 { 2 } else { 1 };
    let start = place.saturating_add(place.min(wide)).saturating_mul(small);
    let size = if place < wide { 2 * small } else { small };
    match row.get(start..start.saturating_add(size))? {
        [a] => Some(i32::from(i8::from_be_bytes([*a]))),
        [a, b] => Some(i32::from(i16::from_be_bytes([*a, *b]))),
        [a, b, c, d] => Some(i32::from_be_bytes([*a, *b, *c, *d])),
        _ => None,
    }
}

/// Axes of a region that count as one: more than a font's designspace needs.
const AXES_PER_STEP: usize = 16;

/// How many regions [`between`] goes through for `index`. Every axis of a region is read, also those
/// past the font's own, so a region with more than [`AXES_PER_STEP`] counts as several.
pub(crate) fn work(store: &ItemVariationStore<'_>, index: DeltaSetIndex) -> usize {
    match store.item_variation_data().get(usize::from(index.outer)) {
        Some(Ok(data)) => {
            let axes = store.variation_region_list().map_or(0, |list| usize::from(list.axis_count()));
            data.region_indexes().len().saturating_mul(axes.div_ceil(AXES_PER_STEP).max(1))
        }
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use skrifa::raw::{FontData, FontRead};

    /// A store with one value, which changes by 10 in one region of `axes` axes that peaks at 1 on the first.
    fn store(axes: u16) -> Vec<u8> {
        let mut out: Vec<u8> = [1u16, 0, 22, 1, 0, 12].iter().flat_map(|w| w.to_be_bytes()).collect();
        // One value, no wide deltas, region 0; its delta and a byte of padding.
        out.extend([0, 1, 0, 0, 0, 1, 0, 0, 10, 0]);
        out.extend([axes, 1].iter().flat_map(|w| w.to_be_bytes()));
        out.extend([0u16, 0x4000, 0x4000].iter().flat_map(|w| w.to_be_bytes()));
        out.resize(26 + 6 * usize::from(axes), 0);
        out
    }

    #[test]
    fn a_delta_costs_more_in_regions_of_many_axes() {
        let index = DeltaSetIndex { outer: 0, inner: 0 };
        let at = [F2Dot14::from_f32(0.5)];
        for (axes, steps) in [(1, 1), (16, 1), (17, 2), (1_600, 100)] {
            let bytes = store(axes);
            let store = ItemVariationStore::read(FontData::new(&bytes)).unwrap();
            assert_eq!(work(&store, index), steps, "{axes}");
            // The scalar, the row's one region, and the value it has.
            let cost = DELTA_STEPS + steps * SCALAR_STEPS + 1 + 1;
            let mut enough = DeltaWork { left: cost, ..Default::default() };
            assert_eq!((enough.delta(&store, index, &at), enough.left, enough.cut), (Some(5.0), 0, false), "{axes}");
            let mut short = DeltaWork { left: cost - 1, ..Default::default() };
            assert_eq!((short.delta(&store, index, &at), short.cut), (None, true), "{axes}");
        }
    }

    /// A store on one axis whose regions are `regions` (start, peak and end, as bits), and one item
    /// variation data with `words` as its word delta count whose rows name every region.
    fn wide_store(regions: &[[i16; 3]], words: u16, items: u16, rows: &[u8]) -> Vec<u8> {
        let count = regions.len() as u16;
        let list = 12 + 6 + 2 * u32::from(count) + rows.len() as u32;
        let mut out: Vec<u8> = Vec::new();
        out.extend(1u16.to_be_bytes());
        out.extend(list.to_be_bytes());
        out.extend(1u16.to_be_bytes());
        out.extend(12u32.to_be_bytes());
        out.extend([items, words, count].iter().flat_map(|w| w.to_be_bytes()));
        out.extend((0..count).flat_map(|r| r.to_be_bytes()));
        out.extend(rows);
        out.extend([1, count].iter().flat_map(|w| w.to_be_bytes()));
        out.extend(regions.iter().flatten().flat_map(|w| w.to_be_bytes()));
        out
    }

    #[test]
    fn deltas_are_those_the_store_computes() {
        const ONE: i16 = 0x4000;
        // Up to the maximum, below the default, a peak in the middle, one near it, and no region of its own.
        let regions = [[0, ONE, ONE], [-ONE, -ONE, 0], [0, ONE / 2, ONE], [ONE / 4, ONE / 2, ONE / 2 + 9], [0, 0, 0]];
        let rows: Vec<u8> = (0..60u8).map(|i| i.wrapping_mul(83).wrapping_add(7)).collect();
        // Bytes; two words first; every value a word; words and two long ones; all long, and more of them than regions.
        for (words, len) in [(0u16, 5), (2, 7), (5, 10), (0x8002, 14), (0x8005, 20), (0x8006, 24)] {
            let bytes = wide_store(&regions, words, 2, &rows[..2 * len]);
            let store = ItemVariationStore::read(FontData::new(&bytes)).unwrap();
            let mut deltas = DeltaWork::default();
            // Each location twice, not in one run, and rows and data the store does not have.
            for at in [-1.0f32, 0.3, 0.5, 0.0, 1.0, 0.3, -1.0, 0.75] {
                let at = [F2Dot14::from_f32(at)];
                for (outer, inner) in [(0, 0), (0, 1), (0, 2), (1, 0), (0xFFFF, 0xFFFF)] {
                    let index = DeltaSetIndex { outer, inner };
                    let want = store.compute_delta(index, &at).map(|d| d.to_f64());
                    assert_eq!(deltas.delta(&store, index, &at), want, "{words:#x} {outer} {inner} at {at:?}");
                }
            }
            // What is kept goes when it is too much, and the deltas stay the same.
            deltas.kept = MAX_KEPT + 1;
            let (index, at) = (DeltaSetIndex { outer: 0, inner: 1 }, [F2Dot14::from_f32(0.75)]);
            assert_eq!(deltas.delta(&store, index, &at), store.compute_delta(index, &at).map(|d| d.to_f64()));
            assert_eq!((deltas.at.len(), deltas.places.len()), (1, 1));
        }
    }

    /// Many values may name one row of a thousand regions, of which few count at a location.
    #[test]
    fn values_that_share_a_long_row_cost_what_counts_of_it() {
        let regions: Vec<[i16; 3]> = (1..=1_000).map(|i| [16 * i - 8, 16 * i, 16 * i + 8]).collect();
        let bytes = wide_store(&regions, 0, 1, &[3; 1_000]);
        let store = ItemVariationStore::read(FontData::new(&bytes)).unwrap();
        let (index, at) = (DeltaSetIndex { outer: 0, inner: 0 }, [F2Dot14::from_bits(16 * 500)]);
        let mut deltas = DeltaWork::default();
        let before = deltas.left;
        for _ in 0..1_000 {
            assert_eq!(deltas.delta(&store, index, &at), Some(3.0));
        }
        assert!(before - deltas.left < 20_000, "{}", before - deltas.left);
    }
}
