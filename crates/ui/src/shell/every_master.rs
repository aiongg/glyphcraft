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
//! A panel that repairs one master says so with `matchLayers: false`, which keeps its command there. A batch whose steps are
//! for masters that a person or a panel chose, also when that is a single one, says so with `everyMaster: false`
//! ([`for_chosen`]).

use craft::i18n::fmt;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::WordSet as _;
use glyphcraft_engine::cmd::every_master::{Left, REPEAT, goes, goes_now, parted};
use glyphcraft_engine::interp::{Designspace, missing};
use glyphcraft_engine::model::Font;
use serde_json::{Map, Value, json};

use super::commands::{Module, UiCommand};
use super::every_weight::{Everywhere, glyphs_in, stays};
use crate::app::GlyphCraftApp;
use crate::app::notices::{self, counted};
use crate::app::plain_text;
use crate::app::targets::BATCH;
use crate::app::tongue::Tongue;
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
const QUIET: &[&str] = &[
    "path.addNodesAtLine",
    "path.convertNodes",
    "path.convertSegmentToCurve",
    "path.insertNode",
    "path.makeNodeFirst",
    "path.reverseContours",
    "path.setCorner",
];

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
        command_only: "glyphcraftEveryMaster.commandOnly" = "{command} in {master} Only";
        /// After what was done, as in "Glyph decomposed in 3 masters".
        all: count "glyphcraftEveryMaster.all" = "{done} in {n} masters" | "{done} in {n} masters";
        some: "glyphcraftEveryMaster.some" = "{done} in {count} of {total} masters.";
        one: "glyphcraftEveryMaster.one" = "{done} in {master} only";
        /// The same for several glyphs.
        glyphs_all: "glyphcraftEveryMaster.glyphsAll" = "{done} in {glyphs} glyphs, {count} masters";
        glyphs_decomposed: "glyphcraftEveryMaster.glyphsDecomposed" = "{glyphs} glyphs decomposed in {count} masters";
        composites: "glyphcraftEveryMaster.composites" = "{glyphs} composites created in {count} masters";
        /// The same when some of the glyphs did not change in every master; `{whole}` of them did.
        glyphs_some: "glyphcraftEveryMaster.glyphsSome" = "{done} in {whole} of {glyphs} glyphs, {count} masters.";
        some_decomposed: "glyphcraftEveryMaster.someDecomposed" = "{whole} of {glyphs} glyphs decomposed in {count} masters.";
        some_composites: "glyphcraftEveryMaster.someComposites" = "{whole} of {glyphs} composites created in {count} masters.";
        /// After it, the first master that was left alone, and in which glyphs, as in "a, b, c and 14 more".
        differs_in: "glyphcraftEveryMaster.differsIn" = "{master} doesn’t match: {names}.";
        refused_in: "glyphcraftEveryMaster.refusedIn" = "Not possible in {master}: {names}.";
        more: "glyphcraftEveryMaster.more" = "{names} and {count} more";
        /// The button that opens those that did not change in every master.
        show_glyph: "glyphcraftEveryMaster.showGlyph" = "Show 1 Glyph";
        show_glyphs: "glyphcraftEveryMaster.showGlyphs" = "Show {count} Glyphs";
        /// Over the list it opens.
        shown: "glyphcraftEveryMaster.shown" = "Not changed in every master";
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
        /// What was done, then what came of it.
        both: "glyphcraftEveryMaster.both" = "{done}. {more}";
        /// A sentence that has no full stop yet.
        full: "glyphcraftEveryMaster.full" = "{sentence}.";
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
    /// In English, for the status line.
    pub words: String,
    /// `words` and the name of the button as they are drawn: in the language of the window.
    pub shown: String,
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
    let one = ["InAllMasters", "ForAllMasters", "AllMasters"].iter().find_map(|end| id.strip_suffix(*end));
    id != "glyph.updateMetricsForAllMasters" && one.is_some_and(|one| glyphcraft_engine::find_command(one).is_some())
}

/// `command`, a batch whose steps are for the layers they name and no other: a person or a panel has chosen them.
pub fn for_chosen(mut command: CommandRef) -> CommandRef {
    if let Some(params) = command.params.as_object_mut().filter(|_| command.id == BATCH) {
        params.insert("everyMaster".into(), Value::Bool(false));
    }
    command
}

/// Whether `command` is a batch that says itself which layers its steps are for.
pub fn has_chosen(command: &CommandRef) -> bool {
    command.id == BATCH && command.params.get("everyMaster").is_some()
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

/// [`only_name`] in the language of `t`.
pub fn only_name_drawn(t: &Tongue, master: &str) -> String {
    fmt(t.words::<EveryMasterWords>().only.as_str(), &[("master", master)])
}

/// `label`, a name of [`only_name`] or any other of a command `id`, in the language of `t`.
pub fn label_drawn(t: &Tongue, id: &str, label: &str) -> String {
    let words = EveryMasterWords::english();
    let master = words.only.as_str().split_once("{master}").filter(|_| id == ONLY);
    match master.and_then(|(before, after)| label.strip_prefix(before)?.strip_suffix(after)) {
        Some(master) => only_name_drawn(t, master),
        None => t.command(id, label).into_owned(),
    }
}

/// The same after the name of a command, as in "Decompose Glyph in Regular Only".
pub fn only_in(master: &str) -> String {
    EveryMasterWords::english().only_in.as_str().replace("{master}", master)
}

/// The name of a command or a dialog and the master, of a `name` with [`only_in`] after it.
pub fn kept_to_one(name: &str) -> Option<(&str, &str)> {
    let words = EveryMasterWords::english();
    let (before, after) = words.only_in.as_str().split_once("{master}")?;
    let rest = name.strip_suffix(after)?;
    // The name of the master may have the word in it too.
    rest.match_indices(before).find_map(|(at, _)| {
        let (own, master) = rest.split_at_checked(at)?;
        let own = own.strip_suffix(' ').filter(|own| plain_text::is_ours(own))?;
        Some((own, master.strip_prefix(before)?))
    })
}

/// `command`, a name in the language of `t`, with [`only_in`] after it.
pub fn only_in_drawn(t: &Tongue, command: &str, master: &str) -> String {
    let words = t.words::<EveryMasterWords>();
    fmt(words.command_only.as_str(), &[("command", command), ("master", master)])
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
    if font.masters.len() < 2 || has_chosen(command) || (command.id == BATCH && command.params.get("matchAdded").is_some()) {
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
        if builds(app, (id, params)) {
            out.push(json!({ "command": id, "params": params }));
            continue;
        }
        let more = other(id, params).unwrap_or_else(|| vec![(id.to_string(), params.clone())]);
        for (id, mut params) in more {
            // It is where it goes: the batch must not take it to the other masters once more.
            if !params.contains_key("matchLayers") && goes_now(&app.session, &id, &params).is_some() {
                params.insert("matchLayers".into(), Value::Bool(false));
            }
            out.push(json!({ "command": id, "params": params }));
        }
    }
    let own = command.params.get("label").and_then(Value::as_str).filter(|_| command.id == BATCH);
    let label = own.or_else(|| glyphcraft_engine::find_command(&command.id).map(|spec| spec.label)).unwrap_or_default();
    let params = json!({ "label": label, "steps": out, "everyMaster": true });
    Some(Everywhere { command: CommandRef::with_params(BATCH, params), left_out: Vec::new() })
}

/// What was done, as in "Glyph decomposed".
fn done(t: &Tongue, id: &str, label: &str) -> String {
    let words = t.words::<EveryMasterWords>();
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
        _ => return fmt(words.done.as_str(), &[("command", called(t, id, label).as_str())]),
    };
    done.as_str().to_string()
}

/// The command `id` as the window calls it, in the language of `t`, without a "…".
fn called(t: &Tongue, id: &str, label: &str) -> String {
    t.command(id, crate::app::names::label(id, label).trim_end_matches('…')).into_owned()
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
fn unavailable(t: &Tongue, font: &Font, glyph: &str) -> String {
    let missing = Designspace::new(font).map(|space| missing::styles(font, &space, glyph)).unwrap_or_default();
    let names = missing.iter().map(|style| font.instances.get(style.instance).map(|style| style.name.clone()).unwrap_or_default());
    let said = t.words::<MissingWords>().missing(&names.collect::<Vec<_>>());
    fmt(t.words::<EveryMasterWords>().full.as_str(), &[("sentence", said.as_str())])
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
/// masters, and for one that changed nothing: then what the command itself says counts, such as that a glyph is locked.
/// In English.
pub fn message(before: &Font, font: &Font, asked: &CommandRef, reply: &Value) -> Option<Told> {
    let told = written(&Tongue::default(), before, font, asked, reply)?;
    let button = told.button.map(|(name, runs)| (notices::plain(name), runs));
    Some(Told { words: notices::plain(told.words), shown: notices::plain(told.shown), button })
}

/// [`message`] in English and in the language of `t`, for `GlyphCraftApp::tell`.
pub fn message_in(t: &Tongue, before: &Font, font: &Font, asked: &CommandRef, reply: &Value) -> Option<Told> {
    let english = message(before, font, asked, reply)?;
    let drawn = if t.is_english() { None } else { written(t, before, font, asked, reply) };
    Some(match drawn {
        Some(drawn) => Told { words: english.words, ..drawn },
        None => english,
    })
}

fn written(t: &Tongue, before: &Font, font: &Font, asked: &CommandRef, reply: &Value) -> Option<Told> {
    let total = font.masters.len();
    if total < 2 {
        return None;
    }
    let all = steps(asked);
    let (id, params, label) = first_building(asked)?;
    if all.iter().flat_map(|(_, params)| glyphs_in(params)).all(|glyph| before.glyph(glyph) == font.glyph(glyph)) {
        return None;
    }
    let words = t.words::<EveryMasterWords>();
    let done = done(t, id, label);
    let told = |shown: String, button| Told { words: shown.clone(), shown, button };
    let both = |done: &str, more: &str| fmt(words.both.as_str(), &[("done", done), ("more", more)]);
    let own = layer_in(params)?;
    let name = |id: &str| font.masters.iter().find(|m| m.id == id).map(|m| font.master_label(m).to_string());
    let one = |master: &str| fmt(words.one.as_str(), &[("done", done.as_str()), ("master", master)]);
    if kept(params) {
        let one = one(&name(own)?);
        let Some(apart) = glyphs_in(params).find(|glyph| !parted(before, font, glyph, own).is_empty()) else {
            return Some(told(one, None));
        };
        let mut again = asked.clone();
        free(&mut again);
        let button = fmt(words.in_all.as_str(), &[("command", called(t, id, label).as_str())]);
        let runs = vec![CommandRef::new("edit.undo"), again];
        return Some(told(both(&one, &unavailable(t, font, apart)), Some((button, runs))));
    }
    let list = |key: &str| reply.get(key).and_then(Value::as_array).into_iter().flatten();
    if id != FROM_SELECTION {
        reply.get("apart")?;
    }
    let master = |entry: &Value| entry.get("layer").and_then(Value::as_str).filter(|id| name(id).is_some()).map(str::to_string);
    // An alternate counts as the master it is drawn for; a layer between the masters is none.
    let drawn = |glyph: &str, id: &str| {
        let layer = font.glyph(glyph)?.layers.iter().find(|layer| layer.id == id)?;
        (layer.is_master_layer() || !layer.info.attrs.axis_rules.is_empty()).then(|| layer.master.clone())
    };
    let took = list("matched").filter_map(|entry| Some((entry.get("glyph")?.as_str()?, entry.get("layer")?.as_str()?)));
    let mut masters: std::collections::BTreeSet<String> = took.filter_map(|(glyph, id)| drawn(glyph, id)).collect();
    masters.extend(glyphs_in(params).find_map(|glyph| drawn(glyph, own)));
    let left_alone = || list("skipped").filter_map(master).count();
    let count = if id == FROM_SELECTION { total.saturating_sub(left_alone()) } else { masters.len() };
    let (digits, of) = (t.count(count), t.count(total));
    let put = |text: &str| fmt(text, &[("done", done.as_str()), ("count", digits.as_str()), ("total", of.as_str())]);
    let undo = || Some((words.undo.as_str().to_string(), vec![CommandRef::new("edit.undo")]));
    let apart = list("apart").next().and_then(|entry| entry.get("glyph")?.as_str());
    let glyphs = all.iter().flat_map(|(_, params)| glyphs_in(params)).collect::<std::collections::HashSet<_>>().len();
    let quiet = QUIET.contains(&id);
    if let Some(told) = several(t, (before, font, own), reply, (id, &done), glyphs).filter(|_| !quiet) {
        return Some(told);
    }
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
        let said = format!("{} {}", put(words.some.as_str()), fmt(why, &[("master", who.as_str())]));
        let shows = left.get("layer").and_then(Value::as_str).filter(|id| name(id).is_some());
        let show = |id: &str| {
            (fmt(words.show.as_str(), &[("master", who.as_str())]), vec![CommandRef::with_params("view.selectMaster", json!({ "master": id }))])
        };
        return Some(told(said, shows.map(show)));
    }
    let pattern = match id {
        _ if glyphs < 2 => counted(t, &words.all, count),
        "glyph.decomposeGlyph" => words.glyphs_decomposed.as_str().to_string(),
        "glyph.createComposite" => words.composites.as_str().to_string(),
        _ => words.glyphs_all.as_str().to_string(),
    };
    // Nothing went to another master, as when all that is drawn was deleted: then the one is named.
    let alone = (count < 2 && glyphs < 2).then(|| {
        let layer = glyphs_in(params).find_map(|glyph| font.glyph(glyph)?.layers.iter().find(|layer| layer.id == own))?;
        Some(one(&glyphcraft_engine::interp::labels::layer_title(font, layer)))
    });
    let said = alone.flatten().unwrap_or_else(|| fmt(&put(&pattern), &[("glyphs", t.count(glyphs).as_str())]));
    let redrawn: std::collections::BTreeSet<&str> = list("replaced").filter_map(|entry| entry.get("name")?.as_str()).collect();
    if !redrawn.is_empty() {
        let names = every_name(&words, &redrawn.into_iter().collect::<Vec<_>>());
        return Some(told(both(&said, &fmt(words.redrawn.as_str(), &[("master", names.as_str())])), undo()));
    }
    if let Some(apart) = apart {
        return Some(told(both(&said, &unavailable(t, font, apart)), undo()));
    }
    (!quiet).then(|| told(said, None))
}

/// Most glyphs that a message names.
const NAMED: usize = 3;

/// [`message`] for a step on `glyphs` glyphs, on the layer `own` of each, of which some did not change in every master: how many
/// did, and for the first master that was left alone in which glyphs. `None` when all of them changed, or for a single glyph.
fn several(t: &Tongue, (before, font, own): (&Font, &Font, &str), reply: &Value, (id, done): (&str, &str), glyphs: usize) -> Option<Told> {
    if glyphs < 2 || id == FROM_SELECTION {
        return None;
    }
    let words = &t.words::<EveryMasterWords>();
    let told = |shown: String, button| Told { words: shown.clone(), shown, button };
    let text = |entry: &Value, key: &str| entry.get(key).and_then(Value::as_str).map(str::to_string);
    let left: Vec<&Value> = reply.get("skipped").and_then(Value::as_array).into_iter().flatten().collect();
    // What the command itself left alone, such as a locked glyph.
    let mut out: std::collections::BTreeSet<String> = left.iter().filter_map(|entry| text(entry, "glyph")).collect();
    for step in reply.get("results").and_then(Value::as_array).into_iter().flatten() {
        let alone = Left::new(step, before, font);
        let named = step.get("skipped").and_then(Value::as_array).into_iter().flatten();
        let named = named.filter_map(|entry| entry.as_str().or_else(|| entry.get("glyph")?.as_str()));
        out.extend(named.filter(|glyph| alone.why(glyph, own).is_some()).map(str::to_string));
    }
    if out.is_empty() {
        return None;
    }
    let pattern = match id {
        "glyph.decomposeGlyph" => &words.some_decomposed,
        "glyph.createComposite" => &words.some_composites,
        _ => &words.glyphs_some,
    };
    let (masters, of, whole) = (t.count(font.masters.len()), t.count(glyphs), t.count(glyphs.saturating_sub(out.len())));
    let said = fmt(pattern.as_str(), &[("done", done), ("count", masters.as_str()), ("glyphs", of.as_str()), ("whole", whole.as_str())]);
    let Some(first) = left.first() else { return Some(told(said.trim_end_matches('.').to_string(), None)) };
    let refused = |entry: &Value| text(entry, "why").as_deref() == Some("refused");
    let same = |entry: &&&Value| text(entry, "layer") == text(first, "layer") && refused(entry) == refused(first);
    let there: Vec<String> = left.iter().filter(same).filter_map(|entry| text(entry, "glyph")).collect();
    let mut names = there.iter().take(NAMED).map(String::as_str).collect::<Vec<_>>().join(", ");
    if let Some(more) = there.len().checked_sub(NAMED).filter(|more| *more > 0) {
        names = fmt(words.more.as_str(), &[("names", names.as_str()), ("count", t.count(more).as_str())]);
    }
    let why = if refused(first) { &words.refused_in } else { &words.differs_in };
    let why = fmt(why.as_str(), &[("master", text(first, "name").unwrap_or_default().as_str()), ("names", names.as_str())]);
    Some(told(format!("{said} {why}"), Some(show(t, font, &out, text(first, "layer")))))
}

/// The button that opens Glyphs with `glyphs`, all of them selected, at the master `master`.
fn show(t: &Tongue, font: &Font, glyphs: &std::collections::BTreeSet<String>, master: Option<String>) -> (String, Vec<CommandRef>) {
    let words = t.words::<EveryMasterWords>();
    let name = match glyphs.len() {
        1 => words.show_glyph.as_str().to_string(),
        count => fmt(words.show_glyphs.as_str(), &[("count", t.count(count).as_str())]),
    };
    // A layer between the masters is none that Glyphs can show.
    let master = master.filter(|id| font.masters.iter().any(|m| m.id == *id));
    let master = master.map(|id| CommandRef::with_params("view.selectMaster", json!({ "master": id })));
    let at = json!({
        "place": crate::places::glyphs::DEF.id,
        "glyph": glyphs.first(),
        "show": { "title": EveryMasterWords::english().shown.as_str(), "names": glyphs, "selected": true },
    });
    (name, master.into_iter().chain([CommandRef::with_params("places.go", at)]).collect())
}

/// "Bold", "Bold and Black", "Light, Bold and Black".
fn every_name(words: &EveryMasterWords, names: &[&str]) -> String {
    match names {
        [first @ .., last] if !first.is_empty() => fmt(words.and.as_str(), &[("a", first.join(", ").as_str()), ("b", last)]),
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
