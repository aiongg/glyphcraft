//! Scaling `MATH` to new units per em, as fontTools' `scaleUpem` scales it: every value record
//! (constants, italic corrections, top accent positions, kern heights and values), the two
//! minimum heights, the connector overlap and lengths, and the advances of the glyph variants
//! and assembly parts. The percentages stay, and so do device tables, which hold pixels.

use read_fonts::{FontData, FontRead};
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::tables::math::{Math, MathConstants, MathValueRecord};
use write_fonts::types::{FWord, UfWord};

use super::layout::{Scaler, damaged, written};
use crate::{Result, TablesError};

fn value(v: &mut MathValueRecord, s: Scaler) -> Result<()> {
    v.value = FWord::new(s.i16(v.value.to_i16(), "a MATH value")?);
    Ok(())
}

fn length(v: &mut UfWord, s: Scaler) -> Result<()> {
    let r = s.i32(i32::from(v.to_u16()));
    *v = UfWord::new(u16::try_from(r).map_err(|_| TablesError::Invalid(format!("a MATH length would be {r}, outside 0 to 65,535")))?);
    Ok(())
}

pub(super) fn scale_math(data: &[u8], s: Scaler) -> Result<Vec<u8>> {
    crate::layout_budget::check_math(data)?;
    let read = read_fonts::tables::math::Math::read(FontData::new(data)).map_err(|e| damaged("MATH", e))?;
    let mut math: Math = read.to_owned_table();
    constants(&mut math.math_constants, s)?;

    let info = &mut *math.math_glyph_info;
    if let Some(t) = info.math_italics_correction_info.as_mut() {
        t.italics_correction.iter_mut().try_for_each(|v| value(v, s))?;
    }
    if let Some(t) = info.math_top_accent_attachment.as_mut() {
        t.top_accent_attachment.iter_mut().try_for_each(|v| value(v, s))?;
    }
    if let Some(t) = info.math_kern_info.as_mut() {
        for r in &mut t.math_kern_info_records {
            for kern in [&mut r.top_right_math_kern, &mut r.top_left_math_kern, &mut r.bottom_right_math_kern, &mut r.bottom_left_math_kern] {
                if let Some(k) = kern.as_mut() {
                    k.correction_height.iter_mut().chain(k.kern_values.iter_mut()).try_for_each(|v| value(v, s))?;
                }
            }
        }
    }

    let variants = &mut *math.math_variants;
    length(&mut variants.min_connector_overlap, s)?;
    for c in variants.vert_glyph_constructions.iter_mut().chain(variants.horiz_glyph_constructions.iter_mut()) {
        for r in &mut c.math_glyph_variant_records {
            length(&mut r.advance_measurement, s)?;
        }
        if let Some(assembly) = c.glyph_assembly.as_mut() {
            value(&mut assembly.italics_correction, s)?;
            for p in &mut assembly.part_records {
                length(&mut p.start_connector_length, s)?;
                length(&mut p.end_connector_length, s)?;
                length(&mut p.full_advance, s)?;
            }
        }
    }
    written(&math, "MATH")
}

fn constants(c: &mut MathConstants, s: Scaler) -> Result<()> {
    length(&mut c.delimited_sub_formula_min_height, s)?;
    length(&mut c.display_operator_min_height, s)?;
    for v in [
        &mut c.math_leading,
        &mut c.axis_height,
        &mut c.accent_base_height,
        &mut c.flattened_accent_base_height,
        &mut c.subscript_shift_down,
        &mut c.subscript_top_max,
        &mut c.subscript_baseline_drop_min,
        &mut c.superscript_shift_up,
        &mut c.superscript_shift_up_cramped,
        &mut c.superscript_bottom_min,
        &mut c.superscript_baseline_drop_max,
        &mut c.sub_superscript_gap_min,
        &mut c.superscript_bottom_max_with_subscript,
        &mut c.space_after_script,
        &mut c.upper_limit_gap_min,
        &mut c.upper_limit_baseline_rise_min,
        &mut c.lower_limit_gap_min,
        &mut c.lower_limit_baseline_drop_min,
        &mut c.stack_top_shift_up,
        &mut c.stack_top_display_style_shift_up,
        &mut c.stack_bottom_shift_down,
        &mut c.stack_bottom_display_style_shift_down,
        &mut c.stack_gap_min,
        &mut c.stack_display_style_gap_min,
        &mut c.stretch_stack_top_shift_up,
        &mut c.stretch_stack_bottom_shift_down,
        &mut c.stretch_stack_gap_above_min,
        &mut c.stretch_stack_gap_below_min,
        &mut c.fraction_numerator_shift_up,
        &mut c.fraction_numerator_display_style_shift_up,
        &mut c.fraction_denominator_shift_down,
        &mut c.fraction_denominator_display_style_shift_down,
        &mut c.fraction_numerator_gap_min,
        &mut c.fraction_num_display_style_gap_min,
        &mut c.fraction_rule_thickness,
        &mut c.fraction_denominator_gap_min,
        &mut c.fraction_denom_display_style_gap_min,
        &mut c.skewed_fraction_horizontal_gap,
        &mut c.skewed_fraction_vertical_gap,
        &mut c.overbar_vertical_gap,
        &mut c.overbar_rule_thickness,
        &mut c.overbar_extra_ascender,
        &mut c.underbar_vertical_gap,
        &mut c.underbar_rule_thickness,
        &mut c.underbar_extra_descender,
        &mut c.radical_vertical_gap,
        &mut c.radical_display_style_vertical_gap,
        &mut c.radical_rule_thickness,
        &mut c.radical_extra_ascender,
        &mut c.radical_kern_before_degree,
        &mut c.radical_kern_after_degree,
    ] {
        value(v, s)?;
    }
    Ok(())
}
