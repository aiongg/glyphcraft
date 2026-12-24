//! "Change every weight" (Edit › Match When Editing) for what a person changes in a letter: in Properties, by a menu row, in
//! a dialog, at once or while a value is dragged. [`everywhere`] turns a command for the edited weight into one for every
//! weight whose drawing matches it, by what the command is ([`follows`]):
//!
//! | [`Follows`] | What happens |
//! |---|---|
//! | `Matches` | the command takes `matchLayers` and finds the other weights itself |
//! | `Repeats` | a `command.batch` of the same command on each of those weights |
//! | `Itself` | it goes to every weight in any case |
//! | `Alone` | it changes the edited weight only, and its control says so ([`says_alone`]) |
//!
//! The canvas tools ask for `matchLayers` themselves where they need it (`glyphcraft_tools::all_layers`). Space, Marks and
//! Weights have choices of their own for how many weights they change, so the switch counts in Edit and Draw, and in the
//! window without places.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::WordSet as _;
use glyphcraft_engine::cmd::all_layers::{LayerMatch, layer_match};
use glyphcraft_engine::find_command;
use glyphcraft_engine::interp::labels::layer_title;
use glyphcraft_engine::model::LayerSide;
use glyphcraft_engine::selection_targets::takes_param;
use serde_json::{Map, Value, json};

use crate::app::GlyphCraftApp;

const BATCH: &str = "command.batch";

craft::ui::words! {
    /// What a control says that the switch does not reach.
    pub struct EveryWeightWords {
        alone: "glyphcraftEveryWeight.alone" = "Changes this weight only";
        /// Over the numbers of a line, whose kind goes to every weight.
        numbers_alone: "glyphcraftEveryWeight.numbersAlone" = "Numbers change in this weight only";
        /// Before the weights that did not take a change, each with the reason.
        left_out: "glyphcraftEveryWeight.leftOut" = "Not changed";
    }
}

/// How a command follows the switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follows {
    Matches,
    Repeats,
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
    "path.makeInkTrap",
    "path.makeParallel",
    "path.nameContour",
    "path.openCorner",
    "path.reconnectNodes",
    "path.removeOverlap",
    "path.replaceWithCorner",
    "path.roundCoordinates",
    "path.setCurveTension",
    "path.setMask",
    "path.setReversePaths",
    "path.slideNode",
    "path.spacePoints",
    "path.tidyUpPaths",
    "path.toggleNodeType",
    "path.toggleNodeTypeKeepingOutline",
    "smartComponent.setValue",
    "transform.booleanIntersect",
    "transform.booleanSubtract",
    "transform.booleanUnion",
];

/// The filters that make no change a weight could share.
const NOT_REPEATED: &[&str] = &["filter.glyphAsImage", "filter.repeatLastFilter"];

/// The commands that reach every weight without being asked.
const ITSELF: &[&str] = &["component.setBaseGlyph", "glyph.addComponent", "glyph.componentFromSelection", "glyph.createComposite"];

/// What belongs to one weight: the thickness of its lines, what is measured or drawn in it, and, by the areas of commands
/// for a layer, what lies beside its drawing.
const ALONE: &[&str] = &[
    "autometer.setStemWidth",
    "edit.paste",
    "edit.pasteSpecial",
    "glyph.addImage",
    "glyph.autotraceImage",
    "glyph.replaceWithInstance",
    "path.addEllipse",
    "path.addRectangle",
    "path.insertNodeAt",
    "path.interpolateWithBackground",
    "path.setNodeWidths",
    "path.setStroke",
    "pixel.setPixels",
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
    } else if ALONE.contains(&id) || (takes_param(spec, "layer") && ALONE_AREAS.iter().any(|area| id.starts_with(area))) {
        Some(Follows::Alone)
    } else {
        None
    }
}

/// Whether what a person does in a letter goes to every weight now.
pub fn on(app: &GlyphCraftApp) -> bool {
    let here = app.places.as_ref().is_none_or(|places| matches!(places.active().place, "edit" | "draw"));
    here && app.view.display.match_when_editing
}

/// The line beside a control or in a dialog whose command changes the edited weight only while the switch is on.
pub fn says_alone(app: &GlyphCraftApp, id: &str) -> bool {
    on(app) && follows(id) == Some(Follows::Alone)
}

/// A command for every weight.
pub struct Everywhere {
    pub command: CommandRef,
    /// The weights that do not take it, with the reason, when the command does not say so in its reply.
    pub left_out: Vec<String>,
}

impl Everywhere {
    /// Which weights did not take the change, as a line for the status.
    pub fn notice(&self) -> Option<String> {
        (!self.left_out.is_empty()).then(|| format!("{}: {}", EveryWeightWords::english().left_out.as_str(), self.left_out.join(", ")))
    }
}

/// `command` for every weight while the switch is on; `None` leaves it as it is. A batch of steps on one layer goes to the
/// others step by step; one that names several layers has chosen its weights. While a change is shown before it is kept, the
/// weights are compared as they were before it.
pub fn everywhere(app: &GlyphCraftApp, command: &CommandRef) -> Option<Everywhere> {
    // A point that is added changes no outline, and a weight without it would no longer blend.
    let added = app.places.is_some() && command.id == "path.insertNode";
    if !(on(app) || added) {
        return None;
    }
    if command.id != BATCH {
        let mut left_out = Vec::new();
        let mut steps = spread(app, &command.id, command.params.as_object()?, &mut left_out)?;
        if steps.len() > 1 {
            return Some(Everywhere { command: batch(find_command(&command.id)?.label, &steps), left_out });
        }
        let (id, params) = steps.pop()?;
        return Some(Everywhere { command: CommandRef::with_params(id, Value::Object(params)), left_out });
    }
    let steps = command.params.get("steps")?.as_array()?;
    let mut layers = steps.iter().map(|step| step.pointer("/params/layer").and_then(Value::as_str));
    let first = layers.next()??;
    if layers.any(|layer| layer != Some(first)) {
        return None;
    }
    let (mut all, mut left_out, mut changed) = (Vec::new(), Vec::new(), false);
    for step in steps {
        let id = step.get("command")?.as_str()?;
        let params = step.get("params")?.as_object()?;
        match spread(app, id, params, &mut left_out) {
            Some(more) => {
                changed |= more.len() > 1 || more.iter().any(|(_, now)| now != params);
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

fn batch(label: &str, steps: &[(String, Map<String, Value>)]) -> CommandRef {
    let steps: Vec<Value> = steps.iter().map(|(id, params)| json!({ "command": id, "params": params })).collect();
    CommandRef::with_params(BATCH, json!({ "label": label, "steps": steps }))
}

type Step = (String, Map<String, Value>);

/// The command `id` on the edited layer and wherever else it goes; `None` when it stays as it is.
fn spread(app: &GlyphCraftApp, id: &str, params: &Map<String, Value>, left_out: &mut Vec<String>) -> Option<Vec<Step>> {
    match follows(id)? {
        Follows::Matches if params.contains_key("matchLayers") => None,
        Follows::Matches => {
            let mut params = params.clone();
            params.insert("matchLayers".into(), Value::Bool(true));
            Some(vec![(id.to_string(), params)])
        }
        Follows::Repeats => {
            let (layers, others) = others(app, params)?;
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
            Some(steps)
        }
        Follows::Itself | Follows::Alone => None,
    }
}

/// The ids of the layers that match the one `params` name, and the names of the weights that do not, with the reason.
/// `None` when they name no one layer of a letter, or its background.
fn others(app: &GlyphCraftApp, params: &Map<String, Value>) -> Option<(Vec<String>, Vec<String>)> {
    if params.get("side").and_then(Value::as_str) == Some("background") {
        return None;
    }
    let font = app.session.interaction_start().or_else(|| app.session.font().ok())?;
    let glyph = font.glyph(params.get("glyph")?.as_str()?)?;
    let id = params.get("layer")?.as_str()?;
    let edited = glyph.layers.iter().find(|l| l.id == id)?;
    let (mut layers, mut left) = (Vec::new(), Vec::new());
    for layer in &glyph.layers {
        match layer_match(layer, edited, LayerSide::Foreground) {
            LayerMatch::Matched => layers.push(layer.id.clone()),
            LayerMatch::LeftAlone { reason, named: true } => left.push(format!("{} ({reason})", layer_title(font, layer))),
            LayerMatch::Edited | LayerMatch::LeftAlone { .. } => {}
        }
    }
    Some((layers, left))
}

#[cfg(test)]
#[path = "every_weight_tests.rs"]
mod tests;
