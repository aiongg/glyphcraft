//! `vhea`, `vmtx`, `VORG`, `hdmx`, `LTSH`, `VDMX`, `kern`, `meta`, `cvt `, `fpgm` and `prep`.

use super::raw::{Ty, count, nth, peek};
use super::{Kids, Tree, num_glyphs};
use crate::sfnt::SfntFont;

/// Longest stretch of a `meta` value shown, in bytes.
const MAX_META_TEXT: usize = 200;

pub(super) fn vhea(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    t.record(
        k,
        d,
        0,
        &[
            ("version", Ty::Version),
            ("vertTypoAscender", Ty::FWord),
            ("vertTypoDescender", Ty::FWord),
            ("vertTypoLineGap", Ty::FWord),
            ("advanceHeightMax", Ty::UfWord),
            ("minTopSideBearing", Ty::FWord),
            ("minBottomSideBearing", Ty::FWord),
            ("yMaxExtent", Ty::FWord),
            ("caretSlopeRise", Ty::I16),
            ("caretSlopeRun", Ty::I16),
            ("caretOffset", Ty::I16),
            ("reserved1", Ty::I16),
            ("reserved2", Ty::I16),
            ("reserved3", Ty::I16),
            ("reserved4", Ty::I16),
            ("metricDataFormat", Ty::I16),
            ("numOfLongVerMetrics", Ty::U16),
        ],
    );
}

pub(super) fn vmtx(t: &mut Tree<'_>, k: &mut Kids, font: &SfntFont, d: &[u8]) {
    let Some(long) = font.get(*b"vhea").and_then(|h| peek(h, 34, Ty::U16)) else {
        t.error_at(k, "vMetrics", 0, "the font has no readable vhea, so the number of metrics is not known");
        return;
    };
    let long = long as usize;
    t.array(k, "vMetrics", 0, long, |t, k, i| {
        let at = nth(0, i, 4);
        let (Some(advance), Some(tsb)) = (peek(d, at, Ty::UfWord), peek(d, at.saturating_add(2), Ty::FWord)) else {
            t.cut(k, i.to_string(), at);
            return false;
        };
        let label = t.glyph(i as u32);
        k.extend(t.leaf_at(label, "longVerMetric", at, format!("advanceHeight {advance}, tsb {tsb}")));
        true
    });
    let glyphs = usize::from(num_glyphs(font).unwrap_or(0));
    if glyphs <= long {
        return;
    }
    let start = nth(0, long, 4);
    t.array(k, "topSideBearings", start, glyphs - long, |t, k, i| {
        let at = nth(start, i, 2);
        let Some(tsb) = peek(d, at, Ty::FWord) else {
            t.cut(k, i.to_string(), at);
            return false;
        };
        let label = t.glyph(u32::try_from(i.saturating_add(long)).unwrap_or(u32::MAX));
        k.extend(t.leaf_at(label, "FWORD", at, tsb));
        true
    });
}

pub(super) fn vorg(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    let header = [("majorVersion", Ty::U16), ("minorVersion", Ty::U16), ("defaultVertOriginY", Ty::FWord), ("numVertOriginYMetrics", Ty::U16)];
    if t.record(k, d, 0, &header).is_none() {
        return;
    }
    t.records(k, d, 8, "vertOriginYMetrics", "VertOriginYMetrics", count(d, 6, Ty::U16), &[("glyphIndex", Ty::Gid), ("vertOriginY", Ty::FWord)]);
}

pub(super) fn hdmx(t: &mut Tree<'_>, k: &mut Kids, font: &SfntFont, d: &[u8]) {
    if t.record(k, d, 0, &[("version", Ty::U16), ("numRecords", Ty::I16), ("sizeDeviceRecord", Ty::U32)]).is_none() {
        return;
    }
    let records = count(d, 2, Ty::U16);
    let size = count(d, 4, Ty::U32);
    let Some(glyphs) = num_glyphs(font).map(usize::from) else {
        t.error_at(k, "records", 8, "the font has no readable maxp, so the number of glyphs is not known");
        return;
    };
    if records > 0 && size < glyphs.saturating_add(2) {
        t.error_at(k, "records", 4, "sizeDeviceRecord is too small for the font's glyphs");
        return;
    }
    t.array(k, "records", 8, records, |t, k, i| {
        let start = nth(8, i, size);
        if d.get(start..nth(start, 1, glyphs.saturating_add(2))).is_none() {
            t.cut(k, i.to_string(), start);
            return false;
        }
        k.extend(t.group(i.to_string(), "DeviceRecord", Some(start), |t, k| {
            if t.record(k, d, start, &[("pixelSize", Ty::U8), ("maxWidth", Ty::U8)]).is_some() {
                t.list(k, d, start.saturating_add(2), "widths", Ty::U8, glyphs);
            }
        }));
        true
    });
}

pub(super) fn ltsh(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    if t.record(k, d, 0, &[("version", Ty::U16), ("numGlyphs", Ty::U16)]).is_some() {
        t.list(k, d, 4, "yPels", Ty::U8, count(d, 2, Ty::U16));
    }
}

pub(super) fn vdmx(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    if t.record(k, d, 0, &[("version", Ty::U16), ("numRecs", Ty::U16), ("numRatios", Ty::U16)]).is_none() {
        return;
    }
    let ratios = count(d, 4, Ty::U16);
    let fields = [("bCharSet", Ty::U8), ("xRatio", Ty::U8), ("yStartRatio", Ty::U8), ("yEndRatio", Ty::U8)];
    t.records(k, d, 6, "ratRange", "RatioRange", ratios, &fields);
    let offsets = nth(6, ratios, 4);
    t.array(k, "groups", offsets, ratios, |t, k, i| {
        let field = nth(offsets, i, 2);
        let Some(offset) = peek(d, field, Ty::Offset16) else {
            t.cut(k, i.to_string(), field);
            return false;
        };
        t.sub(k, i.to_string(), "VDMXGroup", offset as usize, |t, k, at| {
            if t.record(k, d, at, &[("recs", Ty::U16), ("startsz", Ty::U8), ("endsz", Ty::U8)]).is_some() {
                let fields = [("yPelHeight", Ty::U16), ("yMax", Ty::I16), ("yMin", Ty::I16)];
                t.records(k, d, at.saturating_add(4), "entry", "vTable", count(d, at, Ty::U16), &fields);
            }
        });
        true
    });
}

/// The pairs of a format 0 subtable whose binary search header starts at `at`.
fn kern_pairs(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize) {
    let header = [("nPairs", Ty::U16), ("searchRange", Ty::U16), ("entrySelector", Ty::U16), ("rangeShift", Ty::U16)];
    let Some(pairs) = t.record(k, d, at, &header) else { return };
    let n = count(d, at, Ty::U16);
    t.array(k, "kernPairs", pairs, n, |t, k, i| {
        let start = nth(pairs, i, 6);
        let (Some(left), Some(right), Some(value)) =
            (peek(d, start, Ty::U16), peek(d, start.saturating_add(2), Ty::U16), peek(d, start.saturating_add(4), Ty::FWord))
        else {
            t.cut(k, i.to_string(), start);
            return false;
        };
        let text = format!("{} {} {value}", t.glyph(left as u32), t.glyph(right as u32));
        k.extend(t.leaf_at(i.to_string(), "KernPair", start, text));
        true
    });
}

pub(super) fn kern(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    let apple = peek(d, 0, Ty::U16) == Some(1);
    let (version_type, count_type) = if apple { (Ty::Fixed, Ty::U32) } else { (Ty::U16, Ty::U16) };
    let Some(first) = t.record(k, d, 0, &[("version", version_type), ("nTables", count_type)]) else { return };
    let n = count(d, version_type.size(), count_type);
    let mut at = first;
    t.array(k, "subtables", first, n, |t, k, i| {
        let start = at;
        let (length_at, length_type, header, format_shift) = if apple { (start, Ty::U32, 8, 0) } else { (start.saturating_add(2), Ty::U16, 6, 8) };
        let (Some(length), Some(coverage)) = (peek(d, length_at, length_type), peek(d, start.saturating_add(4), Ty::U16)) else {
            t.cut(k, i.to_string(), start);
            return false;
        };
        let format = (coverage >> format_shift) & 0xFF;
        k.extend(t.group(i.to_string(), "KernSubtable", Some(start), |t, k| {
            let fields: &[(&str, Ty)] = if apple {
                &[("length", Ty::U32), ("coverage", Ty::Hex16), ("tupleIndex", Ty::U16)]
            } else {
                &[("version", Ty::U16), ("length", Ty::U16), ("coverage", Ty::Hex16)]
            };
            let Some(body) = t.record(k, d, start, fields) else { return };
            match format {
                0 => kern_pairs(t, k, d, body),
                2 => {
                    t.record(
                        k,
                        d,
                        body,
                        &[("rowWidth", Ty::U16), ("leftClassTable", Ty::Offset16), ("rightClassTable", Ty::Offset16), ("kerningArray", Ty::Offset16)],
                    );
                }
                _ => k.extend(t.leaf("data", "note", format!("format {format} is not expanded"))),
            }
        }));
        // The 16-bit length of 10,921 pairs or more wraps around: the pair count gives the size.
        let pairs = if !apple && format == 0 { count(d, start.saturating_add(6), Ty::U16).saturating_mul(6).saturating_add(14) } else { 0 };
        let length = (length as usize).max(pairs);
        at = start.saturating_add(length);
        length >= header
    });
}

pub(super) fn meta(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    if t.record(k, d, 0, &[("version", Ty::U32), ("flags", Ty::Hex32), ("reserved", Ty::U32), ("dataMapsCount", Ty::U32)]).is_none() {
        return;
    }
    let maps = count(d, 12, Ty::U32);
    t.array(k, "dataMaps", 16, maps, |t, k, i| {
        let start = nth(16, i, 12);
        if d.get(start..start.saturating_add(12)).is_none() {
            t.cut(k, i.to_string(), start);
            return false;
        }
        k.extend(t.group(i.to_string(), "DataMap", Some(start), |t, k| {
            if t.record(k, d, start, &[("tag", Ty::Tag), ("dataOffset", Ty::Offset32), ("dataLength", Ty::U32)]).is_none() {
                return;
            }
            let at = count(d, start.saturating_add(4), Ty::U32);
            let length = count(d, start.saturating_add(8), Ty::U32);
            let Some(value) = d.get(at..at.saturating_add(length)) else {
                t.error_at(k, "data", at, "the value ends outside the table");
                return;
            };
            let shown = value.get(..MAX_META_TEXT).unwrap_or(value);
            let text = match std::str::from_utf8(shown) {
                Ok(text) if length <= MAX_META_TEXT => text.to_string(),
                _ => format!("{length} bytes"),
            };
            k.extend(t.leaf_at("data", "string", at, text));
        }));
        true
    });
}

pub(super) fn cvt(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    t.array(k, "values", 0, d.len() / 2, |t, k, i| t.field(k, d, nth(0, i, 2), &i.to_string(), Ty::FWord).is_some());
    if !d.len().is_multiple_of(2) {
        t.cut(k, "value", d.len() - 1);
    }
}

/// `fpgm` or `prep`: one instruction per node, at its offset.
pub(super) fn program(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    let instructions = match glyphcraft_ttasm::decode(d) {
        Ok(instructions) => instructions,
        Err(e) => {
            t.error_at(k, "instructions", 0, e);
            return;
        }
    };
    t.array(k, "instructions", 0, instructions.len(), |t, k, i| {
        let Some(instruction) = instructions.get(i) else { return false };
        let at = instruction.offset;
        let bytes = d.get(at..at.saturating_add(instruction.len())).unwrap_or_default();
        match glyphcraft_ttasm::disassemble(bytes) {
            Ok(text) => k.extend(t.leaf_at(i.to_string(), "instruction", at, text.trim())),
            Err(e) => t.error_at(k, i.to_string(), at, e),
        }
        true
    });
}
