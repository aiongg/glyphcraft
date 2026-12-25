//! A glyph's TrueType instructions (Snap, Stem, Shift, Interpolate, Delta) as a text program:
//! replacing them from text and reading them as text.
//!
//! Rows: `hint.tt.setProgramText`, `hint.tt.getProgramText`. The grammar is
//! `glyphcraft_hinting::tt_text`'s. The raw assembly of a glyph is `hint.tt.setAssembly`
//! (`tt_assembly`), a different program form. Text that parses to no instruction removes the
//! glyph's instructions; hints that are not TrueType instructions stay. Text that does not parse,
//! fails the touched-state check, or holds a Delta for a layer of a master that is not a hint
//! master changes nothing and names the line.

use glyphcraft_hinting::settings::main_master;
use glyphcraft_hinting::tt_text::{TextEnv, format_program, parse_program};
use glyphcraft_hinting::{TtInstruction, TtKind, set_tt_instructions, tt_instructions};
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::hint_tt::{Read, settings};
use super::hint_tt_more::{column, hint_master_only};
use super::{CommandSpec, cmd, has_doc};
use crate::params::{Params, TargetKind, Targets};
use crate::{Result, Session};

const ONE_LAYER: &[TargetKind] = &[TargetKind::Layer];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "hint.tt.setProgramText",
            "Set TrueType Hint Program",
            ["Glyph", "TrueType Hinting"],
            None,
            "{glyph: name, master?: id (default the main master), program: string} replace the layer's TrueType instructions with the text program, one instruction per line: `Snap 0.3 zone \"x-height\"`, `Stem 0.3 0.5 stem \"Thin\" triple`, `Shift 0.3 0.5`, `Interpolate 0.3 0.5 0.4`, `Delta 0.3 \"Bold\" 12-14 up 16 down`; points are `path.node`, `path.node&path.node`, `lsb` or `rsb`; options `rounding up|down|none|gdiOnly|round`, `horizontal`; `;` starts a comment. Each instruction is checked against the points the ones before it touch, and a Delta needs a hint master (the main master, or with a discrete axis the one of each other value of it). Text without an instruction removes them. Text that does not parse, or fails a check, changes nothing and names the line → {glyph, layer, instructions: count, program: the normalized text, changed: bool}",
            has_doc,
            set_program_text
        ).own_text(const { &["program"] })
        .targets(ONE_LAYER),
        cmd!(
            query "hint.tt.getProgramText",
            "Get TrueType Hint Program",
            [],
            None,
            "{glyph: name, master?: id (default the main master)} read the layer's TrueType instructions as the text program `hint.tt.setProgramText` takes → {glyph, layer, instructions: count, program}",
            has_doc,
            get_program_text
        ).own_text(const { &["program"] })
        .targets(ONE_LAYER),
    ]
}

fn read(p: &Params, font: &Font) -> Result<Read> {
    let layer = match p.opt_str("master")? {
        Some(id) => id.to_string(),
        None => main_master(font),
    };
    let target = Targets::new(p.command(), p.str("glyph")?, Some(layer));
    let list = tt_instructions(target.resolve(font)?.layer).map_err(|e| p.bad(e.to_string()))?.into_iter().map(|(_, t)| t).collect();
    Ok(Read { target, list })
}

/// The zone and stem names of the main master.
type Names = (Vec<String>, Vec<(String, bool)>);

fn names(p: &Params, font: &Font) -> Result<Names> {
    let hs = settings(p, font)?;
    Ok((hs.zone_references(), hs.stem_references().into_iter().zip(hs.tt_stems.iter().map(|s| s.horizontal)).collect()))
}

fn get_program_text(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("hint.tt.getProgramText", v)?;
    let font = s.font()?;
    let r = read(&p, font)?;
    let (zones, stems) = names(&p, font)?;
    let layer = r.target.resolve(font)?.layer;
    Ok(json!({"glyph": p.str("glyph")?, "layer": layer.id, "instructions": r.list.len(), "program": format_program(&r.list, &zones, &stems)}))
}

fn set_program_text(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("hint.tt.setProgramText", v)?;
    let font = s.font()?;
    let r = read(&p, font)?;
    let text = p.str("program")?;
    let (zones, stems) = names(&p, font)?;
    let layer = r.target.resolve(font)?.layer;
    let column_of = |key: &str| column(&p, font, key).map_err(|e| e.to_string());
    let env = TextEnv { layer, zones: &zones, stems: &stems, column: &column_of };
    let mut list = parse_program(text, &env).map_err(|e| p.bad(format!("`program`: {e}")))?;
    if list.iter().any(|t| matches!(t.kind, TtKind::Delta { .. })) {
        hint_master_only(&p, font, &r)?;
    }
    // An instruction that stays as it was keeps its stored value, so a round trip changes nothing.
    for (new, old) in list.iter_mut().zip(&r.list) {
        if std::mem::discriminant(&new.kind) == std::mem::discriminant(&old.kind) {
            new.source = old.source.clone();
        }
    }
    let changed = list.len() != r.list.len() || list.iter().zip(&r.list).any(|(a, b): (&TtInstruction, &TtInstruction)| !a.same_as(b));
    let layer_id = layer.id.clone();
    let program = format_program(&list, &zones, &stems);
    if changed {
        s.edit("Set TrueType Hint Program", |font| r.target.edit_layer(font, |l| set_tt_instructions(l, &list).map_err(|e| p.bad(e.to_string()))))?;
    }
    Ok(json!({"glyph": p.str("glyph")?, "layer": layer_id, "instructions": list.len(), "program": program, "changed": changed}))
}
