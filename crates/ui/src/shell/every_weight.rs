//! "Change every weight" (Edit › Match When Editing) for what a person changes in a letter: in Properties, by a menu row, in
//! a dialog, at once or while a value is dragged. [`everywhere`] turns a command for the edited weight into one for every
//! weight whose drawing matches it, by what the command is ([`follows`]):
//!
//! | [`Follows`] | What happens |
//! |---|---|
//! | `Matches` | the command takes `matchLayers` and finds the other weights itself |
//! | `Repeats` | a `command.batch` of the same command on each of those weights; what a component is drawn from has its counterpart in each ([`drawn_from`]) |
//! | `Adds` | a `command.batch` that adds what the command added to each of those weights (`matchAdded`) |
//! | `Lists` | the command takes a list of masters and changes each by its own drawing, whether they match or not |
//! | `Itself` | it goes to every weight in any case |
//! | `Alone` | it changes the edited weight only, and its dialog says so ([`says_alone`]) |
//!
//! A paste of what was copied from every master gives each its own ([`super::every_master::pastes_own`]), so `Adds` is for any
//! other.
//!
//! A drawing that is left out between the masters takes nothing that only moves what there is, on whatever way it comes: what
//! that is says `only_moves` of the engine, and which drawings take it [`movers`]. What adds or takes away something goes there
//! too, so that it can be used again.
//!
//! The canvas tools ask for `matchLayers` themselves where they need it (`glyphcraft_tools::all_layers`), and [`on_used`] looks
//! through what they ask for. Space, Marks and Weights have choices of their own for how many weights they change, so the
//! switch counts in Edit, and in the window without places.
//!
//! What is changed in Properties or Transform on a drawing that is no master's, or on a background, goes to that drawing
//! alone, whatever the switch says: [`on_its_own`] writes `matchLayers: false` into all that these panels send for one.
//! No command that carries it goes anywhere else, here and in [`super::every_master`]. The same holds for
//! a dialog that was opened for such a drawing, from whatever panel or menu ([`for_dialog`]).

use std::collections::HashMap;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::cmd::all_layers::{LayerMatch, Takers, layer_match, takers};
use glyphcraft_engine::cmd::every_master::only_moves;
use glyphcraft_engine::find_command;
use glyphcraft_engine::interp::labels::layer_title;
use glyphcraft_engine::interp::sources::used_with;
use glyphcraft_engine::model::{Font, Glyph, LayerSide};
use glyphcraft_engine::selection_targets::takes_param;
use glyphcraft_engine::step_names;
use serde_json::{Map, Value, json};

use crate::app::models::component_state::component_state;
use crate::app::notices::{Told, because, plain};
use crate::app::tongue::Tongue;
use crate::app::{GlyphCraftApp, Msg, Preview};
use crate::shell::drawn_from;

const BATCH: &str = "command.batch";
const ENABLE_ALIGNMENT: &str = "component.enableAutomaticAlignment";
/// Why a weight keeps a component off.
const LOCKED_PART: &str = "the component is locked";

craft::ui::words! {
    /// What a dialog says that the switch does not reach.
    pub struct EveryWeightWords {
        alone: "glyphcraftEveryWeight.alone" = "Changes this master only";
        /// The weights that did not take a change, each with the reason.
        left_out: template "glyphcraftEveryWeight.leftOut" = "Not changed: {list}";
    }
}

/// How a command follows the switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follows {
    Matches,
    Repeats,
    Adds,
    Lists,
    Itself,
    Alone,
}

/// The commands that mean the same on each weight with the same shapes and points, by the same indices and values.
const REPEATED: &[&str] = &[
    "anchor.add",
    "anchor.remove",
    "anchor.rename",
    "anchor.setContext",
    "anchor.setExpressions",
    "component.decompose",
    "component.disableAutomaticAlignment",
    "component.enableAutomaticAlignment",
    "component.flatten",
    "component.lock",
    "component.setAnchor",
    "component.setInstanceLocation",
    "component.unlock",
    "fitCurve.applyStep",
    "fitCurve.balanceHandles",
    "fitCurve.decrease",
    "fitCurve.increase",
    "fitCurve.setHandleLength",
    "glyph.transformMetrics",
    "path.addExtremes",
    "path.addInflections",
    "path.alignNodesToExtremes",
    "path.closeOpenPaths",
    "path.collapsePoints",
    "path.connectNodes",
    "path.convertSegmentToCurve",
    "path.convertToCubic",
    "path.convertToQuadratic",
    "path.correctPathDirection",
    "path.deleteAndBreak",
    "path.eraseOpenCorners",
    "path.expandOutline",
    "path.forceExtremes",
    "path.harmonizeHandles",
    "path.harmonizeNodes",
    "path.loopCorner",
    "path.makeArc",
    "path.makeInkTrap",
    "path.makeParallel",
    "path.nameContour",
    "path.openCorner",
    "path.reconnectNodes",
    "path.removeOverlap",
    "path.replaceWithCorner",
    "path.roundCoordinates",
    "path.scaleToSameSize",
    "path.setCurveTension",
    "path.setMask",
    "path.setNodes",
    "path.setReversePaths",
    "path.simplify",
    "path.slideNode",
    "path.spacePoints",
    "path.tidyUpPaths",
    "path.toggleNodeType",
    "path.toggleNodeTypeKeepingOutline",
    "path.toggleSuperSmooth",
    "smartComponent.setValue",
    "transform.booleanExclude",
    "transform.booleanIntersect",
    "transform.booleanSubtract",
    "transform.booleanUnion",
];

/// The filters that make no change a weight could share.
const NOT_REPEATED: &[&str] = &["filter.glyphAsImage", "filter.repeatLastFilter"];

/// The commands that reach every weight without being asked. For `path.setCorner` Properties names the weights: a kind goes to
/// all that have a corner there, a size to those the switch and the checks of the masters say. Paste Special has a choice for it.
/// `cornerComponent.decompose` goes there in the window with places ([`super::every_master::building`]); without them it changes
/// the edited weight only, as its indices may mean other corners in another weight.
const ITSELF: &[&str] = &[
    "component.setBaseGlyph",
    "cornerComponent.decompose",
    "edit.pasteSpecial",
    "glyph.addComponent",
    "glyph.componentFromSelection",
    "glyph.createComposite",
    "path.setCorner",
];

/// The commands that move a drawing in its own width: each master has its own, so none has to match.
const LISTS: &[&str] = &["spacing.centerInWidth"];

/// It spaces every master of the font unless it is told which.
const AUTO_SPACE: &str = "spacing.autoSpace";

/// The commands that add shapes to a letter. What they add is the same in each weight, whatever else is drawn there.
const ADDS: &[&str] =
    &["edit.paste", "file.importOutlines", "glyph.autotraceImage", "path.addEllipse", "path.addPath", "path.addRectangle", "pixel.setPixels"];

/// What belongs to one weight: the thickness of its lines, what is measured or drawn in it, and, by the areas of commands
/// for a layer, what lies beside its drawing.
const ALONE: &[&str] = &[
    "autometer.setStemWidth",
    "glyph.addImage",
    "glyph.replaceWithInstance",
    "path.insertNodeAt",
    "path.interpolateWithBackground",
    "path.setNodeWidths",
    "path.setStroke",
];
const ALONE_AREAS: &[&str] = &["annotation.", "guide.", "hint.", "hoi.", "image.", "spacing."];

/// How the command `id` follows the switch; `None` for one that changes nothing in a letter's drawing.
pub fn follows(id: &str) -> Option<Follows> {
    let spec = find_command(id).filter(|spec| spec.journal)?;
    if takes_param(spec, "matchLayers") {
        Some(Follows::Matches)
    } else if id.ends_with("AllMasters") || ITSELF.contains(&id) {
        Some(Follows::Itself)
    } else if REPEATED.contains(&id) || (id.starts_with("filter.") && !NOT_REPEATED.contains(&id)) {
        Some(Follows::Repeats)
    } else if ADDS.contains(&id) {
        Some(Follows::Adds)
    } else if LISTS.contains(&id) {
        Some(Follows::Lists)
    } else if ALONE.contains(&id) || (takes_param(spec, "layer") && ALONE_AREAS.iter().any(|area| id.starts_with(area))) {
        Some(Follows::Alone)
    } else {
        None
    }
}

/// Whether what a person does in a letter goes to every weight now.
pub fn on(app: &GlyphCraftApp) -> bool {
    let here = app.places.as_ref().is_none_or(|places| places.active().place == crate::places::edit::DEF.id);
    here && app.view.display.match_when_editing
}

/// The line in a dialog whose command changes the edited weight only while the switch is on.
pub fn says_alone(app: &GlyphCraftApp, id: &str) -> bool {
    on(app) && follows(id) == Some(Follows::Alone)
}

/// A weight a change does not reach, by its name, and why.
type LeftOut = (String, String);

/// A command for every weight.
pub struct Everywhere {
    pub command: CommandRef,
    /// The weights that do not take it, with the reason, when the command does not say so in its reply.
    pub left_out: Vec<LeftOut>,
}

impl Everywhere {
    /// Which weights did not take the change, as a line for the status.
    pub fn notice(&self) -> Option<String> {
        self.written(&Tongue::default()).map(plain)
    }

    /// [`Self::notice`] in English and in the language of `t`.
    pub fn told(&self, t: &Tongue) -> Option<Told> {
        Told::of(t, |t| self.written(t))
    }

    fn written(&self, t: &Tongue) -> Option<String> {
        let words = t.words::<EveryWeightWords>();
        let list: Vec<String> = self.left_out.iter().map(|(name, why)| because(t, name, why)).collect();
        (!list.is_empty()).then(|| words.left_out.fill(&[("list", list.join(", ").as_str())]))
    }
}

/// Whether `params` say that their command stays on the drawing they name.
pub fn stays(params: &Map<String, Value>) -> bool {
    params.get("matchLayers") == Some(&Value::Bool(false))
}

/// Has each command a panel sent since `from`, an earlier length of `app.sent`, stay on its drawing when that is no
/// master's, or a background.
pub fn on_its_own(app: &mut GlyphCraftApp, from: usize) {
    let mut sent = std::mem::take(&mut app.sent);
    if let Ok(font) = app.session.font() {
        for msg in sent.iter_mut().skip(from) {
            let command = match msg {
                Msg::Run(command) | Msg::Shell(command) | Msg::Change(Preview::Update(command)) => command,
                Msg::Ask(question) => &mut question.command,
                _ => continue,
            };
            stay_all(font, command, true);
        }
    }
    app.sent = sent;
}

/// [`everywhere`] for what a dialog runs on the drawing it is about: on one that is no master's, or on a background, it stays
/// there, unless it changes how the glyph is built ([`stay_all`]).
pub fn for_dialog(app: &GlyphCraftApp, run: &CommandRef) -> Option<Everywhere> {
    let mut run = run.clone();
    stay_all(app.session.font().ok()?, &mut run, app.places.is_some());
    everywhere(app, &run)
}

/// Has `command`, or each step of a batch, stay on the drawing it names where that is no master's, or a background. With
/// `built`, what changes how a glyph is built goes on from an intermediate layer or an alternate to those it blends with
/// ([`super::every_master`]).
fn stay_all(font: &Font, command: &mut CommandRef, built: bool) {
    stay(font, &command.id, &mut command.params, built);
    if command.id == BATCH {
        let steps = command.params.get_mut("steps").and_then(Value::as_array_mut);
        for step in steps.into_iter().flatten() {
            let id = step.get("command").and_then(Value::as_str).unwrap_or_default().to_string();
            if let Some(params) = step.get_mut("params") {
                stay(font, &id, params, built);
            }
        }
    }
}

fn stay(font: &Font, command: &str, params: &mut Value, built: bool) {
    let Some(params) = params.as_object_mut() else { return };
    let given: &Map<String, Value> = params;
    let text = |key: &str| given.get(key).and_then(Value::as_str);
    let Some(id) = text("layer") else { return };
    let listed = given.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    let mut glyphs = text("glyph").into_iter().chain(listed).filter_map(|name| font.glyph(name));
    let Some(layer) = glyphs.find_map(|glyph| glyph.layers.iter().find(|layer| layer.id == id)) else { return };
    let sketch = text("side") == Some("background");
    let goes_on = built && !sketch && layer.is_source_layer() && glyphcraft_engine::cmd::every_master::goes(command, given).is_some();
    if (!layer.is_master_layer() || sketch) && !goes_on && !given.contains_key("matchLayers") {
        params.insert("matchLayers".into(), Value::Bool(false));
    }
}

/// `command` for every weight while the switch is on; `None` leaves it as it is. A batch of steps on one layer goes to the
/// others step by step; one that names several layers has chosen its weights, less those that [`on_used`] takes out. While a
/// change is shown before it is kept, the weights are compared as they were before it.
pub fn everywhere(app: &GlyphCraftApp, command: &CommandRef) -> Option<Everywhere> {
    if super::every_master::has_chosen(command) {
        return None;
    }
    if !super::every_master::pastes_own(app, command)
        && let Some(every) = adding(app, command)
    {
        return Some(every);
    }
    if command.id == AUTO_SPACE {
        return space(app, command);
    }
    let mut left = Vec::new();
    let other = |id: &str, params: &Map<String, Value>| if on(app) { spread(app, id, params, &mut left) } else { None };
    if let Some(mut every) = super::every_master::building(app, command, other) {
        every.left_out = left;
        return Some(every);
    }
    // A point that is added changes no outline, and a weight without it would no longer blend; a corner that becomes a curve
    // adds handles.
    let added = app.places.is_some() && matches!(command.id.as_str(), "path.insertNode" | "path.addNodesAtLine" | "path.convertNodes");
    if !(on(app) || added) {
        return None;
    }
    if command.id != BATCH {
        let mut left_out = Vec::new();
        let mut steps = spread(app, &command.id, command.params.as_object()?, &mut left_out)?;
        if steps.len() != 1 {
            return Some(Everywhere { command: batch(step_names::label(&command.id, &command.params)?, &steps), left_out });
        }
        let (id, params) = steps.pop()?;
        return Some(Everywhere { command: CommandRef::with_params(id, Value::Object(params)), left_out });
    }
    let steps = command.params.get("steps")?.as_array()?;
    let mut layers = steps.iter().map(|step| step.pointer("/params/layer").and_then(Value::as_str));
    let first = layers.next()??;
    if layers.any(|layer| layer != Some(first)) {
        return on_used(app, command);
    }
    let (mut all, mut left_out, mut changed) = (Vec::new(), Vec::new(), false);
    for step in steps {
        let id = step.get("command")?.as_str()?;
        let params = step.get("params")?.as_object()?;
        match spread(app, id, params, &mut left_out) {
            Some(more) => {
                changed |= more.len() != 1 || more.iter().any(|(_, now)| now != params);
                all.extend(more);
            }
            None => all.push((id.to_string(), params.clone())),
        }
    }
    if !changed {
        return (!left_out.is_empty()).then(|| Everywhere { command: command.clone(), left_out });
    }
    let label = command.params.get("label").and_then(Value::as_str).unwrap_or_default();
    Some(Everywhere { command: batch(label, &all), left_out })
}

/// The step `step` of a batch: its command and what that is given.
fn read(step: &Value) -> Option<(&str, &Map<String, Value>)> {
    Some((step.get("command")?.as_str()?, step.get("params")?.as_object()?))
}

/// `command` with only the drawings that are used between the masters, where it is a batch in which a step asks for all that
/// match, as a tool with Edit All Masters does: steps that only move something name the drawings that take it, and those that
/// make another drawing ready for that, such as freeing a component there, are left out. `None` leaves it as it is.
pub fn on_used(app: &GlyphCraftApp, command: &CommandRef) -> Option<Everywhere> {
    if !on(app) || command.id != BATCH || super::every_master::has_chosen(command) {
        return None;
    }
    let steps = command.params.get("steps")?.as_array()?;
    let asks = |id: &str, params: &Map<String, Value>| params.get("matchLayers") == Some(&Value::Bool(true)) || id.ends_with("InAllMasters");
    // For each letter the drawing in hand, and those that take a move of it.
    let mut taken: HashMap<&str, (&str, Vec<String>)> = HashMap::new();
    for (id, params) in steps.iter().filter_map(read).filter(|(id, params)| asks(id, params)) {
        if let (Some(glyph), Some(own)) = (glyphs_in(params).next(), params.get("layer").and_then(Value::as_str))
            && let Some(movers) = checked(app, id, params)
        {
            taken.insert(glyph, (own, movers));
        }
    }
    if taken.is_empty() {
        return None;
    }
    let kept = |step: &Value| {
        let mut step = step.clone();
        let Some((id, params)) = read(&step).filter(|(id, params)| !stays(params) && only_moves(&app.session, id, params)) else {
            return Some(step);
        };
        let Some((own, movers)) = glyphs_in(params).next().and_then(|glyph| taken.get(glyph)) else { return Some(step) };
        if !asks(id, params) {
            let layer = params.get("layer").and_then(Value::as_str);
            return layer.is_none_or(|layer| layer == *own || movers.iter().any(|id| id == layer)).then_some(step);
        }
        if let Some(params) = step.get_mut("params").and_then(Value::as_object_mut) {
            params.insert("matchLayers".into(), json!(movers));
        }
        Some(step)
    };
    let steps: Vec<Value> = steps.iter().filter_map(kept).collect();
    let mut command = command.clone();
    command.params.as_object_mut()?.insert("steps".into(), Value::Array(steps));
    Some(Everywhere { command, left_out: Vec::new() })
}

/// `command` for every weight when it adds shapes to a letter, or when it is a batch of steps on one layer of which one
/// does: the engine adds what it added to each weight that matched before. `None` for any other command, or while the switch
/// is off.
pub fn adding(app: &GlyphCraftApp, command: &CommandRef) -> Option<Everywhere> {
    if !on(app) {
        return None;
    }
    let font = app.session.interaction_start().or_else(|| app.session.font().ok())?;
    let alone = [json!({ "command": command.id, "params": command.params })];
    let steps: &[Value] = if command.id != BATCH {
        &alone
    } else if command.params.get("matchAdded").is_none() {
        command.params.get("steps")?.as_array()?
    } else {
        return None;
    };
    let mut glyphs: Vec<String> = Vec::new();
    let mut layer: Option<&str> = None;
    for step in steps {
        let (Some(id), Some(params)) = (step.get("command").and_then(Value::as_str), step.get("params").and_then(Value::as_object)) else { continue };
        if stays(params) {
            continue;
        }
        if let Some(on) = params.get("layer").and_then(Value::as_str) {
            if layer.is_some_and(|layer| layer != on) {
                return None;
            }
            layer = Some(on);
        }
        for name in added_to(font, id, params) {
            if !glyphs.contains(&name) {
                glyphs.push(name);
            }
        }
    }
    let layer = layer.filter(|_| !glyphs.is_empty())?;
    let (mut any, mut left_out) = (false, Vec::new());
    for glyph in glyphs.iter().filter_map(|name| font.glyph(name)) {
        let Takers { layers, left_out: left } = takers(font, glyph, layer);
        any |= !layers.is_empty();
        for (_, name, why) in left {
            let left = (name.to_string(), why.to_string());
            if !left_out.contains(&left) {
                left_out.push(left);
            }
        }
    }
    if !any {
        return (!left_out.is_empty()).then(|| Everywhere { command: command.clone(), left_out });
    }
    let own = || command.params.get("label").and_then(Value::as_str);
    let label = if command.id == BATCH { own().unwrap_or_default() } else { step_names::label(&command.id, &command.params)? };
    let params = json!({ "label": label, "steps": steps, "matchAdded": { "glyphs": glyphs, "layer": layer } });
    Some(Everywhere { command: CommandRef::with_params(BATCH, params), left_out })
}

/// The letters to whose drawing the command `id` adds shapes.
fn added_to(font: &Font, id: &str, params: &Map<String, Value>) -> Vec<String> {
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let list = |key: &str| params.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    let sketch = text("side") == Some("background");
    // What replaces a drawing is no addition, unless there is nothing yet.
    let empty = || {
        let layer = text("glyph").and_then(|name| font.glyph(name)).and_then(|g| g.layers.iter().find(|l| Some(l.id.as_str()) == text("layer")));
        layer.is_none_or(|layer| layer.shapes.is_empty())
    };
    let adds = match id {
        "path.addSelectionToBackground" => sketch,
        "path.selectionToBackground" => sketch && empty(),
        "path.swapWithBackground" => empty(),
        // The window Import Outlines asks for the weights itself, and fits the drawing to each.
        "file.importOutlines" if params.contains_key("as") => false,
        _ => ADDS.contains(&id) && !sketch,
    };
    if !adds {
        return Vec::new();
    }
    let mut names: Vec<String> = text("glyph").into_iter().chain(list("glyphs")).map(str::to_string).collect();
    if names.is_empty() {
        // A file goes to the letter it is named after.
        let stem = |file: &str| Some(std::path::Path::new(file).file_stem()?.to_str()?.to_string());
        names.extend(list("files").filter_map(stem));
    }
    names
}

/// Auto Space in Edit: with the switch off for the master in use, and with it on for those whose drawing of the letter is used
/// between the masters. `None` leaves it to every master, as elsewhere.
fn space(app: &GlyphCraftApp, command: &CommandRef) -> Option<Everywhere> {
    let in_edit = app.places.as_ref().is_some_and(|places| places.active().place == crate::places::edit::DEF.id);
    if !in_edit || command.params.get("masters").is_some() {
        return None;
    }
    let (master, _) = super::every_master::in_use(app)?;
    let mut params = command.params.as_object().cloned().unwrap_or_default();
    if !on(app) {
        params.insert("masters".into(), json!([master]));
        return Some(Everywhere { command: CommandRef::with_params(command.id.clone(), Value::Object(params)), left_out: Vec::new() });
    }
    let font = app.session.font().ok()?;
    let groups = groups(app, font, &params, &master);
    if groups.iter().all(|(masters, _)| masters.len() == font.masters.len()) {
        return None;
    }
    let step = |(masters, glyphs): &(Vec<String>, Vec<&str>)| {
        let mut params = params.clone();
        params.insert("glyphs".into(), json!(glyphs));
        params.insert("masters".into(), json!(masters));
        (command.id.to_string(), params)
    };
    let steps: Vec<Step> = groups.iter().filter(|(masters, _)| !masters.is_empty()).map(step).collect();
    Some(Everywhere { command: batch(step_names::label(&command.id, &command.params)?, &steps), left_out: Vec::new() })
}

/// The glyphs that `params` name, those together for which the same masters take what only moves something on the layer `own`,
/// with these masters.
fn groups<'p>(app: &GlyphCraftApp, font: &Font, params: &'p Map<String, Value>, own: &str) -> Vec<(Vec<String>, Vec<&'p str>)> {
    let mut out: Vec<(Vec<String>, Vec<&'p str>)> = Vec::new();
    for name in glyphs_in(params) {
        let movers = font.glyph(name).and_then(|glyph| movers(app, font, glyph, own));
        let ids = font.masters.iter().map(|master| master.id.clone());
        let masters: Vec<String> = ids.filter(|id| movers.as_ref().is_none_or(|movers| movers.contains(id))).collect();
        match out.iter_mut().find(|(known, _)| *known == masters) {
            Some((_, glyphs)) => glyphs.push(name),
            None => out.push((masters, vec![name])),
        }
    }
    out
}

fn batch(label: &str, steps: &[(String, Map<String, Value>)]) -> CommandRef {
    let steps: Vec<Value> = steps.iter().map(|(id, params)| json!({ "command": id, "params": params })).collect();
    CommandRef::with_params(BATCH, json!({ "label": label, "steps": steps }))
}

type Step = (String, Map<String, Value>);

/// The command `id` on the edited layer and wherever else it goes; `None` when it stays as it is.
fn spread(app: &GlyphCraftApp, id: &str, params: &Map<String, Value>, left_out: &mut Vec<LeftOut>) -> Option<Vec<Step>> {
    if between(app, params) {
        return None;
    }
    match follows(id)? {
        Follows::Matches if params.get("matchLayers").is_some_and(|given| given != &Value::Bool(true)) => None,
        // Its weights are chosen, as in a form that lists them, or it is for one drawing.
        Follows::Repeats if stays(params) => None,
        Follows::Matches => {
            let chosen = checked(app, id, params).map(|ids| json!(ids));
            if chosen.is_none() && (params.contains_key("matchLayers") || id.ends_with("InAllMasters")) {
                return None;
            }
            let mut params = params.clone();
            params.insert("matchLayers".into(), chosen.unwrap_or(Value::Bool(true)));
            Some(vec![(id.to_string(), params)])
        }
        Follows::Repeats => {
            let (layers, others) = others(app, params, checked(app, id, params).as_deref())?;
            for other in others {
                if !left_out.contains(&other) {
                    left_out.push(other);
                }
            }
            if layers.is_empty() && left_out.is_empty() {
                return None;
            }
            let mut steps = vec![(id.to_string(), params.clone())];
            steps.extend(layers.into_iter().map(|layer| {
                let mut params = params.clone();
                params.insert("layer".into(), Value::String(layer));
                (id.to_string(), params)
            }));
            Some(match id {
                ENABLE_ALIGNMENT => still_off(app, steps, left_out),
                drawn_from::COMMAND => drawn_from_its_own(app, params, steps, left_out),
                _ => steps,
            })
        }
        Follows::Lists if stays(params) => None,
        Follows::Lists => {
            let font = app.session.interaction_start().or_else(|| app.session.font().ok())?;
            let own = params.get("layer")?.as_str()?;
            if !font.masters.iter().any(|master| master.id == own) {
                return None;
            }
            let groups = groups(app, font, params, own);
            let several = groups.len() > 1;
            let step = |(masters, names): (Vec<String>, Vec<&str>)| {
                let glyphs: Vec<_> = names.iter().filter_map(|name| font.glyph(name)).collect();
                let drawn = |id: &String| glyphs.iter().any(|glyph| glyph.layers.iter().any(|layer| layer.id == *id));
                let masters: Vec<String> = masters.into_iter().filter(drawn).collect();
                let mut params = params.clone();
                params.remove("layer");
                if several {
                    params.remove("glyph");
                    params.insert("glyphs".into(), json!(names));
                }
                params.insert("layers".into(), json!(masters));
                (!(several && masters.is_empty())).then(|| (id.to_string(), params))
            };
            let steps: Vec<Step> = groups.into_iter().filter_map(step).collect();
            (!steps.is_empty()).then_some(steps)
        }
        // A step that adds takes its whole batch along ([`adding`]).
        Follows::Adds | Follows::Itself | Follows::Alone => None,
    }
}

/// Each step of [`ENABLE_ALIGNMENT`] with the components that are off on its own layer: one that is aligned there
/// already, horizontally only perhaps, stays as it is. A locked one that is off is not taken, and its weight is named.
fn still_off(app: &GlyphCraftApp, steps: Vec<Step>, left_out: &mut Vec<LeftOut>) -> Vec<Step> {
    let Some(font) = app.session.interaction_start().or_else(|| app.session.font().ok()) else { return steps };
    let data = app.session.glyph_data().ok();
    let off = |(id, mut params): Step| {
        let glyph = font.glyph(params.get("glyph")?.as_str()?)?;
        let on = params.get("layer")?.as_str()?;
        let layer = glyph.layers.iter().find(|layer| layer.id == on)?;
        let listed: Vec<usize> = match params.get("components").and_then(Value::as_array) {
            Some(list) => list.iter().filter_map(|i| usize::try_from(i.as_u64()?).ok()).collect(),
            None => (0..layer.shapes.len()).collect(),
        };
        let state = component_state(font, data.as_deref(), &glyph.name, layer, &listed);
        if state.locked.iter().any(|i| !state.aligned.contains(i)) {
            let left = (layer_title(font, layer), LOCKED_PART.to_string());
            if !left_out.contains(&left) {
                left_out.push(left);
            }
        }
        (!state.alignable.is_empty()).then(|| {
            params.insert("components".into(), json!(state.alignable));
            (id, params)
        })
    };
    steps.into_iter().filter_map(off).collect()
}

/// The steps of [`drawn_from::COMMAND`], each with what its own layer draws the component from; `edited` is what the edited layer
/// gets. A weight that keeps something is named.
fn drawn_from_its_own(app: &GlyphCraftApp, edited: &Map<String, Value>, steps: Vec<Step>, left_out: &mut Vec<LeftOut>) -> Vec<Step> {
    let Some(font) = app.session.interaction_start().or_else(|| app.session.font().ok()) else { return steps };
    let layer_of = |params: &Map<String, Value>| {
        let id = params.get("layer")?.as_str()?;
        font.glyph(params.get("glyph")?.as_str()?)?.layers.iter().find(|layer| layer.id == id)
    };
    let Some(from) = layer_of(edited) else { return steps };
    let own = |(id, params): Step| {
        let layer = layer_of(&params)?;
        if layer.id == from.id {
            return Some((id, params));
        }
        let own = drawn_from::for_layer(font, from, layer, edited);
        if let Some(why) = own.left {
            let left = (layer_title(font, layer), why.to_string());
            if !left_out.contains(&left) {
                left_out.push(left);
            }
        }
        own.params.map(|params| (id, params))
    };
    steps.into_iter().filter_map(own).collect()
}

/// The glyphs that `params` name.
pub(super) fn glyphs_in(params: &Map<String, Value>) -> impl Iterator<Item = &str> {
    let listed = params.get("glyphs").and_then(Value::as_array).into_iter().flatten();
    params.get("glyph").into_iter().chain(listed).filter_map(Value::as_str)
}

/// Whether `params` name an intermediate layer or an alternate, in the window with places: what only moves or reshapes
/// there is for that drawing. What builds it goes on to the masters ([`super::every_master`]).
fn between(app: &GlyphCraftApp, params: &Map<String, Value>) -> bool {
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let layer = || {
        let font = app.session.interaction_start().or_else(|| app.session.font().ok())?;
        let id = text("layer")?;
        font.glyph(text("glyph")?)?.layers.iter().find(|layer| layer.id == id)
    };
    app.places.is_some() && layer().is_some_and(|layer| !layer.is_master_layer())
}

/// What a tool asked for on an intermediate layer or an alternate, without what would carry a move to the masters: with Edit
/// All Masters on the tool names every layer itself.
pub fn on_this_layer(app: &GlyphCraftApp, command: &mut CommandRef) {
    let own = |id: &str, params: &mut Value| {
        let Some(params) = params.as_object_mut() else { return };
        if between(app, params) && glyphcraft_engine::cmd::every_master::goes(id, params).is_none() {
            params.remove("matchLayers");
        }
    };
    if command.id != BATCH {
        return own(&command.id, &mut command.params);
    }
    let Some(steps) = command.params.get_mut("steps").and_then(Value::as_array_mut) else { return };
    let layer = |step: &Value| step.pointer("/params/layer").and_then(Value::as_str).map(str::to_string);
    // The first step is on the layer in hand; those that free components of the other layers for a move follow it.
    let first = steps.first().filter(|step| step.get("params").and_then(Value::as_object).is_some_and(|params| between(app, params))).and_then(layer);
    if let Some(first) = first {
        steps.retain(|step| layer(step).is_none_or(|layer| layer == first));
    }
    for step in steps {
        let id = step.get("command").and_then(Value::as_str).unwrap_or_default().to_string();
        if let Some(params) = step.get_mut("params") {
            own(&id, params);
        }
    }
}

/// The drawings that take the command `id`, where it only moves what there is and not all that match take it ([`movers`]);
/// `None` for all of them.
fn checked(app: &GlyphCraftApp, id: &str, params: &Map<String, Value>) -> Option<Vec<String>> {
    if app.view.edits_background() || !only_moves(&app.session, id, params) {
        return None;
    }
    let font = app.session.interaction_start().or_else(|| app.session.font().ok())?;
    let mut names = glyphs_in(params);
    let name = names.next()?;
    if names.any(|other| other != name) {
        return None;
    }
    movers(app, font, font.glyph(name)?, params.get("layer")?.as_str()?)
}

/// The drawings of `glyph` that take what only moves something on its layer `own`, that one too; `None` for all that match. It
/// is those that are used between the masters with it, and of these the masters that are checked in Properties. The checks
/// stand there while one node is selected (card P21), and hold only then.
fn movers(app: &GlyphCraftApp, font: &Font, glyph: &Glyph, own: &str) -> Option<Vec<String>> {
    let used = used_with(font, glyph, own);
    let (name, unchecked) = &app.view.unchecked_masters;
    if unchecked.is_empty() || glyph.name.as_str() != name.as_str() || !holds_one_node(app, glyph, own) {
        return used;
    }
    let masters = font.masters.iter().map(|m| m.id.clone()).filter(|id| !unchecked.contains(id));
    Some(masters.filter(|id| used.as_ref().is_none_or(|used| used.contains(id))).collect())
}

/// Whether one node of the layer `id` of `glyph` is all that is selected.
fn holds_one_node(app: &GlyphCraftApp, glyph: &Glyph, id: &str) -> bool {
    let selection = &app.view.selected().selection;
    let (1, Some((shape, node))) = (selection.len(), selection.points.first()) else { return false };
    let layer = glyph.layers.iter().find(|l| l.id == id);
    let path = layer.and_then(|layer| layer.path(*shape));
    path.and_then(|path| path.nodes.get(*node)).is_some_and(|node| node.on_curve())
}

/// The ids of the layers that match the one `params` name, and the names of the weights that do not, with the reason. With
/// `only`, of these layers and no other. `None` when they name no one layer of a letter, or its background.
fn others(app: &GlyphCraftApp, params: &Map<String, Value>, only: Option<&[String]>) -> Option<(Vec<String>, Vec<LeftOut>)> {
    if params.get("side").and_then(Value::as_str) == Some("background") {
        return None;
    }
    let font = app.session.interaction_start().or_else(|| app.session.font().ok())?;
    let glyph = font.glyph(params.get("glyph")?.as_str()?)?;
    let id = params.get("layer")?.as_str()?;
    let edited = glyph.layers.iter().find(|l| l.id == id)?;
    let (mut layers, mut left) = (Vec::new(), Vec::new());
    for layer in glyph.layers.iter().filter(|layer| only.is_none_or(|only| only.contains(&layer.id))) {
        match layer_match(layer, edited, LayerSide::Foreground) {
            LayerMatch::Matched => layers.push(layer.id.clone()),
            LayerMatch::LeftAlone { reason, named: true } => left.push((layer_title(font, layer), reason.to_string())),
            LayerMatch::Edited | LayerMatch::LeftAlone { .. } => {}
        }
    }
    Some((layers, left))
}

#[cfg(test)]
#[path = "every_weight_tests.rs"]
mod tests;
