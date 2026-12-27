//! The user's keyboard shortcuts: `settings.listShortcuts`, `settings.setShortcut`, `settings.removeShortcut` and
//! `settings.resetShortcut` (`crate::shortcuts`), and `shortcuts.resolve`, which names the command a key combination
//! runs. A combination another command has, or the system keeps, is answered with data and changes nothing, so a person
//! or an agent can decide. The window's commands are the list a window handed over, else `crate::window_commands`.

use glyphcraft_plugins::Kind;
use serde_json::{Map, Value, json};

use super::*;
use crate::EngineError;
use crate::params::Params;
use crate::settings::Reserved;
use crate::shortcuts::{
    Chord, Custom, MAX_CUSTOM, Place, Platform, arg_key, arg_name, arg_params, built_in, display, meet, read_arg, script_module, system,
};
use crate::window_commands::{self, WINDOW_COMMANDS};

/// Most entries whose command, macro or module is not there that `problems` names.
const MAX_GONE_NAMED: usize = 64;
/// Longest search text, in characters.
const MAX_SEARCH_CHARS: usize = 128;
/// Largest file of shortcuts read, in bytes.
const MAX_FILE_BYTES: usize = 1 << 20;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "settings.listShortcuts",
            "List Shortcuts",
            [],
            None,
            "{scope?: \"all\" | \"customized\" | \"menu\" | \"commands\" (default all; commands: what the open document allows now), search?: string, platform?: \"mac\" | \"windows\" | \"linux\" (default this one)} every command that can have a keyboard shortcut, under its menu or the area its id starts with: the engine's, then the window's (those commands.list {host: true} gives, unless a window handed over its own list), the tools' letters and the keys of one area; every macro of the Macros folder and every script module under Script and every filter module under Filter, each with the params (script.run {macro} or {module}, plugin.runFilter {id}) its shortcut runs. shortcut is the one it has now in Mac notation, display the same as menus on `platform` show it, default the built-in one on this platform (some differ on Windows and Linux, where Cmd is Ctrl); fixed ones cannot be changed, and params is what the row runs its command with; when says where it works; system says what the operating system does with the combination; problems names stored shortcuts that cannot be read and those whose macro or module is gone (kept, and listed) → {shortcuts: [{command, label, section, default, shortcut, display, customized, fixed?, params?, when?, system?}], problems: [string]}",
            always,
            list
        ),
        cmd!(
            "settings.setShortcut",
            "Set Shortcut",
            [],
            None,
            "{command: id, params?: {macro} or {module} for script.run, or {id} for plugin.runFilter (the shortcut of that macro, script module or filter module), shortcut: string in Mac notation (Cmd+Alt+K: at least one modifier and a key), replace?: bool} give a command a keyboard shortcut in place of its own. When another command that can get the same press has it, or the system keeps it, nothing changes and the reply says which (set false); with replace true it is taken from those commands, unless one of them is fixed → {command, params?, shortcut, set, conflicts: [{command, params?, label, fixed?}], system?}",
            always,
            set
        ),
        cmd!(
            "settings.removeShortcut",
            "Remove Shortcut",
            [],
            None,
            "{command: id, params?: object (as settings.setShortcut takes it)} take a command's keyboard shortcut away, so that no combination runs it → {command, params?, shortcut: null}",
            always,
            remove
        ),
        cmd!(
            "settings.resetShortcut",
            "Reset Shortcut",
            [],
            None,
            "{command?: id, params?: object (as settings.setShortcut takes it), replace?: bool} give a command its built-in keyboard shortcut back, or every command without one. When another command has the built-in shortcut now, nothing changes and conflicts names it, unless replace is true, which takes it back → {reset: [id, or {command, params} for a macro or a filter], conflicts: [{command, params?, label, fixed?}]}",
            always,
            reset
        ),
        cmd!(
            "settings.importShortcuts",
            "Import Shortcuts",
            [],
            None,
            "{path?: a file settings.exportShortcuts wrote, shortcuts?: [{command, params?, shortcut: string in Mac notation, or \"\" for none}] (exactly one of the two), keepParams?: bool} replace every keyboard shortcut of the user's own by this set; keepParams keeps the stored macro and filter shortcuts the set neither names nor takes the keys of. Entries that cannot be read, that the system keeps, or that a fixed key has are left out and named; one for a command this build does not have, or for a macro or filter module that is not there, is kept and named → {imported, problems: [string]}",
            always,
            import
        ).files(const { &[FileParam::read("path")] }),
        cmd!(
            "settings.exportShortcuts",
            "Export Shortcuts",
            [],
            None,
            "{path: string} write the keyboard shortcuts of the user's own as a JSON file → {path, exported}",
            always,
            export
        ).files(const { &[FileParam::write("path")] }).writes_files(),
        cmd!(
            query "shortcuts.resolve",
            "Resolve Shortcut",
            [],
            None,
            "{key: a key name (S, Return, Left, F5, +), cmd?: bool, ctrl?: bool, alt?: bool, shift?: bool, place?: \"fontView\" | \"editView\" | \"textMode\" (default editView), tool?: tool id (default select), platform?: \"mac\" | \"windows\" | \"linux\" (default this one; for display only)} the engine command a key combination runs there: the one whose shortcut, the user's own or else the built-in one, is that combination and whose when allows the place and the tool. A shortcut of the user's own comes before a built-in one, then the command whose when is narrowest. source says whose shortcut it is; display is the shortcut as menus on `platform` show it; system says what the operating system does with the combination, and blocked that no application receives it → {command, params? (what to run it with), label, shortcut, display, source: \"custom\" | \"builtin\", system?: {reason, blocked}} or {command: null, system?}",
            always,
            resolve_shortcut
        ),
    ]
}

/// Longest tool id `shortcuts.resolve` takes, in bytes.
const MAX_TOOL_BYTES: usize = 64;

/// The platform `platform` names, else this one: what `display` in a reply is written for.
pub fn requested_platform(p: &Params) -> Result<Platform> {
    match p.opt_str("platform")? {
        None => Ok(Platform::here()),
        Some(text) => Platform::parse(text).ok_or_else(|| p.bad("`platform` is mac, windows or linux")),
    }
}

/// The key combination of a `shortcuts.resolve` request.
fn requested_chord(p: &Params) -> Result<Chord> {
    let key = p.str("key")?.trim();
    if key.len() > 1 && key.contains('+') {
        return Err(p.bad("`key` is one key; give the modifiers as cmd, ctrl, alt and shift"));
    }
    let mut text = String::new();
    for (flag, name) in [("cmd", "Cmd+"), ("ctrl", "Ctrl+"), ("alt", "Alt+"), ("shift", "Shift+")] {
        if p.bool_or(flag, false)? {
            text.push_str(name);
        }
    }
    text.push_str(key);
    Chord::parse(&text).map_err(|e| p.bad(e))
}

fn resolve_shortcut(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("shortcuts.resolve", v)?;
    let chord = requested_chord(&p)?;
    let place = match p.opt_str("place")? {
        None => Place::EditView,
        Some(text) => Place::parse(text).ok_or_else(|| p.bad("`place` is fontView, editView or textMode"))?,
    };
    let tool = p.opt_str("tool")?.unwrap_or("select");
    if tool.len() > MAX_TOOL_BYTES {
        return Err(p.bad(format!("`tool` is a tool id of at most {MAX_TOOL_BYTES} bytes")));
    }
    let platform = requested_platform(&p)?;
    let custom = Custom::of(s.settings());
    let mut out = Map::new();
    match crate::shortcuts::resolve(&chord, &custom, place, tool) {
        Some(found) => {
            out.insert("command".into(), json!(found.command));
            let arg = found.params.as_ref().and_then(|params| read_arg(found.command, params).ok());
            let name = arg.and_then(|arg| installed(s, found.command, &arg));
            out.insert("label".into(), json!(name.map_or(found.label, |found| found.label)));
            if let Some(params) = found.params {
                out.insert("params".into(), params);
            }
            out.insert("display".into(), json!(display(&found.shortcut, platform)));
            out.insert("shortcut".into(), json!(found.shortcut));
            out.insert("source".into(), json!(if found.custom { "custom" } else { "builtin" }));
        }
        None => {
            out.insert("command".into(), Value::Null);
        }
    }
    if let Some(found) = system(&chord) {
        out.insert("system".into(), json!({"reason": found.reason, "blocked": found.blocked}));
    }
    Ok(Value::Object(out))
}

/// A command that can have a shortcut, or a key the window keeps.
struct Action {
    id: String,
    label: String,
    section: String,
    default: Option<String>,
    when: Option<&'static str>,
    menu: bool,
    fixed: bool,
    allowed: bool,
    /// What a numbered key runs its command with.
    params: Option<Value>,
    /// The macro, script module or filter module the shortcut runs ([`arg_key`]).
    arg: Option<String>,
    /// The macro or module is not there.
    gone: bool,
}

/// The section the tools' letters are listed under.
const TOOLS_SECTION: &str = "Tools";
/// The section the keys of one area and the numbered keys are listed under.
const AREA_SECTION: &str = "Keys of one area";

impl Action {
    /// A key that cannot be changed.
    fn fixed(id: String, label: &str, section: &str, key: &str) -> Action {
        Action {
            id,
            label: label.to_string(),
            section: section.to_string(),
            default: Some(key.to_string()),
            when: None,
            menu: false,
            fixed: true,
            allowed: true,
            params: None,
            arg: None,
            gone: false,
        }
    }

    fn customized(&self, custom: &Custom) -> bool {
        !self.fixed && custom.get_for(&self.id, self.arg.as_deref()).is_some()
    }

    /// Whether this is the command of `id` with `arg`.
    fn is(&self, id: &str, arg: Option<&str>) -> bool {
        self.id == id && self.arg.as_deref() == arg
    }

    fn shortcut(&self, custom: &Custom) -> Option<String> {
        if self.fixed { self.default.clone() } else { custom.shortcut_for(&self.id, self.arg.as_deref(), self.default.as_deref()) }
    }
}

/// The group a command without a menu row is listed under: the first part of its id, as a title.
fn area_title(id: &str) -> String {
    let area = id.split('.').next().unwrap_or_default();
    let mut out = String::new();
    for (at, c) in area.chars().enumerate() {
        match (at, c.is_uppercase()) {
            (0, _) => out.extend(c.to_uppercase()),
            (_, true) => out.extend([' ', c]),
            _ => out.push(c),
        }
    }
    out
}

fn section_of(id: &str, menu: &[&str]) -> String {
    if menu.is_empty() { area_title(id) } else { menu.join(" › ") }
}

/// The window's commands, the tools' letters, the keys of one area and the numbered keys, for a session no window has
/// handed its own list over to. A command with a fixed key is listed twice: once with the shortcut the user can give
/// it, once with the key. Select Tool has the Select tool's id, so it is listed as that tool.
fn table_actions() -> Vec<Action> {
    let is_tool = |id: &str| id.strip_prefix("tool.").is_some_and(|name| glyphcraft_tools::TOOLS.iter().any(|t| t.id == name));
    let mut out: Vec<Action> = WINDOW_COMMANDS
        .iter()
        .filter(|c| !c.query && !is_tool(c.id))
        .map(|c| Action {
            id: c.id.to_string(),
            label: c.label.to_string(),
            section: section_of(c.id, c.menu),
            default: c.changeable_shortcut().map(str::to_string),
            when: c.when,
            menu: !c.menu.is_empty(),
            fixed: false,
            allowed: true,
            params: None,
            arg: None,
            gone: false,
        })
        .collect();
    let tools = glyphcraft_tools::TOOLS.iter().filter(|t| !t.shortcut.is_empty());
    out.extend(tools.map(|t| Action::fixed(format!("tool.{}", t.id), t.label, TOOLS_SECTION, t.shortcut)));
    let numbered = window_commands::numbered_keys();
    let keys = WINDOW_COMMANDS.iter().filter(|c| c.fixed);
    out.extend(keys.filter_map(|c| Some(Action { when: c.when, ..Action::fixed(c.id.to_string(), c.label, AREA_SECTION, c.shortcut?) })));
    out.extend(
        numbered.into_iter().map(|n| Action { params: Some(n.params), ..Action::fixed(n.command.to_string(), &n.label, AREA_SECTION, &n.shortcut) }),
    );
    out
}

/// A macro, script module or filter module a shortcut can name.
struct Installed {
    /// The argument the shortcut stores: a macro's path in the Macros folder, a filter's id, or a script's marked id.
    arg: String,
    label: String,
    allowed: bool,
}

/// The macro or module `name` means for `command`; a macro goes by its path, path without extension or title.
fn installed(s: &Session, command: &str, name: &str) -> Option<Installed> {
    let ext = s.extensions();
    if let Some(id) = script_module(name) {
        return ext.registry.get(id).filter(|m| m.plugin.kind() == Kind::Script).map(|m| Installed {
            arg: name.to_string(),
            label: m.plugin.manifest().name.clone(),
            allowed: super::script_module::ready(s, id).is_ok(),
        });
    }
    match arg_key(command)? {
        "macro" => {
            let (path, _) = ext.find_macro(name)?;
            ext.macros.iter().find(|e| e.path == path).map(|e| Installed { arg: e.path.clone(), label: e.title.clone(), allowed: e.error.is_none() })
        }
        _ => ext.registry.get(name).filter(|m| m.plugin.kind() == Kind::Filter).map(|m| Installed {
            arg: name.to_string(),
            label: m.plugin.manifest().name.clone(),
            allowed: ext.runnable(name, Kind::Filter).is_ok(),
        }),
    }
}

/// The action of the macro, script module or filter module `arg`; `found` is `None` when it is not there.
fn module_action(command: &str, arg: &str, found: Option<Installed>) -> Action {
    let macro_ = arg_key(command) == Some("macro");
    let gone = found.is_none();
    let (label, allowed) = found.map_or_else(|| (arg_name(arg).to_string(), false), |f| (f.label, f.allowed));
    Action {
        id: command.to_string(),
        label,
        section: if macro_ { "Script" } else { "Filter" }.to_string(),
        default: None,
        when: None,
        menu: !gone,
        fixed: false,
        allowed,
        params: arg_params(command, arg),
        arg: Some(arg.to_string()),
        gone,
    }
}

/// Every macro of the Macros folder, every script module and every filter module, then the entries of
/// `custom` for ones that are gone.
fn module_actions(s: &Session, custom: &Custom) -> Vec<Action> {
    let ext = s.extensions();
    let macros = ext.macros.iter().map(|e| ("script.run", e.path.clone()));
    let scripts = ext.registry.list().iter().filter(|m| m.plugin.kind() == Kind::Script);
    let scripts = scripts.filter_map(|m| Some(("script.run", read_arg("script.run", &json!({"module": m.plugin.id()})).ok()?)));
    let filters = ext.registry.list().iter().filter(|m| m.plugin.kind() == Kind::Filter);
    let filters = filters.map(|m| ("plugin.runFilter", m.plugin.id().to_string()));
    let mut out: Vec<Action> =
        macros.chain(scripts).chain(filters).map(|(command, arg)| module_action(command, &arg, installed(s, command, &arg))).collect();
    let gone: Vec<Action> = custom
        .entries()
        .filter_map(|(command, arg, _)| Some((command, arg?)))
        .filter(|(command, arg)| !out.iter().any(|a| a.is(command, Some(*arg))))
        .map(|(command, arg)| module_action(command, arg, None))
        .collect();
    out.extend(gone);
    out
}

/// The engine's commands that change or show something, unless the window's list stands for them, then the window's (the
/// list a window handed over, else the table's), then the macros and modules, those `custom` names included.
fn actions(s: &Session, custom: &Custom) -> Vec<Action> {
    let engine = command_specs().iter().filter(|spec| spec.journal && !s.window_has_all()).map(|spec| Action {
        id: spec.id.to_string(),
        label: spec.label.to_string(),
        section: section_of(spec.id, spec.menu),
        default: spec.shortcut.map(|text| built_in(spec.id, text, Platform::here()).to_string()),
        when: spec.when,
        menu: !spec.menu.is_empty(),
        fixed: false,
        allowed: (spec.enabled)(s).is_ok(),
        params: None,
        arg: None,
        gone: false,
    });
    if s.window_commands().is_empty() {
        return engine.chain(table_actions()).chain(module_actions(s, custom)).collect();
    }
    let window = s.window_commands().iter().map(|w| Action {
        id: w.id.clone(),
        label: w.label.clone(),
        section: if w.section.is_empty() { area_title(&w.id) } else { w.section.clone() },
        default: w.shortcut.clone(),
        when: w.when,
        menu: w.menu,
        fixed: w.fixed,
        allowed: true,
        params: None,
        arg: None,
        gone: false,
    });
    engine.chain(window).chain(module_actions(s, custom)).collect()
}

fn list(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.listShortcuts", v)?;
    let scope = p.opt_str("scope")?.unwrap_or("all");
    if !matches!(scope, "all" | "customized" | "menu" | "commands") {
        return Err(p.bad("`scope` is all, customized, menu or commands"));
    }
    let platform = requested_platform(&p)?;
    let search: String = p.opt_str("search")?.unwrap_or_default().chars().take(MAX_SEARCH_CHARS).collect::<String>().to_lowercase();
    let custom = Custom::of(s.settings());
    let actions = actions(s, &custom);
    let mut problems = custom.problems().to_vec();
    problems.extend(actions.iter().filter(|a| a.gone).take(MAX_GONE_NAMED).map(gone_problem));
    let rows: Vec<Value> = actions
        .iter()
        .filter(|a| match scope {
            "customized" => a.customized(&custom),
            "menu" => a.menu,
            "commands" => a.allowed,
            _ => true,
        })
        .filter(|a| search.is_empty() || a.label.to_lowercase().contains(&search) || a.id.to_lowercase().contains(&search))
        .map(|a| row(a, &custom, platform))
        .collect();
    Ok(json!({ "shortcuts": rows, "problems": problems }))
}

/// What `problems` says of a shortcut whose macro or module is gone.
fn gone_problem(a: &Action) -> String {
    let what = match &a.arg {
        Some(arg) if script_module(arg).is_some() => "script module",
        _ if arg_key(&a.id) == Some("macro") => "macro",
        _ => "filter module",
    };
    format!("{}: there is no {what} `{}`; its shortcut is kept", a.id, a.label)
}

fn row(a: &Action, custom: &Custom, platform: Platform) -> Value {
    let shortcut = a.shortcut(custom);
    let mut out = Map::new();
    out.insert("command".into(), json!(a.id));
    out.insert("label".into(), json!(a.label));
    out.insert("section".into(), json!(a.section));
    out.insert("default".into(), json!(a.default));
    out.insert("customized".into(), json!(a.customized(custom)));
    if a.fixed {
        out.insert("fixed".into(), json!(true));
    }
    if let Some(params) = &a.params {
        out.insert("params".into(), params.clone());
    }
    if let Some(when) = a.when {
        out.insert("when".into(), json!(when));
    }
    if let Some(found) = shortcut.as_deref().and_then(|text| Chord::parse(text).ok()).and_then(|chord| system(&chord)) {
        out.insert("system".into(), json!(found.reason));
    }
    out.insert("display".into(), json!(shortcut.as_deref().map(|text| display(text, platform))));
    out.insert("shortcut".into(), json!(shortcut));
    Value::Object(out)
}

/// The command and argument a request names with `command` and `params`. A macro is taken by its path in the Macros
/// folder however it was named; one that is not there keeps the name given.
fn requested_target(s: &Session, p: &Params, id: &str) -> Result<Option<String>> {
    let Some(params) = p.get("params") else { return Ok(None) };
    let arg = read_arg(id, params).map_err(|e| p.bad(e))?;
    Ok(Some(installed(s, id, &arg).map_or(arg, |found| found.arg)))
}

/// The action of `id` and `arg` whose shortcut can be changed.
fn changeable<'a>(actions: &'a [Action], p: &Params, id: &str, arg: Option<&str>) -> Result<&'a Action> {
    match actions.iter().find(|a| a.is(id, arg) && !a.fixed) {
        Some(action) => Ok(action),
        None if actions.iter().any(|a| a.is(id, arg)) => Err(p.bad(format!("the key of `{id}` is fixed"))),
        None => match arg {
            Some(arg) => Err(p.bad(format!("`{id}` has no shortcut for `{}`, and there is nothing of that name to give one", arg_name(arg)))),
            None => Err(p.bad(format!("there is no command `{id}` a shortcut can run"))),
        },
    }
}

/// The other actions that have `chord` now and can get the same press as `of`.
fn holders<'a>(actions: &'a [Action], of: &Action, chord: &Chord, custom: &Custom) -> Vec<&'a Action> {
    let pressed = chord.pressed();
    actions
        .iter()
        .filter(|a| !a.is(&of.id, of.arg.as_deref()) && meet(a.when, of.when))
        .filter(|a| a.shortcut(custom).and_then(|text| Chord::parse(&text).ok()).is_some_and(|c| c.pressed() == pressed))
        .collect()
}

/// `{command, params?}` of a macro's, script's or filter's action, for a reply.
fn named(id: &str, arg: Option<&str>) -> Value {
    let mut out = json!({ "command": id });
    if let (Some(params), Some(map)) = (arg.and_then(|arg| arg_params(id, arg)), out.as_object_mut()) {
        map.insert("params".into(), params);
    }
    out
}

fn conflicts_json(holders: &[&Action]) -> Vec<Value> {
    holders
        .iter()
        .map(|a| {
            let mut out = named(&a.id, a.arg.as_deref());
            if let Some(map) = out.as_object_mut() {
                map.insert("label".into(), json!(a.label));
                if a.fixed {
                    map.insert("fixed".into(), json!(true));
                }
            }
            out
        })
        .collect()
}

/// Takes the shortcut away from each of `holders`.
fn take_from(custom: &mut Custom, holders: &[&Action], p: &Params) -> Result<()> {
    for holder in holders {
        if holder.default.is_none() {
            custom.remove(&holder.id, holder.arg.as_deref());
        } else if !custom.set(&holder.id, holder.arg.as_deref(), None) {
            return Err(p.bad(format!("at most {MAX_CUSTOM} commands have a shortcut of their own")));
        }
    }
    Ok(())
}

fn store(s: &mut Session, custom: &Custom, p: &Params) -> Result<()> {
    if custom.is_empty() {
        s.settings_mut().clear_reserved(Reserved::Shortcuts);
        return Ok(());
    }
    s.settings_mut().set_reserved(Reserved::Shortcuts, &custom.to_value()).map_err(|e| p.bad(e.to_string()))
}

fn set(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.setShortcut", v)?;
    let id = p.str("command")?;
    let chord = Chord::custom(p.str("shortcut")?).map_err(|e| p.bad(e))?;
    let replace = p.bool_or("replace", false)?;
    let arg = requested_target(s, &p, id)?;
    let arg = arg.as_deref();
    let mut custom = Custom::of(s.settings());
    let actions = actions(s, &custom);
    let action = changeable(&actions, &p, id, arg)?;
    if action.gone {
        return Err(p.bad(gone_problem(action)));
    }
    let found = system(&chord);
    let holders = holders(&actions, action, &chord, &custom);
    let blocked = found.is_some_and(|f| f.blocked);
    let held = !holders.is_empty() && (!replace || holders.iter().any(|h| h.fixed));
    let set = !blocked && !held;
    if set {
        take_from(&mut custom, &holders, &p)?;
        let own = action.default.as_deref().and_then(|text| Chord::parse(text).ok()) == Some(chord);
        if own {
            custom.remove(id, arg);
        } else if !custom.set(id, arg, Some(chord)) {
            return Err(p.bad(format!("at most {MAX_CUSTOM} commands have a shortcut of their own")));
        }
        store(s, &custom, &p)?;
    }
    let mut out = named(id, arg);
    if let Some(map) = out.as_object_mut() {
        map.insert("shortcut".into(), json!(action.shortcut(&custom)));
        map.insert("set".into(), json!(set));
        map.insert("conflicts".into(), json!(conflicts_json(&holders)));
        if let Some(found) = found {
            map.insert("system".into(), json!(found.reason));
        }
    }
    Ok(out)
}

fn remove(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.removeShortcut", v)?;
    let id = p.str("command")?;
    let arg = requested_target(s, &p, id)?;
    let arg = arg.as_deref();
    let mut custom = Custom::of(s.settings());
    let actions = actions(s, &custom);
    let action = changeable(&actions, &p, id, arg)?;
    if action.default.is_none() {
        custom.remove(id, arg);
    } else if !custom.set(id, arg, None) {
        return Err(p.bad(format!("at most {MAX_CUSTOM} commands have a shortcut of their own")));
    }
    store(s, &custom, &p)?;
    let mut out = named(id, arg);
    if let Some(map) = out.as_object_mut() {
        map.insert("shortcut".into(), Value::Null);
    }
    Ok(out)
}

fn reset(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.resetShortcut", v)?;
    let mut custom = Custom::of(s.settings());
    let listed = |id: &str, arg: Option<&str>| match arg {
        Some(_) => named(id, arg),
        None => json!(id),
    };
    let Some(id) = p.opt_str("command")? else {
        if p.get("params").is_some() {
            return Err(p.bad("`params` goes with `command`"));
        }
        let reset: Vec<Value> = custom.entries().map(|(id, arg, _)| listed(id, arg)).collect();
        s.settings_mut().clear_reserved(Reserved::Shortcuts);
        return Ok(json!({ "reset": reset, "conflicts": [] }));
    };
    let replace = p.bool_or("replace", false)?;
    let arg = requested_target(s, &p, id)?;
    let arg = arg.as_deref();
    // An override of a command this build does not have can be dropped too.
    if custom.get_for(id, arg).is_none() {
        changeable(&actions(s, &custom), &p, id, arg)?;
        return Ok(json!({ "reset": [], "conflicts": [] }));
    }
    let actions = actions(s, &custom);
    let mut conflicts = Vec::new();
    if let Some(action) = actions.iter().find(|a| a.is(id, arg) && !a.fixed)
        && let Some(chord) = action.default.as_deref().and_then(|text| Chord::parse(text).ok())
    {
        // Only a command the user gave the shortcut to stands in the way; built-in ones may share it.
        let taken: Vec<&Action> = holders(&actions, action, &chord, &custom)
            .into_iter()
            .filter(|h| matches!(custom.get_for(&h.id, h.arg.as_deref()), Some(Some(_))))
            .collect();
        conflicts = conflicts_json(&taken);
        if !taken.is_empty() && !replace {
            return Ok(json!({ "reset": [], "conflicts": conflicts }));
        }
        take_from(&mut custom, &taken, &p)?;
    }
    custom.remove(id, arg);
    store(s, &custom, &p)?;
    Ok(json!({ "reset": [listed(id, arg)], "conflicts": conflicts }))
}

/// Most problems an import lists.
const MAX_PROBLEMS: usize = 200;
/// Most commands an import names that share one shortcut.
const MAX_HOLDERS_NAMED: usize = 4;

/// What the exported file holds under its one key.
const FILE_KEY: &str = "shortcuts";

fn read_set(path: &str) -> Result<Value> {
    let bytes = crate::io::read_file(std::path::Path::new(path))?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(EngineError::Input(format!("{path} is {} bytes long; at most {MAX_FILE_BYTES} are read", bytes.len())));
    }
    let file: Value = serde_json::from_slice(&bytes).map_err(|e| EngineError::Input(format!("{path} is no file of shortcuts: {e}")))?;
    file.get(FILE_KEY).filter(|v| v.is_array()).cloned().ok_or_else(|| EngineError::Input(format!("{path} is no file of shortcuts")))
}

/// Adds `text` to the problems of an import while there are fewer than [`MAX_PROBLEMS`]; the last one says that there
/// are more.
fn note(problems: &mut Vec<String>, text: String) {
    match problems.len().cmp(&MAX_PROBLEMS) {
        std::cmp::Ordering::Less => problems.push(text),
        std::cmp::Ordering::Equal => problems.push("there are more problems".into()),
        std::cmp::Ordering::Greater => {}
    }
}

fn import(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.importShortcuts", v)?;
    let given = v.get("shortcuts").filter(|list| !list.is_null());
    let list = match (p.opt_str("path")?, given) {
        (Some(path), None) => read_set(path)?,
        (None, Some(list)) if list.is_array() => list.clone(),
        (None, Some(_)) => return Err(p.bad("`shortcuts` is a list of {command, shortcut}")),
        _ => return Err(p.bad("give either `path` or `shortcuts`")),
    };
    let keep = p.bool_or("keepParams", false)?;
    let read = Custom::read(&list);
    let mut problems = read.problems().to_vec();
    // A macro named by its title or without its extension is stored by its path.
    let mut wanted = Custom::default();
    for (id, arg, chord) in read.entries() {
        let found = arg.and_then(|arg| installed(s, id, arg));
        wanted.set(id, found.as_ref().map(|f| f.arg.as_str()).or(arg), chord);
    }
    let actions = actions(s, &wanted);
    let mut custom = Custom::default();
    let mut unknown = 0usize;
    for (id, arg, chord) in wanted.entries() {
        let known = actions.iter().find(|a| a.is(id, arg) && !a.fixed);
        if known.is_none() {
            unknown += 1;
            if unknown <= MAX_GONE_NAMED {
                problems.push(format!("there is no command `{id}` a shortcut can run; its shortcut is kept"));
            }
        }
        if let Some(gone) = known.filter(|a| a.gone) {
            // The person would run what the name comes to mean later.
            if crate::file_access::current().is_some() {
                note(&mut problems, format!("{id}: `{}` is not installed; its shortcut is left out", gone.label));
                continue;
            }
            note(&mut problems, gone_problem(gone));
        }
        if let Some(chord) = chord {
            let held = known.map(|a| holders(&actions, a, &chord, &wanted)).unwrap_or_default();
            let fixed = held.iter().any(|h| h.fixed);
            let blocked = system(&chord).is_some_and(|found| found.blocked);
            if fixed || blocked {
                let why = if fixed { "a fixed key has it" } else { "the system keeps it" };
                note(&mut problems, format!("{id}: {} is left out: {why}", chord.text()));
                continue;
            }
            // Two commands of the set that share a shortcut are named once.
            let listed = |h: &Action| wanted.get_for(&h.id, h.arg.as_deref()).is_some();
            let shared: Vec<&str> = held
                .iter()
                .filter(|h| !((h.id.as_str(), h.arg.as_deref()) < (id, arg) && listed(h)))
                .map(|h| if h.arg.is_some() { h.label.as_str() } else { h.id.as_str() })
                .collect();
            if !shared.is_empty() {
                let more = match shared.len().saturating_sub(MAX_HOLDERS_NAMED) {
                    0 => String::new(),
                    n => format!(" and {n} more"),
                };
                let named: Vec<&str> = shared.into_iter().take(MAX_HOLDERS_NAMED).collect();
                note(&mut problems, format!("{id}: {} is also the shortcut of {}{more}", chord.text(), named.join(", ")));
            }
        }
        // The built-in shortcut, or none where there is none, is no override.
        let built_in = known.map(|a| a.default.as_deref().and_then(|text| Chord::parse(text).ok()));
        if built_in != Some(chord) {
            custom.set(id, arg, chord);
        }
    }
    if keep {
        let stored = Custom::of(s.settings());
        for (id, arg, chord) in stored.entries() {
            let Some(arg) = arg else { continue };
            let taken = chord.is_some_and(|chord| wanted.entries().any(|(_, _, c)| c.is_some_and(|c| c.pressed() == chord.pressed())));
            if wanted.get_for(id, Some(arg)).is_none() && !taken && !custom.set(id, Some(arg), chord) {
                return Err(p.bad(format!("at most {MAX_CUSTOM} commands have a shortcut of their own, those keepParams keeps included")));
            }
        }
    }
    store(s, &custom, &p)?;
    Ok(json!({ "imported": custom.len(), "problems": problems }))
}

fn export(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.exportShortcuts", v)?;
    let path = p.str("path")?;
    let custom = Custom::of(s.settings());
    let text = serde_json::to_string_pretty(&json!({ FILE_KEY: custom.to_value() })).map_err(|e| p.bad(e.to_string()))?;
    glyphcraft_format::write_atomic(std::path::Path::new(path), text.as_bytes())?;
    Ok(json!({ "path": path, "exported": custom.len() }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use glyphcraft_engine::Session;

    fn shown(s: &mut Session, id: &str) -> Value {
        let list = s.query("settings.listShortcuts", &json!({})).unwrap();
        list["shortcuts"].as_array().unwrap().iter().find(|r| r["command"] == id && r["fixed"] != true).cloned().unwrap()
    }

    #[test]
    fn an_import_of_many_macros_on_one_key_answers_briefly() {
        let mut s = Session::with_document();
        let list: Vec<Value> = (0..600)
            .map(|i| json!({"command": "script.run", "params": {"macro": format!("{i:04}{}", "x".repeat(400))}, "shortcut": "Cmd+Alt+Shift+F9"}))
            .collect();
        let r = s.execute("settings.importShortcuts", &json!({"shortcuts": list})).unwrap();
        assert_eq!(r["imported"], 600);
        let problems = r["problems"].as_array().unwrap();
        assert!(problems.len() <= MAX_PROBLEMS + 1, "{}", problems.len());
        assert!(problems.iter().any(|p| p.as_str().unwrap().contains("more")));
        assert!(r.to_string().len() < 1 << 20, "{} bytes", r.to_string().len());
    }

    /// A combination another command has changes nothing until it is taken, removing and resetting bring the built-in
    /// one back, and the system's combinations are refused as data.
    #[test]
    fn shortcuts_are_set_taken_removed_and_reset() {
        let mut s = Session::with_document();
        let run = |s: &mut Session, id: &str, p: Value| s.execute(id, &p).unwrap();
        let undo = shown(&mut s, "edit.undo");
        assert_eq!((&undo["shortcut"], &undo["section"], &undo["customized"]), (&json!("Cmd+Z"), &json!("Edit"), &json!(false)));
        let r = run(&mut s, "settings.setShortcut", json!({"command": "edit.redo", "shortcut": "cmd+z"}));
        assert_eq!((&r["set"], &r["conflicts"][0]["command"], &r["shortcut"]), (&json!(false), &json!("edit.undo"), &json!("Cmd+Shift+Z")));
        assert_eq!(shown(&mut s, "edit.undo")["shortcut"], "Cmd+Z", "a conflict leaves the old binding");
        run(&mut s, "settings.setShortcut", json!({"command": "edit.redo", "shortcut": "Cmd+Z", "replace": true}));
        assert_eq!((shown(&mut s, "edit.redo")["shortcut"].clone(), shown(&mut s, "edit.undo")["shortcut"].clone()), (json!("Cmd+Z"), Value::Null));
        let customized = s.query("settings.listShortcuts", &json!({"scope": "customized"})).unwrap();
        assert_eq!(customized["shortcuts"].as_array().unwrap().len(), 2);
        let r = run(&mut s, "settings.resetShortcut", json!({"command": "edit.undo"}));
        assert_eq!((&r["reset"], &r["conflicts"][0]["command"]), (&json!([]), &json!("edit.redo")));
        run(&mut s, "settings.resetShortcut", json!({"command": "edit.undo", "replace": true}));
        assert_eq!((shown(&mut s, "edit.undo")["shortcut"].clone(), shown(&mut s, "edit.redo")["shortcut"].clone()), (json!("Cmd+Z"), Value::Null));
        run(&mut s, "settings.resetShortcut", json!({}));
        assert_eq!(s.settings().get("shortcuts.custom").unwrap(), Value::Null, "nothing is stored when nothing is customized");
        run(&mut s, "settings.removeShortcut", json!({"command": "edit.undo"}));
        assert_eq!(shown(&mut s, "edit.undo")["shortcut"], Value::Null);

        let blocked = if cfg!(target_os = "macos") { "Cmd+Tab" } else { "Alt+F4" };
        let r = run(&mut s, "settings.setShortcut", json!({"command": "edit.redo", "shortcut": blocked, "replace": true}));
        assert!(r["set"] == false && r["system"].is_string(), "{r}");
        for bad in [json!({"command": "edit.redo", "shortcut": "K"}), json!({"command": "no.such", "shortcut": "Cmd+Alt+Shift+K"})] {
            assert!(s.execute("settings.setShortcut", &bad).is_err());
        }
        assert!(s.execute("settings.set", &json!({"id": "shortcuts.custom", "value": []})).is_err(), "only these commands write it");

        // A set written to a file comes back whole; a hostile file changes nothing.
        let path = std::env::temp_dir().join(format!("glyphcraft-shortcuts-{}.json", std::process::id()));
        let text = path.to_string_lossy().into_owned();
        assert_eq!(run(&mut s, "settings.exportShortcuts", json!({"path": text}))["exported"], 1);
        run(&mut s, "settings.resetShortcut", json!({}));
        assert_eq!(run(&mut s, "settings.importShortcuts", json!({"path": text}))["imported"], 1);
        assert_eq!(shown(&mut s, "edit.undo")["shortcut"], Value::Null);
        std::fs::write(&path, "{\"shortcuts\": 7}").unwrap();
        assert!(s.execute("settings.importShortcuts", &json!({"path": text})).is_err());
        assert_eq!(shown(&mut s, "edit.undo")["shortcut"], Value::Null);
        let _ = std::fs::remove_file(&path);
        let r = run(
            &mut s,
            "settings.importShortcuts",
            json!({"shortcuts": [{"command": "edit.redo", "shortcut": blocked}, {"command": "edit.undo", "shortcut": "Cmd+Z"}]}),
        );
        assert_eq!((&r["imported"], r["problems"].as_array().unwrap().len()), (&json!(0), 1), "a built-in shortcut is no override: {r}");
        let set = json!([{"command": "edit.redo", "shortcut": "Cmd+Alt+Shift+E"}, {"command": "edit.undo", "shortcut": "Cmd+Alt+Shift+E"}]);
        let r = run(&mut s, "settings.importShortcuts", json!({ "shortcuts": set }));
        assert_eq!((&r["imported"], r["problems"].as_array().unwrap().len()), (&json!(2), 1), "a shared shortcut is named once: {r}");
    }
}
