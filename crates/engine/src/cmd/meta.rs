//! Commands about commands: what agents call first.

use serde_json::{Value, json};

use super::*;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "commands.list",
            "List Commands",
            [],
            None,
            "{pattern?: string, detail?: bool (default false)} every command (or those whose id or label contains `pattern`, ignoring case). With detail, each entry also has the keys its params doc lists, the keys of its result and a JSON Schema for its parameters → {commands: [{id, label, menu, shortcut, params, query, targets?: [\"glyphs\"|\"layer\"|\"points\"|\"segments\"|\"shapes\"|\"anchors\"|\"guides\"|\"annotations\"], when?, context?: [menus], file_params?: [{name, access: \"read\"|\"write\", form: \"path\"|\"tables\"|\"document\", keywords?: [string]}] (the parameters that name files), writes_files?: true (writes to disk, even as a query), enabled, disabled_reason?, paramKeys?: [{name, optional, type, alternative?: true (a call gives one of the keys the doc joins), choices?: [string], default?: string}], resultKeys?: [{name, optional}], inputSchema?: object}]}",
            always,
            list
        ),
        cmd!(
            query "document.inspect",
            "Inspect Documents",
            [],
            None,
            "{} the open documents → {documents: [{index, active, title, path, modified, revision, familyName, glyphs, masters, undo: [labels], redo: [labels]}], active}",
            always,
            inspect
        ),
    ]
}

fn list(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("commands.list", p)?;
    let pattern = p.opt_str("pattern")?.map(str::to_lowercase);
    let detail = p.bool_or("detail", false)?;
    let commands: Vec<CommandInfo> = super::registry::command_specs()
        .iter()
        .filter(|c| pattern.as_deref().is_none_or(|pat| c.id.to_lowercase().contains(pat) || c.label.to_lowercase().contains(pat)))
        .map(|c| if detail { c.info_detailed(s) } else { c.info(s) })
        .collect();
    Ok(json!({ "commands": commands }))
}

fn inspect(s: &mut Session, p: &Value) -> Result<Value> {
    Params::new("document.inspect", p)?;
    Ok(s.inspect())
}
