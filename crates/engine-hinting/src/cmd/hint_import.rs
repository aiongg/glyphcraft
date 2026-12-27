//! Imported TrueType hinting: removing what an opened hinted font brought.
//!
//! Rows: `hint.tt.removeImportedHinting`.
//!
//! Opening a hinted TrueType font keeps its hinting (`glyphcraft_decompile::tt_hints`): the cvt
//! Table, prep Table Assembly and fpgm Table Assembly parameters on every master, each glyph's
//! program in its layer's user data, and the gasp Table parameter. This command takes them out
//! in one undo step, so the font can be instructed afresh or exported unhinted. The parameters
//! are removed wherever they are set (font, masters, instances), since export reads them at each
//! of those scopes. Nothing to remove changes nothing and makes no undo step.

use std::sync::Arc;

use glyphcraft_hinting::imported::remove_imported_program;
use glyphcraft_hinting::settings::{
    CVT_TABLE, FPGM_TABLE_ASSEMBLY, GASP_TABLE, IMPORTED_GLYPH_PROGRAM_KEY, IMPORTED_OUTLINE_KEY, PREP_TABLE_ASSEMBLY,
};
use glyphcraft_model::{Font, Params as ParamList};
use serde_json::{Value, json};

use super::{CommandSpec, cmd, has_doc};
use crate::params::Params;
use crate::{EngineError, Result, Session};

/// The parameters that hold the imported font-wide programs.
const TABLE_PARAMS: [&str; 3] = [CVT_TABLE, PREP_TABLE_ASSEMBLY, FPGM_TABLE_ASSEMBLY];
/// The gasp Table parameter in both spellings export reads.
const GASP_PARAMS: [&str; 2] = [GASP_TABLE, "GASP Table"];

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "hint.tt.removeImportedHinting",
        "Remove Imported TrueType Hinting",
        ["Glyph", "TrueType Hinting"],
        None,
        "{glyphPrograms?: bool (default true), controlValueProgram?: bool (default true), gasp?: bool (default false)} remove the hinting an opened TrueType font brought: with glyphPrograms the imported program of every layer, with controlValueProgram the cvt Table, prep Table Assembly and fpgm Table Assembly parameters, with gasp the gasp Table parameter, each wherever it is set (font, masters, instances); a locked glyph with a program refuses the call when controlValueProgram is on, since the program it would keep needs those parameters, whatever glyphPrograms says, and is skipped otherwise; one undo step, none when there is nothing to remove → {glyphs: layers whose program was removed, parameters: parameters removed, skipped: [{glyph, reason}]}",
        has_doc,
        run
    )]
}

fn run(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("hint.tt.removeImportedHinting", v)?;
    let programs = p.bool_or("glyphPrograms", true)?;
    let mut names: Vec<&str> = Vec::new();
    let font_programs = p.bool_or("controlValueProgram", true)?;
    if font_programs {
        names.extend(TABLE_PARAMS);
    }
    if p.bool_or("gasp", false)? {
        names.extend(GASP_PARAMS);
    }
    let font = s.font()?;
    let params = param_lists(font).map(|list| names.iter().map(|n| list.all(n).count()).sum::<usize>()).sum::<usize>();
    let mut found = glyphs_with_programs(font);
    let mut skipped = Vec::new();
    for (i, _) in &found {
        if let Some(g) = font.glyphs.as_arcs().get(*i).filter(|g| g.info.locked) {
            // The program a locked glyph keeps, whether or not the others lose theirs, runs on the font's cvt, prep and fpgm.
            if font_programs {
                return Err(EngineError::Locked(g.name.clone()));
            }
            if programs {
                skipped.push(super::common::locked_entry(&g.name));
            }
        }
    }
    if !programs {
        found.clear();
    }
    found.retain(|(i, _)| font.glyphs.as_arcs().get(*i).is_some_and(|g| !g.info.locked));
    let layers: usize = found.iter().map(|(_, n)| n).sum();
    if layers == 0 && params == 0 {
        return Ok(json!({"glyphs": 0, "parameters": 0, "skipped": skipped}));
    }
    s.edit("Remove Imported TrueType Hinting", |font| {
        if programs {
            for (i, _) in found {
                if let Some(mut g) = font.glyphs.get_mut_at(i) {
                    for layer in g.layers.iter_mut() {
                        remove_imported_program(layer);
                    }
                }
            }
        }
        if params > 0 {
            let remove = |list: &mut ParamList| names.iter().for_each(|n| _ = list.remove(n));
            remove(&mut Arc::make_mut(&mut font.info).params);
            Arc::make_mut(&mut font.masters).iter_mut().for_each(|m| remove(&mut m.params));
            Arc::make_mut(&mut font.instances).iter_mut().for_each(|i| remove(&mut i.params));
        }
        Ok(())
    })?;
    Ok(json!({"glyphs": layers, "parameters": params, "skipped": skipped}))
}

/// The font's parameter lists: font, masters, instances.
fn param_lists(font: &Font) -> impl Iterator<Item = &ParamList> {
    std::iter::once(&font.info.params).chain(font.masters.iter().map(|m| &m.params)).chain(font.instances.iter().map(|i| &i.params))
}

/// The glyphs with an imported program on some layer, by index, each with the number of such
/// layers.
fn glyphs_with_programs(font: &Font) -> Vec<(usize, usize)> {
    font.glyphs
        .as_arcs()
        .iter()
        .enumerate()
        .filter_map(|(i, g)| {
            let n = g
                .layers
                .iter()
                .filter(|l| [IMPORTED_GLYPH_PROGRAM_KEY, IMPORTED_OUTLINE_KEY].iter().any(|k| l.info.user_data.get(k).is_some()))
                .count();
            (n > 0).then_some((i, n))
        })
        .collect()
}
