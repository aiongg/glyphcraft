//! The Actions window as queries: which commands can be actions (`actions.list`), and what running one over a glyph and
//! layer scope comes to (`actions.plan`): the glyphs, the layers and the command steps. The steps run as one undo step
//! through `command.batch`, or are kept in an action set (`script.saveActionSet`, `script.runActionSet`).
//!
//! The window state the scope reads (the shown glyph and layer, the Font View selection, the visible layers) is given
//! in the parameters; neither query reads it from the session.

use std::collections::HashSet;

use glyphcraft_model::{Font, MAX_GLYPHS};
use serde_json::{Map, Value, json};

use super::*;
use crate::params::{Params, TargetKind};
use crate::params_doc;

/// Most bytes of the action's parameters.
const MAX_PARAMS_BYTES: usize = 1 << 20;
/// Most layers a layer scope holds.
const MAX_SCOPE_LAYERS: usize = 1_024;
/// The keys the scope sets; an action's own parameters leave them out.
const SCOPE_KEYS: &[&str] = &["glyph", "glyphs", "layer", "layers", "allMasters"];
/// The menus in menu-bar order; a command of another menu, or of none, comes after them.
const MENU_ORDER: &[&str] = &["File", "Edit", "Font", "Glyph", "Path", "Filter", "View", "Script", "Window", "Help"];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "actions.list",
            "List Actions",
            [],
            None,
            "{search?: string (a part of the label or the id, any case)} the commands that can be actions: editing commands that take `glyphs`, not the script commands that record or repeat → {actions: [{id, label, group}]} in menu-bar order, by label within a menu; group is the menu path (`Path › Transformations`) or `Other`",
            always,
            list
        ),
        cmd!(
            query "actions.plan",
            "Plan an Action",
            [],
            None,
            "{command: id (an action of actions.list), params?: object (the command's own parameters, without the scope's glyphs, glyph, layer, layers and allMasters), scope?: \"shown\"|\"selection\"|\"category\"|\"font\" (default selection), category?: string (the scope category's name, any case), layers?: \"active\"|\"visible\"|\"masters\" (default active), shown?: {glyph: name, layer?: id} (the glyph and layer on show), selected?: [name] (the Font View selection), visibleLayers?: [id] (the layers shown with the active one for `visible`; default the visible layers of the glyphs), master?: id|name (whose layer is the active one when no layer is shown or the scope is other glyphs than the shown one; default the default master), asSet?: bool} what running the action over the scope does; `shown` is the shown glyph, `selection` the selected glyphs (the shown glyph when none is selected), `category` the glyphs of the category in font order, `font` every glyph. A command that takes `layers` gets them in one step; with `masters` and a command that takes `allMasters`, that; one that takes one `layer` runs once per layer; else the command's own layer applies. asSet makes the steps of an action set: glyphs and layers are the placeholders {\"$arg\": \"glyphs\"} and {\"$arg\": \"layers\"}, the one `layer` of the active scope is {\"$chosen\": \"layer\"}, and a scope with no glyphs is no error → {command, label, glyphs: [names], layers: [ids], steps: [{command, params}]}",
            has_doc,
            plan
        ),
    ]
}

/// Whether `spec` can be an action: an editing command whose targets include `glyphs` and that a macro may run.
fn is_action(spec: &CommandSpec) -> bool {
    spec.journal
        && spec.targets.contains(&TargetKind::Glyphs)
        && names_param(spec.params, "glyphs")
        && !spec.id.starts_with("script.")
        && !crate::macros::NOT_STEPS.contains(&spec.id)
}

/// Whether the params doc of a command names the parameter `key`.
fn names_param(doc: &str, key: &str) -> bool {
    params_doc::parse(doc).params.iter().any(|k| k.name == key)
}

fn group_of(spec: &CommandSpec) -> String {
    if spec.menu.is_empty() { "Other".to_string() } else { spec.menu.join(" › ") }
}

fn list(_: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("actions.list", raw)?;
    let needle = p.opt_str("search")?.unwrap_or("").trim().to_lowercase();
    let rank = |spec: &CommandSpec| spec.menu.first().and_then(|m| MENU_ORDER.iter().position(|o| o == m)).unwrap_or(MENU_ORDER.len());
    let mut found: Vec<(usize, String, &CommandSpec)> = command_specs()
        .iter()
        .filter(|s| is_action(s))
        .filter(|s| needle.is_empty() || s.label.to_lowercase().contains(&needle) || s.id.to_lowercase().contains(&needle))
        .map(|s| (rank(s), group_of(s), s))
        .collect();
    found.sort_by(|(a, ga, x), (b, gb, y)| a.cmp(b).then_with(|| ga.cmp(gb)).then_with(|| x.label.cmp(y.label)).then_with(|| x.id.cmp(y.id)));
    let actions: Vec<Value> = found.iter().map(|(_, group, s)| json!({"id": s.id, "label": s.label, "group": group})).collect();
    Ok(json!({"actions": actions}))
}

/// The action's own parameters: an object whose keys the command's params doc names, none of them a scope key.
fn action_params(p: &Params<'_>, spec: &CommandSpec) -> Result<Map<String, Value>> {
    let map = match p.get("params") {
        None => return Ok(Map::new()),
        Some(Value::Object(m)) => m,
        Some(_) => return Err(p.bad("`params` must be an object")),
    };
    if serde_json::to_string(map).map_or(usize::MAX, |s| s.len()) > MAX_PARAMS_BYTES {
        return Err(p.bad(format!("the parameters hold more than {} MiB", MAX_PARAMS_BYTES >> 20)));
    }
    for key in map.keys() {
        if SCOPE_KEYS.contains(&key.as_str()) {
            return Err(p.bad(format!("`{key}` comes from the scope: leave it out")));
        }
        if !names_param(spec.params, key) {
            return Err(p.bad(format!("`{key}` is not a parameter of {}", spec.id)));
        }
    }
    Ok(map.clone())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Shown,
    Selection,
    Category,
    Font,
}

impl Scope {
    fn word(self) -> &'static str {
        match self {
            Scope::Shown => "shown",
            Scope::Selection => "selection",
            Scope::Category => "category",
            Scope::Font => "font",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layers {
    Active,
    Visible,
    Masters,
}

fn names(p: &Params<'_>, key: &str) -> Result<Vec<String>> {
    Ok(p.opt_strings(key)?.unwrap_or_default().into_iter().map(str::to_string).collect())
}

/// The shown glyph and layer.
fn shown(p: &Params<'_>) -> Result<(Option<String>, Option<String>)> {
    match p.get("shown") {
        None => Ok((None, None)),
        Some(Value::Object(m)) => {
            let text = |key: &str| match m.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(s)) => Ok(Some(s.clone())),
                Some(_) => Err(p.bad(format!("`shown.{key}` is text"))),
            };
            Ok((text("glyph")?, text("layer")?))
        }
        Some(_) => Err(p.bad("`shown` is {glyph, layer?}")),
    }
}

/// The glyphs of the scope, in font order for a category or the font.
fn scope_glyphs(s: &mut Session, p: &Params<'_>, scope: Scope, shown_glyph: Option<&str>) -> Result<Vec<String>> {
    let selected = names(p, "selected")?;
    let names: Vec<String> = match scope {
        Scope::Shown => vec![shown_glyph.or(selected.first().map(String::as_str)).ok_or_else(|| p.bad("no glyph is shown or selected"))?.to_string()],
        Scope::Selection if selected.is_empty() => shown_glyph.map(str::to_string).into_iter().collect(),
        Scope::Selection => selected,
        Scope::Category => {
            let wanted = p.opt_str("category")?.unwrap_or("").trim().to_string();
            if wanted.is_empty() {
                return Err(p.bad("give the category whose glyphs the action acts on"));
            }
            let props = s.effective_props()?;
            let font = s.font()?;
            font.glyphs
                .iter()
                .filter(|g| props.get(g).and_then(|p| p.category.as_deref()).is_some_and(|c| c.eq_ignore_ascii_case(&wanted)))
                .map(|g| g.name.clone())
                .collect()
        }
        Scope::Font => s.font()?.glyphs.iter().map(|g| g.name.clone()).collect(),
    };
    let font = s.font()?;
    let mut seen = HashSet::new();
    let names: Vec<String> = names.into_iter().filter(|n| font.glyph(n).is_some() && seen.insert(n.clone())).collect();
    if names.len() > MAX_GLYPHS {
        return Err(p.bad(format!("the scope holds more than {MAX_GLYPHS} glyphs")));
    }
    Ok(names)
}

/// The layer the action acts on when the layer scope is `active`: the shown layer for the shown glyph (also when the
/// selection is empty and stands for it), else the master.
fn active_layer(p: &Params<'_>, font: &Font, scope: Scope, glyphs: &[String], shown_layer: Option<&str>) -> Result<String> {
    let of_shown = scope == Scope::Shown || (scope == Scope::Selection && names(p, "selected")?.is_empty() && !glyphs.is_empty());
    if of_shown && let Some(id) = shown_layer {
        let glyph = glyphs.first().and_then(|g| font.glyph(g));
        return match glyph.filter(|g| g.layers.iter().any(|l| l.id == id)) {
            Some(_) => Ok(id.to_string()),
            None => Err(p.bad(format!("the shown glyph has no layer `{id}`"))),
        };
    }
    match p.opt_str("master")? {
        Some(m) => font
            .masters
            .iter()
            .find(|x| x.id == m)
            .or_else(|| font.masters.iter().find(|x| x.name == m))
            .map(|x| x.id.clone())
            .ok_or_else(|| p.bad(format!("no master has the id or name `{m}`"))),
        None => font.default_master().map(|m| m.id.clone()).map_err(|_| p.bad("the font has no master")),
    }
}

fn scope_layers(p: &Params<'_>, font: &Font, scope: Scope, layers: Layers, glyphs: &[String], shown_layer: Option<&str>) -> Result<Vec<String>> {
    let active = active_layer(p, font, scope, glyphs, shown_layer)?;
    let mut out = vec![active];
    match layers {
        Layers::Active => {}
        Layers::Visible => {
            let given = p.opt_strings("visibleLayers")?;
            let ids: Vec<&str> = match given {
                Some(list) => list,
                None => glyphs
                    .iter()
                    .filter_map(|g| font.glyph(g))
                    .flat_map(|g| g.layers.iter().filter(|l| l.info.visible).map(|l| l.id.as_str()))
                    .collect(),
            };
            for id in ids {
                if !out.iter().any(|o| o == id) {
                    if out.len() >= MAX_SCOPE_LAYERS {
                        return Err(p.bad(format!("the visible layers are more than {MAX_SCOPE_LAYERS}")));
                    }
                    out.push(id.to_string());
                }
            }
        }
        Layers::Masters => out = font.masters.iter().take(MAX_SCOPE_LAYERS).map(|m| m.id.clone()).collect(),
    }
    Ok(out)
}

/// The steps that run `spec` with `params` on `glyphs` and `layers` (values or placeholders).
fn build_steps(spec: &CommandSpec, params: &Map<String, Value>, glyphs: &Value, layers: &[Value], layers_value: &Value, scope: Layers) -> Vec<Value> {
    let step = |extra: Option<(&str, Value)>| {
        let mut p = params.clone();
        p.insert("glyphs".into(), glyphs.clone());
        if let Some((key, value)) = extra {
            p.insert(key.into(), value);
        }
        json!({"command": spec.id, "params": Value::Object(p)})
    };
    if names_param(spec.params, "layers") {
        return vec![step(Some(("layers", layers_value.clone())))];
    }
    if scope == Layers::Masters && names_param(spec.params, "allMasters") {
        return vec![step(Some(("allMasters", json!(true))))];
    }
    if names_param(spec.params, "layer") {
        return layers.iter().map(|id| step(Some(("layer", id.clone())))).collect();
    }
    vec![step(None)]
}

/// The glyphs and layer ids an action set made for `scope` runs on: `window` holds `selected`, `category` and `master`
/// as `actions.plan` takes them; `given` replaces the scope's glyphs. A scope that holds no glyphs gives none.
pub(super) fn on_scope(
    s: &mut Session,
    scope: &crate::macros::Scope,
    window: &Value,
    given: Option<Vec<String>>,
) -> Result<(Vec<String>, Vec<String>)> {
    use crate::macros::{GlyphScope, LayerScope};
    let p = Params::new("script.run", window)?;
    let of = match scope.glyphs {
        GlyphScope::Shown => Scope::Shown,
        GlyphScope::Selection => Scope::Selection,
        GlyphScope::Category => Scope::Category,
        GlyphScope::Font => Scope::Font,
    };
    let layers = match scope.layers {
        LayerScope::Active => Layers::Active,
        LayerScope::Visible => Layers::Visible,
        LayerScope::Masters => Layers::Masters,
    };
    let glyphs = match given {
        Some(glyphs) => glyphs,
        None if of == Scope::Shown && names(&p, "selected")?.is_empty() => Vec::new(),
        None => scope_glyphs(s, &p, of, None)?,
    };
    let ids = scope_layers(&p, s.font()?, of, layers, &glyphs, None)?;
    Ok((glyphs, ids))
}

fn plan(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("actions.plan", raw)?;
    let id = p.str("command")?;
    let spec = find_command(id).ok_or_else(|| p.bad(format!("unknown command `{id}`")))?;
    if !is_action(spec) {
        return Err(p.bad(format!("`{id}` is not an action: an action is an editing command that takes `glyphs`")));
    }
    let params = action_params(&p, spec)?;
    let scope = match p.opt_str("scope")?.unwrap_or("selection") {
        "shown" => Scope::Shown,
        "selection" => Scope::Selection,
        "category" => Scope::Category,
        "font" => Scope::Font,
        other => return Err(p.bad(format!("`scope` must be \"shown\", \"selection\", \"category\" or \"font\", got \"{other}\""))),
    };
    let layers = match p.opt_str("layers")?.unwrap_or("active") {
        "active" => Layers::Active,
        "visible" => Layers::Visible,
        "masters" => Layers::Masters,
        other => return Err(p.bad(format!("`layers` must be \"active\", \"visible\" or \"masters\", got \"{other}\""))),
    };
    let as_set = p.bool_or("asSet", false)?;
    let (shown_glyph, shown_layer) = shown(&p)?;
    let found = scope_glyphs(s, &p, scope, shown_glyph.as_deref());
    let glyphs = match found {
        Ok(list) if !list.is_empty() => list,
        // An action set is made before any glyph is chosen: it gets its glyphs when it runs.
        Ok(_) | Err(_) if as_set => Vec::new(),
        Ok(_) => return Err(p.bad(format!("the scope ({}) holds no glyphs", scope.word()))),
        Err(e) => return Err(e),
    };
    let font = s.font()?;
    let layer_ids = scope_layers(&p, font, scope, layers, &glyphs, shown_layer.as_deref())?;
    let mut each: Vec<Value> = layer_ids.iter().map(|id| json!(id)).collect();
    let steps = if as_set {
        // The set runs on the layer in hand then, not on the one in hand now.
        if layers == Layers::Active {
            each = vec![json!({"$chosen": "layer"})];
        }
        build_steps(spec, &params, &json!({"$arg": "glyphs"}), &each, &json!({"$arg": "layers"}), layers)
    } else {
        build_steps(spec, &params, &json!(glyphs), &each, &json!(layer_ids), layers)
    };
    if steps.is_empty() {
        return Err(p.bad(format!("{}: the layer scope names no layer", spec.label)));
    }
    Ok(json!({"command": spec.id, "label": spec.label, "glyphs": glyphs, "layers": layer_ids, "steps": steps}))
}
