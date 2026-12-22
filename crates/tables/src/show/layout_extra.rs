//! `BASE`, `JSTF` and `MATH`.

use read_fonts::tables::layout::CoverageTable;
use read_fonts::{FontData, FontRead, ReadError};

use super::raw::{Ty, count, nth, peek};
use super::variations::item_variation_store;
use super::{Kids, Tree};

/// The glyphs of the coverage table at `at`.
fn coverage(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize, name: &str) {
    let table = d.get(at..).ok_or(ReadError::OutOfBounds).and_then(|b| CoverageTable::read(FontData::new(b)));
    k.extend(t.coverage(name, table));
}

/// `count` records of a tag and an `Offset16` from `base`, each a group holding what the offset
/// points to.
#[allow(clippy::too_many_arguments)]
fn tagged(
    t: &mut Tree<'_>,
    k: &mut Kids,
    d: &[u8],
    records: usize,
    n: usize,
    base: usize,
    names: (&str, &str, &str, &'static str),
    each: impl Fn(&mut Tree<'_>, &mut Kids, usize),
) {
    let (array, tag_name, offset_name, kind) = names;
    t.array(k, array, records, n, |t, k, i| {
        let start = nth(records, i, 6);
        if d.get(start..start.saturating_add(6)).is_none() {
            t.cut(k, i.to_string(), start);
            return false;
        }
        k.extend(t.group(i.to_string(), "record", Some(start), |t, k| {
            if t.field(k, d, start, tag_name, Ty::Tag).is_some() {
                t.follow(k, d, start.saturating_add(4), offset_name, Ty::Offset16, base, kind, "table", |t, k, at| each(t, k, at));
            }
        }));
        true
    });
}

/// `count` offsets (`Offset16`, from `base`) at `offsets`, each followed by `each`; a zero offset
/// is shown as none.
#[allow(clippy::too_many_arguments)]
fn offsets(
    t: &mut Tree<'_>,
    k: &mut Kids,
    d: &[u8],
    name: &str,
    at: usize,
    n: usize,
    base: usize,
    kind: &'static str,
    each: impl Fn(&mut Tree<'_>, &mut Kids, usize, usize),
) {
    t.array(k, name, at, n, |t, k, i| {
        let field = nth(at, i, 2);
        let Some(offset) = peek(d, field, Ty::Offset16) else {
            t.cut(k, i.to_string(), field);
            return false;
        };
        if offset == 0 {
            k.extend(t.leaf_at(i.to_string(), "Offset16", field, "none"));
        } else {
            t.sub(k, i.to_string(), kind, base.saturating_add(offset as usize), |t, k, sub| each(t, k, sub, i));
        }
        true
    });
}

pub(super) fn base(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    if t.record(k, d, 0, &[("majorVersion", Ty::U16), ("minorVersion", Ty::U16)]).is_none() {
        return;
    }
    for (field, name, at) in [("horizAxisOffset", "horizAxis", 4), ("vertAxisOffset", "vertAxis", 6)] {
        if t.follow(k, d, at, field, Ty::Offset16, 0, name, "Axis", |t, k, axis| base_axis(t, k, d, axis)).is_none() {
            return;
        }
    }
    if count(d, 2, Ty::U16) >= 1 {
        t.follow(k, d, 8, "itemVarStoreOffset", Ty::Offset32, 0, "itemVarStore", "ItemVariationStore", |t, k, at| item_variation_store(t, k, d, at));
    }
}

fn base_axis(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize) {
    if t.follow(k, d, at, "baseTagListOffset", Ty::Offset16, at, "baseTagList", "BaseTagList", |t, k, list| {
        let Some(n) = t.field(k, d, list, "baseTagCount", Ty::U16) else { return };
        t.list(k, d, list.saturating_add(2), "baselineTags", Ty::Tag, n as usize);
    })
    .is_none()
    {
        return;
    }
    t.follow(k, d, at.saturating_add(2), "baseScriptListOffset", Ty::Offset16, at, "baseScriptList", "BaseScriptList", |t, k, list| {
        let Some(n) = t.field(k, d, list, "baseScriptCount", Ty::U16) else { return };
        let names = ("baseScriptRecords", "baseScriptTag", "baseScriptOffset", "baseScript");
        tagged(t, k, d, list.saturating_add(2), n as usize, list, names, |t, k, script| base_script(t, k, d, script));
    });
}

fn base_script(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize) {
    if t.follow(k, d, at, "baseValuesOffset", Ty::Offset16, at, "baseValues", "BaseValues", |t, k, values| {
        let Some(_) = t.record(k, d, values, &[("defaultBaselineIndex", Ty::U16), ("baseCoordCount", Ty::U16)]) else { return };
        let n = count(d, values.saturating_add(2), Ty::U16);
        offsets(t, k, d, "baseCoords", values.saturating_add(4), n, values, "BaseCoord", |t, k, coord, _| base_coord(t, k, d, coord));
    })
    .is_none()
    {
        return;
    }
    if t.follow(k, d, at.saturating_add(2), "defaultMinMaxOffset", Ty::Offset16, at, "defaultMinMax", "MinMax", |t, k, m| min_max(t, k, d, m))
        .is_none()
    {
        return;
    }
    let Some(n) = t.field(k, d, at.saturating_add(4), "baseLangSysCount", Ty::U16) else { return };
    let names = ("baseLangSysRecords", "baseLangSysTag", "minMaxOffset", "minMax");
    tagged(t, k, d, at.saturating_add(6), n as usize, at, names, |t, k, m| min_max(t, k, d, m));
}

fn base_coord(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize) {
    if t.record(k, d, at, &[("baseCoordFormat", Ty::U16), ("coordinate", Ty::FWord)]).is_none() {
        return;
    }
    let extra = at.saturating_add(4);
    match count(d, at, Ty::U16) {
        2 => {
            t.record(k, d, extra, &[("referenceGlyph", Ty::Gid), ("baseCoordPoint", Ty::U16)]);
        }
        3 => {
            t.field(k, d, extra, "deviceOffset", Ty::Offset16);
        }
        _ => {}
    }
}

fn min_max(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize) {
    for (field, name, start) in [("minCoordOffset", "minCoord", at), ("maxCoordOffset", "maxCoord", at.saturating_add(2))] {
        if t.follow(k, d, start, field, Ty::Offset16, at, name, "BaseCoord", |t, k, c| base_coord(t, k, d, c)).is_none() {
            return;
        }
    }
    let Some(n) = t.field(k, d, at.saturating_add(4), "featMinMaxCount", Ty::U16) else { return };
    let records = at.saturating_add(6);
    t.array(k, "featMinMaxRecords", records, n as usize, |t, k, i| {
        let start = nth(records, i, 8);
        if d.get(start..start.saturating_add(8)).is_none() {
            t.cut(k, i.to_string(), start);
            return false;
        }
        k.extend(t.group(i.to_string(), "FeatMinMaxRecord", Some(start), |t, k| {
            if t.field(k, d, start, "featureTableTag", Ty::Tag).is_none() {
                return;
            }
            for (field, name, o) in [("minCoordOffset", "minCoord", 4), ("maxCoordOffset", "maxCoord", 6)] {
                t.follow(k, d, start.saturating_add(o), field, Ty::Offset16, at, name, "BaseCoord", |t, k, c| base_coord(t, k, d, c));
            }
        }));
        true
    });
}

pub(super) fn jstf(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    if t.record(k, d, 0, &[("majorVersion", Ty::U16), ("minorVersion", Ty::U16), ("jstfScriptCount", Ty::U16)]).is_none() {
        return;
    }
    let names = ("jstfScriptRecords", "jstfScriptTag", "jstfScriptOffset", "jstfScript");
    tagged(t, k, d, 6, count(d, 4, Ty::U16), 0, names, |t, k, script| {
        if t.follow(k, d, script, "extenderGlyphOffset", Ty::Offset16, script, "extenderGlyph", "ExtenderGlyph", |t, k, at| {
            let Some(n) = t.field(k, d, at, "glyphCount", Ty::U16) else { return };
            t.list(k, d, at.saturating_add(2), "extenderGlyphs", Ty::Gid, n as usize);
        })
        .is_none()
        {
            return;
        }
        let default = script.saturating_add(2);
        if t.follow(k, d, default, "defJstfLangSysOffset", Ty::Offset16, script, "defJstfLangSys", "JstfLangSys", |t, k, at| {
            jstf_lang_sys(t, k, d, at)
        })
        .is_none()
        {
            return;
        }
        let Some(n) = t.field(k, d, script.saturating_add(4), "jstfLangSysCount", Ty::U16) else { return };
        let names = ("jstfLangSysRecords", "jstfLangSysTag", "jstfLangSysOffset", "jstfLangSys");
        tagged(t, k, d, script.saturating_add(6), n as usize, script, names, |t, k, at| jstf_lang_sys(t, k, d, at));
    });
}

fn jstf_lang_sys(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize) {
    let Some(n) = t.field(k, d, at, "jstfPriorityCount", Ty::U16) else { return };
    offsets(t, k, d, "jstfPriorities", at.saturating_add(2), n as usize, at, "JstfPriority", |t, k, priority, _| {
        const FIELDS: [&str; 10] = [
            "shrinkageEnableGSUB",
            "shrinkageDisableGSUB",
            "shrinkageEnableGPOS",
            "shrinkageDisableGPOS",
            "shrinkageJstfMax",
            "extensionEnableGSUB",
            "extensionDisableGSUB",
            "extensionEnableGPOS",
            "extensionDisableGPOS",
            "extensionJstfMax",
        ];
        for (i, name) in FIELDS.iter().enumerate() {
            // Both lists hold a count and then 16-bit values: lookup indices, or for the maximum
            // tables the offsets of their lookups.
            let values = if name.ends_with("Max") { "lookupOffsets" } else { "lookupListIndices" };
            let field = format!("{name}Offset");
            if t.follow(k, d, nth(priority, i, 2), &field, Ty::Offset16, priority, *name, "table", |t, k, at| {
                let Some(n) = t.field(k, d, at, "lookupCount", Ty::U16) else { return };
                t.list(k, d, at.saturating_add(2), values, Ty::U16, n as usize);
            })
            .is_none()
            {
                break;
            }
        }
    });
}

/// The `MathConstants` fields that are `MathValueRecord`s, in table order.
const MATH_VALUES: [&str; 51] = [
    "mathLeading",
    "axisHeight",
    "accentBaseHeight",
    "flattenedAccentBaseHeight",
    "subscriptShiftDown",
    "subscriptTopMax",
    "subscriptBaselineDropMin",
    "superscriptShiftUp",
    "superscriptShiftUpCramped",
    "superscriptBottomMin",
    "superscriptBaselineDropMax",
    "subSuperscriptGapMin",
    "superscriptBottomMaxWithSubscript",
    "spaceAfterScript",
    "upperLimitGapMin",
    "upperLimitBaselineRiseMin",
    "lowerLimitGapMin",
    "lowerLimitBaselineDropMin",
    "stackTopShiftUp",
    "stackTopDisplayStyleShiftUp",
    "stackBottomShiftDown",
    "stackBottomDisplayStyleShiftDown",
    "stackGapMin",
    "stackDisplayStyleGapMin",
    "stretchStackTopShiftUp",
    "stretchStackBottomShiftDown",
    "stretchStackGapAboveMin",
    "stretchStackGapBelowMin",
    "fractionNumeratorShiftUp",
    "fractionNumeratorDisplayStyleShiftUp",
    "fractionDenominatorShiftDown",
    "fractionDenominatorDisplayStyleShiftDown",
    "fractionNumeratorGapMin",
    "fractionNumDisplayStyleGapMin",
    "fractionRuleThickness",
    "fractionDenominatorGapMin",
    "fractionDenomDisplayStyleGapMin",
    "skewedFractionHorizontalGap",
    "skewedFractionVerticalGap",
    "overbarVerticalGap",
    "overbarRuleThickness",
    "overbarExtraAscender",
    "underbarVerticalGap",
    "underbarRuleThickness",
    "underbarExtraDescender",
    "radicalVerticalGap",
    "radicalDisplayStyleVerticalGap",
    "radicalRuleThickness",
    "radicalExtraAscender",
    "radicalKernBeforeDegree",
    "radicalKernAfterDegree",
];

/// A `MathValueRecord` as one leaf: the value, and the offset of its device table if it has one.
fn math_value(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize, name: String) -> bool {
    let (Some(value), Some(device)) = (peek(d, at, Ty::FWord), peek(d, at.saturating_add(2), Ty::Offset16)) else {
        t.cut(k, name, at);
        return false;
    };
    let text = if device == 0 { value.to_string() } else { format!("{value}, device table at {device}") };
    k.extend(t.leaf_at(name, "MathValueRecord", at, text));
    true
}

pub(super) fn math(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    if t.record(k, d, 0, &[("majorVersion", Ty::U16), ("minorVersion", Ty::U16)]).is_none() {
        return;
    }
    if t.follow(k, d, 4, "mathConstantsOffset", Ty::Offset16, 0, "mathConstants", "MathConstants", |t, k, at| {
        let head = [
            ("scriptPercentScaleDown", Ty::I16),
            ("scriptScriptPercentScaleDown", Ty::I16),
            ("delimitedSubFormulaMinHeight", Ty::UfWord),
            ("displayOperatorMinHeight", Ty::UfWord),
        ];
        let Some(values) = t.record(k, d, at, &head) else { return };
        for (i, name) in MATH_VALUES.iter().enumerate() {
            if t.truncated || !math_value(t, k, d, nth(values, i, 4), (*name).to_string()) {
                return;
            }
        }
        t.field(k, d, nth(values, MATH_VALUES.len(), 4), "radicalDegreeBottomRaisePercent", Ty::I16);
    })
    .is_none()
    {
        return;
    }
    if t.follow(k, d, 6, "mathGlyphInfoOffset", Ty::Offset16, 0, "mathGlyphInfo", "MathGlyphInfo", |t, k, at| math_glyph_info(t, k, d, at)).is_none()
    {
        return;
    }
    t.follow(k, d, 8, "mathVariantsOffset", Ty::Offset16, 0, "mathVariants", "MathVariants", |t, k, at| math_variants(t, k, d, at));
}

/// A coverage table, a count and one `MathValueRecord` per covered glyph.
fn math_value_list(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize, name: &str) {
    if t.follow(k, d, at, "coverageOffset", Ty::Offset16, at, "coverage", "array", |t, k, c| coverage(t, k, d, c, "glyphs")).is_none() {
        return;
    }
    let Some(n) = t.field(k, d, at.saturating_add(2), "count", Ty::U16) else { return };
    let records = at.saturating_add(4);
    t.array(k, name, records, n as usize, |t, k, i| math_value(t, k, d, nth(records, i, 4), i.to_string()));
}

fn math_glyph_info(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize) {
    for (field, name, o) in
        [("mathItalicsCorrectionInfoOffset", "italicsCorrections", 0), ("mathTopAccentAttachmentOffset", "topAccentAttachments", 2)]
    {
        if t.follow(k, d, at.saturating_add(o), field, Ty::Offset16, at, name, "table", |t, k, list| math_value_list(t, k, d, list, name)).is_none() {
            return;
        }
    }
    if t.follow(k, d, at.saturating_add(4), "extendedShapeCoverageOffset", Ty::Offset16, at, "extendedShapeCoverage", "array", |t, k, c| {
        coverage(t, k, d, c, "glyphs")
    })
    .is_none()
    {
        return;
    }
    t.follow(k, d, at.saturating_add(6), "mathKernInfoOffset", Ty::Offset16, at, "mathKernInfo", "MathKernInfo", |t, k, info| {
        if t.follow(k, d, info, "mathKernCoverageOffset", Ty::Offset16, info, "mathKernCoverage", "array", |t, k, c| coverage(t, k, d, c, "glyphs"))
            .is_none()
        {
            return;
        }
        let Some(n) = t.field(k, d, info.saturating_add(2), "mathKernCount", Ty::U16) else { return };
        let records = info.saturating_add(4);
        t.array(k, "mathKernInfoRecords", records, n as usize, |t, k, i| {
            let start = nth(records, i, 8);
            if d.get(start..start.saturating_add(8)).is_none() {
                t.cut(k, i.to_string(), start);
                return false;
            }
            k.extend(t.group(i.to_string(), "MathKernInfoRecord", Some(start), |t, k| {
                for (j, corner) in ["topRightMathKern", "topLeftMathKern", "bottomRightMathKern", "bottomLeftMathKern"].iter().enumerate() {
                    let field = format!("{corner}Offset");
                    t.follow(k, d, nth(start, j, 2), &field, Ty::Offset16, info, *corner, "MathKern", |t, k, m| math_kern(t, k, d, m));
                }
            }));
            true
        });
    });
}

fn math_kern(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize) {
    let Some(n) = t.field(k, d, at, "heightCount", Ty::U16) else { return };
    let heights = at.saturating_add(2);
    let kerns = nth(heights, n as usize, 4);
    t.array(k, "correctionHeight", heights, n as usize, |t, k, i| math_value(t, k, d, nth(heights, i, 4), i.to_string()));
    t.array(k, "kernValues", kerns, (n as usize).saturating_add(1), |t, k, i| math_value(t, k, d, nth(kerns, i, 4), i.to_string()));
}

fn math_variants(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize) {
    if t.field(k, d, at, "minConnectorOverlap", Ty::UfWord).is_none() {
        return;
    }
    for (field, name, o) in [("vertGlyphCoverageOffset", "vertGlyphCoverage", 2), ("horizGlyphCoverageOffset", "horizGlyphCoverage", 4)] {
        if t.follow(k, d, at.saturating_add(o), field, Ty::Offset16, at, name, "array", |t, k, c| coverage(t, k, d, c, "glyphs")).is_none() {
            return;
        }
    }
    let counts = [("vertGlyphCount", Ty::U16), ("horizGlyphCount", Ty::U16)];
    if t.record(k, d, at.saturating_add(6), &counts).is_none() {
        return;
    }
    let vertical = count(d, at.saturating_add(6), Ty::U16);
    let horizontal = count(d, at.saturating_add(8), Ty::U16);
    let first = at.saturating_add(10);
    offsets(t, k, d, "vertGlyphConstruction", first, vertical, at, "MathGlyphConstruction", |t, k, c, _| construction(t, k, d, c));
    let second = nth(first, vertical, 2);
    offsets(t, k, d, "horizGlyphConstruction", second, horizontal, at, "MathGlyphConstruction", |t, k, c, _| construction(t, k, d, c));
}

fn construction(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize) {
    if t.follow(k, d, at, "glyphAssemblyOffset", Ty::Offset16, at, "glyphAssembly", "GlyphAssembly", |t, k, assembly| {
        if !math_value(t, k, d, assembly, "italicsCorrection".to_string()) {
            return;
        }
        let Some(n) = t.field(k, d, assembly.saturating_add(4), "partCount", Ty::U16) else { return };
        t.records(
            k,
            d,
            assembly.saturating_add(6),
            "partRecords",
            "GlyphPartRecord",
            n as usize,
            &[
                ("glyphID", Ty::Gid),
                ("startConnectorLength", Ty::UfWord),
                ("endConnectorLength", Ty::UfWord),
                ("fullAdvance", Ty::UfWord),
                ("partFlags", Ty::Hex16),
            ],
        );
    })
    .is_none()
    {
        return;
    }
    let Some(n) = t.field(k, d, at.saturating_add(2), "variantCount", Ty::U16) else { return };
    let fields = [("variantGlyph", Ty::Gid), ("advanceMeasurement", Ty::UfWord)];
    t.records(k, d, at.saturating_add(4), "mathGlyphVariantRecord", "MathGlyphVariantRecord", n as usize, &fields);
}
