//! In the window with places, what changes how a glyph is built goes to all its masters, whatever Edit All Masters says
//! (`glyphcraft_engine::cmd::every_master`), because the weights between them are calculated only while they match. This
//! module sends it there ([`building`]), has the second way, for the master in use alone ([`ONLY`]), and says what came of
//! it ([`message`]).
//!
//! | What the person does | Goes to |
//! |---|---|
//! | a command that builds: from a menu, a key, a panel, a dialog | all masters that match |
//! | the same with a tool on the canvas: drawing, erasing, cutting, moving | the master in use, or all with Edit All Masters |
//! | adding a node to a path, converting a node or a segment with a tool | all masters that match |
//! | a command under "In Regular Only", or a button pressed with Alt | the master in use |
//! | anything on a background, a color layer or a kept version | that layer |
//!
//! A panel that repairs one master says so with `matchLayers: false`, which keeps its command there.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::WordSet as _;
use glyphcraft_engine::cmd::every_master::goes;
use glyphcraft_engine::model::Font;
use serde_json::{Map, Value, json};

use super::commands::{Module, UiCommand};
use super::every_weight::{Everywhere, stays};
use crate::app::GlyphCraftApp;
use crate::app::targets::BATCH;

/// Runs a command on the master in use alone.
pub const ONLY: &str = "glyph.inThisMasterOnly";

/// What a tool does to a path that is there goes to all masters at once: one that lacked the node would no longer match.
const AT_ONCE: &[&str] = &["path.addNodesAtLine", "path.convertNodes", "path.convertSegmentToCurve", "path.insertNode"];

/// Steps of the canvas that say nothing when every master took them.
const QUIET: &[&str] = &["path.addNodesAtLine", "path.convertNodes", "path.convertSegmentToCurve", "path.insertNode", "path.makeNodeFirst"];

pub const MODULE: Module = Module {
    commands: &[UiCommand {
        id: ONLY,
        label: "In This Master Only",
        menu: &[],
        shortcut: None,
        params: "{command: id (a command that changes how a glyph is built, such as glyph.decomposeGlyph)} run it as its menu row does, on the master in use alone; without this it goes to every master of the glyph that matches",
    }],
    run,
};

craft::ui::words! {
    /// What the window says of the masters after a command.
    pub struct EveryMasterWords {
        /// The submenu of the commands for the master in use; `{master}` is its name.
        only: "glyphcraftEveryMaster.only" = "In {master} Only";
        /// After what was done, as in "Glyph decomposed in 3 masters".
        all: "glyphcraftEveryMaster.all" = "{done} in {count} masters";
        some: "glyphcraftEveryMaster.some" = "{done} in {count} of {total} masters.";
        one: "glyphcraftEveryMaster.one" = "{done} in {master} only";
        /// The same for several glyphs.
        glyphs_all: "glyphcraftEveryMaster.glyphsAll" = "{done} in {glyphs} glyphs, {count} masters";
        apart: "glyphcraftEveryMaster.apart" = "The masters don't match now.";
        empty: "glyphcraftEveryMaster.empty" = "{master} is empty.";
        start: "glyphcraftEveryMaster.start" = "A path begins at another node in {master}.";
        differs: "glyphcraftEveryMaster.differs" = "{master} doesn't match.";
        show: "glyphcraftEveryMaster.show" = "Show {master}";
        in_all: "glyphcraftEveryMaster.inAll" = "{command} in All Masters";
        undo: "glyphcraftEveryMaster.undo" = "Undo";
        done: "glyphcraftEveryMaster.done" = "{command} done";
        composite: "glyphcraftEveryMaster.composite" = "Composite created";
        component: "glyphcraftEveryMaster.component" = "Component added";
        decomposed: "glyphcraftEveryMaster.decomposed" = "Glyph decomposed";
        part_decomposed: "glyphcraftEveryMaster.partDecomposed" = "Component decomposed";
        deleted: "glyphcraftEveryMaster.deleted" = "Deleted";
        flipped: "glyphcraftEveryMaster.flipped" = "Flipped";
        turned: "glyphcraftEveryMaster.turned" = "Turned";
        reversed: "glyphcraftEveryMaster.reversed" = "Direction reversed";
        directed: "glyphcraftEveryMaster.directed" = "Path direction corrected";
        overlap: "glyphcraftEveryMaster.overlap" = "Overlap removed";
        united: "glyphcraftEveryMaster.united" = "Paths united";
        subtracted: "glyphcraftEveryMaster.subtracted" = "Paths subtracted";
        order: "glyphcraftEveryMaster.order" = "Order changed";
        extremes: "glyphcraftEveryMaster.extremes" = "Extremes added";
        tidied: "glyphcraftEveryMaster.tidied" = "Paths tidied up";
        anchor_added: "glyphcraftEveryMaster.anchorAdded" = "Anchor added";
        anchor_removed: "glyphcraftEveryMaster.anchorRemoved" = "Anchor removed";
        anchors_set: "glyphcraftEveryMaster.anchorsSet" = "Anchors set";
    }
}

/// What the window says, with the button beside it: its name, and the commands it runs one after the other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Told {
    pub words: String,
    pub button: Option<(String, Vec<CommandRef>)>,
}

/// Whether the engine command `id` has a second way, for one master, in the menus: it builds, whatever its parameters say.
pub fn offered(id: &str) -> bool {
    id != "edit.delete" && !id.ends_with("AllMasters") && goes(id, &Map::new()).is_some()
}

/// The master in use, its id and its name, where a command can be kept to it: in a font with several, while one of its
/// drawings shows, not a background, a color layer or a version.
pub fn in_use(app: &GlyphCraftApp) -> Option<(String, String)> {
    app.places.as_ref()?;
    let font = app.session.font().ok()?;
    if font.masters.len() < 2 || (app.view.edit_background && !app.font_view_shows()) {
        return None;
    }
    // In Glyphs with nothing selected no layer shows.
    let layer = super::masters::panel_layer(font, &app.view);
    let master = match layer {
        Some(layer) if !layer.is_master_layer() => return None,
        Some(layer) => font.masters.iter().find(|m| m.id == layer.id)?,
        None => super::masters::current_master(font, &app.view.layers)?,
    };
    Some((master.id.clone(), font.master_label(master).to_string()))
}

/// The name of the submenu for the master called `master`.
pub fn only_name(master: &str) -> String {
    EveryMasterWords::english().only.as_str().replace("{master}", master)
}

/// Runs the command that `command` names on the master in use.
fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    let id = command.params.get("command").and_then(Value::as_str).ok_or("give `command`, the id of the command to run")?;
    if !offered(id) {
        return Err(format!("`{id}` is no command that changes how a glyph is built"));
    }
    match app.fired(CommandRef::new(id.to_string()))? {
        Some(crate::app::Msg::Run(mut run)) => {
            keep(&mut run);
            app.sent.push(crate::app::Msg::Run(run));
        }
        Some(other) => app.sent.push(other),
        // It asks first, in a dialog or in the picker.
        None => {
            if let Some(dialog) = app.dialogs.open.as_mut().filter(|dialog| dialog.command == id) {
                for targets in std::iter::once(&mut dialog.targets).chain(&mut dialog.also) {
                    targets.insert("matchLayers".into(), Value::Bool(false));
                }
            }
            if let Some(picker) = app.view.components.picker.as_mut() {
                picker.keep_to_master();
            }
        }
    }
    Ok(())
}

/// Keeps `command`, or each step of a batch, on the layers it names.
pub fn keep(command: &mut CommandRef) {
    let keep = |params: &mut Value| {
        if params.is_null() {
            *params = json!({});
        }
        if let Some(params) = params.as_object_mut() {
            params.insert("matchLayers".into(), Value::Bool(false));
        }
    };
    if command.id != BATCH {
        keep(&mut command.params);
        return;
    }
    let steps = command.params.get_mut("steps").and_then(Value::as_array_mut);
    steps.into_iter().flatten().filter_map(|step| step.get_mut("params")).for_each(keep);
}

/// The steps of `command`: its own, or those of a batch.
fn steps(command: &CommandRef) -> Vec<(&str, &Map<String, Value>)> {
    if command.id != BATCH {
        return command.params.as_object().map(|params| (&*command.id, params)).into_iter().collect();
    }
    let steps = command.params.get("steps").and_then(Value::as_array).into_iter().flatten();
    steps.filter_map(|step| Some((step.get("command")?.as_str()?, step.get("params")?.as_object()?))).collect()
}

/// Whether the step goes to the other masters.
fn builds(app: &GlyphCraftApp, (id, params): (&str, &Map<String, Value>)) -> bool {
    // Marks places its anchors master by master, as its own choice of masters says.
    let marks = app.places.as_ref().is_some_and(|places| places.active().place == crate::places::marks::DEF.id);
    let by_tool = app.tools.by_tool && !AT_ONCE.contains(&id);
    !by_tool
        && !(marks && id.starts_with("anchor."))
        // Another glyph for a component goes to every master with that component ([`super::compatibility::parts_everywhere`]).
        && id != "component.setBaseGlyph"
        && !stays(params)
        && params.get("side").and_then(Value::as_str) != Some("background")
        && goes(id, params).is_some()
}

/// `command` for all masters when it changes how a glyph is built, or when it is a batch with such a step. `None` for any
/// other, and for a batch that names several layers of one glyph: it has chosen its masters. The steps that build nothing
/// go where `other` sends them.
pub fn building(
    app: &GlyphCraftApp,
    command: &CommandRef,
    mut other: impl FnMut(&str, &Map<String, Value>) -> Option<Vec<(String, Map<String, Value>)>>,
) -> Option<Everywhere> {
    app.places.as_ref()?;
    let font = app.session.interaction_start().or_else(|| app.session.font().ok())?;
    if font.masters.len() < 2 || ["everyMaster", "matchAdded"].iter().any(|key| command.id == BATCH && command.params.get(*key).is_some()) {
        return None;
    }
    let all = steps(command);
    if !all.iter().any(|step| builds(app, *step)) {
        return None;
    }
    let mut layers: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
    for (_, params) in &all {
        let text = |key: &str| params.get(key).and_then(Value::as_str);
        let one = |key: &str| params.get(key).and_then(Value::as_array).and_then(|list| list.first()).and_then(Value::as_str);
        let Some(layer) = text("layer").or_else(|| one("layers")) else { continue };
        if params.get("layers").and_then(Value::as_array).is_some_and(|list| list.len() > 1) {
            return None;
        }
        let listed = params.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
        for glyph in text("glyph").into_iter().chain(listed) {
            if *layers.entry(glyph).or_insert(layer) != layer {
                return None;
            }
        }
    }
    let mut out: Vec<Value> = Vec::with_capacity(all.len());
    for (id, params) in all {
        match (!builds(app, (id, params))).then(|| other(id, params)).flatten() {
            Some(more) => out.extend(more.into_iter().map(|(id, params)| json!({ "command": id, "params": params }))),
            None => out.push(json!({ "command": id, "params": params })),
        }
    }
    let own = command.params.get("label").and_then(Value::as_str).filter(|_| command.id == BATCH);
    let label = own.or_else(|| glyphcraft_engine::find_command(&command.id).map(|spec| spec.label)).unwrap_or_default();
    let params = json!({ "label": label, "steps": out, "everyMaster": true });
    Some(Everywhere { command: CommandRef::with_params(BATCH, params), left_out: Vec::new() })
}

/// What was done, as in "Glyph decomposed".
fn done(words: &EveryMasterWords, id: &str, label: &str) -> String {
    let done = match id {
        "glyph.createComposite" => &words.composite,
        "glyph.addComponent" => &words.component,
        "glyph.decomposeGlyph" => &words.decomposed,
        "component.decompose" => &words.part_decomposed,
        "edit.delete" => &words.deleted,
        "transform.mirrorHorizontal" | "transform.mirrorVertical" | "transform.scale" | "transform.reverseScale" => &words.flipped,
        "transform.rotateClockwise" | "transform.rotateCounterclockwise" => &words.turned,
        "path.reverseContours" => &words.reversed,
        "path.correctPathDirection" => &words.directed,
        "path.removeOverlap" => &words.overlap,
        "transform.booleanUnion" => &words.united,
        "transform.booleanSubtract" => &words.subtracted,
        "filter.shapeOrder" | "glyph.setShapeOrder" | "glyph.swapShapes" => &words.order,
        "path.addExtremes" | "path.forceExtremes" => &words.extremes,
        "path.tidyUpPaths" => &words.tidied,
        "anchor.add" => &words.anchor_added,
        "anchor.remove" => &words.anchor_removed,
        "glyph.setAnchors" | "glyph.resetAnchors" => &words.anchors_set,
        _ => return words.done.as_str().replace("{command}", crate::app::names::label(id, label).trim_end_matches('…')),
    };
    done.as_str().to_string()
}

/// What the window says after `asked` ran and answered `reply`: in how many masters it was done, which were left out and
/// why, and whether they still match. `None` for a command that has nothing to do with the masters.
///
/// `matched`: whether the masters of the glyph still match, when the command was kept to one.
pub fn message(font: &Font, asked: &CommandRef, reply: &Value, matched: bool) -> Option<Told> {
    let total = font.masters.len();
    if total < 2 {
        return None;
    }
    let all = steps(asked);
    let (id, params) = *all.iter().find(|(id, params)| goes(id, params).is_some())?;
    let words = EveryMasterWords::english();
    let label = glyphcraft_engine::find_command(id).map(|spec| spec.label)?;
    let done = done(&words, id, label);
    let own = params.get("layer").and_then(Value::as_str).or_else(|| params.get("layers")?.get(0)?.as_str())?;
    let name = |id: &str| font.masters.iter().find(|m| m.id == id).map(|m| font.master_label(m).to_string());
    if stays(params) {
        let one = words.one.as_str().replace("{done}", &done).replace("{master}", &name(own)?);
        if matched {
            return Some(Told { words: one, button: None });
        }
        let mut again = asked.clone();
        free(&mut again);
        let button = words.in_all.as_str().replace("{command}", crate::app::names::label(id, label).trim_end_matches('…'));
        let runs = vec![CommandRef::new("edit.undo"), again];
        return Some(Told { words: format!("{one}. {}", words.apart.as_str()), button: Some((button, runs)) });
    }
    let list = |key: &str| reply.get(key).and_then(Value::as_array).into_iter().flatten();
    reply.get("apart")?;
    let master = |entry: &Value| entry.get("layer").and_then(Value::as_str).filter(|id| name(id).is_some()).map(str::to_string);
    let mut masters: std::collections::BTreeSet<String> = list("matched").filter_map(master).collect();
    masters.extend(name(own).map(|_| own.to_string()));
    let count = masters.len();
    let put = |text: &str| text.replace("{done}", &done).replace("{count}", &count.to_string()).replace("{total}", &total.to_string());
    let undo = || Some((words.undo.as_str().to_string(), vec![CommandRef::new("edit.undo")]));
    let apart = list("apart").next().is_some();
    let glyphs = all.iter().map(|(_, p)| p.get("glyphs").and_then(Value::as_array).map_or(1, Vec::len)).sum::<usize>();
    if let Some(left) = list("skipped").find(|entry| entry.get("why").is_some()) {
        let who = left.get("name").and_then(Value::as_str).unwrap_or_default();
        let why = match left.get("why").and_then(Value::as_str) {
            Some("empty") => words.empty.as_str(),
            Some("start") => words.start.as_str(),
            _ => words.differs.as_str(),
        };
        let said = format!("{} {}", put(words.some.as_str()), why.replace("{master}", who));
        let shows = left.get("layer").and_then(Value::as_str).filter(|id| name(id).is_some());
        let show = |id: &str| (words.show.as_str().replace("{master}", who), vec![CommandRef::with_params("view.selectMaster", json!({ "master": id }))]);
        return Some(Told { words: said, button: shows.map(show) });
    }
    let said = if glyphs > 1 { put(words.glyphs_all.as_str()).replace("{glyphs}", &glyphs.to_string()) } else { put(words.all.as_str()) };
    if apart {
        return Some(Told { words: format!("{said}. {}", words.apart.as_str()), button: undo() });
    }
    (count > 1 && !QUIET.contains(&id)).then_some(Told { words: said, button: None })
}

/// Takes the word off `command` that keeps it on its layer.
fn free(command: &mut CommandRef) {
    let off = |params: &mut Value| _ = params.as_object_mut().map(|params| params.remove("matchLayers"));
    if command.id != BATCH {
        return off(&mut command.params);
    }
    let steps = command.params.get_mut("steps").and_then(Value::as_array_mut);
    steps.into_iter().flatten().filter_map(|step| step.get_mut("params")).for_each(off);
}

#[cfg(test)]
#[path = "every_master_tests.rs"]
mod tests;
