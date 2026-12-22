//! `commands.help`: what one command is, in words for a person, for a tooltip or a help panel.

use serde_json::{Map, Value, json};

use super::*;
use crate::params::Params;
use crate::shortcuts::Custom;
use crate::window_commands;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "commands.help",
        "Get Command Help",
        [],
        None,
        "{id: string} the help of one command, engine or window → {label, help: string|null (one or two plain sentences; null where none is written, as for a query that is in no menu), shortcut: string|null (the user's own where set, else the default, in Mac notation), menu: [string], enabled: bool, reason?: string, host?: true}. `enabled` and `reason` are the command's own enabled rule, without any selection; a window command is marked `host` and is always enabled. An unknown id is refused",
        always,
        help
    )]
}

fn help(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("commands.help", v)?;
    let id = p.str("id")?;
    let custom = Custom::of(s.settings());
    let mut out = Map::new();
    if let Some(spec) = super::find_command(id) {
        out.insert("label".into(), json!(spec.label));
        out.insert("shortcut".into(), json!(custom.shortcut(spec.id, spec.shortcut)));
        out.insert("menu".into(), json!(spec.menu));
        let refused = (spec.enabled)(s).err();
        out.insert("enabled".into(), json!(refused.is_none()));
        if let Some(reason) = refused {
            out.insert("reason".into(), json!(reason));
        }
    } else if let Some(spec) = window_commands::find(id) {
        out.insert("label".into(), json!(spec.label));
        out.insert("shortcut".into(), json!(spec.shown_shortcut(&custom)));
        out.insert("menu".into(), json!(spec.menu));
        out.insert("enabled".into(), json!(true));
        out.insert("host".into(), json!(true));
    } else {
        return Err(p.bad(format!("`id`: there is no command `{id}`")));
    }
    out.insert("help".into(), json!(crate::help::text(id)));
    Ok(Value::Object(out))
}
