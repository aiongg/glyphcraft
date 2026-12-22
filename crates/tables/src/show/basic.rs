//! `head`, `OS/2`, `post`, `name`, `cmap`, `hmtx`, `loca`, `glyf`, `GDEF` and `fvar`, read with
//! read-fonts' typed tables.

use read_fonts::tables::cmap::{Cmap, CmapIterLimits, CmapSubtable};
use read_fonts::tables::fvar::Fvar;
use read_fonts::tables::gdef::Gdef;
use read_fonts::tables::glyf::{Anchor, Glyph};
use read_fonts::tables::head::Head;
use read_fonts::tables::hhea::Hhea;
use read_fonts::tables::hmtx::Hmtx;
use read_fonts::tables::loca::Loca;
use read_fonts::tables::name::Name;
use read_fonts::tables::os2::Os2;
use read_fonts::tables::post::Post;
use read_fonts::{FontData, FontRead, ReadError};

use super::raw::{Ty, peek};
use super::variations::item_variation_store;
use super::{Decoded, Field, Kids, Tree, camel, hex16, hex32, join, num_glyphs, post_glyph_names};
use crate::sfnt::SfntFont;

pub(super) fn head(t: &mut Tree<'_>, k: &mut Kids, fd: FontData<'_>) -> Decoded {
    let h = Head::read(fd)?;
    fields!(t, k, h, [version, font_revision]);
    k.extend(t.leaf("checksumAdjustment", "uint32", hex32(h.checksum_adjustment())));
    k.extend(t.leaf("magicNumber", "uint32", hex32(h.magic_number())));
    k.extend(t.leaf("flags", "uint16", hex16(h.flags().bits())));
    fields!(t, k, h, [units_per_em, created, modified, x_min, y_min, x_max, y_max]);
    k.extend(t.leaf("macStyle", "uint16", hex16(h.mac_style().bits())));
    fields!(t, k, h, [lowest_rec_ppem, font_direction_hint, index_to_loc_format, glyph_data_format]);
    Ok(())
}

pub(super) fn os2(t: &mut Tree<'_>, k: &mut Kids, fd: FontData<'_>) -> Decoded {
    let o = Os2::read(fd)?;
    fields!(t, k, o, [version, x_avg_char_width, us_weight_class, us_width_class]);
    k.extend(t.leaf("fsType", "uint16", hex16(o.fs_type())));
    fields!(
        t,
        k,
        o,
        [
            y_subscript_x_size,
            y_subscript_y_size,
            y_subscript_x_offset,
            y_subscript_y_offset,
            y_superscript_x_size,
            y_superscript_y_size,
            y_superscript_x_offset,
            y_superscript_y_offset,
            y_strikeout_size,
            y_strikeout_position,
            s_family_class
        ]
    );
    k.extend(t.leaf("panose", "uint8[10]", join(o.panose_10().iter())));
    for (name, v) in [
        ("ulUnicodeRange1", o.ul_unicode_range_1()),
        ("ulUnicodeRange2", o.ul_unicode_range_2()),
        ("ulUnicodeRange3", o.ul_unicode_range_3()),
        ("ulUnicodeRange4", o.ul_unicode_range_4()),
    ] {
        k.extend(t.leaf(name, "uint32", hex32(v)));
    }
    k.extend(t.leaf("achVendID", "Tag", o.ach_vend_id()));
    k.extend(t.leaf("fsSelection", "uint16", hex16(o.fs_selection().bits())));
    fields!(t, k, o, [us_first_char_index, us_last_char_index, s_typo_ascender, s_typo_descender, s_typo_line_gap, us_win_ascent, us_win_descent]);
    for (name, v) in [("ulCodePageRange1", o.ul_code_page_range_1()), ("ulCodePageRange2", o.ul_code_page_range_2())] {
        if let Some(v) = v {
            k.extend(t.leaf(name, "uint32", hex32(v)));
        }
    }
    fields!(
        t,
        k,
        o,
        [sx_height, s_cap_height, us_default_char, us_break_char, us_max_context, us_lower_optical_point_size, us_upper_optical_point_size]
    );
    Ok(())
}

pub(super) fn post(t: &mut Tree<'_>, k: &mut Kids, font: &SfntFont, fd: FontData<'_>) -> Decoded {
    let p = Post::read(fd)?;
    fields!(
        t,
        k,
        p,
        [
            version,
            italic_angle,
            underline_position,
            underline_thickness,
            is_fixed_pitch,
            min_mem_type42,
            max_mem_type42,
            min_mem_type1,
            max_mem_type1,
            num_glyphs
        ]
    );
    let names = post_glyph_names(font);
    if !names.is_empty() {
        k.extend(t.group("glyphNames", "array", None, |t, k| {
            for (i, n) in names.iter().enumerate() {
                if t.truncated {
                    break;
                }
                k.extend(t.leaf(i.to_string(), "string", n));
            }
        }));
    }
    Ok(())
}

pub(super) fn name(t: &mut Tree<'_>, k: &mut Kids, fd: FontData<'_>) -> Decoded {
    let n = Name::read(fd)?;
    fields!(t, k, n, [version, count]);
    let records = n.name_record();
    let strings = n.string_data();
    k.extend(t.group("nameRecord", "array", None, |t, k| {
        for (i, r) in records.iter().enumerate() {
            if t.truncated {
                break;
            }
            k.extend(t.group(i.to_string(), "NameRecord", None, |t, k| {
                fields!(t, k, r, [platform_id, encoding_id, language_id, name_id]);
                match r.string(strings) {
                    Ok(s) => {
                        let text = t.value(|| s.chars().collect());
                        k.extend(t.leaf("string", "string", text));
                    }
                    Err(e) => k.extend(t.err("string", e)),
                }
            }));
        }
    }));
    Ok(())
}

pub(super) fn cmap(t: &mut Tree<'_>, k: &mut Kids, font: &SfntFont, fd: FontData<'_>) -> Decoded {
    let c = Cmap::read(fd)?;
    let glyph_count = u32::from(num_glyphs(font).unwrap_or(u16::MAX));
    k.extend(t.leaf("version", "uint16", c.version()));
    let records = c.encoding_records();
    k.extend(t.leaf("numTables", "uint16", records.len()));
    k.extend(t.group("encodingRecords", "array", None, |t, k| {
        for (i, r) in records.iter().enumerate() {
            if t.truncated {
                break;
            }
            k.extend(t.group(i.to_string(), "EncodingRecord", None, |t, k| {
                k.extend(t.leaf("platformID", "uint16", r.platform_id() as u16));
                k.extend(t.leaf("encodingID", "uint16", r.encoding_id()));
                match r.subtable(c.offset_data()) {
                    Ok(sub) => {
                        let at = t.at(sub.offset_data());
                        k.extend(t.group("subtable", "record", at, |t, k| cmap_subtable(t, k, &sub, glyph_count)));
                    }
                    Err(e) => k.extend(t.err("subtable", e)),
                }
            }));
        }
    }));
    Ok(())
}

fn cmap_subtable(t: &mut Tree<'_>, k: &mut Kids, sub: &CmapSubtable<'_>, glyph_count: u32) {
    let format: u16 = match sub {
        CmapSubtable::Format0(_) => 0,
        CmapSubtable::Format2(_) => 2,
        CmapSubtable::Format4(_) => 4,
        CmapSubtable::Format6(_) => 6,
        CmapSubtable::Format8(_) => 8,
        CmapSubtable::Format10(_) => 10,
        CmapSubtable::Format12(_) => 12,
        CmapSubtable::Format13(_) => 13,
        CmapSubtable::Format14(_) => 14,
    };
    k.extend(t.leaf("format", "uint16", format));
    match sub {
        CmapSubtable::Format0(s) => {
            let array = s.glyph_id_array();
            k.extend(t.group("mappings", "array", None, |t, k| {
                for (code, gid) in array.iter().enumerate() {
                    let label = t.glyph(u32::from(*gid));
                    k.extend(t.leaf(format!("U+{code:04X}"), "GlyphID", label));
                }
            }));
        }
        CmapSubtable::Format14(s) => {
            k.extend(t.leaf("numVarSelectorRecords", "uint32", s.num_var_selector_records()));
        }
        CmapSubtable::Format2(_) | CmapSubtable::Format8(_) => {
            k.extend(t.leaf("mappings", "note", "not expanded for this format"));
        }
        _ => {
            let limits = CmapIterLimits { max_char: 0x10_FFFF, glyph_count };
            let pairs = sub.iter_with_limits(limits);
            k.extend(t.group("mappings", "array", None, |t, k| {
                for (code, gid) in pairs {
                    if t.truncated {
                        break;
                    }
                    let label = t.glyph(gid.to_u32());
                    k.extend(t.leaf(format!("U+{code:04X}"), "GlyphID", label));
                }
            }));
        }
    }
}

pub(super) fn hmtx(t: &mut Tree<'_>, k: &mut Kids, font: &SfntFont, fd: FontData<'_>) -> Decoded {
    let hhea = font.get(*b"hhea").ok_or(ReadError::OutOfBounds).and_then(|d| Hhea::read(FontData::new(d)))?;
    let h = Hmtx::read_with_args(fd, hhea.number_of_h_metrics())?;
    let metrics = h.h_metrics();
    let bearings = h.left_side_bearings();
    k.extend(t.group("hMetrics", "array", None, |t, k| {
        for (i, m) in metrics.iter().enumerate() {
            if t.truncated {
                break;
            }
            let label = t.glyph(i as u32);
            k.extend(t.leaf(label, "longHorMetric", format!("advanceWidth {}, lsb {}", m.advance(), m.side_bearing())));
        }
    }));
    if !bearings.is_empty() {
        k.extend(t.group("leftSideBearings", "array", None, |t, k| {
            for (i, lsb) in bearings.iter().enumerate() {
                if t.truncated {
                    break;
                }
                let label = t.glyph(u32::try_from(i.saturating_add(metrics.len())).unwrap_or(u32::MAX));
                k.extend(t.leaf(label, "FWORD", lsb.get()));
            }
        }));
    }
    Ok(())
}

pub(super) fn loca<'a>(font: &SfntFont, data: &'a [u8]) -> std::result::Result<Loca<'a>, ReadError> {
    let head = font.get(*b"head").ok_or(ReadError::OutOfBounds).and_then(|d| Head::read(FontData::new(d)))?;
    Loca::read(FontData::new(data), head.index_to_loc_format() == 1)
}

pub(super) fn glyf(t: &mut Tree<'_>, k: &mut Kids, font: &SfntFont, data: &[u8]) -> Decoded {
    let loca_data = font.get(*b"loca").ok_or(ReadError::OutOfBounds)?;
    let loca = loca(font, loca_data)?;
    let count = loca.len().saturating_sub(1);
    k.extend(t.group("glyphs", "array", None, |t, k| {
        for i in 0..count {
            if t.truncated {
                break;
            }
            let label = t.glyph(i as u32);
            let (start, end) = (loca.get_raw(i).unwrap_or_default() as usize, loca.get_raw(i.saturating_add(1)).unwrap_or_default() as usize);
            if end <= start {
                k.extend(t.leaf(label, "glyph", "empty"));
                continue;
            }
            let Some(bytes) = data.get(start..end) else {
                k.extend(t.err(label, ReadError::OutOfBounds));
                continue;
            };
            match Glyph::read(FontData::new(bytes)) {
                Ok(g) => k.extend(t.group(label, "glyph", Some(start), |t, k| glyph(t, k, &g))),
                Err(e) => k.extend(t.err(label, e)),
            }
        }
    }));
    Ok(())
}

fn glyph(t: &mut Tree<'_>, k: &mut Kids, g: &Glyph<'_>) {
    match g {
        Glyph::Simple(s) => {
            fields!(t, k, s, [number_of_contours, x_min, y_min, x_max, y_max]);
            k.extend(t.leaf("points", "uint16", s.num_points()));
            k.extend(t.leaf("instructionLength", "uint16", s.instruction_length()));
        }
        Glyph::Composite(c) => {
            fields!(t, k, c, [number_of_contours, x_min, y_min, x_max, y_max]);
            let components = c.components();
            k.extend(t.group("components", "array", None, |t, k| {
                for (i, comp) in components.enumerate() {
                    if t.truncated {
                        break;
                    }
                    let place = match comp.anchor {
                        Anchor::Offset { x, y } => format!("offset ({x}, {y})"),
                        Anchor::Point { base, component } => format!("point {component} on point {base}"),
                    };
                    let label = t.glyph(comp.glyph.to_u32());
                    k.extend(t.leaf(i.to_string(), "component", format!("{label}, {place}")));
                }
            }));
        }
    }
}

const GLYPH_CLASSES: [&str; 5] = ["", "base", "ligature", "mark", "component"];

pub(super) fn gdef(t: &mut Tree<'_>, k: &mut Kids, data: &[u8]) -> Decoded {
    let g = Gdef::read(FontData::new(data))?;
    fields!(t, k, g, [version]);
    if let Some(cd) = g.glyph_class_def() {
        k.extend(t.class_def("glyphClassDef", cd, &GLYPH_CLASSES));
    }
    if let Some(list) = g.attach_list() {
        match list {
            Ok(l) => k.extend(t.leaf("attachList", "Offset16", format!("{} glyphs", l.glyph_count()))),
            Err(e) => k.extend(t.err("attachList", e)),
        }
    }
    if let Some(list) = g.lig_caret_list() {
        match list {
            Ok(l) => k.extend(t.leaf("ligCaretList", "Offset16", format!("{} ligatures", l.lig_glyph_count()))),
            Err(e) => k.extend(t.err("ligCaretList", e)),
        }
    }
    if let Some(cd) = g.mark_attach_class_def() {
        k.extend(t.class_def("markAttachClassDef", cd, &[]));
    }
    if let Some(sets) = g.mark_glyph_sets_def() {
        match sets {
            Ok(s) => {
                let at = t.at(s.offset_data());
                let coverages = s.coverages();
                k.extend(t.group("markGlyphSetsDef", "record", at, |t, k| {
                    for (i, c) in coverages.iter().enumerate() {
                        if t.truncated {
                            break;
                        }
                        k.extend(t.coverage(&i.to_string(), c));
                    }
                }));
            }
            Err(e) => k.extend(t.err("markGlyphSetsDef", e)),
        }
    }
    if peek(data, 0, Ty::U32).is_some_and(|v| v >= 0x0001_0003) {
        t.follow(k, data, 14, "itemVarStoreOffset", Ty::Offset32, 0, "itemVarStore", "ItemVariationStore", |t, k, at| {
            item_variation_store(t, k, data, at)
        });
    }
    Ok(())
}

pub(super) fn fvar(t: &mut Tree<'_>, k: &mut Kids, fd: FontData<'_>) -> Decoded {
    let f = Fvar::read(fd)?;
    fields!(t, k, f, [version, axis_count, axis_size, instance_count, instance_size]);
    let axes = f.axes()?;
    k.extend(t.group("axes", "array", None, |t, k| {
        for (i, a) in axes.iter().enumerate() {
            if t.truncated {
                break;
            }
            k.extend(t.group(i.to_string(), "VariationAxisRecord", None, |t, k| {
                fields!(t, k, a, [axis_tag, min_value, default_value, max_value]);
                k.extend(t.leaf("flags", "uint16", hex16(a.flags())));
                fields!(t, k, a, [axis_name_id]);
            }));
        }
    }));
    let instances = f.instances()?;
    k.extend(t.group("instances", "array", None, |t, k| {
        for (i, inst) in instances.iter().enumerate() {
            if t.truncated {
                break;
            }
            match inst {
                Ok(inst) => k.extend(t.group(i.to_string(), "InstanceRecord", None, |t, k| {
                    k.extend(t.leaf("subfamilyNameID", "uint16", inst.subfamily_name_id.to_u16()));
                    k.extend(t.leaf("flags", "uint16", hex16(inst.flags)));
                    let coordinates = t.value(|| join(axes.iter().zip(inst.coordinates).map(|(a, c)| format!("{} {}", a.axis_tag(), c.get()))));
                    k.extend(t.leaf("coordinates", "UserTuple", coordinates));
                    if let Some(id) = inst.post_script_name_id {
                        k.extend(t.leaf("postScriptNameID", "uint16", id.to_u16()));
                    }
                })),
                Err(e) => k.extend(t.err(i.to_string(), e)),
            }
        }
    }));
    Ok(())
}
