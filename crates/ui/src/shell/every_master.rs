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
use glyphcraft_engine::cmd::every_master::{REPEAT, goes, goes_now, parted};
use glyphcraft_engine::interp::{Designspace, missing};
use glyphcraft_engine::model::Font;
use serde_json::{Map, Value, json};

use super::commands::{Module, UiCommand};
use super::every_weight::{Everywhere, glyphs_in, stays};
use crate::app::GlyphCraftApp;
use crate::app::targets::BATCH;
use crate::places::edit::missing::MissingWords;
use crate::places::kit::panel::Reach;

/// Runs a command on the master in use alone.
pub const ONLY: &str = "glyph.inThisMasterOnly";

/// This one finds the masters that match itself, and names the others in its reply.
const FROM_SELECTION: &str = "glyph.componentFromSelection";

/// What a tool does to a path that is there goes to all masters at once: one that lacked the node would no longer match.
const AT_ONCE: &[&str] = &["path.addNodesAtLine", "path.convertNodes", "path.convertSegmentToCurve", "path.insertNode"];

/// What the Knife and the Eraser send, for the master in use or, with Edit All Masters, for all. The others are cut at the same
/// nodes and segments, a segment at the same share of its length, not along the same line.
const CUTS: &[&str] = &["edit.delete", "path.cutWithLine", "path.deleteAndBreak", "path.erase", "path.openAtLine"];

/// They say nothing while the masters that matched still do: what they change is seen at once.
const QUIET: &[&str] =
    &["path.addNodesAtLine", "path.convertNodes", "path.convertSegmentToCurve", "path.insertNode", "path.makeNodeFirst", "path.reverseContours"];

pub const MODULE: Module = Module {
    commands: &[UiCommand {
        id: ONLY,
        label: "In This Master Only",
        menu: &[],
        shortcut: None,
        params: "{command: id (a command that changes how a glyph is built, such as glyph.decomposeGlyph), params?: object (what its row gives it)} run it as its menu row does, on the master in use alone; without this it goes to every master of the glyph that matches",
    }],
    run,
};

craft::ui::words! {
    /// What the window says of the masters after a command.
    pub struct EveryMasterWords {
        /// The submenu of the commands for the master in use; `{master}` is its name.
        only: "glyphcraftEveryMaster.only" = "In {master} Only";
        /// After the name of a command.
        only_in: "glyphcraftEveryMaster.onlyIn" = "in {master} Only";
        /// After what was done, as in "Glyph decomposed in 3 masters".
        all: "glyphcraftEveryMaster.all" = "{done} in {count} masters";
        some: "glyphcraftEveryMaster.some" = "{done} in {count} of {total} masters.";
        one: "glyphcraftEveryMaster.one" = "{done} in {master} only";
        /// The same for several glyphs.
        glyphs_all: "glyphcraftEveryMaster.glyphsAll" = "{done} in {glyphs} glyphs, {count} masters";
        glyphs_decomposed: "glyphcraftEveryMaster.glyphsDecomposed" = "{glyphs} glyphs decomposed in {count} masters";
        composites: "glyphcraftEveryMaster.composites" = "{glyphs} composites created in {count} masters";
        empty: "glyphcraftEveryMaster.empty" = "Nothing is drawn in {master} yet.";
        start: "glyphcraftEveryMaster.start" = "A shape (path) begins at another node in {master}.";
        differs: "glyphcraftEveryMaster.differs" = "{master} doesn’t match.";
        /// It matches, but the command can't be done with its own drawing.
        refused: "glyphcraftEveryMaster.refused" = "It can’t be done in {master}.";
        show: "glyphcraftEveryMaster.show" = "Show {master}";
        in_all: "glyphcraftEveryMaster.inAll" = "{command} in All Masters";
        undo: "glyphcraftEveryMaster.undo" = "Undo";
        done: "glyphcraftEveryMaster.done" = "{command} done";
        composite: "glyphcraftEveryMaster.composite" = "Composite created";
        component: "glyphcraftEveryMaster.component" = "Component added";
        made: "glyphcraftEveryMaster.made" = "Component made";
        replaced: "glyphcraftEveryMaster.replaced" = "Component replaced";
        decomposed: "glyphcraftEveryMaster.decomposed" = "Glyph decomposed";
        part_decomposed: "glyphcraftEveryMaster.partDecomposed" = "Component decomposed";
        deleted: "glyphcraftEveryMaster.deleted" = "Deleted";
        flipped: "glyphcraftEveryMaster.flipped" = "Flipped";
        turned: "glyphcraftEveryMaster.turned" = "Turned";
        /// After the first sentence, when a master was drawn in another way before; `{master}` may be several names.
        redrawn: "glyphcraftEveryMaster.redrawn" = "The drawing in {master} was replaced.";
        /// The last two of several names.
        and: "glyphcraftEveryMaster.and" = "{a} and {b}";
        started: "glyphcraftEveryMaster.started" = "Start node set";
        cut: "glyphcraftEveryMaster.cut" = "Paths cut";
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

/// Whether the engine command `id`, with the `params` its row gives it, has a second way in the menus, for one master:
/// it builds, whatever is selected.
pub fn offered(id: &str, params: &Value) -> bool {
    let none = Map::new();
    id == FROM_SELECTION || (id != "edit.delete" && !id.ends_with("AllMasters") && goes(id, params.as_object().unwrap_or(&none)).is_some())
}

/// Whether the menus of the window with places leave out the command `id`: a "for All Masters" of what goes to all of them
/// already, or follows Edit All Masters.
pub fn left_out(id: &str) -> bool {
    id.ends_with("AllMasters") && id != "glyph.updateMetricsForAllMasters"
}

/// The master in use, its id and its name, where a command can be kept to it: in a font with several, while one of its
/// drawings shows, not a background, a color layer or a version.
pub fn in_use(app: &GlyphCraftApp) -> Option<(String, String)> {
    app.places.as_ref()?;
    at_hand(app)
}

/// [`in_use`] for a place or a panel of the window with places, which draws itself while the app has no hold of them.
pub fn at_hand(app: &GlyphCraftApp) -> Option<(String, String)> {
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

/// The name of the submenu for the master called `master`: "In Regular Only".
pub fn only_name(master: &str) -> String {
    EveryMasterWords::english().only.as_str().replace("{master}", master)
}

/// The same after the name of a command, as in "Decompose Glyph in Regular Only".
pub fn only_in(master: &str) -> String {
    EveryMasterWords::english().only_in.as_str().replace("{master}", master)
}

/// Runs the command that `command` names on the master in use.
fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    let id = command.params.get("command").and_then(Value::as_str).ok_or("give `command`, the id of the command to run")?;
    let given = command.params.get("params").cloned().unwrap_or_default();
    if !offered(id, &given) {
        return Err(format!("`{id}` is no command that changes how a glyph is built"));
    }
    let master = in_use(app);
    let was_open = app.dialogs.open.is_some();
    match app.fired(CommandRef::with_params(id.to_string(), given))? {
        Some(crate::app::Msg::Run(mut run)) => {
            keep(&mut run, master.as_ref().map(|(id, _)| id.as_str()));
            app.sent.push(crate::app::Msg::Run(run));
        }
        Some(other) => app.sent.push(other),
        // It asks first, in a dialog or in the picker.
        None => {
            let master = master.as_ref().map(|(id, name)| (id.as_str(), name.as_str()));
            if !was_open && app.dialogs.open.as_ref().is_some_and(|dialog| dialog.command == id) {
                crate::dialogs::form::keep_to(app, master);
            }
            if let Some(picker) = app.view.components.picker.as_mut() {
                picker.keep_to(master);
            }
        }
    }
    Ok(())
}

/// Keeps `command`, or each step of a batch, on the layers it names. In a line of text that shows a glyph in another master,
/// it goes to `master`, the one in use.
pub fn keep(command: &mut CommandRef, master: Option<&str>) {
    if command.params.is_null() {
        command.params = json!({});
    }
    if command.id != BATCH {
        if let Some(params) = command.params.as_object_mut() {
            keep_params(params, master);
        }
        return;
    }
    let steps = command.params.get_mut("steps").and_then(Value::as_array_mut);
    for step in steps.into_iter().flatten() {
        if let Some(params) = step.get_mut("params").and_then(Value::as_object_mut) {
            keep_params(params, master);
        }
    }
}

/// `command` as a button was pressed for it ([`Reach`]).
pub fn reaching(mut command: CommandRef, reach: Reach) -> CommandRef {
    if reach == Reach::Only {
        keep(&mut command, None);
    }
    command
}

/// [`keep`] for the parameters of one run.
pub fn keep_params(params: &mut Map<String, Value>, master: Option<&str>) {
    params.insert("matchLayers".into(), Value::Bool(false));
    let Some(master) = master else { return };
    if params.contains_key("layer") {
        params.insert("layer".into(), json!(master));
    }
    if params.contains_key("layers") {
        params.insert("layers".into(), json!([master]));
    }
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
    let by_tool = app.tools.by_tool && !AT_ONCE.contains(&id) && !(CUTS.contains(&id) && super::every_weight::on(app));
    !by_tool
        && !(marks && id.starts_with("anchor."))
        && !stays(params)
        && params.get("side").and_then(Value::as_str) != Some("background")
        && goes_now(&app.session, id, params).is_some()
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
        FROM_SELECTION => &words.made,
        "component.setBaseGlyph" => &words.replaced,
        "glyph.decomposeGlyph" => &words.decomposed,
        "component.decompose" => &words.part_decomposed,
        "edit.delete" => &words.deleted,
        "transform.mirrorHorizontal" | "transform.mirrorVertical" | "transform.scale" | "transform.reverseScale" => &words.flipped,
        "transform.rotateClockwise" | "transform.rotateCounterclockwise" => &words.turned,
        "path.makeNodeFirst" => &words.started,
        "path.cutWithLine" | "path.openAtLine" => &words.cut,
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

/// The first step of `command` that builds, with the label of its command.
fn first_building<'c>(command: &'c CommandRef) -> Option<(&'c str, &'c Map<String, Value>, &'static str)> {
    let sketch = |params: &Map<String, Value>| params.get("side").and_then(Value::as_str) == Some("background");
    let (id, params) =
        steps(command).into_iter().find(|(id, params)| !sketch(params) && (*id == FROM_SELECTION || *id == REPEAT || goes(id, params).is_some()))?;
    Some((id, params, glyphcraft_engine::find_command(id)?.label))
}

/// The layer that `params` name.
fn layer_in(params: &Map<String, Value>) -> Option<&str> {
    params.get("layer").and_then(Value::as_str).or_else(|| params.get("layers")?.get(0)?.as_str())
}

/// Whether `params` keep their command to one master.
fn kept(params: &Map<String, Value>) -> bool {
    stays(params) || params.get("masters").and_then(Value::as_str) == Some("own")
}

/// The styles of `font` that can't be calculated for `glyph` now: "Medium and SemiBold are unavailable."
fn unavailable(font: &Font, glyph: &str) -> String {
    let missing = Designspace::new(font).map(|space| missing::styles(font, &space, glyph)).unwrap_or_default();
    let names = missing.iter().map(|style| font.instances.get(style.instance).map(|style| style.name.clone()).unwrap_or_default());
    format!("{}.", MissingWords::english().missing(&names.collect::<Vec<_>>()))
}

/// What the history calls `command` when it was kept to one master: "Decompose Glyph in Regular Only".
pub fn step_name(font: &Font, command: &CommandRef) -> Option<String> {
    let (id, params, label) = first_building(command)?;
    let master = font.masters.iter().find(|m| kept(params) && Some(m.id.as_str()) == layer_in(params)).filter(|_| font.masters.len() > 1)?;
    let name = crate::app::names::label(id, label);
    Some(format!("{} {}", name.trim_end_matches('…'), only_in(font.master_label(master))))
}

/// What the window says after `asked` ran, which made `font` of `before` and answered `reply`: in how many masters it was
/// done, which were left out and why, and whether they still match. `None` for a command that has nothing to do with the
/// masters.
pub fn message(before: &Font, font: &Font, asked: &CommandRef, reply: &Value) -> Option<Told> {
    let total = font.masters.len();
    if total < 2 {
        return None;
    }
    let all = steps(asked);
    let (id, params, label) = first_building(asked)?;
    let words = EveryMasterWords::english();
    let done = done(&words, id, label);
    let own = layer_in(params)?;
    let name = |id: &str| font.masters.iter().find(|m| m.id == id).map(|m| font.master_label(m).to_string());
    if kept(params) {
        let one = words.one.as_str().replace("{done}", &done).replace("{master}", &name(own)?);
        let Some(apart) = glyphs_in(params).find(|glyph| !parted(before, font, glyph, own).is_empty()) else {
            return Some(Told { words: one, button: None });
        };
        let mut again = asked.clone();
        free(&mut again);
        let button = words.in_all.as_str().replace("{command}", crate::app::names::label(id, label).trim_end_matches('…'));
        let runs = vec![CommandRef::new("edit.undo"), again];
        return Some(Told { words: format!("{one}. {}", unavailable(font, apart)), button: Some((button, runs)) });
    }
    let list = |key: &str| reply.get(key).and_then(Value::as_array).into_iter().flatten();
    if id != FROM_SELECTION {
        reply.get("apart")?;
    }
    let master = |entry: &Value| entry.get("layer").and_then(Value::as_str).filter(|id| name(id).is_some()).map(str::to_string);
    let mut masters: std::collections::BTreeSet<String> = list("matched").filter_map(master).collect();
    masters.extend(name(own).map(|_| own.to_string()));
    let left_alone = || list("skipped").filter_map(master).count();
    let count = if id == FROM_SELECTION { total.saturating_sub(left_alone()) } else { masters.len() };
    let put = |text: &str| text.replace("{done}", &done).replace("{count}", &count.to_string()).replace("{total}", &total.to_string());
    let undo = || Some((words.undo.as_str().to_string(), vec![CommandRef::new("edit.undo")]));
    let apart = list("apart").next().and_then(|entry| entry.get("glyph")?.as_str());
    let glyphs = all.iter().map(|(_, p)| p.get("glyphs").and_then(Value::as_array).map_or(1, Vec::len)).sum::<usize>();
    let quiet = QUIET.contains(&id);
    // The row over the axes says already that they don't match.
    if let Some(left) = list("skipped").filter(|_| !quiet).find(|entry| id == FROM_SELECTION || entry.get("why").is_some()) {
        let of_master = || left.get("layer").and_then(Value::as_str).and_then(name);
        let who = &left.get("name").and_then(Value::as_str).map(str::to_string).or_else(of_master).unwrap_or_default();
        let why = match left.get("why").and_then(Value::as_str) {
            Some("empty") => words.empty.as_str(),
            Some("start") => words.start.as_str(),
            Some("refused") => words.refused.as_str(),
            _ => words.differs.as_str(),
        };
        let said = format!("{} {}", put(words.some.as_str()), why.replace("{master}", who));
        let shows = left.get("layer").and_then(Value::as_str).filter(|id| name(id).is_some());
        let show =
            |id: &str| (words.show.as_str().replace("{master}", who), vec![CommandRef::with_params("view.selectMaster", json!({ "master": id }))]);
        return Some(Told { words: said, button: shows.map(show) });
    }
    let pattern = match id {
        _ if glyphs < 2 => &words.all,
        "glyph.decomposeGlyph" => &words.glyphs_decomposed,
        "glyph.createComposite" => &words.composites,
        _ => &words.glyphs_all,
    };
    let said = put(pattern.as_str()).replace("{glyphs}", &glyphs.to_string());
    let redrawn: std::collections::BTreeSet<&str> = list("replaced").filter_map(|entry| entry.get("name")?.as_str()).collect();
    if !redrawn.is_empty() {
        let names = every_name(&words, &redrawn.into_iter().collect::<Vec<_>>());
        return Some(Told { words: format!("{said}. {}", words.redrawn.as_str().replace("{master}", &names)), button: undo() });
    }
    if let Some(apart) = apart {
        return Some(Told { words: format!("{said}. {}", unavailable(font, apart)), button: undo() });
    }
    (count > 1 && !quiet).then_some(Told { words: said, button: None })
}

/// "Bold", "Bold and Black", "Light, Bold and Black".
fn every_name(words: &EveryMasterWords, names: &[&str]) -> String {
    match names {
        [first @ .., last] if !first.is_empty() => words.and.as_str().replace("{a}", &first.join(", ")).replace("{b}", last),
        _ => names.concat(),
    }
}

/// Takes the word off `command` that keeps it on its layer.
fn free(command: &mut CommandRef) {
    let off = |params: &mut Value| {
        if let Some(params) = params.as_object_mut() {
            params.remove("matchLayers");
            params.remove("masters");
        }
    };
    if command.id != BATCH {
        return off(&mut command.params);
    }
    let steps = command.params.get_mut("steps").and_then(Value::as_array_mut);
    steps.into_iter().flatten().filter_map(|step| step.get_mut("params")).for_each(off);
}

#[cfg(test)]
#[path = "every_master_tests.rs"]
mod tests;
