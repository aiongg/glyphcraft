//! `COLR` (versions 0 and 1), `CPAL`, `SVG `, `sbix`, `CBLC` and `EBLC`.

use super::raw::{Ty, count, nth, peek};
use super::variations::{index_map, item_variation_store};
use super::{Kids, Tree, num_glyphs};
use crate::sfnt::SfntFont;

/// Deepest paint graph shown. A font may share paints or point them back at each other.
const MAX_PAINT_DEPTH: usize = 32;
/// Longest stretch of an SVG document shown, in bytes.
const MAX_SVG_TEXT: usize = 200;

pub(super) fn colr(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    let header = [("version", Ty::U16), ("numBaseGlyphRecords", Ty::U16)];
    if t.record(k, d, 0, &header).is_none() {
        return;
    }
    let version = count(d, 0, Ty::U16);
    let bases = count(d, 2, Ty::U16);
    let layers = count(d, 12, Ty::U16);
    if t.follow(k, d, 4, "baseGlyphRecordsOffset", Ty::Offset32, 0, "baseGlyphRecords", "array", |t, k, at| {
        for i in 0..bases {
            let start = nth(at, i, 6);
            if t.truncated || d.get(start..start.saturating_add(6)).is_none() {
                if !t.truncated {
                    t.cut(k, i.to_string(), start);
                }
                break;
            }
            k.extend(t.group(i.to_string(), "BaseGlyph", Some(start), |t, k| {
                t.record(k, d, start, &[("glyphID", Ty::Gid), ("firstLayerIndex", Ty::U16), ("numLayers", Ty::U16)]);
            }));
        }
    })
    .is_none()
    {
        return;
    }
    if t.follow(k, d, 8, "layerRecordsOffset", Ty::Offset32, 0, "layerRecords", "array", |t, k, at| {
        for i in 0..layers {
            let start = nth(at, i, 4);
            if t.truncated || d.get(start..start.saturating_add(4)).is_none() {
                if !t.truncated {
                    t.cut(k, i.to_string(), start);
                }
                break;
            }
            k.extend(t.group(i.to_string(), "Layer", Some(start), |t, k| {
                t.record(k, d, start, &[("glyphID", Ty::Gid), ("paletteIndex", Ty::U16)]);
            }));
        }
    })
    .is_none()
    {
        return;
    }
    if t.field(k, d, 12, "numLayerRecords", Ty::U16).is_none() || version < 1 {
        return;
    }
    // Where each layer's paint is, for `PaintColrLayers`.
    let layer_list = count(d, 18, Ty::Offset32);
    let paints = Paints { d, layer_list };
    if t.follow(k, d, 14, "baseGlyphListOffset", Ty::Offset32, 0, "baseGlyphList", "BaseGlyphList", |t, k, at| {
        let Some(n) = t.field(k, d, at, "numBaseGlyphPaintRecords", Ty::U32) else { return };
        let records = at.saturating_add(4);
        t.array(k, "baseGlyphPaintRecords", records, n as usize, |t, k, i| {
            let start = nth(records, i, 6);
            if d.get(start..start.saturating_add(6)).is_none() {
                t.cut(k, i.to_string(), start);
                return false;
            }
            k.extend(t.group(i.to_string(), "BaseGlyphPaintRecord", Some(start), |t, k| {
                if t.field(k, d, start, "glyphID", Ty::Gid).is_some() {
                    t.follow(k, d, start.saturating_add(2), "paintOffset", Ty::Offset32, at, "paint", "Paint", |t, k, p| paints.paint(t, k, p, 0));
                }
            }));
            true
        });
    })
    .is_none()
    {
        return;
    }
    if t.follow(k, d, 18, "layerListOffset", Ty::Offset32, 0, "layerList", "LayerList", |t, k, at| {
        let Some(n) = t.field(k, d, at, "numLayers", Ty::U32) else { return };
        let offsets = at.saturating_add(4);
        t.array(k, "paints", offsets, n as usize, |t, k, i| {
            let field = nth(offsets, i, 4);
            let Some(offset) = peek(d, field, Ty::Offset32) else {
                t.cut(k, i.to_string(), field);
                return false;
            };
            t.sub(k, i.to_string(), "Paint", at.saturating_add(offset as usize), |t, k, p| paints.paint(t, k, p, 0));
            true
        });
    })
    .is_none()
    {
        return;
    }
    if t.follow(k, d, 22, "clipListOffset", Ty::Offset32, 0, "clipList", "ClipList", |t, k, at| clip_list(t, k, d, at)).is_none() {
        return;
    }
    if t.follow(k, d, 26, "varIndexMapOffset", Ty::Offset32, 0, "varIndexMap", "DeltaSetIndexMap", |t, k, at| index_map(t, k, d, at)).is_none() {
        return;
    }
    t.follow(k, d, 30, "itemVariationStoreOffset", Ty::Offset32, 0, "itemVariationStore", "ItemVariationStore", |t, k, at| {
        item_variation_store(t, k, d, at)
    });
}

fn clip_list(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize) {
    let Some(clips) = t.record(k, d, at, &[("format", Ty::U8), ("numClips", Ty::U32)]) else { return };
    let n = count(d, at.saturating_add(1), Ty::U32);
    t.array(k, "clips", clips, n, |t, k, i| {
        let start = nth(clips, i, 7);
        if d.get(start..start.saturating_add(7)).is_none() {
            t.cut(k, i.to_string(), start);
            return false;
        }
        k.extend(t.group(i.to_string(), "Clip", Some(start), |t, k| {
            if t.record(k, d, start, &[("startGlyphID", Ty::Gid), ("endGlyphID", Ty::Gid)]).is_none() {
                return;
            }
            t.follow(k, d, start.saturating_add(4), "clipBoxOffset", Ty::Offset24, at, "clipBox", "ClipBox", |t, k, b| {
                let fields = [("format", Ty::U8), ("xMin", Ty::FWord), ("yMin", Ty::FWord), ("xMax", Ty::FWord), ("yMax", Ty::FWord)];
                if let Some(next) = t.record(k, d, b, &fields)
                    && count(d, b, Ty::U8) == 2
                {
                    t.field(k, d, next, "varIndexBase", Ty::U32);
                }
            });
        }));
        true
    });
}

#[derive(Clone, Copy)]
struct Paints<'a> {
    d: &'a [u8],
    layer_list: usize,
}

impl Paints<'_> {
    /// One paint table at `at` and the paints below it, `depth` paints down.
    fn paint(self, t: &mut Tree<'_>, k: &mut Kids, at: usize, depth: usize) {
        use Ty::{F2Dot14 as F2, FWord as FW, U16, UfWord as UFW};
        let d = self.d;
        let Some(format) = t.field(k, d, at, "format", Ty::U8) else { return };
        let body = at.saturating_add(1);
        match format {
            1 => {
                let Some(_) = t.record(k, d, body, &[("numLayers", Ty::U8), ("firstLayerIndex", Ty::U32)]) else { return };
                let n = count(d, body, Ty::U8);
                let first = count(d, body.saturating_add(1), Ty::U32);
                let list = self.layer_list;
                if list == 0 {
                    return;
                }
                t.array(k, "layers", list, n, |t, k, i| {
                    let index = first.saturating_add(i);
                    let field = nth(list.saturating_add(4), index, 4);
                    let Some(offset) = peek(d, field, Ty::Offset32) else {
                        t.cut(k, i.to_string(), field);
                        return false;
                    };
                    self.child(t, k, &i.to_string(), list.saturating_add(offset as usize), depth);
                    true
                });
            }
            2 | 3 => {
                if let Some(next) = t.record(k, d, body, &[("paletteIndex", U16), ("alpha", F2)])
                    && format == 3
                {
                    t.field(k, d, next, "varIndexBase", Ty::U32);
                }
            }
            4..=9 => {
                let variable = format % 2 == 1;
                if t.follow(k, d, body, "colorLineOffset", Ty::Offset24, at, "colorLine", "ColorLine", |t, k, line| {
                    color_line(t, k, d, line, variable)
                })
                .is_none()
                {
                    return;
                }
                let fields: &[(&str, Ty)] = match format {
                    4 | 5 => &[("x0", FW), ("y0", FW), ("x1", FW), ("y1", FW), ("x2", FW), ("y2", FW)],
                    6 | 7 => &[("x0", FW), ("y0", FW), ("radius0", UFW), ("x1", FW), ("y1", FW), ("radius1", UFW)],
                    _ => &[("centerX", FW), ("centerY", FW), ("startAngle", F2), ("endAngle", F2)],
                };
                if let Some(next) = t.record(k, d, body.saturating_add(3), fields)
                    && variable
                {
                    t.field(k, d, next, "varIndexBase", Ty::U32);
                }
            }
            10 => {
                if self.link(t, k, body, "paintOffset", "paint", at, depth) {
                    t.field(k, d, body.saturating_add(3), "glyphID", Ty::Gid);
                }
            }
            11 => {
                t.field(k, d, body, "glyphID", Ty::Gid);
            }
            12 | 13 => {
                if !self.link(t, k, body, "paintOffset", "paint", at, depth) {
                    return;
                }
                t.follow(k, d, body.saturating_add(3), "transformOffset", Ty::Offset24, at, "transform", "Affine2x3", |t, k, m| {
                    let fields = [("xx", Ty::Fixed), ("yx", Ty::Fixed), ("xy", Ty::Fixed), ("yy", Ty::Fixed), ("dx", Ty::Fixed), ("dy", Ty::Fixed)];
                    if let Some(next) = t.record(k, d, m, &fields)
                        && format == 13
                    {
                        t.field(k, d, next, "varIndexBase", Ty::U32);
                    }
                });
            }
            14..=31 => {
                if !self.link(t, k, body, "paintOffset", "paint", at, depth) {
                    return;
                }
                let fields: &[(&str, Ty)] = match format {
                    14 | 15 => &[("dx", FW), ("dy", FW)],
                    16 | 17 => &[("scaleX", F2), ("scaleY", F2)],
                    18 | 19 => &[("scaleX", F2), ("scaleY", F2), ("centerX", FW), ("centerY", FW)],
                    20 | 21 => &[("scale", F2)],
                    22 | 23 => &[("scale", F2), ("centerX", FW), ("centerY", FW)],
                    24 | 25 => &[("angle", F2)],
                    26 | 27 => &[("angle", F2), ("centerX", FW), ("centerY", FW)],
                    28 | 29 => &[("xSkewAngle", F2), ("ySkewAngle", F2)],
                    _ => &[("xSkewAngle", F2), ("ySkewAngle", F2), ("centerX", FW), ("centerY", FW)],
                };
                if let Some(next) = t.record(k, d, body.saturating_add(3), fields)
                    && format % 2 == 1
                {
                    t.field(k, d, next, "varIndexBase", Ty::U32);
                }
            }
            32 => {
                if !self.link(t, k, body, "sourcePaintOffset", "sourcePaint", at, depth) {
                    return;
                }
                if t.field(k, d, body.saturating_add(3), "compositeMode", Ty::U8).is_some() {
                    self.link(t, k, body.saturating_add(4), "backdropPaintOffset", "backdropPaint", at, depth);
                }
            }
            _ => t.error_at(k, "paint", at, format!("paint format {format} is not known")),
        }
    }

    /// A paint below the current one, unless that is too deep.
    fn child(self, t: &mut Tree<'_>, k: &mut Kids, name: &str, at: usize, depth: usize) {
        if depth >= MAX_PAINT_DEPTH {
            t.error_at(k, name, at, format!("paints nest more than {MAX_PAINT_DEPTH} deep"));
            return;
        }
        t.sub(k, name, "Paint", at, |t, k, p| self.paint(t, k, p, depth + 1));
    }

    /// The `Offset24` field at `field` and the paint it names; false when the field is cut.
    #[allow(clippy::too_many_arguments)]
    fn link(self, t: &mut Tree<'_>, k: &mut Kids, field: usize, offset_name: &str, name: &str, at: usize, depth: usize) -> bool {
        let Some(offset) = t.field(k, self.d, field, offset_name, Ty::Offset24) else { return false };
        if offset != 0 {
            self.child(t, k, name, at.saturating_add(offset as usize), depth);
        }
        true
    }
}

fn color_line(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize, variable: bool) {
    let Some(stops) = t.record(k, d, at, &[("extend", Ty::U8), ("numStops", Ty::U16)]) else { return };
    let n = count(d, at.saturating_add(1), Ty::U16);
    let fields: &[(&str, Ty)] = if variable {
        &[("stopOffset", Ty::F2Dot14), ("paletteIndex", Ty::U16), ("alpha", Ty::F2Dot14), ("varIndexBase", Ty::U32)]
    } else {
        &[("stopOffset", Ty::F2Dot14), ("paletteIndex", Ty::U16), ("alpha", Ty::F2Dot14)]
    };
    t.records(k, d, stops, "colorStops", "ColorStop", n, fields);
}

pub(super) fn cpal(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    let header = [("version", Ty::U16), ("numPaletteEntries", Ty::U16), ("numPalettes", Ty::U16), ("numColorRecords", Ty::U16)];
    if t.record(k, d, 0, &header).is_none() || t.field(k, d, 8, "colorRecordsArrayOffset", Ty::Offset32).is_none() {
        return;
    }
    let version = count(d, 0, Ty::U16);
    let entries = count(d, 2, Ty::U16);
    let palettes = count(d, 4, Ty::U16);
    let colors = count(d, 8, Ty::Offset32);
    if !t.list(k, d, 12, "colorRecordIndices", Ty::U16, palettes) {
        return;
    }
    t.array(k, "palettes", colors, palettes, |t, k, i| {
        let first = count(d, nth(12, i, 2), Ty::U16);
        let start = nth(colors, first, 4);
        if d.get(start..nth(start, entries, 4)).is_none() {
            t.cut(k, i.to_string(), start);
            return true;
        }
        t.array(k, &i.to_string(), start, entries, |t, k, j| {
            let at = nth(start, j, 4);
            let Some(&[b, g, r, a]) = d.get(at..at.saturating_add(4)) else { return false };
            k.extend(t.leaf_at(j.to_string(), "ColorRecord", at, format!("#{r:02X}{g:02X}{b:02X}{a:02X}")));
            true
        });
        true
    });
    if version < 1 {
        return;
    }
    let mut at = nth(12, palettes, 2);
    for (field, name, ty, n) in [
        ("paletteTypesArrayOffset", "paletteTypes", Ty::Hex32, palettes),
        ("paletteLabelsArrayOffset", "paletteLabels", Ty::NameId, palettes),
        ("paletteEntryLabelsArrayOffset", "paletteEntryLabels", Ty::NameId, entries),
    ] {
        let Some(offset) = t.field(k, d, at, field, Ty::Offset32) else { return };
        if offset != 0 {
            t.list(k, d, offset as usize, name, ty, n);
        }
        at = at.saturating_add(4);
    }
}

pub(super) fn svg(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    if t.field(k, d, 0, "version", Ty::U16).is_none() {
        return;
    }
    if t.follow(k, d, 2, "svgDocumentListOffset", Ty::Offset32, 0, "svgDocumentList", "SVGDocumentList", |t, k, list| {
        let Some(n) = t.field(k, d, list, "numEntries", Ty::U16) else { return };
        let records = list.saturating_add(2);
        t.array(k, "documentRecords", records, n as usize, |t, k, i| {
            let start = nth(records, i, 12);
            if d.get(start..start.saturating_add(12)).is_none() {
                t.cut(k, i.to_string(), start);
                return false;
            }
            k.extend(t.group(i.to_string(), "SVGDocumentRecord", Some(start), |t, k| {
                let fields = [("startGlyphID", Ty::Gid), ("endGlyphID", Ty::Gid), ("svgDocOffset", Ty::Offset32), ("svgDocLength", Ty::U32)];
                if t.record(k, d, start, &fields).is_none() {
                    return;
                }
                let at = list.saturating_add(count(d, start.saturating_add(4), Ty::U32));
                let length = count(d, start.saturating_add(8), Ty::U32);
                let Some(document) = d.get(at..at.saturating_add(length)) else {
                    t.error_at(k, "document", at, "the document ends outside the table");
                    return;
                };
                let text = if document.starts_with(&[0x1F, 0x8B]) {
                    format!("gzip, {length} bytes")
                } else {
                    let shown = document.get(..MAX_SVG_TEXT).unwrap_or(document);
                    let more = if length > shown.len() { "…" } else { "" };
                    format!("{}{more}", String::from_utf8_lossy(shown))
                };
                k.extend(t.leaf_at("document", "SVG", at, text));
            }));
            true
        });
    })
    .is_none()
    {
        return;
    }
    t.field(k, d, 6, "reserved", Ty::U32);
}

pub(super) fn sbix(t: &mut Tree<'_>, k: &mut Kids, font: &SfntFont, d: &[u8]) {
    if t.record(k, d, 0, &[("version", Ty::U16), ("flags", Ty::Hex16), ("numStrikes", Ty::U32)]).is_none() {
        return;
    }
    let strikes = count(d, 4, Ty::U32);
    let Some(glyphs) = num_glyphs(font) else {
        t.error_at(k, "strikes", 8, "the font has no readable maxp, so the number of glyphs is not known");
        return;
    };
    t.array(k, "strikes", 8, strikes, |t, k, i| {
        let field = nth(8, i, 4);
        let Some(offset) = peek(d, field, Ty::Offset32) else {
            t.cut(k, i.to_string(), field);
            return false;
        };
        t.sub(k, i.to_string(), "Strike", offset as usize, |t, k, at| {
            if t.record(k, d, at, &[("ppem", Ty::U16), ("ppi", Ty::U16)]).is_none() {
                return;
            }
            let offsets = at.saturating_add(4);
            t.array(k, "glyphData", offsets, usize::from(glyphs), |t, k, gid| {
                let (Some(start), Some(end)) = (peek(d, nth(offsets, gid, 4), Ty::U32), peek(d, nth(offsets, gid.saturating_add(1), 4), Ty::U32))
                else {
                    t.cut(k, gid.to_string(), nth(offsets, gid, 4));
                    return false;
                };
                if end <= start {
                    return true;
                }
                let label = t.glyph(gid as u32);
                let (start, end) = (at.saturating_add(start as usize), at.saturating_add(end as usize));
                if end > d.len() || end - start < 8 {
                    t.error_at(k, label, start, "the glyph data is cut short");
                    return true;
                }
                t.sub(k, label, "GlyphData", start, |t, k, g| {
                    let fields = [("originOffsetX", Ty::I16), ("originOffsetY", Ty::I16), ("graphicType", Ty::Tag)];
                    if t.record(k, d, g, &fields).is_some() {
                        k.extend(t.leaf_at("data", "bytes", g.saturating_add(8), format!("{} bytes", end - start - 8)));
                    }
                });
                true
            });
        });
        true
    });
}

/// `CBLC` and `EBLC`, which share a layout.
pub(super) fn bitmap_location(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    if t.record(k, d, 0, &[("majorVersion", Ty::U16), ("minorVersion", Ty::U16), ("numSizes", Ty::U32)]).is_none() {
        return;
    }
    let sizes = count(d, 4, Ty::U32);
    t.array(k, "bitmapSizes", 8, sizes, |t, k, i| {
        let start = nth(8, i, 48);
        if d.get(start..start.saturating_add(48)).is_none() {
            t.cut(k, i.to_string(), start);
            return false;
        }
        k.extend(t.group(i.to_string(), "BitmapSize", Some(start), |t, k| bitmap_size(t, k, d, start)));
        true
    });
}

fn bitmap_size(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize) {
    let head = [("indexSubTableArrayOffset", Ty::Offset32), ("indexTablesSize", Ty::U32), ("numberOfIndexSubTables", Ty::U32), ("colorRef", Ty::U32)];
    if t.record(k, d, at, &head).is_none() {
        return;
    }
    for (name, start) in [("hori", at.saturating_add(16)), ("vert", at.saturating_add(28))] {
        k.extend(t.group(name, "SbitLineMetrics", Some(start), |t, k| {
            t.record(
                k,
                d,
                start,
                &[
                    ("ascender", Ty::I8),
                    ("descender", Ty::I8),
                    ("widthMax", Ty::U8),
                    ("caretSlopeNumerator", Ty::I8),
                    ("caretSlopeDenominator", Ty::I8),
                    ("caretOffset", Ty::I8),
                    ("minOriginSB", Ty::I8),
                    ("minAdvanceSB", Ty::I8),
                    ("maxBeforeBL", Ty::I8),
                    ("minAfterBL", Ty::I8),
                    ("pad1", Ty::I8),
                    ("pad2", Ty::I8),
                ],
            );
        }));
    }
    let tail =
        [("startGlyphIndex", Ty::Gid), ("endGlyphIndex", Ty::Gid), ("ppemX", Ty::U8), ("ppemY", Ty::U8), ("bitDepth", Ty::U8), ("flags", Ty::I8)];
    if t.record(k, d, at.saturating_add(40), &tail).is_none() {
        return;
    }
    let array = count(d, at, Ty::Offset32);
    let subtables = count(d, at.saturating_add(8), Ty::U32);
    t.array(k, "indexSubTables", array, subtables, |t, k, i| {
        let start = nth(array, i, 8);
        if d.get(start..start.saturating_add(8)).is_none() {
            t.cut(k, i.to_string(), start);
            return false;
        }
        k.extend(t.group(i.to_string(), "IndexSubTableRecord", Some(start), |t, k| {
            let fields = [("firstGlyphIndex", Ty::Gid), ("lastGlyphIndex", Ty::Gid)];
            if t.record(k, d, start, &fields).is_none() {
                return;
            }
            let first = count(d, start, Ty::U16);
            let last = count(d, start.saturating_add(2), Ty::U16);
            t.follow(
                k,
                d,
                start.saturating_add(4),
                "additionalOffsetToIndexSubtable",
                Ty::Offset32,
                array,
                "subtable",
                "IndexSubTable",
                |t, k, s| index_subtable(t, k, d, s, (last + 1).saturating_sub(first)),
            );
        }));
        true
    });
}

fn big_metrics(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize) {
    k.extend(t.group("bigMetrics", "BigGlyphMetrics", Some(at), |t, k| {
        t.record(
            k,
            d,
            at,
            &[
                ("height", Ty::U8),
                ("width", Ty::U8),
                ("horiBearingX", Ty::I8),
                ("horiBearingY", Ty::I8),
                ("horiAdvance", Ty::U8),
                ("vertBearingX", Ty::I8),
                ("vertBearingY", Ty::I8),
                ("vertAdvance", Ty::U8),
            ],
        );
    }));
}

fn index_subtable(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize, glyphs: usize) {
    let header = [("indexFormat", Ty::U16), ("imageFormat", Ty::U16), ("imageDataOffset", Ty::Offset32)];
    let Some(body) = t.record(k, d, at, &header) else { return };
    match count(d, at, Ty::U16) {
        1 => {
            t.list(k, d, body, "sbitOffsets", Ty::Offset32, glyphs.saturating_add(1));
        }
        2 => {
            if t.field(k, d, body, "imageSize", Ty::U32).is_some() {
                big_metrics(t, k, d, body.saturating_add(4));
            }
        }
        3 => {
            t.list(k, d, body, "sbitOffsets", Ty::Offset16, glyphs.saturating_add(1));
        }
        4 => {
            let Some(n) = t.field(k, d, body, "numGlyphs", Ty::U32) else { return };
            let pairs = (n as usize).saturating_add(1);
            t.records(k, d, body.saturating_add(4), "glyphArray", "GlyphIdOffsetPair", pairs, &[("glyphID", Ty::Gid), ("sbitOffset", Ty::Offset16)]);
        }
        5 => {
            if t.field(k, d, body, "imageSize", Ty::U32).is_none() {
                return;
            }
            big_metrics(t, k, d, body.saturating_add(4));
            let Some(n) = t.field(k, d, body.saturating_add(12), "numGlyphs", Ty::U32) else { return };
            t.list(k, d, body.saturating_add(16), "glyphIdArray", Ty::Gid, n as usize);
        }
        other => t.error_at(k, "offsets", at, format!("index format {other} is not known")),
    }
}
