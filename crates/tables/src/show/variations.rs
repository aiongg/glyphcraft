//! `avar`, `STAT`, `gvar`, `cvar`, `HVAR`, `VVAR`, `MVAR`, and the item variation store and delta
//! set index map that they, `GDEF`, `BASE`, `COLR` and `CFF2` share.

use super::raw::{Ty, count, nth, peek};
use super::{Kids, MAX_LIST_ITEMS, Tree, join};
use crate::sfnt::SfntFont;

/// Most packed points or deltas one tuple may unpack to: x and y for 65,536 points.
const MAX_PACKED: usize = 2 * 65_536;

pub(super) fn avar(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    let Some(mut at) = t.record(k, d, 0, &[("majorVersion", Ty::U16), ("minorVersion", Ty::U16), ("reserved", Ty::U16), ("axisCount", Ty::U16)])
    else {
        return;
    };
    let major = count(d, 0, Ty::U16);
    let axes = count(d, 6, Ty::U16);
    let maps = at;
    let mut cut = false;
    let mut end = maps;
    // The segment maps are of varying length, so their end is found before they are shown.
    for _ in 0..axes {
        match peek(d, end, Ty::U16) {
            Some(n) => end = nth(end.saturating_add(2), n as usize, 4),
            None => break,
        }
    }
    t.array(k, "axisSegmentMaps", maps, axes, |t, k, i| {
        let pairs = count(d, at, Ty::U16);
        let start = at.saturating_add(2);
        if peek(d, at, Ty::U16).is_none() || d.get(start..nth(start, pairs, 4)).is_none() {
            t.cut(k, i.to_string(), at);
            cut = true;
            return false;
        }
        let text = join((0..pairs.min(MAX_LIST_ITEMS + 1)).filter_map(|j| {
            let from = peek(d, nth(start, j, 4), Ty::F2Dot14)?;
            let to = peek(d, nth(start, j, 4).saturating_add(2), Ty::F2Dot14)?;
            Some(format!("{} → {}", t.show_value(Ty::F2Dot14, from), t.show_value(Ty::F2Dot14, to)))
        }));
        k.extend(t.leaf_at(i.to_string(), "SegmentMaps", at, text));
        at = nth(start, pairs, 4);
        true
    });
    if major < 2 || cut {
        return;
    }
    let Some(next) = t.follow(k, d, end, "axisIdxMapOffset", Ty::Offset32, 0, "axisIdxMap", "DeltaSetIndexMap", |t, k, at| index_map(t, k, d, at))
    else {
        return;
    };
    t.follow(k, d, next, "varStoreOffset", Ty::Offset32, 0, "varStore", "ItemVariationStore", |t, k, at| item_variation_store(t, k, d, at));
}

/// A `DeltaSetIndexMap` at `at`.
pub(super) fn index_map(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize) {
    let Some(next) = t.record(k, d, at, &[("format", Ty::U8), ("entryFormat", Ty::U8)]) else { return };
    let format = count(d, at, Ty::U8);
    if format > 1 {
        t.error_at(k, "mapData", at, format!("delta set index map format {format} is not known"));
        return;
    }
    let entry_format = count(d, at.saturating_add(1), Ty::U8);
    let count_type = if format == 0 { Ty::U16 } else { Ty::U32 };
    let Some(n) = t.field(k, d, next, "mapCount", count_type) else { return };
    let start = next.saturating_add(count_type.size());
    let size = ((entry_format >> 4) & 3) + 1;
    let inner_bits = (entry_format & 0x0F) + 1;
    t.array(k, "mapData", start, n as usize, |t, k, i| {
        let entry_at = nth(start, i, size);
        let Some(bytes) = d.get(entry_at..entry_at.saturating_add(size)) else {
            t.cut(k, i.to_string(), entry_at);
            return false;
        };
        let entry = bytes.iter().fold(0u32, |acc, b| (acc << 8) | u32::from(*b));
        let (outer, inner) = (entry >> inner_bits, entry & ((1u32 << inner_bits) - 1));
        k.extend(t.leaf_at(i.to_string(), "DeltaSetIndex", entry_at, format!("outer {outer}, inner {inner}")));
        true
    });
}

/// An `ItemVariationStore` at `at`.
pub(super) fn item_variation_store(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize) {
    if t.field(k, d, at, "format", Ty::U16).is_none() {
        return;
    }
    let regions_field = at.saturating_add(2);
    let Some(next) =
        t.follow(k, d, regions_field, "variationRegionListOffset", Ty::Offset32, at, "variationRegionList", "VariationRegionList", |t, k, list| {
            region_list(t, k, d, list)
        })
    else {
        return;
    };
    let Some(n) = t.field(k, d, next, "itemVariationDataCount", Ty::U16) else { return };
    let offsets = next.saturating_add(2);
    t.array(k, "itemVariationData", offsets, n as usize, |t, k, i| {
        let field = nth(offsets, i, 4);
        let Some(offset) = peek(d, field, Ty::Offset32) else {
            t.cut(k, i.to_string(), field);
            return false;
        };
        if offset == 0 {
            k.extend(t.leaf_at(i.to_string(), "ItemVariationData", field, "none"));
        } else {
            let target = at.saturating_add(offset as usize);
            t.sub(k, i.to_string(), "ItemVariationData", target, |t, k, sub| item_variation_data(t, k, d, sub));
        }
        true
    });
}

fn region_list(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize) {
    let Some(start) = t.record(k, d, at, &[("axisCount", Ty::U16), ("regionCount", Ty::U16)]) else { return };
    let axes = count(d, at, Ty::U16);
    let regions = count(d, at.saturating_add(2), Ty::U16);
    let stride = axes.saturating_mul(6);
    t.array(k, "variationRegions", start, regions, |t, k, i| {
        let region = nth(start, i, stride);
        if d.get(region..region.saturating_add(stride)).is_none() {
            t.cut(k, i.to_string(), region);
            return false;
        }
        t.records(
            k,
            d,
            region,
            &i.to_string(),
            "RegionAxisCoordinates",
            axes,
            &[("startCoord", Ty::F2Dot14), ("peakCoord", Ty::F2Dot14), ("endCoord", Ty::F2Dot14)],
        );
        true
    });
}

fn item_variation_data(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize) {
    let Some(next) = t.record(k, d, at, &[("itemCount", Ty::U16), ("wordDeltaCount", Ty::Hex16), ("regionIndexCount", Ty::U16)]) else { return };
    let items = count(d, at, Ty::U16);
    let word_field = count(d, at.saturating_add(2), Ty::U16);
    let regions = count(d, at.saturating_add(4), Ty::U16);
    let (long, words) = (word_field & 0x8000 != 0, word_field & 0x7FFF);
    if !t.list(k, d, next, "regionIndexes", Ty::U16, regions) {
        return;
    }
    if words > regions {
        t.error_at(k, "deltaSets", at, "wordDeltaCount is greater than regionIndexCount");
        return;
    }
    let (wide, narrow) = if long { (Ty::I32, Ty::I16) } else { (Ty::I16, Ty::I8) };
    let start = nth(next, regions, 2);
    let stride = nth(words * wide.size(), regions - words, narrow.size());
    t.array(k, "deltaSets", start, items, |t, k, i| {
        let row = nth(start, i, stride);
        if d.get(row..row.saturating_add(stride)).is_none() {
            t.cut(k, i.to_string(), row);
            return false;
        }
        t.charge(regions / 16);
        let text = join((0..regions.min(MAX_LIST_ITEMS + 1)).filter_map(|r| {
            if r < words {
                peek(d, nth(row, r, wide.size()), wide)
            } else {
                peek(d, nth(row + words * wide.size(), r - words, narrow.size()), narrow)
            }
        }));
        k.extend(t.leaf_at(i.to_string(), "DeltaSet", row, text));
        true
    });
}

pub(super) fn stat(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    let header = [("majorVersion", Ty::U16), ("minorVersion", Ty::U16), ("designAxisSize", Ty::U16), ("designAxisCount", Ty::U16)];
    if t.record(k, d, 0, &header).is_none() {
        return;
    }
    let size = count(d, 4, Ty::U16);
    let axes = count(d, 6, Ty::U16);
    if t.follow(k, d, 8, "designAxesOffset", Ty::Offset32, 0, "designAxes", "array", |t, k, at| {
        for i in 0..axes {
            if t.truncated {
                break;
            }
            let start = nth(at, i, size);
            if peek(d, start.saturating_add(6), Ty::U16).is_none() {
                t.cut(k, i.to_string(), start);
                break;
            }
            k.extend(t.group(i.to_string(), "AxisRecord", Some(start), |t, k| {
                t.record(k, d, start, &[("axisTag", Ty::Tag), ("axisNameID", Ty::NameId), ("axisOrdering", Ty::U16)]);
            }));
        }
    })
    .is_none()
    {
        return;
    }
    if t.field(k, d, 12, "axisValueCount", Ty::U16).is_none() {
        return;
    }
    let values = count(d, 12, Ty::U16);
    t.follow(k, d, 14, "offsetToAxisValueOffsets", Ty::Offset32, 0, "axisValues", "array", |t, k, offsets| {
        for i in 0..values {
            if t.truncated {
                break;
            }
            let field = nth(offsets, i, 2);
            let Some(offset) = peek(d, field, Ty::Offset16) else {
                t.cut(k, i.to_string(), field);
                break;
            };
            let target = offsets.saturating_add(offset as usize);
            t.sub(k, i.to_string(), "AxisValue", target, |t, k, at| axis_value(t, k, d, at));
        }
    });
    if count(d, 2, Ty::U16) >= 1 {
        t.field(k, d, 18, "elidedFallbackNameID", Ty::NameId);
    }
}

fn axis_value(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize) {
    if t.field(k, d, at, "format", Ty::U16).is_none() {
        return;
    }
    let format = count(d, at, Ty::U16);
    let body = at.saturating_add(2);
    let head = [("axisIndex", Ty::U16), ("flags", Ty::Hex16), ("valueNameID", Ty::NameId)];
    let value_at = at.saturating_add(8);
    match format {
        1..=3 => {
            if t.record(k, d, body, &head).is_none() {
                return;
            }
            let fields: &[(&str, Ty)] = match format {
                1 => &[("value", Ty::Fixed)],
                2 => &[("nominalValue", Ty::Fixed), ("rangeMinValue", Ty::Fixed), ("rangeMaxValue", Ty::Fixed)],
                _ => &[("value", Ty::Fixed), ("linkedValue", Ty::Fixed)],
            };
            t.record(k, d, value_at, fields);
        }
        4 => {
            let Some(start) = t.record(k, d, body, &[("axisCount", Ty::U16), ("flags", Ty::Hex16), ("valueNameID", Ty::NameId)]) else {
                return;
            };
            let n = count(d, body, Ty::U16);
            t.records(k, d, start, "axisValues", "AxisValue", n, &[("axisIndex", Ty::U16), ("value", Ty::Fixed)]);
        }
        _ => t.error_at(k, "value", at, format!("axis value format {format} is not known")),
    }
}

/// Packed point numbers from `at`: the points (empty for "all points") and the offset after them.
fn packed_points(d: &[u8], at: usize, end: usize) -> Option<(Vec<u32>, usize)> {
    let d = d.get(..end.min(d.len()))?;
    let mut pos = at;
    let first = *d.get(pos)?;
    pos += 1;
    let n = if first & 0x80 != 0 {
        let low = *d.get(pos)?;
        pos += 1;
        (usize::from(first & 0x7F) << 8) | usize::from(low)
    } else {
        usize::from(first)
    };
    let mut points = Vec::new();
    let mut last = 0u32;
    while points.len() < n {
        let control = *d.get(pos)?;
        pos += 1;
        let ty = if control & 0x80 != 0 { Ty::U16 } else { Ty::U8 };
        for _ in 0..=(control & 0x7F) {
            let v = peek(d, pos, ty)?;
            pos += ty.size();
            last = last.wrapping_add(v as u32);
            points.push(last);
            if points.len() >= n {
                break;
            }
        }
    }
    Some((points, pos))
}

/// Packed deltas filling `at..end`.
fn packed_deltas(d: &[u8], at: usize, end: usize) -> Option<Vec<i32>> {
    let d = d.get(..end)?;
    let mut pos = at;
    let mut out = Vec::new();
    while pos < d.len() {
        let control = *d.get(pos)?;
        pos += 1;
        let run = usize::from(control & 0x3F) + 1;
        if out.len() + run > MAX_PACKED {
            return None;
        }
        let ty = match control & 0xC0 {
            0x80 => None,
            0x40 => Some(Ty::I16),
            0xC0 => Some(Ty::I32),
            _ => Some(Ty::I8),
        };
        for _ in 0..run {
            match ty {
                None => out.push(0),
                Some(ty) => {
                    out.push(peek(d, pos, ty)? as i32);
                    pos += ty.size();
                }
            }
        }
    }
    Some(out)
}

fn points_text(points: &[u32]) -> String {
    if points.is_empty() { "all".into() } else { join(points.iter()) }
}

/// Where the tuple variations of one glyph, or of `cvt `, lie.
struct Tuples {
    /// The `tupleVariationCount` field; the tuple headers follow the offset field after it.
    header: usize,
    /// Where the serialized data starts.
    data: usize,
    /// Where it ends.
    end: usize,
    axes: usize,
    /// Deltas are x for every point then y for every point (`gvar`), not one list (`cvar`).
    xy: bool,
}

fn tuple_variations(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: Tuples) {
    let word = count(d, at.header, Ty::U16);
    let (shared_points, n) = (word & 0x8000 != 0, word & 0x0FFF);
    let mut data = at.data;
    if shared_points {
        match packed_points(d, data, at.end) {
            Some((points, next)) => {
                t.charge(points.len() / 16);
                k.extend(t.leaf_at("sharedPointNumbers", "packed points", data, points_text(&points)));
                data = next;
            }
            None => {
                t.charge(MAX_PACKED / 16);
                t.cut(k, "sharedPointNumbers", data);
                return;
            }
        }
    }
    let mut header = at.header.saturating_add(4);
    let tuple_size = at.axes.saturating_mul(2);
    t.array(k, "tupleVariations", header, n, |t, k, i| {
        let (Some(size), Some(index)) = (peek(d, header, Ty::U16), peek(d, header.saturating_add(2), Ty::U16)) else {
            t.cut(k, i.to_string(), header);
            return false;
        };
        let (size, index) = (size as usize, index as usize);
        let start = header;
        let mut next = header.saturating_add(4);
        let peak = (index & 0x8000 != 0).then(|| {
            let here = next;
            next = next.saturating_add(tuple_size);
            here
        });
        let region = (index & 0x4000 != 0).then(|| {
            let here = next;
            next = nth(next, 2, tuple_size);
            here
        });
        header = next;
        let body = data;
        data = data.saturating_add(size);
        let body_end = data.min(at.end);
        k.extend(t.group(i.to_string(), "TupleVariation", Some(start), |t, k| {
            let fields = [("variationDataSize", Ty::U16), ("tupleIndex", Ty::Hex16)];
            if t.record(k, d, start, &fields).is_none() {
                return;
            }
            if let Some(here) = peak {
                t.list(k, d, here, "peakTuple", Ty::F2Dot14, at.axes);
            }
            if let Some(here) = region {
                t.list(k, d, here, "intermediateStartTuple", Ty::F2Dot14, at.axes);
                t.list(k, d, here.saturating_add(tuple_size), "intermediateEndTuple", Ty::F2Dot14, at.axes);
            }
            if body.saturating_add(size) > at.end {
                t.cut(k, "deltas", body);
                return;
            }
            let mut deltas_at = body;
            if index & 0x2000 != 0 {
                let Some((points, next)) = packed_points(d, body, body_end) else {
                    t.charge(MAX_PACKED / 16);
                    t.cut(k, "privatePointNumbers", body);
                    return;
                };
                t.charge(points.len() / 16);
                k.extend(t.leaf_at("privatePointNumbers", "packed points", body, points_text(&points)));
                deltas_at = next;
            }
            let Some(deltas) = packed_deltas(d, deltas_at, body_end) else {
                t.charge(MAX_PACKED / 16);
                t.error_at(k, "deltas", deltas_at, "the packed deltas cannot be read");
                return;
            };
            t.charge(deltas.len() / 16);
            if at.xy {
                let half = deltas.len() / 2;
                k.extend(t.leaf_at("xDeltas", "packed deltas", deltas_at, join(deltas.iter().take(half))));
                k.extend(t.leaf_at("yDeltas", "packed deltas", deltas_at, join(deltas.iter().skip(half))));
            } else {
                k.extend(t.leaf_at("deltas", "packed deltas", deltas_at, join(deltas.iter())));
            }
        }));
        true
    });
}

pub(super) fn gvar(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    let header = [("majorVersion", Ty::U16), ("minorVersion", Ty::U16), ("axisCount", Ty::U16), ("sharedTupleCount", Ty::U16)];
    if t.record(k, d, 0, &header).is_none() {
        return;
    }
    let axes = count(d, 4, Ty::U16);
    let shared = count(d, 6, Ty::U16);
    if t.follow(k, d, 8, "sharedTuplesOffset", Ty::Offset32, 0, "sharedTuples", "array", |t, k, at| {
        for i in 0..shared {
            if t.truncated || !t.list(k, d, nth(at, i, axes.saturating_mul(2)), &i.to_string(), Ty::F2Dot14, axes) {
                break;
            }
        }
    })
    .is_none()
    {
        return;
    }
    if t.record(k, d, 12, &[("glyphCount", Ty::U16), ("flags", Ty::Hex16), ("glyphVariationDataArrayOffset", Ty::Offset32)]).is_none() {
        return;
    }
    let glyphs = count(d, 12, Ty::U16);
    let long = count(d, 14, Ty::U16) & 1 != 0;
    let base = count(d, 16, Ty::Offset32);
    let offset = |i: usize| {
        if long { peek(d, nth(20, i, 4), Ty::U32) } else { peek(d, nth(20, i, 2), Ty::U16).map(|v| v * 2) }
    };
    t.array(k, "glyphVariationData", 20, glyphs, |t, k, i| {
        let (Some(start), Some(end)) = (offset(i), offset(i.saturating_add(1))) else {
            t.cut(k, i.to_string(), 20);
            return false;
        };
        let label = t.glyph(i as u32);
        let (start, end) = (base.saturating_add(start as usize), base.saturating_add(end as usize));
        if end <= start {
            k.extend(t.leaf(label, "GlyphVariationData", "none"));
            return true;
        }
        if end > d.len() {
            t.error_at(k, label, start, "the variation data ends outside the table");
            return true;
        }
        t.sub(k, label, "GlyphVariationData", start, |t, k, at| {
            if t.record(k, d, at, &[("tupleVariationCount", Ty::Hex16), ("dataOffset", Ty::Offset16)]).is_none() {
                return;
            }
            let data = at.saturating_add(count(d, at.saturating_add(2), Ty::U16));
            tuple_variations(t, k, d, Tuples { header: at, data, end, axes, xy: true });
        });
        true
    });
}

pub(super) fn cvar(t: &mut Tree<'_>, k: &mut Kids, font: &SfntFont, d: &[u8]) {
    let header = [("majorVersion", Ty::U16), ("minorVersion", Ty::U16), ("tupleVariationCount", Ty::Hex16), ("dataOffset", Ty::Offset16)];
    if t.record(k, d, 0, &header).is_none() {
        return;
    }
    let Some(axes) = font.get(*b"fvar").and_then(|f| peek(f, 8, Ty::U16)) else {
        t.error_at(k, "tupleVariations", 8, "the font has no readable fvar, so the number of axes is not known");
        return;
    };
    let data = count(d, 6, Ty::U16);
    tuple_variations(t, k, d, Tuples { header: 4, data, end: d.len(), axes: axes as usize, xy: false });
}

/// `HVAR` (`vertical` false) or `VVAR`.
pub(super) fn metrics_variations(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], vertical: bool) {
    if t.record(k, d, 0, &[("majorVersion", Ty::U16), ("minorVersion", Ty::U16)]).is_none() {
        return;
    }
    let Some(mut at) = t.follow(k, d, 4, "itemVariationStoreOffset", Ty::Offset32, 0, "itemVariationStore", "ItemVariationStore", |t, k, at| {
        item_variation_store(t, k, d, at)
    }) else {
        return;
    };
    let maps: &[(&str, &str)] = if vertical {
        &[
            ("advanceHeightMappingOffset", "advanceHeightMapping"),
            ("tsbMappingOffset", "tsbMapping"),
            ("bsbMappingOffset", "bsbMapping"),
            ("vOrgMappingOffset", "vOrgMapping"),
        ]
    } else {
        &[("advanceWidthMappingOffset", "advanceWidthMapping"), ("lsbMappingOffset", "lsbMapping"), ("rsbMappingOffset", "rsbMapping")]
    };
    for (field, name) in maps {
        let Some(next) = t.follow(k, d, at, field, Ty::Offset32, 0, *name, "DeltaSetIndexMap", |t, k, at| index_map(t, k, d, at)) else { return };
        at = next;
    }
}

pub(super) fn mvar(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    let header =
        [("majorVersion", Ty::U16), ("minorVersion", Ty::U16), ("reserved", Ty::U16), ("valueRecordSize", Ty::U16), ("valueRecordCount", Ty::U16)];
    if t.record(k, d, 0, &header).is_none() {
        return;
    }
    if t.follow(k, d, 10, "itemVariationStoreOffset", Ty::Offset16, 0, "itemVariationStore", "ItemVariationStore", |t, k, at| {
        item_variation_store(t, k, d, at)
    })
    .is_none()
    {
        return;
    }
    let size = count(d, 6, Ty::U16);
    let records = count(d, 8, Ty::U16);
    if records > 0 && size < 8 {
        t.error_at(k, "valueRecords", 6, "valueRecordSize is less than 8");
        return;
    }
    t.array(k, "valueRecords", 12, records, |t, k, i| {
        let start = nth(12, i, size);
        if d.get(start..start.saturating_add(8)).is_none() {
            t.cut(k, i.to_string(), start);
            return false;
        }
        k.extend(t.group(i.to_string(), "ValueRecord", Some(start), |t, k| {
            t.record(k, d, start, &[("valueTag", Ty::Tag), ("deltaSetOuterIndex", Ty::U16), ("deltaSetInnerIndex", Ty::U16)]);
        }));
        true
    });
}
