//! Commands about commands: what agents call first.

use serde_json::{Value, json};

use super::*;
use crate::params::Params;
use crate::window_commands::WINDOW_COMMANDS;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "commands.list",
            "List Commands",
            [],
            None,
            "{pattern?: string, detail?: bool (default false), host?: bool (default false)} every command (or those whose id or label contains `pattern`, ignoring case). With host, the window's own commands instead (view and window state: zoom, panels), which the window runs and the engine refuses: each has `host: true`, `alternate` (the command its menu row runs while Option is held), `switch` (an on/off switch's name in menus.bar's `switches`, and its state in a new window) and `fixed` (its key cannot be changed), and none of targets, context and the file keys. With detail, each entry also has its help text for a person, the keys its params doc lists, the keys of its result and a JSON Schema for its parameters → {commands: [{id, label, menu, shortcut, params, query, targets?: [\"glyphs\"|\"layer\"|\"points\"|\"segments\"|\"shapes\"|\"anchors\"|\"guides\"|\"annotations\"], when?, context?: [menus], file_params?: [{name, access: \"read\"|\"write\", form: \"path\"|\"tables\"|\"document\", keywords?: [string]}] (the parameters that name files), writes_files?: true (writes to disk, even as a query), enabled, disabled_reason?, switch?: {key, default} (an on/off switch the session holds: its name in view.getDisplayOptions and its state in a new session; with host, one of the window's), host?: true, alternate?: id, fixed?: true, help?: string, paramKeys?: [{name, optional, type, alternative?: true (a call gives one of the keys the doc joins), choices?: [string], default?: string}], resultKeys?: [{name, optional}], inputSchema?: object}]}",
            always,
            list
        ),
        cmd!(
            query "document.inspect",
            "Inspect Documents",
            [],
            None,
            "{} the open documents, the running interaction and the open projects → {documents: [{index, id (the `document` of the events), active, title, path, modified, revision, familyName, glyphs: number, masters: [{id, name}], undo: [labels], redo: [labels] (at most the newest 100 of each), undoCount, redoCount, canUndo, canRedo, viewOnly, format, face}], active: index|null, interaction: {label, document}|null, dialog: {session, id, title, document}|null (the open dialog), projects: [as project.list gives them], activeProject: id|null}",
            always,
            inspect
        ),
    ]
}

fn list(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("commands.list", p)?;
    let pattern = p.opt_str("pattern")?.map(str::to_lowercase);
    let detail = p.bool_or("detail", false)?;
    let matches = |id: &str, label: &str| pattern.as_deref().is_none_or(|pat| id.to_lowercase().contains(pat) || label.to_lowercase().contains(pat));
    if p.bool_or("host", false)? {
        let commands: Vec<Value> = WINDOW_COMMANDS.iter().filter(|c| matches(c.id, c.label)).map(|c| c.info(detail)).collect();
        return Ok(json!({ "commands": commands }));
    }
    let commands: Vec<CommandInfo> = super::registry::command_specs()
        .iter()
        .filter(|c| matches(c.id, c.label))
        .map(|c| if detail { c.info_detailed(s) } else { c.info(s) })
        .collect();
    Ok(json!({ "commands": commands }))
}

fn inspect(s: &mut Session, p: &Value) -> Result<Value> {
    Params::new("document.inspect", p)?;
    Ok(s.inspect())
}
