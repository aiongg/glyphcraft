//! The live-preview tools of a headless session: `interaction_begin`, `interaction_preview`, `interaction_commit` and
//! `interaction_cancel`. Each calls the `interaction.*` method of the same name ([`crate::Server::interaction`]): an
//! agent previews a command as a dialog or a drag does, as often as it likes, and keeps the last preview as one undo
//! step or drops it. A read-only server neither lists nor runs them; the running app drives its own previews.

use serde_json::{Value, json};

use crate::{LogLevel, Server};

/// Each tool with the method it calls.
const TOOLS: &[(&str, &str)] = &[
    ("interaction_begin", "interaction.begin"),
    ("interaction_preview", "interaction.preview"),
    ("interaction_commit", "interaction.commit"),
    ("interaction_cancel", "interaction.cancel"),
];

pub(crate) fn list() -> Vec<Value> {
    TOOLS.iter().map(|(name, _)| definition(name)).collect()
}

/// Runs a live-preview tool and returns its MCP content. `None`: `name` is not one.
pub(crate) fn call(server: &mut Server, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
    let (_, method) = TOOLS.iter().find(|(n, _)| *n == name)?;
    if server.backend.has_app() {
        return Some(Err(format!(
            "`{name}` needs a headless session: the running app drives its own previews from its dialogs and drags; run the command with run_command"
        )));
    }
    let args = if args.is_null() { json!({}) } else { args.clone() };
    let result = server.interaction(method, &args);
    match &result {
        Ok(_) => server.log(LogLevel::Info, json!({"tool": name, "ok": true})),
        Err(e) => server.log(LogLevel::Warning, json!({"tool": name, "error": e})),
    }
    Some(result.map(|value| vec![json!({"type": "text", "text": value.to_string()})]))
}

fn definition(name: &str) -> Value {
    let state = "The reply also holds running, label, and the active document's index and revision.";
    let (description, properties, required): (String, Value, &[&str]) = match name {
        "interaction_begin" => (
            format!(
                "Start a live preview on the active document, as a dialog or a drag does: interaction_preview then runs commands on the font as it is now, each replacing the one before, and interaction_commit keeps the last as one undo step named label. One runs at a time. {state}"
            ),
            json!({"label": {"type": "string", "description": "The undo step's name, such as Scale."}}),
            &["label"],
        ),
        "interaction_preview" => (
            format!(
                "Run an editing command on the font as it was when the interaction began, replacing the previous preview, without an undo step. A preview that fails changes nothing. Returns the command's result in result. {state}"
            ),
            json!({"command": {"type": "string", "description": "An editing command id, such as transform.scale."}, "params": {"type": "object", "description": "Its parameters."}}),
            &["command"],
        ),
        "interaction_commit" => (
            format!(
                "End the interaction, keeping the last preview as one undo step; changed is false when the font ended as it began. A command whose preview left out a check that takes long runs once more with it; result is its reply then. {state}"
            ),
            json!({}),
            &[],
        ),
        _ => (format!("End the interaction and put the font back as it was when it began. {state}"), json!({}), &[]),
    };
    json!({"name": name, "description": description, "inputSchema": {"type": "object", "properties": properties, "required": required}})
}
