//! The value records of a `MATH` table, for every tool that changes them.

use write_fonts::tables::math::{Math, MathValueRecord};

use crate::Result;

/// Calls `f` on every value record: the constants, the italic corrections (of glyphs and of
/// glyph assemblies), the top accent positions and the kern heights and values. A table several
/// glyphs share is a copy each in `math`, so each record is met once.
pub(crate) fn each_value(math: &mut Math, f: &mut dyn FnMut(&mut MathValueRecord) -> Result<()>) -> Result<()> {
    let c = &mut *math.math_constants;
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
        f(v)?;
    }
    let info = &mut *math.math_glyph_info;
    if let Some(t) = info.math_italics_correction_info.as_mut() {
        t.italics_correction.iter_mut().try_for_each(&mut *f)?;
    }
    if let Some(t) = info.math_top_accent_attachment.as_mut() {
        t.top_accent_attachment.iter_mut().try_for_each(&mut *f)?;
    }
    if let Some(t) = info.math_kern_info.as_mut() {
        for r in &mut t.math_kern_info_records {
            for kern in [&mut r.top_right_math_kern, &mut r.top_left_math_kern, &mut r.bottom_right_math_kern, &mut r.bottom_left_math_kern] {
                if let Some(k) = kern.as_mut() {
                    k.correction_height.iter_mut().chain(k.kern_values.iter_mut()).try_for_each(&mut *f)?;
                }
            }
        }
    }
    let variants = &mut *math.math_variants;
    for c in variants.vert_glyph_constructions.iter_mut().chain(variants.horiz_glyph_constructions.iter_mut()) {
        if let Some(assembly) = c.glyph_assembly.as_mut() {
            f(&mut assembly.italics_correction)?;
        }
    }
    Ok(())
}
