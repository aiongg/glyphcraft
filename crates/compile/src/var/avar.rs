//! The `avar` table (M9.6).
//!
//! Rows: the `avar` table row, `compile.avarMaps`.
//!
//! Contract: one segment map per axis from [`VarAxis::avar`](super::VarAxis::avar), an identity
//! map for axes without one; no table when every axis is identity, as fontc writes it.
//!
//! The segment maps come from [`Designspace::avar_map`], which normalizes both sides of each
//! point of an axis's external-to-internal map with the axis's own orientation, so a map whose
//! internal values fall as the external ones rise writes the same table as its rising mirror.
//! As in fontc (`fontbe` `avar.rs`, Apache-2.0), an axis whose points all map to themselves at
//! F2Dot14 precision writes the required (−1, −1), (0, 0), (1, 1) map.

use glyphcraft_geom::variation::{Region, VariationModel};
use glyphcraft_interp::{Designspace, Location};
use glyphcraft_model::plist::{Num, Value as PValue};
use glyphcraft_model::{Font, MAX_COORDINATE, fc_keys};
use write_fonts::NullableOffsetMarker;
use write_fonts::tables::avar::{Avar, AxisValueMap, SegmentMaps};
use write_fonts::tables::variations::ivs_builder::VariationStoreBuilder;
use write_fonts::tables::variations::{DeltaSetIndexMap, ItemVariationStore, RegionAxisCoordinates, VariationRegion};
use write_fonts::types::F2Dot14;

use super::VarAxes;
use crate::CompileError;

/// The most points of one segment map (the map's own limit, plus the three required points).
pub const MAX_SEGMENT_POINTS: usize = glyphcraft_interp::error::MAX_MAPPING_POINTS + 3;
/// Most cross-axis mappings written (the engine's and the tables crate's limit).
pub const MAX_CROSS_AXIS_MAPPINGS: usize = 1_024;
/// The index map entry of an axis without deltas.
const NO_VARIATION_INDEX: u32 = 0xFFFF_FFFF;

fn avar_error(message: String) -> CompileError {
    CompileError::Table { table: "avar", message }
}

fn f2dot14(v: f64) -> F2Dot14 {
    F2Dot14::from_f32(v as f32)
}

/// The segment map of the axis at `axis` in `designspace`: `(normalized external, normalized
/// internal)` pairs, sorted, with −1, 0 and 1 present; empty when the map is the identity at
/// F2Dot14 precision.
pub fn segment_map(designspace: &Designspace, axis: usize) -> Vec<(f64, f64)> {
    let Some(points) = designspace.avar_map(axis) else { return Vec::new() };
    let mut map: Vec<(f64, f64)> = Vec::with_capacity(points.len());
    for (from, to) in points {
        // Points that round to one F2Dot14 value keep one of them; −1, 0 and 1 win.
        if let Some(last) = map.last_mut()
            && f2dot14(last.0) == f2dot14(from)
        {
            if [-1.0, 0.0, 1.0].contains(&from) {
                *last = (from, to);
            }
            continue;
        }
        map.push((from, to));
    }
    if map.iter().all(|(f, t)| f2dot14(*f) == f2dot14(*t)) {
        return Vec::new();
    }
    map
}

/// The required map of an axis without its own: (−1, −1), (0, 0), (1, 1).
fn identity_map() -> SegmentMaps {
    SegmentMaps::new(vec![
        AxisValueMap::new(F2Dot14::from_f32(-1.0), F2Dot14::from_f32(-1.0)),
        AxisValueMap::new(F2Dot14::from_f32(0.0), F2Dot14::from_f32(0.0)),
        AxisValueMap::new(F2Dot14::from_f32(1.0), F2Dot14::from_f32(1.0)),
    ])
}

/// The `avar` table of `axes`; `None` when every map is identity.
pub fn build_avar(axes: &VarAxes) -> Result<Option<Avar>, CompileError> {
    if axes.axes.len() > usize::from(u16::MAX) {
        return Err(avar_error(format!("{} axes are more than the table holds", axes.axes.len())));
    }
    let mut maps = Vec::with_capacity(axes.axes.len());
    let mut any = false;
    for axis in &axes.axes {
        if axis.avar.is_empty() {
            maps.push(identity_map());
            continue;
        }
        if axis.avar.len() > MAX_SEGMENT_POINTS {
            return Err(avar_error(format!("axis `{}` has {} mapping points; at most {MAX_SEGMENT_POINTS} are written", axis.tag, axis.avar.len())));
        }
        let mut values = Vec::with_capacity(axis.avar.len());
        let mut previous: Option<(F2Dot14, F2Dot14)> = None;
        for (from, to) in &axis.avar {
            if !(from.is_finite() && to.is_finite() && (-1.0..=1.0).contains(from) && (-1.0..=1.0).contains(to)) {
                return Err(avar_error(format!("axis `{}` maps {from} to {to}; both must lie between -1 and 1", axis.tag)));
            }
            let (f, t) = (f2dot14(*from), f2dot14(*to));
            if previous.is_some_and(|(pf, pt)| f <= pf || t < pt) {
                return Err(avar_error(format!("the mapping of axis `{}` does not increase", axis.tag)));
            }
            previous = Some((f, t));
            values.push(AxisValueMap::new(f, t));
        }
        let required = [(-1.0, -1.0), (0.0, 0.0), (1.0, 1.0)];
        if !required.iter().all(|(f, t)| values.iter().any(|m| m.from_coordinate == f2dot14(*f) && m.to_coordinate == f2dot14(*t))) {
            return Err(avar_error(format!("the mapping of axis `{}` must map -1, 0 and 1 to themselves", axis.tag)));
        }
        any |= values.iter().any(|m| m.from_coordinate != m.to_coordinate);
        maps.push(SegmentMaps::new(values));
    }
    Ok(any.then(|| Avar::new(maps)))
}

/// One cross-axis mapping in normalized coordinates (after the segment maps), one slot per
/// designspace axis: `None` for an axis the side does not name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NormalizedMapping {
    pub input: Vec<Option<f64>>,
    pub output: Vec<Option<f64>>,
}

/// The font's cross-axis mappings ([`fc_keys::CROSS_AXIS_MAPPINGS`]) normalized through
/// `designspace`, read as the engine's `font.setCrossAxisMappings` stores them: entries that are
/// malformed, name none of the font's axes on a side, or come past
/// [`MAX_CROSS_AXIS_MAPPINGS`] are skipped. A mapping that names an axis the designspace leaves
/// out (a variable font setting dropped it) is left out with a note, and so is one with a value the setting's masters no
/// longer reach. Other values beyond an axis range are clamped to it, as fontTools' `_add_avar` normalizes them.
pub fn cross_axis_mappings(font: &Font, designspace: &Designspace, notes: &mut Vec<String>) -> Vec<NormalizedMapping> {
    let Some(list) =
        font.info.user_data.get(fc_keys::CROSS_AXIS_MAPPINGS).and_then(PValue::as_dict).and_then(|d| d.get("mappings")).and_then(PValue::as_array)
    else {
        return Vec::new();
    };
    let Some(filler) = designspace.origin().map(|o| o.location.clone()) else { return Vec::new() };
    let mut out = Vec::new();
    let mut dropped = 0usize;
    for item in list.items.iter().take(MAX_CROSS_AXIS_MAPPINGS) {
        let Some(d) = item.as_dict() else { continue };
        let side = |key: &str| normalized_side(font, designspace, &filler, d.get(key));
        match (side("input"), side("output")) {
            (Ok(Some(input)), Ok(Some(output))) => out.push(NormalizedMapping { input, output }),
            (Err(()), _) | (_, Err(())) => dropped += 1,
            _ => {}
        }
    }
    if dropped > 0 {
        notes.push(format!(
            "{dropped} {cross}",
            cross = glyphcraft_model::noun(
                dropped,
                "cross-axis mapping names an axis or a place this variable font leaves out; avar is written without it",
                "cross-axis mappings name an axis or a place this variable font leaves out; avar is written without them"
            )
        ));
    }
    out
}

/// One side of a stored cross-axis mapping, normalized. `Ok(None)` for a side that is malformed
/// or names none of the font's axes; `Err(())` when it names a font axis or a place `designspace` lacks.
fn normalized_side(font: &Font, designspace: &Designspace, filler: &Location, side: Option<&PValue>) -> Result<Option<Vec<Option<f64>>>, ()> {
    let Some(side) = side.and_then(PValue::as_dict) else { return Ok(None) };
    let mut out: Vec<Option<f64>> = vec![None; designspace.axes().len()];
    let mut any = false;
    for (font_axis, axis) in font.axes.iter().enumerate() {
        let Some(value) = side.get(axis.tag.as_str()) else { continue };
        let Some(v) = value.as_num().map(Num::as_f64).filter(|v| v.is_finite() && v.abs() <= MAX_COORDINATE) else { return Ok(None) };
        let Some(k) = designspace.axes().iter().position(|a| a.font_axis == font_axis) else { return Err(()) };
        let mut location = filler.clone();
        let Some(slot) = location.0.get_mut(k) else { return Ok(None) };
        *slot = v;
        // A mapping at a value a narrowed axis no longer reaches is left out with the pinned ones: at the axis's end it would
        // move another place of the design.
        if !designspace.admits(|i| (i == font_axis).then_some(v)) || designspace.is_cut_off(font_axis, v) {
            return Err(());
        }
        let Some(n) = designspace.to_normalized(&location).ok().and_then(|n| n.0.get(k).copied()) else { return Ok(None) };
        if let Some(slot) = out.get_mut(k) {
            *slot = Some(n.clamp(-1.0, 1.0));
            any = true;
        }
    }
    Ok(any.then_some(out))
}

/// [`build_avar`] with the cross-axis mappings added as `avar` version 2: a variation store and,
/// where it needs one, its index map, with identity segment maps when every axis's own map is the
/// identity. Without mappings it is [`build_avar`].
pub fn build_avar_with(axes: &VarAxes, mappings: &[NormalizedMapping]) -> Result<Option<Avar>, CompileError> {
    let avar = build_avar(axes)?;
    if mappings.is_empty() {
        return Ok(avar);
    }
    let mut avar = avar.unwrap_or_else(|| Avar::new(axes.axes.iter().map(|_| identity_map()).collect()));
    let (store, map) = cross_axis_store(axes.axes.len(), mappings)?;
    avar.axis_index_map = NullableOffsetMarker::new(map);
    avar.var_store = NullableOffsetMarker::new(Some(store));
    Ok(Some(avar))
}

/// fontTools' `floatToFixed(v, 14)` as a number of F2Dot14 units, saturated to the type's range.
fn f2_units(v: f64) -> f64 {
    crate::ot_round(v * 16384.0).clamp(f64::from(i16::MIN), f64::from(i16::MAX))
}

/// The variation store and index map of the cross-axis mappings, following fontTools'
/// `varLib._add_avar`: deltas of `output − input` per axis at each normalized input location,
/// with the default location added when no mapping starts there. No index map when axis n's deltas
/// are item n of the first subtable, where a reader looks without one. The same computation as
/// the tables crate's `avar` builder, on coordinates already normalized.
fn cross_axis_store(axis_count: usize, mappings: &[NormalizedMapping]) -> Result<(ItemVariationStore, Option<DeltaSetIndexMap>), CompileError> {
    if mappings.len() > MAX_CROSS_AXIS_MAPPINGS {
        return Err(avar_error(format!("{} cross-axis mappings are more than the {MAX_CROSS_AXIS_MAPPINGS} written", mappings.len())));
    }
    let count = u16::try_from(axis_count).map_err(|_| avar_error(format!("{axis_count} axes are more than the table holds")))?;
    let fit = |side: &[Option<f64>]| -> Vec<Option<f64>> { (0..axis_count).map(|i| side.get(i).copied().flatten()).collect() };
    let mut inputs: Vec<Vec<Option<f64>>> = Vec::with_capacity(mappings.len() + 1);
    let mut outputs: Vec<Vec<Option<f64>>> = Vec::with_capacity(mappings.len() + 1);
    for m in mappings {
        if m.input.iter().chain(&m.output).flatten().any(|v| !v.is_finite()) {
            return Err(avar_error("a cross-axis mapping has a value that is not a finite number".into()));
        }
        inputs.push(fit(&m.input));
        outputs.push(fit(&m.output));
    }
    if !inputs.iter().any(|loc| loc.iter().all(|v| v.is_none_or(|v| v == 0.0))) {
        inputs.insert(0, vec![None; axis_count]);
        outputs.insert(0, vec![None; axis_count]);
    }
    let (regions, deltas) = store_deltas(&inputs, &outputs)?;
    let units = |v: f64| F2Dot14::from_bits(f2_units(v) as i16);
    let mut builder = VariationStoreBuilder::new(count);
    let mut ids = Vec::with_capacity(axis_count);
    for a in 0..axis_count {
        let row: Vec<(VariationRegion, i32)> = regions
            .iter()
            .zip(&deltas)
            .skip(1)
            .map(|(region, d)| {
                let coords = region.0.iter().map(|r| RegionAxisCoordinates::new(units(r.start), units(r.peak), units(r.end))).collect();
                let delta = d.get(a).copied().unwrap_or(0.0).clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
                (VariationRegion::new(coords), delta)
            })
            .collect();
        ids.push(builder.add_deltas(row));
    }
    let (store, remap) = builder.build();
    let indexes: Vec<u32> = ids
        .into_iter()
        .map(|id| remap.get(id).map_or(NO_VARIATION_INDEX, |v| (u32::from(v.delta_set_outer_index) << 16) | u32::from(v.delta_set_inner_index)))
        .collect();
    let implied = indexes.iter().zip(0u32..).all(|(index, axis)| *index == axis);
    Ok((store, (!implied).then(|| indexes.into_iter().collect())))
}

/// The regions of the mappings from `inputs` to `outputs` (one location each, the default among
/// the inputs) and, region by region, each axis's delta in whole F2Dot14 units. Each delta is
/// rounded, halves to even, before the later ones are taken from it, as fontTools'
/// `storeMasters` does.
fn store_deltas(inputs: &[Vec<Option<f64>>], outputs: &[Vec<Option<f64>>]) -> Result<(Vec<Region>, Vec<Vec<f64>>), CompileError> {
    let locations: Vec<Vec<f64>> = inputs.iter().map(|loc| loc.iter().map(|v| v.unwrap_or(0.0)).collect()).collect();
    let model = VariationModel::new(&locations, false).map_err(|e| avar_error(format!("the cross-axis mappings: {e}")))?;
    // One row of master values per mapping, one column per axis, in F2Dot14 units.
    let masters: Vec<Vec<f64>> = inputs
        .iter()
        .zip(outputs)
        .map(|(vi, vo)| vi.iter().zip(vo).map(|(i, o)| o.map_or(0.0, |o| f2_units(o - i.unwrap_or(0.0)))).collect())
        .collect();
    let deltas = model.deltas_with(&masters, f64::round_ties_even).map_err(|e| avar_error(format!("the cross-axis mappings: {e}")))?;
    let regions = model.regions();
    if regions.len() != deltas.len() {
        return Err(avar_error("the variation model of the cross-axis mappings gives no regions".into()));
    }
    Ok((regions, deltas))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glyphcraft_model::plist::{Dict, Number, Str, Value};
    use glyphcraft_model::{Axis, AxisRange, Font, Master, PerAxis};
    use write_fonts::dump_table;
    use write_fonts::types::Tag;

    use super::super::VarAxis;
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// A weight axis with masters at `masters` (internal), the first or the one `origin` names as
    /// the origin, and the Axis Mappings `map` (user to internal).
    fn designspace(masters: &[f64], origin: Option<usize>, map: &[(i64, i64)]) -> Designspace {
        Designspace::new(&font(masters, origin, map)).unwrap()
    }

    fn font(masters: &[f64], origin: Option<usize>, map: &[(i64, i64)]) -> Font {
        let mut f = Font::new("Avar");
        f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
        f.masters = Arc::new(
            masters
                .iter()
                .enumerate()
                .map(|(k, v)| Master { id: format!("m{k}"), name: format!("M{k}"), location: PerAxis::as_read(vec![*v]), ..Master::default() })
                .collect(),
        );
        let info = Arc::make_mut(&mut f.info);
        if !map.is_empty() {
            let mut inner = Dict::new();
            for (user, design) in map {
                inner.insert(user.to_string(), Value::Number(Number::int(*design)));
            }
            let mut outer = Dict::new();
            outer.insert("wght", Value::Dict(inner));
            info.params.set(glyphcraft_model::axes::AXIS_MAPPINGS, Value::Dict(outer));
        }
        if let Some(k) = origin {
            info.params.set(glyphcraft_model::axes::ORIGIN, Value::String(Str::new(format!("m{k}"))));
        }
        f
    }

    /// A cross-axis mapping at a place past the masters that are left goes; at the new end of the axis it would move the last
    /// master.
    #[test]
    fn a_cross_axis_mapping_past_the_masters_that_are_left_is_left_out() {
        let mut f = font(&[20.0, 80.0, 200.0], Some(1), &[(200, 20), (400, 80), (700, 200)]);
        let side = |v: i64| {
            let mut d = Dict::new();
            d.insert("wght", Value::Number(Number::int(v)));
            Value::Dict(d)
        };
        let mapping = |from: i64, to: i64| {
            let mut d = Dict::new();
            d.insert("input", side(from));
            d.insert("output", side(to));
            Value::Dict(d)
        };
        let items = vec![mapping(20, 50), mapping(200, 140)];
        let mut root = Dict::new();
        root.insert("mappings", Value::Array(glyphcraft_model::plist::Array { items, ..Default::default() }));
        Arc::make_mut(&mut f.info).user_data.0.insert(fc_keys::CROSS_AXIS_MAPPINGS, Value::Dict(root));
        let mut setting = glyphcraft_model::Instance { name: "VF".into(), kind: Some("variable".into()), ..Default::default() };
        setting.params.set(glyphcraft_interp::params::DISABLE_MASTERS, Value::String(Str::new("M0")));
        f.instances = Arc::new(vec![setting]);
        let read = |ds: &Designspace| {
            let mut notes = Vec::new();
            let list = cross_axis_mappings(&f, ds, &mut notes);
            (list.into_iter().map(|m| (m.input, m.output)).collect::<Vec<_>>(), notes.len())
        };
        let upper = (vec![Some(1.0)], vec![Some(0.5)]);
        assert_eq!(read(&Designspace::new(&f).unwrap()), (vec![(vec![Some(-1.0)], vec![Some(-0.5)]), upper.clone()], 0));
        assert_eq!(read(&Designspace::for_setting(&f, 0).unwrap()), (vec![upper], 1));
    }

    /// As [`designspace`], with the axis range a designspace source states.
    fn ranged(masters: &[f64], map: &[(i64, i64)], (minimum, default, maximum): (f64, f64, f64)) -> Designspace {
        let mut f = font(masters, Some(1), map);
        if let Some(axis) = f.axes.edit().first_mut() {
            axis.range = Some(AxisRange { minimum, default, maximum });
        }
        Designspace::new(&f).unwrap()
    }

    fn axes(avar: Vec<(f64, f64)>) -> VarAxes {
        VarAxes {
            axes: vec![VarAxis {
                tag: Tag::new(b"wght"),
                name: "Weight".into(),
                translations: Vec::new(),
                min: 300.0,
                default: 400.0,
                max: 700.0,
                hidden: false,
                avar,
            }],
        }
    }

    // Expected bytes: fontc 1.0.0 on its test source `WghtVar_Avar.glyphs` (weight class 500 at
    // design 600; user and design range 300, 400, 700).
    #[test]
    fn avar_matches_the_oracle() {
        let ds = designspace(&[300.0, 400.0, 700.0], Some(1), &[(300, 300), (400, 400), (500, 600), (700, 700)]);
        let map = segment_map(&ds, 0);
        assert_eq!(map.len(), 4);
        let avar = build_avar(&axes(map)).unwrap().unwrap();
        assert_eq!(hex(&dump_table(&avar).unwrap()), "00010000000000010004c000c0000000000015552aab40004000");
    }

    #[test]
    fn identity_maps_write_no_avar() {
        let map = segment_map(&designspace(&[400.0, 700.0], None, &[(400, 400), (700, 700)]), 0);
        assert!(map.is_empty());
        assert_eq!(build_avar(&axes(map)).unwrap(), None);
        // A map shifted by a constant normalizes to the identity too.
        assert!(segment_map(&designspace(&[20.0, 220.0], None, &[(200, 20), (700, 220)]), 0).is_empty());
    }

    #[test]
    fn one_sided_axis_gets_the_missing_end() {
        // Default at the minimum: the map starts at 0 and (-1, -1) is added.
        let map = segment_map(&designspace(&[400.0, 700.0], None, &[(400, 400), (500, 600), (700, 700)]), 0);
        assert_eq!(map.first(), Some(&(-1.0, -1.0)));
        assert_eq!(map.get(1), Some(&(0.0, 0.0)));
        assert_eq!(map.last(), Some(&(1.0, 1.0)));
        assert!(build_avar(&axes(map)).unwrap().is_some());
    }

    #[test]
    fn a_falling_map_exports_with_the_axis_orientation() {
        // Internal values fall from 100 to 50 as the user value rises from 300 to 700; user 500
        // sits at 60, four fifths of the way along the internal range.
        let ds = designspace(&[100.0, 50.0], None, &[(300, 100), (500, 60), (700, 50)]);
        let var = VarAxes::from_designspace(&ds).unwrap();
        let axis = var.axes.first().unwrap();
        assert_eq!((axis.min, axis.default, axis.max), (300.0, 300.0, 700.0));
        assert_eq!(axis.avar.len(), 4, "{:?}", axis.avar);
        let (from, to) = axis.avar[2];
        assert!((from - 0.5).abs() < 1e-9 && (to - 0.8).abs() < 1e-9, "{:?}", axis.avar);
        let avar = build_avar(&var).unwrap().unwrap();
        let written = dump_table(&avar).unwrap();
        assert_eq!(hex(&written), "00010000000000010004c000c000000000002000333340004000");
    }

    // A designspace axis 300–700 (default 400) whose map also has points at 100 and 900, with
    // masters at 40, 80 and 150. fontmake 3.12.1 writes no `avar` (the map is linear inside the
    // range) and puts the masters at -1 and 1. fontc 1.0.0 writes from-coordinates of -2 and
    // nearly 2, outside the range the format allows (`docs/spec/40-compile.md` § 4a).
    #[test]
    fn map_points_outside_the_axis_range_are_left_out() {
        let ds = ranged(&[40.0, 80.0, 150.0], &[(100, 20), (300, 40), (400, 80), (700, 150), (900, 200)], (300.0, 400.0, 700.0));
        assert!(segment_map(&ds, 0).is_empty());
        let var = VarAxes::from_designspace(&ds).unwrap();
        let axis = var.axes.first().unwrap();
        assert_eq!((axis.min, axis.default, axis.max), (300.0, 400.0, 700.0));
        assert_eq!(build_avar(&var).unwrap(), None);
    }

    // A designspace axis 100–900 (default 400) whose map covers only 300–700. fontc 1.0.0 and
    // fontmake 3.12.1 both refuse it (the map must reach the axis ends). GlyphCraft reads the map
    // past its ends as fontTools' `piecewiseLinearMap` does, so the internal ends are -160 and 350,
    // and writes what fontTools' normalization gives (`docs/spec/40-compile.md` § 4a).
    #[test]
    fn an_axis_range_wider_than_the_map_extends_the_map() {
        let ds = ranged(&[40.0, 80.0, 150.0], &[(300, 40), (400, 80), (700, 150)], (100.0, 400.0, 900.0));
        let map = segment_map(&ds, 0);
        let expected = [(-1.0, -1.0), (-1.0 / 3.0, -1.0 / 6.0), (0.0, 0.0), (0.6, 7.0 / 27.0), (1.0, 1.0)];
        assert_eq!(map.len(), expected.len(), "{map:?}");
        for ((f, t), (ef, et)) in map.iter().zip(expected) {
            assert!((f - ef).abs() < 1e-9 && (t - et).abs() < 1e-9, "{map:?}");
        }
        let var = VarAxes::from_designspace(&ds).unwrap();
        let axis = var.axes.first().unwrap();
        assert_eq!((axis.min, axis.default, axis.max), (100.0, 400.0, 900.0));
        assert!(build_avar(&var).unwrap().is_some());
    }

    /// Where several user values lead to the default source, the default is the end of the axis if the source stands there, so
    /// that no side is left on which nothing varies; else the one the source states, or the one the map gives read backwards.
    #[test]
    fn the_default_of_an_axis_whose_map_is_flat_at_the_default_source() {
        let range = |ds: &Designspace| ds.axes().first().map(|a| (a.external.minimum, a.external.default, a.external.maximum)).unwrap();
        let writes = |ds: &Designspace| build_avar(&VarAxes::from_designspace(ds).unwrap()).is_ok();
        let falls = [(400, 160), (500, 160), (800, 40)];
        let rises = [(400, 40), (700, 160), (800, 160)];
        let middle = [(100, 10), (200, 30), (300, 30), (400, 40)];
        // The origin is the second master.
        type Case<'a> = (&'a [f64], &'a [(i64, i64)], (f64, f64, f64), f64);
        let cases: [Case<'_>; 9] = [
            (&[40.0, 160.0], &falls, (400.0, 400.0, 800.0), 400.0),
            (&[40.0, 160.0], &falls, (400.0, 500.0, 800.0), 400.0),
            // A stated default that leads to the other master.
            (&[40.0, 160.0], &falls, (400.0, 800.0, 800.0), 400.0),
            (&[40.0, 160.0], &rises, (400.0, 800.0, 800.0), 800.0),
            (&[40.0, 160.0], &rises, (400.0, 700.0, 800.0), 800.0),
            (&[10.0, 30.0, 40.0], &middle, (100.0, 200.0, 400.0), 200.0),
            (&[10.0, 30.0, 40.0], &middle, (100.0, 250.0, 400.0), 250.0),
            (&[10.0, 30.0, 40.0], &middle, (100.0, 300.0, 400.0), 300.0),
            (&[10.0, 30.0, 40.0], &middle, (100.0, 400.0, 400.0), 200.0),
        ];
        for (masters, map, stated, wanted) in cases {
            let ds = ranged(masters, map, stated);
            assert_eq!(range(&ds), (stated.0, wanted, stated.2), "{map:?} {stated:?}");
            assert!(writes(&ds), "{map:?} {stated:?}: {:?}", segment_map(&ds, 0));
        }
        let ds = designspace(&[40.0, 160.0], Some(1), &falls);
        assert_eq!(range(&ds), (400.0, 400.0, 800.0), "no range is stated");
        assert!(writes(&ds), "{:?}", segment_map(&ds, 0));
    }

    #[test]
    fn cross_axis_deltas_round_halves_to_even() {
        // The first axis moves by one unit down at 0.5. The second location, a quarter along the first
        // axis, asks for no change, so its delta takes back half of that unit: 0.5, which is 0.
        let inputs = [vec![None, None], vec![Some(0.5), None], vec![Some(0.25), Some(1.0)]];
        let outputs = [vec![None, None], vec![Some(0.5 - 1.0 / 16384.0), None], vec![None, None]];
        let (regions, deltas) = store_deltas(&inputs, &outputs).unwrap();
        assert_eq!(regions.len(), 3);
        assert_eq!(deltas.iter().map(|d| d[0]).collect::<Vec<_>>(), [0.0, -1.0, 0.0]);
    }

    #[test]
    fn avar_refuses_maps_that_cannot_be_written() {
        assert!(build_avar(&axes(vec![(-1.0, -1.0), (0.5, 0.2), (0.0, 0.0), (1.0, 1.0)])).is_err());
        assert!(build_avar(&axes(vec![(-1.0, -1.0), (0.0, 0.0), (0.5, f64::NAN), (1.0, 1.0)])).is_err());
        assert!(build_avar(&axes(vec![(-1.0, -1.0), (0.5, 0.7), (1.0, 1.0)])).is_err());
    }
}
