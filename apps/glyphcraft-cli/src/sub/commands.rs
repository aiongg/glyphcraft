//! `glyphcraft-cli commands`: the engine's command catalogue, or with `--cli` the subcommands.

use super::Subcommand;
use super::completion;
use crate::args::{self, GLOBAL, OptSpec};
use crate::io::{Failure, Outcome, execute, out, usage};
use glyphcraft_engine::Session;
use serde_json::{Value, json};

pub const SUBCOMMAND: Subcommand =
    Subcommand { name: "commands", summary: "Print the command catalogue as JSON", usage: USAGE, options: OPTIONS, actions: &[], run: commands };

const USAGE: &str = "\
  glyphcraft-cli commands [PATTERN] [--kind engine|ui] [--area AREA] [--describe ID] [--cli [--json]]
      Print the command catalogue as JSON (only commands whose id or label contains PATTERN).
      --kind keeps the engine commands or the window's shell commands (ui); --area keeps one parity
      area (`features`, `compile`, …). --describe ID prints one command in full: its parameter
      documentation, its inventory row's summary and an example call.
      --cli lists the subcommands instead (only those whose name or summary contains PATTERN):
      each one's engine command and actions as text, or with --json also their options, the
      common options and the options of `help`, as one JSON document.
";

const OPTIONS: &[OptSpec] = &[
    OptSpec::value("kind", "KIND", "", "only engine commands or only ui (window shell) commands"),
    OptSpec::value("area", "AREA", "", "only the commands of one parity area"),
    OptSpec::value("describe", "ID", "", "print one command in full: parameters, summary and an example call"),
    OptSpec::switch("cli", false, "list the subcommands and the engine command each one runs"),
    OptSpec::switch("json", false, "with --cli, print JSON instead of text (the catalogue is always JSON)"),
];

/// The engine command behind each subcommand and action that runs one: the `command` field of
/// its row in `spec/inventory/20-cli.toml`, in the order of the rows.
pub(super) const ENGINE_COMMANDS: &[(&str, &str)] = &[
    ("compile", "font.compile"),
    ("dump", "font.dumpTables"),
    ("info", "font.inspect"),
    ("tables list", "tables.list"),
    ("tables extract", "tables.extract"),
    ("tables add", "tables.add"),
    ("tables delete", "tables.delete"),
    ("tables edit", "tables.edit"),
    ("tables copy", "tables.add"),
    ("tables checksum", "tables.checksum"),
    ("tables import", "tables.importTtx"),
    ("tables reorder", "tables.reorder"),
    ("glyphs list", "font.listGlyphs"),
    ("glyphs rename", "font.renameGlyphs"),
    ("glyphs reorder", "font.reorderGlyphs"),
    ("metrics", "font.reportMetrics"),
    ("convert", "font.convert"),
    ("subset", "font.subset"),
    ("instance", "font.instantiate"),
    ("merge", "font.merge"),
    ("transform", "font.transform"),
    ("optimize", "font.optimize"),
    ("collection list", "collection.list"),
    ("collection pack", "collection.pack"),
    ("collection unpack", "collection.unpack"),
    ("woff compress", "woff.compress"),
    ("woff decompress", "woff.decompress"),
    ("diff", "font.diff"),
    ("outlines remove-overlaps", "outlines.removeOverlaps"),
    ("outlines direction", "outlines.correctDirection"),
    ("outlines extremes", "outlines.addExtremes"),
    ("outlines round", "outlines.roundCoordinates"),
    ("outlines to-quadratic", "outlines.convertCurves"),
    ("outlines to-cubic", "outlines.convertCurves"),
    ("outlines componentize", "outlines.componentize"),
    ("outlines decompose", "outlines.decompose"),
    ("autohint", "autohint.ps.run"),
    ("stems", "autohint.ps.reportStems"),
    ("dehint", "hints.remove"),
    ("check", "audit.run"),
    ("check outlines", "audit.checkOutlines"),
    ("check family", "audit.compareFamily"),
    ("check interpolation", "audit.checkInterpolation"),
    ("proof", "font.proof"),
    ("features list", "layout.listFeatures"),
    ("features compile", "layout.compileFeatures"),
    ("features decompile", "layout.decompileFeatures"),
    ("features lint", "layout.lintFeatures"),
    ("features convert", "layout.convertSyntax"),
    ("features normalize", "layout.normalize"),
    ("features freeze", "font.freezeFeatures"),
    ("variations build-avar", "variations.buildAvar"),
    ("variations plan-avar", "variations.planAvar"),
    ("variations map", "variations.mapCoordinates"),
    ("variations build-hvar", "variations.buildHvar"),
    ("variations model", "variations.describeModel"),
    ("variations reachable", "variations.reachable"),
    ("variations analyze", "variations.analyzeAvar"),
    ("variations plot", "variations.plot"),
    ("commands", "commands.list"),
    ("tables show", "tables.show"),
    ("sources diff", "source.diff"),
    ("sources merge", "source.merge"),
    ("extensions list", "pluginManager.list"),
    ("extensions install", "pluginManager.install"),
    ("extensions update", "pluginManager.reloadIndexes"),
    ("extensions remove", "pluginManager.remove"),
];

/// The engine command the subcommand or action `id` (`tables list`) runs.
fn engine_command(id: &str) -> Option<&'static str> {
    ENGINE_COMMANDS.iter().find(|(i, _)| *i == id).map(|(_, command)| *command)
}

fn commands(args: &[String]) -> Outcome {
    let parsed = args::parse(OPTIONS, args)?;
    if parsed.help {
        return out(&super::help(&SUBCOMMAND));
    }
    let pattern = match parsed.positional.as_slice() {
        [] => None,
        [pattern] => Some(pattern.as_str()),
        _ => return Err(usage("commands takes at most one PATTERN")),
    };
    let narrowing = ["kind", "area"].into_iter().filter(|o| parsed.value(o).is_some()).collect::<Vec<_>>();
    let describes = parsed.value("describe").is_some();
    if parsed.switch("cli") && (describes || !narrowing.is_empty()) {
        return Err(usage("--cli lists the subcommands; --kind, --area and --describe are about the engine's commands"));
    }
    if describes && (pattern.is_some() || !narrowing.is_empty()) {
        return Err(usage("--describe prints one command: leave out PATTERN, --kind and --area"));
    }
    if parsed.switch("cli") {
        return if parsed.switch("json") { print_json(&cli_list(pattern)) } else { print_cli(pattern) };
    }
    let kind = parsed.value("kind").filter(|k| !k.is_empty());
    if let Some(kind) = kind
        && kind != "engine"
        && kind != "ui"
    {
        return Err(usage(format!("--kind takes engine or ui, not `{kind}`")));
    }
    let area = parsed.value("area").filter(|a| !a.is_empty());
    if let Some(id) = parsed.value("describe").filter(|d| !d.is_empty()) {
        return print_json(&describe(id)?);
    }
    let list = execute(&mut Session::new(), "commands.list", &json!({"pattern": pattern}))?;
    if kind.is_none() && area.is_none() {
        return print_json(&list);
    }
    print_json(&json!({"commands": narrowed(&list, pattern, kind, area)}))
}

/// The inventory's command rows, as `build.rs` read them.
fn index() -> Vec<Value> {
    serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/commands_index.json"))).unwrap_or_default()
}

fn row_str<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// The commands of `list` (the engine's registry) and the window's shell commands, narrowed by
/// `pattern`, `kind` and `area`. Each entry gets its `kind` and `area` from the inventory; a
/// registered command without a row is an engine command with no area.
fn narrowed(list: &Value, pattern: Option<&str>, kind: Option<&str>, area: Option<&str>) -> Vec<Value> {
    let rows = index();
    let row = |id: &str| rows.iter().find(|r| row_str(r, "id") == id);
    let mut commands: Vec<Value> = list.get("commands").and_then(Value::as_array).cloned().unwrap_or_default();
    for entry in &mut commands {
        let found = row(row_str(entry, "id"));
        if let Some(map) = entry.as_object_mut() {
            map.insert("kind".into(), json!("engine"));
            map.insert("area".into(), found.map_or(Value::Null, |r| json!(row_str(r, "area"))));
        }
    }
    let pattern = pattern.map(str::to_lowercase);
    let known: Vec<String> = commands.iter().map(|c| row_str(c, "id").to_string()).collect();
    for r in rows.iter().filter(|r| row_str(r, "kind") == "ui" && !known.iter().any(|k| k == row_str(r, "id"))) {
        let hit = pattern.as_deref().is_none_or(|p| row_str(r, "id").to_lowercase().contains(p) || row_str(r, "label").to_lowercase().contains(p));
        if hit {
            commands.push(json!({
                "id": row_str(r, "id"), "label": row_str(r, "label"), "menu": r.get("menu"),
                "shortcut": (!row_str(r, "shortcut").is_empty()).then(|| row_str(r, "shortcut")),
                "params": row_str(r, "params"), "kind": "ui", "area": row_str(r, "area"),
            }));
        }
    }
    commands.retain(|c| kind.is_none_or(|k| row_str(c, "kind") == k) && area.is_none_or(|a| row_str(c, "area") == a));
    commands
}

/// One command in full: its registry entry (or, for a window command, its inventory row), the
/// row's summary, and an example call.
fn describe(id: &str) -> Result<Value, Failure> {
    let list = execute(&mut Session::new(), "commands.list", &json!({}))?;
    let mut all = narrowed(&list, None, None, None);
    let Some(pos) = all.iter().position(|c| row_str(c, "id") == id) else {
        let near: Vec<&str> = all.iter().map(|c| row_str(c, "id")).filter(|c| c.to_lowercase().contains(&id.to_lowercase())).take(8).collect();
        let hint = if near.is_empty() { String::new() } else { format!("; similar: {}", near.join(", ")) };
        return Err(usage(format!("no command `{id}`{hint}")));
    };
    let mut entry = all.swap_remove(pos);
    let rows = index();
    let summary = rows.iter().find(|r| row_str(r, "id") == id).map(|r| row_str(r, "summary").to_string()).filter(|s| !s.is_empty());
    let params = example_params(row_str(&entry, "params"));
    let engine = row_str(&entry, "kind") == "engine";
    if let Some(map) = entry.as_object_mut() {
        map.insert("summary".into(), json!(summary));
        map.insert("example".into(), if engine {
            json!({
                "cli": format!("glyphcraft-cli run --cmd {id} --params '{params}'"),
                "control": {"id": 1, "method": "engine.execute", "params": {"command": id, "params": params}},
            })
        } else {
            json!({"control": {"id": 1, "method": "engine.execute", "params": {"command": id, "params": params}}, "note": "a window command: it runs in the app"})
        });
    }
    Ok(entry)
}

/// An example parameter object from a command's parameter documentation (`{a: path, b?: number} → …`):
/// each required key with a placeholder naming its type. Optional keys and alternatives (`a?: … | b?: …`)
/// are left out; the text of a documentation that does not start with `{` gives `{}`.
fn example_params(doc: &str) -> Value {
    let Some(body) = doc.trim_start().strip_prefix('{') else { return json!({}) };
    let mut depth = 0i32;
    let mut end = body.len();
    for (i, c) in body.char_indices() {
        match c {
            '{' | '[' | '(' => depth += 1,
            '}' | ']' | ')' if depth == 0 => {
                end = i;
                break;
            }
            '}' | ']' | ')' => depth -= 1,
            _ => {}
        }
    }
    let inner = body.get(..end).unwrap_or_default();
    let mut items = Vec::new();
    let (mut depth, mut start) = (0i32, 0usize);
    for (i, c) in inner.char_indices() {
        match c {
            '{' | '[' | '(' => depth += 1,
            '}' | ']' | ')' => depth -= 1,
            ',' if depth == 0 => {
                items.push(inner.get(start..i).unwrap_or_default());
                start = i + 1;
            }
            _ => {}
        }
    }
    items.push(inner.get(start..).unwrap_or_default());
    let mut map = serde_json::Map::new();
    for item in items {
        let Some((key, ty)) = item.split_once(':') else { continue };
        let key = key.trim();
        if key.is_empty() || key.ends_with('?') || key.contains(char::is_whitespace) {
            continue;
        }
        let ty = ty.split(" | ").next().unwrap_or_default().trim();
        map.insert(key.to_string(), json!(format!("<{ty}>")));
    }
    Value::Object(map)
}

/// A listing, without the keys a result has.
fn print_json(list: &Value) -> Outcome {
    out(&serde_json::to_string_pretty(list).map_err(|e| Failure::Failed(e.to_string()))?)
}

/// Whether the subcommand matches `pattern`: its name or summary contains it, ignoring case.
fn matches(sub: &Subcommand, pattern: Option<&str>) -> bool {
    pattern.map(str::to_lowercase).is_none_or(|p| sub.name.contains(&p) || sub.summary.to_lowercase().contains(&p))
}

/// The subcommands as JSON: name, summary, engine command, actions with theirs, and the options
/// each accepts (from its option table and its usage text); then the common options and the
/// options of `help`.
fn cli_list(pattern: Option<&str>) -> Value {
    let model = completion::model(super::ALL);
    let subcommands: Vec<Value> = model
        .iter()
        .zip(super::ALL)
        .filter(|(_, sub)| matches(sub, pattern))
        .map(|(entry, sub)| {
            let actions: Vec<Value> =
                sub.actions.iter().map(|a| json!({"name": a, "command": engine_command(&format!("{} {a}", sub.name))})).collect();
            json!({
                "name": sub.name,
                "summary": sub.summary,
                "command": engine_command(sub.name),
                "actions": actions,
                "behaviours": crate::behaviours::row(sub.name, &entry.opts.iter().filter_map(completion::Opt::long_name).collect::<Vec<_>>()),
                "options": entry.opts.iter().map(completion::Opt::to_json).collect::<Vec<_>>(),
            })
        })
        .collect();
    let common: Vec<Value> = GLOBAL.iter().map(|spec| completion::from_spec(spec).to_json()).collect();
    let help: Vec<Value> = crate::HELP_OPTIONS.iter().map(|spec| completion::from_spec(spec).to_json()).collect();
    json!({"subcommands": subcommands, "common_options": common, "help_options": help})
}

/// The subcommands as text: name, engine command (`(shell)` for none) and summary, then each
/// action with its engine command.
fn print_cli(pattern: Option<&str>) -> Outcome {
    for sub in super::ALL.iter().filter(|sub| matches(sub, pattern)) {
        out(&format!("{:<12} {:<28} {}", sub.name, engine_command(sub.name).unwrap_or("(shell)"), sub.summary))?;
        for action in sub.actions {
            out(&format!("  {action:<10} {}", engine_command(&format!("{} {action}", sub.name)).unwrap_or("(shell)")))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_parameters_name_the_required_keys() {
        assert_eq!(example_params("{file: path, glyphs?: [names], n: number} → {x}"), json!({"file": "<path>", "n": "<number>"}));
        assert_eq!(example_params("{} → {}"), json!({}));
        assert_eq!(example_params("no params"), json!({}));
    }

    /// The shell commands come from the inventory rows; the registry's commands are engine ones.
    #[test]
    fn kind_and_area_narrow_the_catalogue() {
        let list = execute(&mut Session::new(), "commands.list", &json!({})).unwrap();
        let ui = narrowed(&list, None, Some("ui"), None);
        assert!(ui.iter().all(|c| c["kind"] == "ui"), "{ui:?}");
        let engine = narrowed(&list, None, Some("engine"), None);
        assert!(engine.iter().all(|c| c["kind"] == "engine") && !engine.is_empty());
        if let Some(area) = engine.iter().find_map(|c| c["area"].as_str().map(str::to_string)) {
            assert!(narrowed(&list, None, None, Some(&area)).iter().all(|c| c["area"] == area.as_str()));
        }
    }

    /// The table follows the inventory, so `help` and `commands --cli` name the right commands.
    #[test]
    fn engine_commands_match_the_inventory() {
        let text = include_str!("../../../../spec/inventory/20-cli.toml");
        let mut expected = Vec::new();
        for block in text.split("\n[[").filter(|b| b.starts_with("cli]]")) {
            let field = |key: &str| block.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(" = \"")?.strip_suffix('"'));
            let (Some(id), Some(command)) = (field("id"), field("command")) else { continue };
            if !command.is_empty() {
                expected.push((id, command));
            }
        }
        assert_eq!(ENGINE_COMMANDS, expected.as_slice());
    }

    #[test]
    fn the_cli_listing_names_subcommands_actions_and_options() {
        let list = cli_list(None);
        let subs = list["subcommands"].as_array().unwrap();
        assert_eq!(subs.len(), super::super::ALL.len());
        let compile = subs.iter().find(|s| s["name"] == "compile").unwrap();
        assert_eq!(compile["command"], "font.compile");
        assert!(compile["options"].as_array().unwrap().iter().any(|o| o["long"] == "format"), "options come from the usage text too");
        let tables = subs.iter().find(|s| s["name"] == "tables").unwrap();
        assert!(tables["command"].is_null(), "a multi-action subcommand runs its actions' commands");
        assert!(tables["actions"].as_array().unwrap().iter().any(|a| a["name"] == "list" && a["command"] == "tables.list"));
        assert!(list["common_options"].as_array().unwrap().iter().any(|o| o["long"] == "jobs" && o["short"] == "j"));
        assert!(list["help_options"].as_array().unwrap().iter().any(|o| o["long"] == "all"));
        // `features` keeps its options per action; `--in-place` is in none of its usage lines.
        let features = subs.iter().find(|s| s["name"] == "features").unwrap();
        for behaviour in ["face", "json", "in-place"] {
            assert_eq!(features["behaviours"][behaviour], true, "{behaviour}");
        }
        let narrowed = cli_list(Some("TABLES"));
        assert!(narrowed["subcommands"].as_array().unwrap().iter().all(|s| s["name"] != "compile"), "PATTERN narrows the list");
    }
}
