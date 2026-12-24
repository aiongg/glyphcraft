//! Task-level tools: `open_font`, `draw_path`, `set_metrics` and `export_font`. Each one turns its
//! arguments into one engine command, or one `command.batch` when it needs several steps, and runs
//! it through [`Server::run_command`], so the policy, the automation roots and the event log treat it
//! as the equivalent `run_command` call. A tool is one undo step and one transaction: when a step
//! fails, nothing changed.

use serde_json::{Map, Value, json};

use crate::Server;

/// The most paths one `draw_path` call draws.
const MAX_PATHS: usize = 1_000;

/// The tools' names, for dispatch.
pub const NAMES: [&str; 4] = ["open_font", "draw_path", "set_metrics", "export_font"];

pub fn list() -> Value {
    json!([
        {
            "name": "open_font",
            "description": "Open a font file (a GlyphCraft source, Glyphs file, UFO, designspace or compiled font) as the active document. Same as run_command file.open; list_commands shows its other options.",
            "inputSchema": {"type": "object", "required": ["path"], "properties": {
                "path": {"type": "string", "description": "The file or folder to open."},
                "face": {"type": "integer", "minimum": 0, "description": "The member of a font collection."},
                "keepGlyphNames": {"type": "boolean", "description": "Whether glyphs keep the file's names or get nice names. By default a UFO or designspace keeps them and a compiled font gets nice names."}
            }}
        },
        {
            "name": "draw_path",
            "description": "Draw one or more paths in a glyph of the active document, as one undo step. A path is a list of nodes {x, y, type?: line|curve|qcurve|offcurve, smooth?} in path direction, with two offcurve nodes before each curve node. Same as path.addPath, repeated.",
            "inputSchema": {"type": "object", "required": ["glyph"], "properties": {
                "glyph": {"type": "string", "description": "The glyph name; a glyph that does not exist is refused."},
                "nodes": {"type": "array", "items": {"type": "object"}, "description": "The nodes of one path."},
                "closed": {"type": "boolean", "description": "Whether the path is closed (default true); with `nodes`."},
                "paths": {"type": "array", "items": {"type": "object", "required": ["nodes"], "properties": {"nodes": {"type": "array", "items": {"type": "object"}}, "closed": {"type": "boolean"}}}, "description": "Several paths in place of `nodes`."},
                "layer": {"type": "string", "description": "A layer id (default: the first master's layer)."},
                "side": {"type": "string", "enum": ["foreground", "background"]}
            }}
        },
        {
            "name": "set_metrics",
            "description": "Set the units per em and the alignment metrics of masters (ascender, cap height, x-height, descender, … by name) as one undo step. Same as font.info.set and font.master.set.",
            "inputSchema": {"type": "object", "properties": {
                "unitsPerEm": {"type": "integer", "description": "Units per em, 16 to 16384; outlines are not scaled."},
                "master": {"type": ["string", "integer"], "description": "A master's id, name or index (default: the first master)."},
                "metrics": {"type": "object", "description": "{metric name: {position?: number, zone?: number}}; a plain number is a position."}
            }}
        },
        {
            "name": "export_font",
            "description": "Compile the active document to static fonts and write them. An instance with incompatible layers stops the export unless strict is false. Same as file.exportStatic; the files stay inside the server's write root.",
            "inputSchema": {"type": "object", "required": ["destination"], "properties": {
                "destination": {"type": "string", "description": "A folder, or one file path ending in .ttf, .otf, .woff or .woff2."},
                "outlines": {"type": "string", "enum": ["truetype", "cff"]},
                "containers": {"type": "array", "items": {"type": "string", "enum": ["plain", "woff", "woff2"]}},
                "instances": {"type": "array", "items": {"type": "string"}},
                "removeOverlap": {"type": "boolean"},
                "autohint": {"type": "boolean"},
                "strict": {"type": "boolean", "description": "false: skip an instance with incompatible layers instead of stopping the export (default true)."},
                "timestamp": {"type": ["integer", "string"], "description": "Seconds since the Unix epoch for the head table (default: now)."}
            }}
        }
    ])
}

/// Runs the task tool `name`; `None` when `name` is not one.
pub fn call(server: &mut Server, name: &str, args: &Value) -> Option<Result<Value, String>> {
    let result = match name {
        "open_font" => open_font(server, args),
        "draw_path" => draw_path(server, args),
        "set_metrics" => set_metrics(server, args),
        "export_font" => export_font(server, args),
        _ => return None,
    };
    // A bad call is a refusal the event log records, as for `list_events`.
    Some(result.map_err(|e| match e {
        Failure::Argument(message) => server.refuse(format!("`{name}`: {message}")),
        Failure::Command(message) => message,
    }))
}

enum Failure {
    /// The arguments are wrong; no command ran.
    Argument(String),
    /// The command ran or was refused, with this reason.
    Command(String),
}

fn bad(message: impl Into<String>) -> Failure {
    Failure::Argument(message.into())
}

fn object<'a>(args: &'a Value, allowed: &[&str]) -> Result<&'a Map<String, Value>, Failure> {
    let map = match args {
        Value::Object(map) => map,
        Value::Null => return Err(bad("arguments are required")),
        _ => return Err(bad("the arguments must be an object")),
    };
    match map.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(unknown) => Err(bad(format!("unknown argument `{unknown}`; it takes {}", allowed.join(", ")))),
        None => Ok(map),
    }
}

/// Copies the named arguments that are present into the parameters of a command.
fn pick(from: &Map<String, Value>, keys: &[&str]) -> Map<String, Value> {
    keys.iter().filter_map(|k| from.get(*k).map(|v| ((*k).to_string(), v.clone()))).collect()
}

fn run(server: &mut Server, command: &str, params: Map<String, Value>) -> Result<Value, Failure> {
    server.run_command(command, &Value::Object(params)).map_err(Failure::Command)
}

fn batch(server: &mut Server, label: &str, steps: Vec<Value>) -> Result<Value, Failure> {
    let params = json!({"label": label, "steps": steps});
    let reply = server.run_command("command.batch", &params).map_err(Failure::Command)?;
    Ok(reply)
}

fn open_font(server: &mut Server, args: &Value) -> Result<Value, Failure> {
    let map = object(args, &["path", "face", "keepGlyphNames"])?;
    if !map.get("path").is_some_and(Value::is_string) {
        return Err(bad("`path` (a file or folder) is required"));
    }
    run(server, "file.open", pick(map, &["path", "face", "keepGlyphNames"]))
}

fn draw_path(server: &mut Server, args: &Value) -> Result<Value, Failure> {
    let map = object(args, &["glyph", "nodes", "closed", "paths", "layer", "side"])?;
    if !map.get("glyph").is_some_and(Value::is_string) {
        return Err(bad("`glyph` (a glyph name) is required"));
    }
    let common = pick(map, &["glyph", "layer", "side"]);
    let paths: Vec<Map<String, Value>> = match (map.get("nodes"), map.get("paths")) {
        (Some(_), Some(_)) => return Err(bad("give `nodes` or `paths`, not both")),
        (None, None) => return Err(bad("`nodes` (one path) or `paths` (several) is required")),
        (Some(_), None) => vec![pick(map, &["nodes", "closed"])],
        (None, Some(Value::Array(list))) => {
            if list.is_empty() || list.len() > MAX_PATHS {
                return Err(bad(format!("`paths` holds 1 to {MAX_PATHS} paths, found {}", list.len())));
            }
            let mut paths = Vec::with_capacity(list.len());
            for path in list {
                let one = object(path, &["nodes", "closed"])?;
                paths.push(pick(one, &["nodes", "closed"]));
            }
            paths
        }
        (None, Some(_)) => return Err(bad("`paths` must be a list")),
    };
    let steps: Vec<Value> = paths
        .into_iter()
        .map(|path| {
            let mut params = common.clone();
            params.extend(path);
            json!({"command": "path.addPath", "params": params})
        })
        .collect();
    let reply = batch(server, "Draw Path", steps)?;
    // One result per path, as path.addPath answers.
    Ok(json!({"paths": reply.get("results").cloned().unwrap_or(Value::Array(Vec::new()))}))
}

fn set_metrics(server: &mut Server, args: &Value) -> Result<Value, Failure> {
    let map = object(args, &["unitsPerEm", "master", "metrics"])?;
    let mut steps = Vec::new();
    if let Some(upm) = map.get("unitsPerEm") {
        steps.push(json!({"command": "font.info.set", "params": {"values": {"unitsPerEm": upm}}}));
    }
    if let Some(metrics) = map.get("metrics") {
        let Value::Object(list) = metrics else { return Err(bad("`metrics` must be an object {metric name: {position?, zone?}}")) };
        let master = map.get("master").cloned().unwrap_or(json!(0));
        // A plain number is a position.
        let spelled: Map<String, Value> =
            list.iter().map(|(name, value)| (name.clone(), if value.is_number() { json!({"position": value}) } else { value.clone() })).collect();
        steps.push(json!({"command": "font.master.set", "params": {"masters": [master], "metrics": spelled}}));
    } else if map.contains_key("master") {
        return Err(bad("`master` names the master `metrics` applies to; give `metrics` too"));
    }
    if steps.is_empty() {
        return Err(bad("give `unitsPerEm` or `metrics`"));
    }
    let reply = batch(server, "Set Metrics", steps)?;
    Ok(json!({"results": reply.get("results").cloned().unwrap_or(Value::Array(Vec::new()))}))
}

fn export_font(server: &mut Server, args: &Value) -> Result<Value, Failure> {
    let keys = ["destination", "outlines", "containers", "instances", "removeOverlap", "autohint", "strict", "timestamp"];
    let map = object(args, &keys)?;
    if !map.get("destination").is_some_and(Value::is_string) {
        return Err(bad("`destination` (a folder or one font file) is required"));
    }
    run(server, "file.exportStatic", pick(map, &keys))
}
