//! Scaling `MATH` to new units per em, as fontTools' `scaleUpem` scales it: every value record
//! (constants, italic corrections, top accent positions, kern heights and values), the two
//! minimum heights, the connector overlap and lengths, and the advances of the glyph variants
//! and assembly parts. The percentages stay, and so do device tables, which hold pixels.

use read_fonts::{FontData, FontRead};
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::tables::math::{Math, MathValueRecord};
use write_fonts::types::{FWord, UfWord};

use super::layout::{Scaler, damaged, written};
use crate::math_values::each_value;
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
    let c = &mut *math.math_constants;
    length(&mut c.delimited_sub_formula_min_height, s)?;
    length(&mut c.display_operator_min_height, s)?;
    each_value(&mut math, &mut |v| value(v, s))?;

    let variants = &mut *math.math_variants;
    length(&mut variants.min_connector_overlap, s)?;
    for c in variants.vert_glyph_constructions.iter_mut().chain(variants.horiz_glyph_constructions.iter_mut()) {
        for r in &mut c.math_glyph_variant_records {
            length(&mut r.advance_measurement, s)?;
        }
        if let Some(assembly) = c.glyph_assembly.as_mut() {
            for p in &mut assembly.part_records {
                length(&mut p.start_connector_length, s)?;
                length(&mut p.end_connector_length, s)?;
                length(&mut p.full_advance, s)?;
            }
        }
    }
    written(&math, "MATH")
}
