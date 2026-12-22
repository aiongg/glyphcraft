//! Variable values in table blocks (H.fea.1; rows `fea.var.tableValues`, `fea.var.locationDef`).
//!
//! fea-rs refuses or cannot parse variable values in `hhea`, `vhea`, `OS/2`, `GDEF` and `BASE`
//! blocks, so `lift.rs` takes them out of the code and this module finishes the job:
//! - [`resolve`] turns each value into a default plus deltas through the font's variation info,
//!   or, for a static font made at a location of the design, into the value there.
//! - `hhea`, `vhea` and `OS/2` fields: [`crate::lift::Lifted::finish`] writes the default and
//!   hands the deltas on by `MVAR` value tag ([`crate::Compiled::metric_variations`]).
//! - Ligature carets ([`apply_carets`]) and `BASE` coordinates ([`apply_base`]): fea-rs built
//!   them with placeholder numbers; each becomes a format 3 value with a variation index into the
//!   table's item variation store (`GDEF`'s is shared with `GPOS`, so the new delta sets go into
//!   subtables of their own after fea-rs's), or a plain value when it does not vary.

use std::collections::HashMap;

use write_fonts_052::NullableOffsetMarker;
use write_fonts_052::tables::base::{Base, BaseCoord, BaseScript, MinMax};
use write_fonts_052::tables::gdef::{CaretValue, Gdef};
use write_fonts_052::tables::layout::DeviceOrVariationIndex;
use write_fonts_052::tables::layout::builders::DeviceOrDeltas;
use write_fonts_052::tables::variations::ItemVariationStore;
use write_fonts_052::tables::variations::ivs_builder::VariationStoreBuilder;

use crate::lift::{Lifted, Slot, Table, VmtxField, mvar_tag};
use crate::variations::Info;
use crate::{Diagnostic, FeaVariations, Instance, Location, Metric, Severity, Tag};

/// The resolved variable values of a compile, and the axis tags their deltas use.
#[derive(Default)]
pub(crate) struct Resolved {
    pub(crate) values: Vec<(Slot, Metric)>,
    pub(crate) axes: Vec<Tag>,
}

/// The variable values of `lifted` as defaults plus deltas, with warnings about them.
/// `variations` is the variable font's; without it, `instance` gives the static font's location
/// and every value is fixed at it. Neither: each value is an error.
pub(crate) fn resolve(
    lifted: &Lifted,
    variations: Option<&dyn FeaVariations>,
    instance: Option<&Instance>,
    max: usize,
) -> Result<(Resolved, Vec<Diagnostic>), Vec<Diagnostic>> {
    if lifted.variables.is_empty() {
        return Ok((Resolved::default(), Vec::new()));
    }
    let (source, design) = match (variations, instance) {
        (Some(v), _) => (Some(v), None),
        (None, Some(i)) => (Some(i.variations), Some(i.design)),
        (None, None) => (None, None),
    };
    let info = Info::new(source, &[]).map_err(|d| vec![d])?;
    let at = info.as_ref().zip(design).map(|(info, design)| info.normalize_design(design));
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut values = Vec::with_capacity(lifted.variables.len());
    for variable in &lifted.variables {
        let error = |message: String| Diagnostic::at(variable.file.clone(), variable.span.clone(), Severity::Error, message);
        let Some(info) = &info else {
            if errors.len() < max {
                errors
                    .push(error("a variable value needs a variable font, or a static font made at a location of one; this font has no axes".into()));
            }
            continue;
        };
        let metric = match info.resolve_scalar(&variable.scalar) {
            Ok(m) => m,
            Err(why) => {
                if errors.len() < max {
                    errors.push(error(why));
                }
                continue;
            }
        };
        let metric = match &at {
            Some(location) => Metric::fixed(value_at(&metric, location)),
            None => metric,
        };
        if let Slot::Field(table, keyword) = variable.slot {
            if matches!(keyword, "winAscent" | "winDescent") && metric.default < 0 {
                if errors.len() < max {
                    errors.push(error(format!("{keyword} cannot be negative; it is {} here", metric.default)));
                }
                continue;
            }
            if metric.is_variable() && mvar_tag(table, keyword).is_none() && warnings.len() < max {
                let name = match table {
                    Table::Hhea => "hhea",
                    Table::Vhea => "vhea",
                    _ => "OS/2",
                };
                warnings.push(Diagnostic::at(
                    variable.file.clone(),
                    variable.span.clone(),
                    Severity::Warning,
                    format!("the {keyword} of {name} cannot vary in a font file; its value at the default location is written"),
                ));
            }
        }
        if matches!(variable.slot, Slot::Vmtx(VmtxField::Advance, ..)) && metric.default < 0 {
            if errors.len() < max {
                errors.push(error(format!("VertAdvanceY cannot be negative; it is {} here", metric.default)));
            }
            continue;
        }
        values.push((variable.slot, metric));
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let axes = info.map(|i| i.tags().to_vec()).unwrap_or_default();
    Ok((Resolved { values, axes }, warnings))
}

/// `metric` at `location`, rounded.
fn value_at(metric: &Metric, location: &Location) -> i16 {
    metric.at(&location.0)
}

/// The new value of each placeholder of one kind: its default, and where its deltas went in the
/// table's store.
struct Placed {
    values: HashMap<i16, (i16, Option<(u16, u16)>)>,
}

/// Builds the delta sets of the variable values `pick` selects into `store` and says where each
/// placeholder's value now is.
fn place(
    resolved: &Resolved,
    store: &mut NullableOffsetMarker<ItemVariationStore, 4>,
    pick: impl Fn(&Slot) -> Option<i16>,
) -> Result<Placed, String> {
    let axis_count = u16::try_from(resolved.axes.len()).map_err(|_| "too many axes".to_string())?;
    let mut builder = VariationStoreBuilder::new(axis_count);
    let mut pending = Vec::new();
    for (slot, metric) in &resolved.values {
        let Some(placeholder) = pick(slot) else { continue };
        let id = match crate::provider::deltas(metric, &resolved.axes) {
            Some(DeviceOrDeltas::Deltas(deltas)) if !deltas.is_empty() => Some(builder.add_deltas(deltas)),
            _ => None,
        };
        pending.push((placeholder, metric.default, id));
    }
    let mut values = HashMap::with_capacity(pending.len());
    if builder.is_empty() {
        values.extend(pending.into_iter().map(|(p, default, _)| (p, (default, None))));
        return Ok(Placed { values });
    }
    let (built, remap) = builder.build();
    let offset = merge(store, built)?;
    for (placeholder, default, id) in pending {
        let index = match id {
            Some(id) => {
                let index = remap.get(id).ok_or("a delta set was lost while building the variation store")?;
                let outer = index.delta_set_outer_index.checked_add(offset).ok_or("the variation store has too many subtables")?;
                Some((outer, index.delta_set_inner_index))
            }
            None => None,
        };
        values.insert(placeholder, (default, index));
    }
    Ok(Placed { values })
}

/// Adds the subtables of `extra` to `store` after its own (or makes `extra` the store), sharing
/// equal regions; the outer index the first of them gets.
fn merge(store: &mut NullableOffsetMarker<ItemVariationStore, 4>, extra: ItemVariationStore) -> Result<u16, String> {
    let Some(into) = store.as_mut() else {
        store.set(extra);
        return Ok(0);
    };
    let regions = &mut into.variation_region_list.variation_regions;
    let mut map = Vec::with_capacity(extra.variation_region_list.variation_regions.len());
    for region in &extra.variation_region_list.variation_regions {
        let index = match regions.iter().position(|r| r == region) {
            Some(i) => i,
            None => {
                regions.push(region.clone());
                regions.len().saturating_sub(1)
            }
        };
        map.push(u16::try_from(index).map_err(|_| "the variation store has too many regions".to_string())?);
    }
    let offset = u16::try_from(into.item_variation_data.len()).map_err(|_| "the variation store has too many subtables".to_string())?;
    for mut data in extra.item_variation_data {
        if let Some(d) = data.as_mut() {
            for r in &mut d.region_indexes {
                *r = map.get(usize::from(*r)).copied().ok_or("a delta set names a region the store does not have")?;
            }
        }
        into.item_variation_data.push(data);
    }
    if into.item_variation_data.len() > usize::from(u16::MAX) {
        return Err("the variation store has too many subtables".into());
    }
    Ok(offset)
}

/// The variable ligature carets of `resolved` put into `gdef` in place of their placeholders.
pub(crate) fn apply_carets(gdef: &mut Gdef, resolved: &Resolved) -> Result<(), String> {
    if !resolved.values.iter().any(|(s, _)| matches!(s, Slot::Caret(_))) {
        return Ok(());
    }
    let placed = place(resolved, &mut gdef.item_var_store, |s| if let Slot::Caret(p) = s { Some(*p) } else { None })?;
    let Some(list) = gdef.lig_caret_list.as_mut() else { return Ok(()) };
    for glyph in &mut list.lig_glyphs {
        let mut changed = false;
        for caret in &mut glyph.caret_values {
            let CaretValue::Format1(plain) = &**caret else { continue };
            let Some(&(default, index)) = placed.values.get(&plain.coordinate) else { continue };
            caret.set(match index {
                Some((outer, inner)) => CaretValue::format_3(default, DeviceOrVariationIndex::variation_index(outer, inner)),
                None => CaretValue::format_1(default),
            });
            changed = true;
        }
        if changed {
            glyph.caret_values.sort_by_key(|c| match &**c {
                CaretValue::Format1(t) => i32::from(t.coordinate),
                CaretValue::Format2(t) => i32::from(t.caret_value_point_index),
                CaretValue::Format3(t) => i32::from(t.coordinate),
            });
        }
    }
    Ok(())
}

/// The variable coordinates of `resolved` put into `base` in place of their placeholders.
pub(crate) fn apply_base(base: &mut Base, resolved: &Resolved) -> Result<(), String> {
    if !resolved.values.iter().any(|(s, _)| matches!(s, Slot::Base(_))) {
        return Ok(());
    }
    let placed = place(resolved, &mut base.item_var_store, |s| if let Slot::Base(p) = s { Some(*p) } else { None })?;
    let fix = |coord: &mut BaseCoord| {
        let BaseCoord::Format1(plain) = &*coord else { return };
        if let Some(&(default, index)) = placed.values.get(&plain.coordinate) {
            *coord = match index {
                Some((outer, inner)) => BaseCoord::format_3(default, Some(DeviceOrVariationIndex::variation_index(outer, inner))),
                None => BaseCoord::format_1(default),
            };
        }
    };
    for axis in [base.horiz_axis.as_mut(), base.vert_axis.as_mut()].into_iter().flatten() {
        for record in &mut axis.base_script_list.base_script_records {
            script_coords(&mut record.base_script, &fix);
        }
    }
    Ok(())
}

fn script_coords(script: &mut BaseScript, fix: &impl Fn(&mut BaseCoord)) {
    if let Some(values) = script.base_values.as_mut() {
        for coord in &mut values.base_coords {
            fix(coord);
        }
    }
    if let Some(min_max) = script.default_min_max.as_mut() {
        min_max_coords(min_max, fix);
    }
    for record in &mut script.base_lang_sys_records {
        min_max_coords(&mut record.min_max, fix);
    }
}

fn min_max_coords(min_max: &mut MinMax, fix: &impl Fn(&mut BaseCoord)) {
    for coord in [min_max.min_coord.as_mut(), min_max.max_coord.as_mut()].into_iter().flatten() {
        fix(coord);
    }
    for record in &mut min_max.feat_min_max_records {
        for coord in [record.min_coord.as_mut(), record.max_coord.as_mut()].into_iter().flatten() {
            fix(coord);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
    use read_fonts::tables::base::BaseCoord as ReadCoord;
    use read_fonts::tables::gdef::CaretValue as ReadCaret;
    use read_fonts::tables::layout::DeviceOrVariationIndex as ReadDevice;
    use read_fonts::tables::variations::{DeltaSetIndex, ItemVariationStore as ReadStore};
    use read_fonts::types::F2Dot14;
    use read_fonts::{FontData, FontRead};

    use crate::*;

    const WGHT: Tag = Tag::new(b"wght");

    /// One axis, `wght` 400 to 700, masters at both ends.
    struct Wght {
        axes: Vec<Axis>,
        masters: Vec<Location>,
    }

    impl Wght {
        fn new() -> Self {
            let axis = Axis { tag: WGHT, name: "Weight".into(), min: 400.0, default: 400.0, max: 700.0, hidden: false, mapping: Vec::new() };
            Self { axes: vec![axis], masters: vec![Location::default(), Location(vec![(WGHT, 1.0)])] }
        }
    }

    impl FeaVariations for Wght {
        fn axes(&self) -> &[Axis] {
            &self.axes
        }
        fn master_locations(&self) -> &[Location] {
            &self.masters
        }
        fn number_value(&self, _: &str, _: &Location) -> Option<f64> {
            None
        }
        fn resolve(&self, values: &[(Location, f64)]) -> Result<Metric, String> {
            let at = |n: f64| values.iter().find(|(l, _)| l.0.first().map_or(0.0, |(_, v)| *v) == n).map(|(_, v)| *v as i16);
            let (Some(default), Some(bold)) = (at(0.0), at(1.0)) else { return Err("only the two masters".into()) };
            let region = Region(vec![RegionAxis { axis: WGHT, start: 0.0, peak: 1.0, end: 1.0 }]);
            let deltas = if bold == default { Vec::new() } else { vec![(region, bold - default)] };
            Ok(Metric { default, deltas })
        }
    }

    fn order() -> GlyphOrder {
        GlyphOrder::new([".notdef", "a", "f_i"].map(String::from).to_vec()).unwrap()
    }

    fn compile_with(code: &str, variations: Option<&dyn FeaVariations>, instance: Option<Instance>) -> Result<Compiled, Vec<Diagnostic>> {
        let files = VirtualFiles::new("features.fea", code).unwrap();
        let order = order();
        let mut req = CompileRequest::new(&files, &order);
        req.variations = variations;
        req.instance = instance;
        compile(&req)
    }

    fn variable(code: &str) -> Compiled {
        compile_with(code, Some(&Wght::new()), None).unwrap_or_else(|d| panic!("{d:#?}"))
    }

    /// The delta of `index` in `store` at normalised `wght`.
    fn delta(store: &ReadStore, index: (u16, u16), wght: f32) -> i32 {
        store.compute_delta(DeltaSetIndex { outer: index.0, inner: index.1 }, &[F2Dot14::from_f32(wght)]).unwrap().to_f64().round() as i32
    }

    fn index(device: Option<Result<ReadDevice, read_fonts::ReadError>>) -> (u16, u16) {
        match device.unwrap().unwrap() {
            ReadDevice::VariationIndex(v) => (v.delta_set_outer_index(), v.delta_set_inner_index()),
            ReadDevice::Device(_) => panic!("a device table"),
        }
    }

    #[test]
    fn metric_fields_give_their_default_and_mvar_deltas() {
        let c = variable(
            "table hhea { CaretOffset (10 wght=700:30); Ascender (800 wght=700:820); } hhea;\n\
             table OS/2 { XHeight (500 wght=700:520); winAscent 900; StrikeoutSize (wght=400:50 wght=700:60); } OS/2;\n\
             table vhea { VertTypoLineGap ( 0 wght = 1n : 4 ); } vhea;",
        );
        assert_eq!((c.hhea.caret_offset, c.hhea.ascender), (Some(10), Some(800)));
        assert_eq!((c.os2.x_height, c.os2.win_ascent, c.os2.strikeout_size, c.vhea.line_gap), (Some(500), Some(900), Some(50), Some(0)));
        let tags: Vec<String> = c.metric_variations.iter().map(|(t, _)| t.to_string()).collect();
        assert_eq!(tags, ["hcof", "strs", "vlgp", "xhgt"]);
        let deltas: Vec<i16> = c.metric_variations.iter().map(|(_, m)| m.deltas[0].1).collect();
        assert_eq!(deltas, [20, 10, 4, 20]);
        assert!(c.warnings.iter().any(|d| d.message.contains("Ascender of hhea cannot vary")), "{:#?}", c.warnings);
    }

    #[test]
    fn carets_and_base_coordinates_vary_through_their_tables_stores() {
        // The kerning value fills GDEF's store first: the carets' delta sets go in after it.
        let c = variable(
            "feature kern { pos a (10 wght=700:30); } kern;\n\
             table GDEF { LigatureCaretByPos f_i (300 wght=700:340) 500; } GDEF;\n\
             table BASE { HorizAxis.BaseTagList ideo romn; HorizAxis.BaseScriptList latn romn -120 (0 wght=700:10); \
             HorizAxis.MinMax latn dflt (-300 wght=700:-320), 900; } BASE;",
        );
        let gdef = read_fonts::tables::gdef::Gdef::read(FontData::new(c.gdef.as_deref().unwrap())).unwrap();
        let store = gdef.item_var_store().unwrap().unwrap();
        assert!(store.item_variation_data_count() >= 2);
        let glyph = gdef.lig_caret_list().unwrap().unwrap().lig_glyphs().get(0).unwrap();
        let carets: Vec<ReadCaret> = glyph.caret_values().iter().map(|c| c.unwrap()).collect();
        let ReadCaret::Format3(varied) = &carets[0] else { panic!("not a variable caret") };
        assert_eq!(varied.coordinate(), 300);
        let i = index(Some(varied.device()));
        assert_eq!((delta(&store, i, 0.5), delta(&store, i, 1.0)), (20, 40));
        assert!(matches!(&carets[1], ReadCaret::Format1(t) if t.coordinate() == 500));

        let base = read_fonts::tables::base::Base::read(FontData::new(c.base.as_deref().unwrap())).unwrap();
        let store = base.item_var_store().unwrap().unwrap();
        let script = base.horiz_axis().unwrap().unwrap().base_script_list().unwrap().base_script_records()[0]
            .base_script(base.horiz_axis().unwrap().unwrap().base_script_list().unwrap().offset_data());
        let script = script.unwrap();
        let coords: Vec<ReadCoord> = script.base_values().unwrap().unwrap().base_coords().iter().map(|c| c.unwrap()).collect();
        let ReadCoord::Format3(romn) = &coords[1] else { panic!("not a variable coordinate") };
        assert_eq!((romn.coordinate(), delta(&store, index(romn.device()), 0.5)), (0, 5));
        let ReadCoord::Format3(min) = script.default_min_max().unwrap().unwrap().min_coord().unwrap().unwrap() else { panic!("not variable") };
        assert_eq!((min.coordinate(), delta(&store, index(min.device()), 1.0)), (-300, -20));
    }

    #[test]
    fn a_static_font_at_a_location_of_the_design_gets_the_values_there() {
        let code = "table OS/2 { XHeight (500 wght=700:520); } OS/2;\ntable GDEF { LigatureCaretByPos f_i (300 wght=700:340); } GDEF;";
        let wght = Wght::new();
        let design = [(WGHT, 550.0)];
        let c = compile_with(code, None, Some(Instance { variations: &wght, design: &design })).unwrap();
        assert_eq!(c.os2.x_height, Some(510));
        assert!(c.metric_variations.is_empty());
        let gdef = read_fonts::tables::gdef::Gdef::read(FontData::new(c.gdef.as_deref().unwrap())).unwrap();
        assert!(gdef.item_var_store().is_none());
        let caret = gdef.lig_caret_list().unwrap().unwrap().lig_glyphs().get(0).unwrap().caret_values().get(0).unwrap();
        assert!(matches!(caret, ReadCaret::Format1(t) if t.coordinate() == 320));

        let d = compile_with(code, None, None).unwrap_err();
        assert!(d.iter().any(|d| d.message.contains("needs a variable font")), "{d:#?}");
    }

    #[test]
    fn named_locations_stand_for_their_location() {
        let c = variable("locationDef wght=700 @bold;\ntable OS/2 { XHeight (500 @bold:520); } OS/2;\nfeature kern { pos a (10 @bold:30); } kern;");
        assert_eq!(c.metric_variations.first().map(|(_, m)| m.deltas[0].1), Some(20));
        assert!(c.gpos.is_some());
        assert!(compile_with("locationDef wght=200 @light;", None, None).is_ok());
        for (code, needle) in [
            ("table OS/2 { XHeight (500 @heavy:520); } OS/2;", "no location is named `@heavy`"),
            ("locationDef wght=700 @bold; locationDef wght=600 @bold;", "named twice"),
            ("locationDef wght=700 @1x;", "a location's name"),
            ("table OS/2 { XHeight (500 opsz=12:520); } OS/2;", "no axis `opsz`"),
            ("table OS/2 { winAscent (-5 wght=700:20); } OS/2;", "cannot be negative"),
            ("table OS/2 { XHeight (500 520); } OS/2;", "default value twice"),
        ] {
            let d = compile_with(code, Some(&Wght::new()), None).unwrap_err();
            assert!(d.iter().any(|d| d.message.contains(needle)), "{code}: {d:#?}");
        }
    }

    /// The cases of AFDKO `tests/addfeatures_data/input/var/99_errors` (commit 21f20b68, Apache
    /// License 2.0, Copyright 2014-2021 Adobe), written for one axis.
    #[test]
    fn wrong_axes_and_location_names_are_errors() {
        let used = |value: &str| format!("feature kern {{ pos a (10 {value}); }} kern;");
        for (code, needle) in [
            (used("fooz=700:30"), "unknown axis"),
            (format!("locationDef fooz=700 @bad; {}", used("@bad:30")), "unknown axis"),
            (used("@missing:30"), ""),
            ("locationDef wght=700 @1Regular;".into(), "a location's name"),
            ("locationDef wght=700 @Light-Weight;".into(), "a location's name"),
            ("locationDef wght=700 @Light Weight;".into(), "a location's name"),
            ("locationDef weight=700 @long;".into(), "is not an axis tag"),
            ("locationDef wght=700x @unit;".into(), "a location is written"),
            ("locationDef @Empty;".into(), "a location is written"),
            ("locationDef wght=700;".into(), "a location's name"),
            ("locationDef wght=700 @bold; valueRecordDef (10 bold:30) VALUE;".into(), ""),
            ("valueRecordDef (10 wght=700) VALUE;".into(), ""),
        ] {
            let d = compile_with(&code, Some(&Wght::new()), None).map(|_| ()).expect_err(&code);
            assert!(d.iter().any(|d| d.is_error() && d.message.contains(needle)), "{code}: {d:#?}");
            assert!(!d.iter().any(|d| d.message.contains("please report")), "{code}: {d:#?}");
        }
        // Locations by name and in place, in a kerning pair, an anchor and a named value.
        let c = variable(
            "locationDef wght=700 @bold; valueRecordDef (10 @bold:30) WIDE; markClass f_i <anchor 0 0> @M; \
             feature kern { pos a a <WIDE>; pos a f_i <0 0 (5 wght=700:15) 0>; } kern; \
             feature mark { pos base a <anchor (250 @bold:260) 620> mark @M; } mark;",
        );
        assert!(c.gpos.is_some() && c.gdef.is_some());
    }

    #[test]
    fn a_later_statement_for_a_field_counts() {
        let c = variable("table OS/2 { XHeight (500 wght=700:520); XHeight 480; CapHeight 1; CapHeight (700 wght=700:710); } OS/2;");
        assert_eq!((c.os2.x_height, c.os2.cap_height), (Some(480), Some(700)));
        assert_eq!(c.metric_variations.iter().map(|(t, _)| t.to_string()).collect::<Vec<_>>(), ["cpht"]);
        let c = variable("table OS/2 { XHeight (500 wght=700:520); XHeight (480 wght=700:480); } OS/2;");
        assert_eq!(c.os2.x_height, Some(480));
        assert!(c.metric_variations.is_empty());
    }

    #[test]
    fn variable_named_anchors_stand_for_their_anchor() {
        let marks = "markClass a <anchor 0 0> @TOP;";
        let named = format!(
            "locationDef wght=700 @bold; anchorDef (10 @bold:30) 5 TOP; anchorDef 1 2 FIXED; {marks} \
             feature mark {{ pos base f_i <anchor TOP> mark @TOP; }} mark; feature mkmk {{ pos mark a <anchor FIXED> mark @TOP; }} mkmk;"
        );
        let written = format!(
            "{marks} feature mark {{ pos base f_i <anchor (10 wght=700:30) 5> mark @TOP; }} mark; \
             feature mkmk {{ pos mark a <anchor 1 2> mark @TOP; }} mkmk;"
        );
        let (named, written) = (variable(&named), variable(&written));
        assert_eq!((named.gpos, named.gdef), (written.gpos, written.gdef));
        // An in-line contextual rule takes named values too.
        let rule = |anchor: &str| {
            variable(&format!(
                "locationDef wght=700 @bold; anchorDef (10 wght=700:30) 5 TOP; {marks} feature mark {{ pos f_i base f_i {anchor} mark @TOP'; }} mark;"
            ))
            .gpos
        };
        assert_eq!(rule("<anchor TOP>"), rule("<anchor (10 @bold:30) 5>"));
        // An anchor given whole at each location.
        assert_eq!(rule("<anchor TOP>"), rule("<anchor (<10 5> @bold:<30 5>)>"));
        // A static font has the name's anchor at its own location.
        let (wght, design) = (Wght::new(), [(WGHT, 550.0)]);
        let fixed = |anchor: &str| {
            let code = format!("{anchor} TOP; {marks} feature mark {{ pos base f_i <anchor TOP> mark @TOP; }} mark;");
            compile_with(&code, None, Some(Instance { variations: &wght, design: &design })).unwrap().gpos
        };
        assert_eq!(fixed("anchorDef (10 wght=700:30) 5"), fixed("anchorDef 20 5"));
        assert_eq!(fixed("anchorDef (<10 5> wght=700:<30 5>)"), fixed("anchorDef 20 5"));
        // Without axes there is nothing to vary: a message, not a panic.
        let d = compile_with("anchorDef (10 wght=700:30) 5 TOP; markClass a <anchor TOP> @TOP;", None, None).unwrap_err();
        assert!(!d.iter().any(|d| d.message.contains("please report")), "{d:#?}");
    }

    #[test]
    fn a_division_by_zero_is_refused() {
        let d = compile_with("feature kern { pos a ${10/0}; } kern;", Some(&Wght::new()), None).unwrap_err();
        assert!(d.iter().any(|d| d.message.contains("divides by zero")), "{d:#?}");
    }

    #[test]
    fn hostile_variable_values_fail_with_a_message() {
        for code in [
            "table OS/2 { XHeight (; } OS/2;",
            "table OS/2 { XHeight (wght=:5); } OS/2;",
            "table OS/2 { XHeight (wght=1e999:5); } OS/2;",
            "table OS/2 { XHeight (99999); } OS/2;",
            "table OS/2 { XHeight () ; } OS/2;",
            "table OS/2 { XHeight (5) (6); } OS/2;",
            "table GDEF { LigatureCaretByPos f_i (300 wght=700:340; } GDEF;",
            "table BASE { HorizAxis.MinMax latn dflt (0 wght=700:-5, 900; } BASE;",
            "locationDef @x;",
            "locationDef wght=700 @x; feature kern { pos a (10 @x:30 @y:5); } kern;",
        ] {
            for variations in [None, Some(&Wght::new() as &dyn FeaVariations)] {
                let _ = compile_with(code, variations, None);
            }
        }
        let many = format!("table OS/2 {{ {} }} OS/2;", "XHeight (500 wght=700:520); ".repeat(5_000));
        assert!(compile_with(&many, Some(&Wght::new()), None).is_err());
    }
}
