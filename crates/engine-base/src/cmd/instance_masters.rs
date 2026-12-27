//! Part of `cmd::instance_masters`: what more than one area uses of it.

use std::sync::Arc;

use glyphcraft_compile::hinted_instance_font;
use glyphcraft_fontinfo::target;
use glyphcraft_fontinfo::warnings::own_family;
use glyphcraft_interp::InterpOptions;
use glyphcraft_interp::instance::options_for;
use glyphcraft_model::{Family, Font, Instance};

use super::*;
use crate::EngineError;
use crate::params::Params;

/// Instance parameters that only steer interpolation; a generated document has interpolated
/// already, so its instance drops them.
const INTERPOLATION_PARAMS: [&str; 2] = ["InterpolationWeightY", "Local Interpolation"];
/// Font parameters that name a master of the source font, which a generated document lacks.
const MASTER_NAMING_FONT_PARAMS: [&str; 1] = ["Variable Font Origin"];

// ── Shared ──────────────────────────────────────────────────────────────────────────────────────

pub fn interp_error(p: &Params, e: glyphcraft_interp::InterpError) -> EngineError {
    match e {
        glyphcraft_interp::InterpError::Cancelled => EngineError::Cancelled,
        other => p.bad(other.to_string()),
    }
}

// ── Generate Instances ──────────────────────────────────────────────────────────────────────────

/// The document made from instance `index` of `font`: its interpolation, with one master named
/// after the instance and the instance as its only export. `round_kerning`: its kerning in whole
/// units.
pub fn generated_font(p: &Params, font: &Font, index: usize, round_kerning: bool) -> Result<(Font, Vec<String>)> {
    let inst = font.instances.get(index).ok_or_else(|| p.bad(format!("there is no instance #{index}")))?;
    let options = InterpOptions { round_kerning, ..options_for(font, index).map_err(|e| interp_error(p, e))? };
    // A glyph's image is that of its heaviest master, whose UFO may not be the one the instance keeps.
    let keyed = crate::image_carry::keyed(font);
    let (mut out, mut notes) = hinted_instance_font(keyed.as_ref().unwrap_or(font), index, &options).map_err(|e| interp_error(p, e))?;
    if keyed.is_some() {
        crate::image_carry::settle(&mut out, &font.files);
    }
    let name = target::instance_name(inst).to_string();
    let location = out.masters.first().map(|m| m.location.clone()).unwrap_or_default();
    for m in Arc::make_mut(&mut out.masters).iter_mut() {
        if !name.is_empty() {
            m.name = name.clone();
        }
        crate::linked::unmark(&mut m.user_data);
    }
    // A family of the instance's own takes the place of the font's Family Names too.
    if let Some(family) = own_family(inst).filter(|family| !family.is_empty()) {
        let mut before = Font { family_name: String::new(), ..out.clone() };
        out.family_name = family.to_string();
        glyphcraft_io_glyphs::follow_names(&mut before, &mut out);
    }
    glyphcraft_io_ufo::public_info::apply(font, index, &mut out, None, &mut notes);
    let mut kept = inst.clone();
    kept.location = location;
    kept.manual_interpolation = false;
    kept.interpolation.clear();
    kept.params.0.retain(|prm| !INTERPOLATION_PARAMS.contains(&prm.name.as_str()));
    out.instances = Arc::new(vec![kept]);
    if inst.style_map_stated.is_some() {
        Arc::make_mut(&mut out.info).style_map_stated = inst.style_map_stated;
    }
    if font.info.params.0.iter().any(|prm| MASTER_NAMING_FONT_PARAMS.contains(&prm.name.as_str())) {
        Arc::make_mut(&mut out.info).params.0.retain(|prm| !MASTER_NAMING_FONT_PARAMS.contains(&prm.name.as_str()));
    }
    // The font can be one read from a file, which no document has joined the names of.
    let (out, names) = glyphcraft_io_glyphs::names_in(&out, &out);
    notes.extend(names.into_iter().map(|line| line.text));
    out.check()?;
    Ok((out, notes))
}
