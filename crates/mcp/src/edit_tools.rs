//! The editing tools of a headless session: `edit_tool_select`, `edit_tool_list`, `edit_pointer`, `edit_key`,
//! `edit_selection` and `edit_command`. Each calls the `edit.*` method of the same name on the backend
//! ([`glyphcraft_editing::ToolSession`]), so an agent draws with the pointer tools without a window.
//!
//! The pointer and the keyboard reach commands the policy cannot name before they run, so a restricted server
//! (`--read-only`, `--allow`, `--deny`) neither lists nor runs `edit_pointer` and `edit_key`.

use serde_json::{Value, json};

use crate::{LogLevel, Server};

/// What a tool can change, which decides how a restricted server treats it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// Changes what the tools edit or select, never the font.
    Safe,
    /// Acts like the mouse and the keyboard.
    Input,
}

/// Each tool with the `edit.*` method it calls.
const TOOLS: &[(&str, &str, Reach)] = &[
    ("edit_tool_select", "edit.tool.select", Reach::Safe),
    ("edit_tool_list", "edit.tool.list", Reach::Safe),
    ("edit_pointer", "edit.pointer", Reach::Input),
    ("edit_key", "edit.key", Reach::Input),
    ("edit_selection", "edit.selection", Reach::Safe),
    ("edit_command", "edit.command", Reach::Safe),
];

/// The tools a server offers: all of them, or without the input tools when `restricted`.
pub(crate) fn list(restricted: bool) -> Vec<Value> {
    TOOLS.iter().filter(|(_, _, reach)| !(restricted && *reach == Reach::Input)).map(|(name, _, _)| definition(name)).collect()
}

/// Runs an editing tool and returns its MCP content. `None`: `name` is not one.
pub(crate) fn call(server: &mut Server, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
    let (_, method, reach) = TOOLS.iter().find(|(n, _, _)| *n == name)?;
    if !server.backend.has_edit() {
        return Some(Err(format!("`{name}` needs a headless session; with the running app use `pointer` and `key`")));
    }
    if *reach == Reach::Input && server.policy.is_restricted() {
        let reason = format!(
            "`{name}` acts like the mouse and keyboard, which can run commands this server's restrictions cannot check first; use run_command"
        );
        server.log(LogLevel::Warning, json!({"tool": name, "refused": reason}));
        server.backend.record_error(&format!("`{name}` refused: {reason}"));
        return Some(Err(reason));
    }
    let args = if args.is_null() { json!({}) } else { args.clone() };
    let result = server.backend.edit(method, &args);
    match &result {
        Ok(_) => server.log(LogLevel::Info, json!({"tool": name, "ok": true})),
        Err(e) => server.log(LogLevel::Warning, json!({"tool": name, "error": e})),
    }
    Some(result.map(|value| vec![json!({"type": "text", "text": value.to_string()})]))
}

fn definition(name: &str) -> Value {
    let mods = json!({"type": "array", "items": {"type": "string", "enum": ["shift", "alt", "cmd", "ctrl"]}, "description": "Modifier keys held."});
    let view = json!({"type": "object", "description": "The canvas camera the tools measure with; kept for later requests. scale: screen points per font unit (hit and snap distances are screen points, default scale 1); origin: [x, y] where the font origin sits on screen; size: [width, height] of the canvas in screen points (Zoom to a rectangle needs it); display: the same switches as edit_selection's options."});
    let (description, properties, required): (&str, Value, &[&str]) = match name {
        "edit_tool_select" => (
            "Make a pointer tool current (edit_tool_list names them); a gesture in progress is cancelled. Returns the tools' state and the tool before in previous.",
            json!({"tool": {"type": "string", "description": "A tool id, such as select, draw, rectangle, ellipse or knife."}}),
            &["tool"],
        ),
        "edit_tool_list" => ("List the pointer tools: id, label, shortcut, group, and the active one.", json!({}), &[]),
        "edit_pointer" => (
            "Drive the active pointer tool like the mouse on the edited glyph (edit_selection names it). Events run in order; a drag is one undo step and Escape (edit_key) cancels it. Positions are font units. Returns the tool, whether a gesture is unfinished (busy), the open interaction, the selection, what the canvas would draw for the tool (overlays and badges), and the errors of commands that failed.",
            json!({"events": {"type": "array", "description": "At most 10,000 events.", "items": {"type": "object", "required": ["kind", "x", "y"], "properties": {
                "kind": {"type": "string", "enum": ["down", "drag", "up", "move", "doubleclick"], "description": "move is hover; send doubleclick after the two clicks' down and up."},
                "x": {"type": "number"},
                "y": {"type": "number"},
                "mods": mods
            }}}, "view": view}),
            &["events"],
        ),
        "edit_key" => (
            "Press a key for the active pointer tool and the Edit View keys: tool letters, arrows, Delete, Escape. Returns the tools' state, handled (false for a key no tool takes) and command (the command a menu shortcut ran, else null).",
            json!({
                "key": {"type": "string", "description": "A key name such as v, ArrowLeft, Delete or Escape."},
                "mods": mods,
                "action": {"type": "string", "enum": ["tap", "press", "release"], "description": "Default tap."},
                "menuShortcuts": {"type": "boolean", "description": "A pressed key no tool takes runs the command whose shortcut it is in the edit view (the user's own, else the built-in one), on the selection. Default false."},
                "view": view
            }),
            &["key"],
        ),
        "edit_command" => (
            "Change which objects are selected, or which paths are focused, on the edited glyph (edit_selection names it). Never changes the font. Returns the tools' state, with selection and focus.",
            json!({
                "id": {"type": "string", "enum": glyphcraft_editing::commands::IDS, "description": "The command."},
                "params": {"type": "object", "description": "selection.set: points ([[shape, node]]), shapes, anchors, guides, annotations, mode (replace, add, remove or toggle). selection.selectInRegion: rect ([x, y, width, height]) with angle (degrees, about (x, y)), or polygon ([[x, y]]); nodesOnly, components, mode. edit.recallSelection: name. path.focusOnSelectedPath: shapes (default the paths with a selected point). The others take none. glyph and layer, where given, must name what is edited (path.clearFocusOnPaths ignores them)."}
            }),
            &["id"],
        ),
        _ => (
            "Name what the pointer tools edit and select: the glyph (default the font's first), its layer, the master and the side, and optionally replace the selection (points as [shape, node], shapes, anchors, guides) or clear it. Without arguments it reads the state. Changing the glyph, layer or side empties the selection. Returns the tools' state.",
            json!({
                "glyph": {"type": ["string", "null"], "description": "The glyph to edit."},
                "layer": {"type": ["string", "null"], "description": "The layer id; default the glyph's layer of the master."},
                "master": {"type": ["string", "null"], "description": "The current master's id."},
                "side": {"type": "string", "enum": ["foreground", "background"]},
                "selection": {"type": "object", "description": "The new selection, as the commands take targets: points, shapes, anchors, guides, annotations."},
                "clear": {"type": "boolean", "description": "Empty the selection."},
                "options": {"type": "object", "description": "View switches the tools read; the ones not named stay: lockOutline (the tools' outline edits are dropped and errors say so), tunniLines, boundingBox (true or false), reference ([x, y] font units or null: the Rotate and Scale reference point), ttDirection (vertical or horizontal), showHints (true or false: PostScript hint marks can be picked and dragged with the Select tool), hoiAxis (an axis tag: the Higher-Order Interpolation tool's axis; ttDirection and hoiAxis follow hint.tt.toggleDirection and hoi.selectAxis until given, and again after null), showImage (true or false, true at the start: placed images take presses), masterCompatibility (true or false: compatibility line ends can be dragged to swap shapes), slide (true or false: arrow keys slide the one selected on-curve node along its outline)."},
                "view": view
            }),
            &[],
        ),
    };
    json!({"name": name, "description": description, "inputSchema": {"type": "object", "properties": properties, "required": required}})
}
