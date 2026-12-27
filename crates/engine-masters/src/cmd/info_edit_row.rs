//! Part of `cmd::info_edit_row`: what only this area uses of it.

pub use glyphcraft_engine_base::cmd::info_edit_row::*;

use glyphcraft_fontinfo::editor::{self};
use glyphcraft_fontinfo::rows::{self};
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::font_fields::{scope_of, targets_of};
use super::*;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "font.info.editRow",
        "Edit Font Info Row",
        [],
        None,
        "{scope: 'font'|'master'|'instance', targets?: [id|name|index] (required below the font), row: {kind: 'field'|'param', key: string, occurrence?: integer (among the rows of that key, from 0)}, edit: {kind: 'value'|'enabled'|'remove'|'addLanguage'|'removeLanguage'|'changeLanguage', value?, language?, to?, entry?}, dryRun?: bool} one edit of a Font Info row as the row's controls make it, in one undo step. value: the new value on every target, added where a target lacks the row; text becomes a number for a number editor or field (Units per Em, Version, weight and width class), a menu choice that reads as a whole number becomes one; with `language` on a field it sets that language's text, on a localized parameter it replaces that language's text in the list (adding it when missing); with `entry` on a dictionary parameter it replaces that entry, keeping a number a number; either way each target keeps the rest of its own value, and a target without the row gets the first holder's. enabled: `value` is the parameter's check box. remove: removes the row from the targets that hold it. addLanguage: adds `language` with `value` (default empty) where a target lacks it. removeLanguage: removes `language` from the targets that hold the field. changeLanguage: moves the text of `language` to `to`. Which targets hold the row is read from the font. dryRun: the steps without running them → {changed: bool, steps: [{command, params}], warnings: [text]}",
        has_doc,
        edit_row
    ).own_text(const { &["steps"] })]
}

fn edit_row(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.info.editRow", v)?;
    let scope = scope_of(&p)?;
    let steps = {
        let font = s.font()?;
        let targets = targets_of(&p, font, scope, "targets")?;
        steps(&p, font, scope, &targets)?
    };
    run_steps(s, &p, "Edit Font Info", &steps)
}

/// Runs `steps` as one undo step labelled `label` (none with `dryRun`) and reports them.
fn run_steps(s: &mut Session, p: &Params, label: &str, steps: &[Step]) -> Result<Value> {
    let listed = listed(steps);
    if p.bool_or("dryRun", false)? {
        return Ok(json!({"changed": false, "steps": listed, "warnings": []}));
    }
    let outputs = s.one_step(label, |s| {
        let mut outputs = Vec::with_capacity(steps.len());
        for (id, params) in steps {
            outputs.push(s.execute(id, params).map_err(|e| step_error(p, e))?);
        }
        Ok(outputs)
    })?;
    Ok(json!({"changed": !steps.is_empty(), "steps": listed, "warnings": warnings_of(&outputs)}))
}
