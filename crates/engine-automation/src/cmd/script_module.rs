//! Script modules (`glyphcraft_plugins::script`): `script.run` with `module`, `script.allowCommands`
//! and whether a module can run now (the Script menu and shortcuts ask). Rows: `script.scope`, `script.requiresModules`, `script.allowCommands`,
//! `extensions.sandboxCapabilities`.
//!
//! A script module is untrusted. It sees the font summary built here and the layers it asks for,
//! and changes the document only through its steps, which pass three gates:
//! 1. the manifest's `commands` lists the command (checked by the plugins crate);
//! 2. the user allowed the module that command (`script.allowCommands`, kept in the settings with
//!    the SHA-256 of the module, so another file with the same id asks again);
//! 3. [`for_scripts`]: the command edits the open font and nothing else.
//!
//! The steps run as a macro's do: one transaction, one undo step, nothing kept when one fails.

use std::collections::BTreeMap;
use std::sync::Arc;

use glyphcraft_model::{Font, glyph_props, keeps_alternates};
use glyphcraft_plugins::layer_json::LayerInput;
use glyphcraft_plugins::script::{self, AxisSummary, FontSummary, GlyphSummary, LayerRequest, MasterSummary, Selection};
use glyphcraft_plugins::{Error as ModuleError, Kind, Manifest, Plugin};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::extensions::{LastRun, MacroRun};
use crate::macros::{Step, resolve_command};
use crate::params::Params;
use crate::settings::Reserved;
use crate::{EngineError, work};

/// Most layer ids `layers` may hold.
const MAX_LAYER_IDS: usize = 1024;

/// The areas whose commands work on the open font alone. An area not listed is closed to scripts,
/// so a new one is closed until someone decides otherwise.
const AREAS: &[&str] = &[
    "anchor",
    "annotation",
    "attributes",
    "autohint",
    "axisMappings",
    "bitmap",
    "brush",
    "capComponent",
    "color",
    "colorPalette",
    "component",
    "cornerComponent",
    "dimensions",
    "filter",
    "fitCurve",
    "font",
    "glyph",
    "glyphInfo",
    "guide",
    "hint",
    "hoi",
    "image",
    "kerning",
    "layer",
    "layers",
    "path",
    "pixel",
    "segmentComponent",
    "selection",
    "smartComponent",
    "smartGlyph",
    "spacing",
    "transform",
];

/// Commands of [`AREAS`] that reach past the open font, or run a command the user did not see in
/// the module's list.
const CLOSED: &[&str] = &[
    // Read or make other documents.
    "font.master.addFromOtherFont",
    "font.overlayFonts",
    // Change a user setting.
    "path.togglePowerNudge",
    "path.toggleMoveAlongSlant",
    // Run other commands.
    "filter.repeatLastFilter",
    "font.addVariation",
    "font.info.editRow",
    "layers.menuAction",
    "layers.drop",
];

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "script.allowCommands",
        "Allow Script Commands",
        [],
        None,
        "{module: string, commands?: [command id]} allow the script module `module` to run these commands, each of which its manifest must list; without `commands`, every command it lists. The list replaces what was allowed before; an empty one takes the permission back. A script runs only when every command it lists is allowed. The permission is a user setting and holds for the installed file alone: an update, or any other file with the same id, asks again. Uninstalling the module drops it. Commands that read or write files, change settings, extensions or other documents, or run other commands cannot be allowed → {module, allowed: [command id], missing: [command id] (listed by the module and not allowed)}",
        always,
        allow_commands
    )]
}

/// What the user allowed one module.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Grant {
    module: String,
    /// SHA-256 of the module file the user allowed, lowercase hex; without one the grant allows nothing.
    #[serde(default)]
    sha256: String,
    commands: Vec<String>,
}

/// The stored permissions; a value that cannot be read allows nothing.
fn grants(s: &Session) -> Vec<Grant> {
    s.settings().reserved::<Vec<Grant>>(Reserved::ScriptCommands).ok().flatten().unwrap_or_default()
}

fn save_grants(s: &mut Session, grants: &[Grant]) -> std::result::Result<(), String> {
    if grants.is_empty() {
        s.settings_mut().clear_reserved(Reserved::ScriptCommands);
        return Ok(());
    }
    s.settings_mut().set_reserved(Reserved::ScriptCommands, grants).map_err(|e| e.to_string())
}

/// Drops what `module` was allowed (the user uninstalled it, or put another module in its file).
pub(super) fn forget(s: &mut Session, module: &str) {
    let mut list = grants(s);
    let before = list.len();
    list.retain(|g| g.module != module);
    if list.len() != before
        && let Err(e) = save_grants(s, &list)
    {
        log::warn!("the permission of the removed module {module:?} was kept: {e}");
    }
}

/// The commands `man` lists that the user has not allowed the installed file of that module.
fn missing(s: &Session, man: &Manifest) -> Vec<String> {
    let list = grants(s);
    let installed = s.extensions().registry.get(&man.id).map(|m| m.sha256.as_str()).filter(|sum| !sum.is_empty());
    let allowed = list.iter().find(|g| g.module == man.id && Some(g.sha256.as_str()) == installed);
    let allowed = allowed.map(|g| g.commands.as_slice()).unwrap_or_default();
    man.commands.iter().filter(|c| !allowed.contains(c)).cloned().collect()
}

/// The script module `id` when `script.run` would start it: installed, turned on, and every command
/// it lists one a script may run and the user has allowed; else why not.
pub fn ready(s: &Session, id: &str) -> std::result::Result<Arc<Plugin>, String> {
    let plugin = s.extensions().runnable(id, Kind::Script)?;
    let man = plugin.manifest();
    for c in &man.commands {
        for_scripts(c).map_err(|e| format!("module {id:?} cannot run: {e}"))?;
    }
    let missing = missing(s, man);
    if !missing.is_empty() {
        return Err(format!(
            "module {id:?} wants to run commands you have not allowed: {}. script.allowCommands {{\"module\": {id:?}}} allows them",
            missing.join(", ")
        ));
    }
    Ok(plugin)
}

/// The command a script may run under the id `id`: one that edits the open font, and neither
/// touches files nor runs other commands. Aliases of renamed commands resolve.
pub(crate) fn for_scripts(id: &str) -> std::result::Result<&'static str, String> {
    let spec = resolve_command(id).and_then(registry::find).ok_or_else(|| format!("there is no command `{id}`"))?;
    let no = |why: &str| Err(format!("`{id}` {why}, which scripts may not do"));
    if !spec.journal {
        return Err(format!("`{id}` changes nothing, and a script gets no results back"));
    }
    if spec.writes_files || !spec.files.is_empty() {
        return no("reads or writes files");
    }
    if crate::view_state::is_view_command(spec.id) {
        return no("changes what the app shows, not the font");
    }
    let area = spec.id.split('.').next().unwrap_or_default();
    if !AREAS.contains(&area) || CLOSED.contains(&spec.id) {
        return no("reaches past the open font or runs other commands");
    }
    Ok(spec.id)
}

fn allow_commands(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("script.allowCommands", value)?;
    let id = p.str("module")?;
    // The permission outlives the session, so a confined agent may not give it for the user.
    if crate::file_access::current().is_some() {
        return Err(p.bad("commands cannot be allowed while automation roots are in force"));
    }
    // `NOT_STEPS` keeps it out of a macro's own steps; this covers a batch inside a macro.
    if !s.batch_is_idle() && !s.extensions().running_macros.is_empty() {
        return Err(p.bad("a macro cannot allow commands: run script.allowCommands yourself"));
    }
    let module = s.extensions().registry.get(id).ok_or_else(|| p.bad(format!("no module {id:?} is installed")))?;
    let (man, sha256) = (module.plugin.manifest().clone(), module.sha256.clone());
    if man.kind != Kind::Script {
        return Err(p.bad(format!("module {id:?} is a {} module; only scripts run commands", man.kind.name())));
    }
    let mut commands: Vec<String> = Vec::new();
    match p.opt_strings("commands")? {
        None => commands.clone_from(&man.commands),
        Some(given) => {
            for c in given {
                if !man.commands.iter().any(|m| m == c) {
                    return Err(p.bad(format!("module {id:?} does not list `{c}` in its `commands`")));
                }
                if !commands.iter().any(|m| m == c) {
                    commands.push(c.to_string());
                }
            }
        }
    }
    for c in &commands {
        for_scripts(c).map_err(|e| p.bad(e))?;
    }
    let mut list = grants(s);
    list.retain(|g| g.module != id);
    if !commands.is_empty() {
        list.push(Grant { module: id.to_string(), sha256, commands: commands.clone() });
    }
    save_grants(s, &list).map_err(|e| p.bad(e))?;
    Ok(json!({ "module": id, "allowed": commands, "missing": missing(s, &man) }))
}

/// Why a script's reading part stopped.
enum Stop {
    /// The module failed, broke a limit or returned something wrong.
    Module(ModuleError),
    Engine(EngineError),
}

impl From<ModuleError> for Stop {
    fn from(e: ModuleError) -> Self {
        Stop::Module(e)
    }
}

/// `script.run` with `module`.
pub(super) fn run(s: &mut Session, p: &Params) -> Result<Value> {
    let id = p.str("module")?;
    if p.get("macro").is_some() {
        return Err(p.bad("give `macro` or `module`, not both"));
    }
    let plugin = ready(s, id).map_err(|e| p.bad(e))?;
    let man = plugin.manifest();
    let args = man.validate_params(p.get("args").unwrap_or(&Value::Null)).map_err(|e| p.bad(e.to_string()))?;
    let dry_run = p.bool_or("dryRun", false)?;
    let selection = selection(p, s.font()?)?;
    let summary = summary(s, selection)?;
    let font = s.doc()?.font.clone();
    work::check()?;
    let ran = script::run(&plugin, plugin.limits(), &args, &summary, |want| {
        work::check().map_err(Stop::Engine)?;
        layers(&font, want).map_err(Stop::Module)
    });
    let out = match ran {
        Ok(out) => out,
        Err(Stop::Engine(e)) => return Err(e),
        Err(Stop::Module(e)) => {
            let message = format!("module {id:?}: {e}");
            s.extensions_mut().note_module_error(id, &message);
            return Err(p.bad(message));
        }
    };
    drop(summary);
    let mut steps = Vec::with_capacity(out.steps.len());
    for step in out.steps {
        // Listed by the manifest, whose commands passed above.
        let command = for_scripts(&step.command).map_err(|e| p.bad(e))?;
        steps.push(Step { command: command.to_string(), params: Value::Object(step.params) });
    }
    let title = man.name.trim().to_string();
    if dry_run {
        return Ok(json!({ "title": title, "module": id, "steps": steps, "log": out.log }));
    }
    super::host_steps::check(s, "script.run", &steps)?;
    let (results, outermost) = run_steps(s, &title, &steps)?;
    if outermost {
        work::seal()?;
        s.extensions_mut().last_run = Some(LastRun::Module(call(p)));
    }
    for line in &out.log {
        s.extensions_mut().log.push_module_line(id, line);
        if s.console_on() {
            s.extensions().console.write(&format!("[{id}] {line}"));
        }
    }
    Ok(json!({ "title": title, "module": id, "steps": steps.len(), "results": results, "log": out.log }))
}

/// Runs the steps as one undo step labelled `title`. Inside a macro they count against the
/// macro's step limit.
fn run_steps(s: &mut Session, title: &str, steps: &[Step]) -> Result<(Vec<Value>, bool)> {
    if s.batch_is_idle() {
        s.extensions_mut().running_macros.clear();
    }
    let outermost = s.extensions().running_macros.is_empty();
    if outermost {
        s.extensions_mut().macro_run = MacroRun::default();
    }
    let ran = super::session::one_step_naming_files(s, title, "script.run", |s| {
        crate::guard::catch_panic(|| super::script::run_steps(s, steps, &[], None))
            .map_err(|panic| EngineError::Internal(format!("the script `{title}` failed unexpectedly: {panic}")))
            .and_then(|r| r)
    });
    if outermost {
        s.extensions_mut().macro_run = MacroRun::default();
    }
    ran.map(|results| (results, outermost))
}

/// The parameters of this call that say what to run and on what, for `script.rerunLast`.
fn call(p: &Params) -> Value {
    let kept = ["module", "args", "glyphs", "layers"].into_iter().filter_map(|key| Some((key.to_string(), p.get(key)?.clone())));
    Value::Object(kept.collect())
}

/// The layers of one request.
fn layers(font: &Font, want: &LayerRequest) -> std::result::Result<Vec<LayerInput>, ModuleError> {
    let shown = |t: &str| t.chars().take(64).collect::<String>();
    let glyph = font
        .glyph(&want.glyph)
        .ok_or_else(|| ModuleError::Output(format!("asks for the glyph {:?}, which the font does not have", shown(&want.glyph))))?;
    match &want.layer {
        None => glyph.layers.iter().filter(|l| l.is_master_layer()).map(|l| LayerInput::from_layer(font, glyph, l)).collect(),
        Some(id) => {
            let layer = glyph
                .layers
                .iter()
                .find(|l| l.id == *id)
                .ok_or_else(|| ModuleError::Output(format!("asks for the layer {:?} of `{}`, which it does not have", shown(id), glyph.name)))?;
            Ok(vec![LayerInput::from_layer(font, glyph, layer)?])
        }
    }
}

/// `glyphs` and `layers` as the script sees them.
fn selection(p: &Params, font: &Font) -> Result<Selection> {
    let glyphs = p.opt_glyphs("glyphs", font)?.unwrap_or_default();
    let layers = match p.get("layers") {
        None => Value::Null,
        Some(v) if matches!(v.as_str(), Some("active" | "visible" | "masters")) => v.clone(),
        Some(Value::Array(a)) if a.len() > MAX_LAYER_IDS => {
            return Err(p.bad(format!("`layers` holds {} ids; at most {MAX_LAYER_IDS} are allowed", a.len())));
        }
        Some(Value::Array(_)) => json!(p.strings("layers")?),
        Some(_) => return Err(p.bad("`layers` is a list of layer ids, \"active\", \"visible\" or \"masters\"")),
    };
    Ok(Selection { glyphs, layers })
}

/// What the script is told about the active document's font.
fn summary(s: &mut Session, selection: Selection) -> Result<FontSummary> {
    let cache = s.effective_props()?;
    let data = s.glyph_data()?;
    let font = s.font()?;
    let keep = keeps_alternates(font);
    let axes = font.axes.iter().map(|a| AxisSummary { tag: a.tag.clone(), name: a.name.clone() }).collect();
    let masters = font
        .masters
        .iter()
        .map(|m| {
            let mut metrics = BTreeMap::new();
            for def in font.metrics.iter().filter(|d| d.name.is_none() && d.filter.is_none()) {
                if let Some(v) = font.metric(m, &def.kind) {
                    metrics.entry(def.kind.clone()).or_insert(v.pos);
                }
            }
            MasterSummary { id: m.id.clone(), name: m.name.clone(), location: m.location.in_order(&font.axes).into_owned(), metrics }
        })
        .collect();
    let glyphs = font
        .glyphs
        .iter()
        .map(|g| {
            let props = cache.get(g).cloned().unwrap_or_else(|| Arc::new(glyph_props(g, &data, keep)));
            GlyphSummary {
                name: g.name.clone(),
                unicodes: g.unicodes.clone(),
                export: g.export,
                locked: g.info.locked,
                category: props.category.value.clone(),
                sub_category: props.sub_category.value.clone(),
                case: props.case.value.clone(),
                script: props.script.value.clone(),
            }
        })
        .collect();
    Ok(FontSummary { family_name: font.family_name.clone(), units_per_em: font.units_per_em, axes, masters, glyphs, selection })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use super::*;

    #[test]
    fn scripts_reach_only_commands_that_edit_the_open_font() {
        // Makes the command tables known.
        let _ = glyphcraft_engine::Session::new();
        for id in ["glyph.newGlyph", "path.addPath", "spacing.setWidth", "kerning.setPair", "font.info.set"] {
            assert_eq!(for_scripts(id), Ok(id));
        }
        for id in [
            "no.such",
            "file.save",
            "file.exportStatic",
            "settings.set",
            "script.run",
            "script.allowCommands",
            "plugin.installFromFile",
            "plugin.runFilter",
            "command.batch",
            "document.activate",
            "edit.undo",
            "app.loadExtensions",
            "url.open",
            "project.close",
            "layers.menuAction",
            "layers.drop",
            "transform.setOrigin",
            "hint.tt.setPixelSize",
            "font.overlayFonts",
            "font.addVariation",
        ] {
            assert!(for_scripts(id).is_err(), "{id}");
        }
        // The lists name commands that exist: a rename must not open one.
        for id in CLOSED {
            assert!(registry::find(id).is_some(), "{id}");
        }
        for spec in registry::command_specs().iter().filter(|c| for_scripts(c.id).is_ok()) {
            assert!(spec.journal && spec.files.is_empty() && !spec.writes_files, "{}", spec.id);
            assert!(!crate::file_access::command::INDIRECT_COMMANDS.contains(&spec.id), "{}", spec.id);
            // A command that takes commands to run would let a script run ones it was not allowed.
            let takes = spec.params.split('→').next().unwrap_or_default();
            assert!(!takes.contains("command: id"), "{} runs commands given to it: add it to CLOSED", spec.id);
        }
    }
}
