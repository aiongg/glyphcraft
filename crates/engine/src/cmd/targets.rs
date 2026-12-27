//! What a command the person fires from a menu, a shortcut, a dialog or a panel button acts on, as a query
//! (`commands.resolveTargets`). The caller passes what is in front and what is selected (decision 0004: the engine holds
//! no selection); the answer is the command to run with its targets filled, one `command.batch`, or the refusal the
//! window shows. Ported from the window's `app/targets.rs` and `menus_dynamic.rs::fill_targets`, which keep their copy
//! until the new UI replaces them.
//!
//! | In front | Glyphs | Layer of each |
//! |---|---|---|
//! | Font View with glyphs selected | the selected ones | its layer of the current master |
//! | Font View with nothing selected | none: a command with targets refuses | |
//! | Text with glyphs of the text selected | the selected ones, each once per layer | the layer its item shows |
//! | Edit View | the edited glyph, with the canvas selection | the layer the canvas shows |
//!
//! Text gives its selection only to commands that take `glyphs`; a command that takes nodes, paths or one layer keeps
//! the edited glyph.

pub use glyphcraft_engine_base::cmd::targets::*;

use std::collections::{HashMap, HashSet};

use glyphcraft_engine_drawing::cmd::stroke::is_stroked;
use glyphcraft_tools::Scene;
use serde_json::{Map, Value, json};

use super::availability::PER_GLYPH;
use super::*;
use crate::model::{Font, Shape};
use crate::params::{Params, TargetKind};
use crate::selection_targets::{LayerParam, layer_param};

/// What runs several commands as one undo step.
const BATCH: &str = "command.batch";

/// The hint commands on whole glyphs: with several glyphs they take the main master's layer ([`hint_command`]).
const HINT_GLYPH_COMMANDS: &[&str] = &["hint.ps.autohintGlyph", "hint.ps.clearGlyphHints", "hint.tt.autohintGlyph", "hint.tt.removeHints"];

/// The commands that run a filter module or a macro; their targets are filled by [`module_targets`].
const RUN_FILTER: &str = "plugin.runFilter";
const RUN_MACROS: &[&str] = &["script.run", "script.runText", "script.runActionSet", "script.rerunLast", "script.repeatLastAction"];
/// The keys that say what is chosen, which `script.run` takes as `chosen`.
const CHOICE_KEYS: &[&str] = &["front", "glyphs", "editedGlyph", "master", "layer", "side", "selection", "image"];

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "commands.resolveTargets",
        "Resolve Command Targets",
        [],
        None,
        "{command: id, params?: object (what the command was fired with; default none), front: \"fontView\" | \"editView\" | \"text\" (what is in front: Font View, the edit view on one glyph, or the edit view in text mode), glyphs?: [{glyph: name, layer?: id} | name] (the glyphs selected in Font View, or the glyphs of the text selection in text order, each with the layer its item shows), editedGlyph?: name (the glyph the edit view shows), master?: id (the current master; default the first), layer?: id (the layer the edit view shows; default the current master's), side?: \"foreground\" | \"background\" (default foreground), selection?: {points?, shapes?, anchors?, guides?, annotations?, hints?} (the canvas selection, as `contextMenu.items` takes it), image?: bool (a placed image is selected)} → {run: {command, params}, batch?: {label, steps: [{command, params}]}} | {refused: text}: the command with the targets it acts on filled in, when it takes targets and was fired with none. Font View's selection gives `glyphs` in the current master; the text selection gives `glyphs` to commands that take them, one step per layer the items show (one `command.batch`, which `run` names); the edit view gives the edited glyph, its layer and the selected objects. `glyph.addComponent` and its All Masters form run once per glyph. The hint commands on glyphs take the main master. A filter run gets `glyphs` and `layers`; a run of a macro, an action set or macro text gets all of this as `chosen`. Refusals: `<label>: select a glyph first` with nothing chosen; `<label>: edit a glyph first` or `<label>: edit a glyph and select nodes first` for a command on one glyph's parts while Font View is in front",
        has_doc,
        resolve_targets
    )]
}

/// The resolved command.
enum Resolved {
    Run(String, Map<String, Value>),
    Batch { label: String, steps: Vec<Value> },
    Refused(String),
}

impl Resolved {
    fn reply(self) -> Value {
        match self {
            Resolved::Run(command, params) => json!({"run": {"command": command, "params": params}}),
            Resolved::Batch { label, steps } => json!({
                "run": {"command": BATCH, "params": {"label": label, "steps": steps}},
                "batch": {"label": label, "steps": steps},
            }),
            Resolved::Refused(text) => json!({ "refused": text }),
        }
    }
}

fn resolve_targets(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("commands.resolveTargets", v)?;
    let id = p.str("command")?;
    let spec = super::find_command(id).ok_or_else(|| p.bad(format!("there is no command `{id}`")))?;
    let given = match p.get("params") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(m)) => m.clone(),
        Some(_) => return Err(p.bad("`params` must be an object")),
    };
    let font = s.font()?;
    let chosen = chosen(&p, font)?;
    let resolved = if id == RUN_FILTER || RUN_MACROS.contains(&id) {
        module_targets(font, spec, given, &chosen, &p)?
    } else {
        resolve(font, spec, given, &chosen, &p)?
    };
    Ok(resolved.reply())
}

/// Whether `spec` acts on every glyph it is given: its targets include `glyphs`, or it runs once per glyph.
fn takes_glyphs(spec: &CommandSpec) -> bool {
    spec.targets.contains(&TargetKind::Glyphs) || PER_GLYPH.contains(&spec.id)
}

/// The resolution of any command but a filter or macro run.
fn resolve(font: &Font, spec: &CommandSpec, given: Map<String, Value>, chosen: &Chosen, p: &Params) -> Result<Resolved> {
    let fired_empty = given.is_empty();
    match chosen.front {
        Front::FontView => {
            if chosen.groups.is_empty() {
                return Ok(if fired_empty && !spec.targets.is_empty() {
                    Resolved::Refused(select_glyph_first(spec))
                } else {
                    Resolved::Run(spec.id.to_string(), given)
                });
            }
            let out = on_glyphs(spec, font, given, &chosen.groups);
            if fired_empty && !spec.targets.is_empty() && matches!(&out, Resolved::Run(_, m) if m.is_empty()) {
                return Ok(Resolved::Refused(match super::context_menu_rules::objects_wanted(spec) {
                    Some(what) => format!("{}: edit a glyph and select {what} first", spec.label),
                    None => format!("{}: edit a glyph first", spec.label),
                }));
            }
            Ok(out)
        }
        Front::Text if takes_glyphs(spec) && !chosen.groups.is_empty() => Ok(on_glyphs(spec, font, given, &chosen.groups)),
        Front::Text | Front::EditView => {
            let Some(glyph) = chosen.edited else {
                return Ok(if fired_empty && !spec.targets.is_empty() {
                    Resolved::Refused(select_glyph_first(spec))
                } else {
                    Resolved::Run(spec.id.to_string(), given)
                });
            };
            if !fired_empty || spec.targets.is_empty() {
                return Ok(Resolved::Run(spec.id.to_string(), given));
            }
            let mut targets = canvas_targets(font, spec, glyph, chosen, p)?;
            if spec.id == "path.expandOutline" && !only_stroked(font, glyph, chosen, &mut targets) {
                return Ok(Resolved::Refused(format!("{}: select a path with a stroke first", spec.label)));
            }
            Ok(Resolved::Run(spec.id.to_string(), targets))
        }
    }
}

/// Leaves out of `shapes` what has no stroke, so that a selection of everything expands the strokes in it. `false` when
/// none of the selected shapes has one.
fn only_stroked(font: &Font, glyph: &str, chosen: &Chosen, targets: &mut Map<String, Value>) -> bool {
    let Some(Value::Array(shapes)) = targets.get_mut("shapes") else { return true };
    let Some(scene) = Scene::from_font_side(font, None, glyph, chosen.layer, chosen.side) else { return true };
    let any = !shapes.is_empty();
    shapes.retain(|at| {
        let at = at.as_u64().and_then(|at| usize::try_from(at).ok());
        matches!(at.and_then(|at| scene.layer.shapes.get(at)), Some(Shape::Path(path)) if is_stroked(path))
    });
    !any || !shapes.is_empty()
}

/// `spec` on the glyphs of `groups`: `glyphs`, with their layer when the command changes one ([`layer_param`]). Glyphs
/// in several layers become one batch with a step per layer, and [`PER_GLYPH`] commands one with a step per glyph. A
/// command that takes no glyphs, or was fired with parameters, stays as it is; a `PER_GLYPH` command keeps the
/// parameters it was given unless they name a glyph.
fn on_glyphs(spec: &CommandSpec, font: &Font, given: Map<String, Value>, groups: &[GlyphLayers]) -> Resolved {
    if HINT_GLYPH_COMMANDS.contains(&spec.id) && given.is_empty() {
        return hint_command(spec, font, groups);
    }
    let param = layer_param(spec);
    if PER_GLYPH.contains(&spec.id) && !given.contains_key("glyph") {
        let sets: Vec<Map<String, Value>> = groups
            .iter()
            .flat_map(|group| group.glyphs.iter().map(move |glyph| (group, glyph)))
            .take(MAX_GLYPHS)
            .map(|(group, glyph)| {
                let mut m = given.clone();
                m.insert("glyph".into(), json!(glyph));
                if let Some(param) = param {
                    let (key, value) = param.entry(&group.layer, &group.master);
                    m.entry(key).or_insert(value);
                }
                m
            })
            .collect();
        return batch(spec, sets);
    }
    if !given.is_empty() || !spec.targets.contains(&TargetKind::Glyphs) {
        return Resolved::Run(spec.id.to_string(), given);
    }
    let mut sets = glyph_sets(param, groups);
    match sets.pop() {
        Some(only) if sets.is_empty() => Resolved::Run(spec.id.to_string(), only),
        Some(last) => {
            sets.push(last);
            batch(spec, sets)
        }
        None => Resolved::Run(spec.id.to_string(), given),
    }
}

/// A hint command on the glyphs of `groups`, each once, on the main master's layer (none for Clear Glyph Hints, which
/// then clears every layer, and for the TrueType commands of a font with several hint masters).
fn hint_command(spec: &CommandSpec, font: &Font, groups: &[GlyphLayers]) -> Resolved {
    let mut seen = HashSet::new();
    let glyphs: Vec<&str> = groups.iter().flat_map(|group| &group.glyphs).map(String::as_str).filter(|glyph| seen.insert(*glyph)).collect();
    let mut m = Map::new();
    m.insert("glyphs".into(), json!(glyphs));
    // Without a `layer` the TrueType commands run on every hint master.
    let every = spec.id.starts_with("hint.tt.") && glyphcraft_hinting::settings::hint_masters(font).len() > 1;
    if spec.id != "hint.ps.clearGlyphHints" && !every {
        m.insert("layer".into(), json!(glyphcraft_hinting::settings::main_master(font)));
    }
    Resolved::Run(spec.id.to_string(), m)
}

/// The parameters of a command whose layer parameter is `param`: one set for each value of it, with the glyphs it goes
/// with, each once.
fn glyph_sets(param: Option<LayerParam>, groups: &[GlyphLayers]) -> Vec<Map<String, Value>> {
    type Set<'g> = (Option<(&'static str, Value)>, Vec<&'g str>);
    let mut sets: Vec<Set<'_>> = Vec::new();
    let mut at: HashMap<Option<&str>, usize> = HashMap::new();
    let mut seen: HashSet<(usize, &str)> = HashSet::new();
    for group in groups {
        // Layers of one master are one set for a parameter that names the master.
        let key = param.map(|p| match p {
            LayerParam::Layer | LayerParam::Layers => group.layer.as_str(),
            LayerParam::LayerMaster | LayerParam::Master => group.master.as_str(),
        });
        let set = *at.entry(key).or_insert_with(|| {
            sets.push((param.map(|p| p.entry(&group.layer, &group.master)), Vec::new()));
            sets.len().saturating_sub(1)
        });
        if let Some((_, glyphs)) = sets.get_mut(set) {
            glyphs.extend(group.glyphs.iter().map(String::as_str).filter(|glyph| seen.insert((set, *glyph))));
        }
    }
    sets.into_iter()
        .map(|(layer, glyphs)| {
            let mut m = Map::new();
            m.insert("glyphs".into(), json!(glyphs));
            if let Some((key, value)) = layer {
                m.insert(key.into(), value);
            }
            m
        })
        .collect()
}

/// One batch that runs `spec` with each set of parameters.
fn batch(spec: &CommandSpec, sets: Vec<Map<String, Value>>) -> Resolved {
    let sets: Vec<Value> = sets.into_iter().map(Value::Object).collect();
    let label = sets.first().and_then(|params| crate::step_names::label(spec.id, params)).unwrap_or(spec.label);
    let steps = sets.iter().map(|params| json!({"command": spec.id, "params": params})).collect();
    Resolved::Batch { label: label.to_string(), steps }
}

fn select_glyph_first(spec: &CommandSpec) -> String {
    format!("{}: select a glyph first", spec.label)
}

/// A filter or macro run with the chosen targets added, when its parameters name none. A macro takes what is chosen as
/// `chosen`, and says itself when it needs letters and none is. A filter takes `glyphs` and `layers`, one run per layer:
/// Font View's glyphs in the current master, the text selection's glyphs, or the edited glyph and its layer; with
/// nothing chosen it refuses.
fn module_targets(font: &Font, spec: &CommandSpec, given: Map<String, Value>, chosen: &Chosen, p: &Params) -> Result<Resolved> {
    if ["glyph", "glyphs", "layer", "layers", "chosen"].iter().any(|k| given.contains_key(*k)) {
        return Ok(Resolved::Run(spec.id.to_string(), given));
    }
    if spec.id != RUN_FILTER {
        let now: Map<String, Value> = CHOICE_KEYS.iter().filter_map(|key| Some(((*key).to_string(), p.get(key)?.clone()))).collect();
        let mut params = given;
        params.insert("chosen".into(), Value::Object(now));
        return Ok(Resolved::Run(spec.id.to_string(), params));
    }
    if !chosen.any() {
        return Ok(Resolved::Refused(select_glyph_first(spec)));
    }
    // What a command on glyphs that changes one layer gets: one set per layer.
    let sets: Vec<Map<String, Value>> = match chosen.front {
        Front::FontView => glyph_sets(Some(LayerParam::Layers), &chosen.groups),
        Front::Text if !chosen.groups.is_empty() => glyph_sets(Some(LayerParam::Layers), &chosen.groups),
        Front::Text | Front::EditView => {
            let Some(glyph) = chosen.edited else { return Ok(Resolved::Run(spec.id.to_string(), given)) };
            let scene = Scene::from_font_side(font, None, glyph, chosen.layer, chosen.side)
                .ok_or_else(|| p.bad(format!("glyph `{glyph}` has no layer `{}`", chosen.layer.unwrap_or("of the first master"))))?;
            let mut m = Map::new();
            m.insert("glyphs".into(), json!([glyph]));
            m.insert("layers".into(), json!([scene.layer_id]));
            vec![m]
        }
    };
    let runs: Vec<Map<String, Value>> = sets
        .into_iter()
        .map(|set| {
            let mut run = given.clone();
            run.extend(set);
            run
        })
        .collect();
    Ok(match <[_; 1]>::try_from(runs) {
        Ok([only]) => Resolved::Run(spec.id.to_string(), only),
        Err(runs) => batch(spec, runs),
    })
}
