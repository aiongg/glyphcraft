//! Components in the edit view: moving to a component's base glyph or a corner's glyph, the composites of a glyph,
//! and the settings windows of smart glyphs and smart components.
//!
//! | Command | Reached from | Does |
//! |---|---|---|
//! | `component.editBaseGlyph` | a double click on a component, its right-click menu, Search, the component Info box, Properties, Layers | edits the component's base glyph: an accent or a part with no place in text inside the letter ([`open_in_letter`]), any other as a letter of the text |
//! | `cornerComponent.editGlyph` | a double click on a corner or cap, its context menu, its Info box, Properties | edits the corner or cap glyph inside the letter ([`open_in_letter`]): where it stands when its place alone puts it there, else alone |
//! | `segmentComponent.editGlyph` | a double click on a segment component, its context menu, its Info box | edits the segment glyph, in the same way |
//! | `brush.editGlyph` | a double click on a brush, its context menu, its Info box | edits the brush glyph, in the same way |
//! | `glyph.showGlyphsUsingAsComponent` | the canvas context menu | opens a tab with every glyph that has a component of the glyph |
//! | `smartGlyph.showSettings` | a component's context menu, Info for Selection in a smart glyph, the Smart Component panel | opens Smart Glyph Settings (`dialogs::smart_settings`) |
//! | `smartComponent.showSettings` | the Smart badge of the component Info box | opens Smart Component Settings |
//!
//! After Component from Selection the new glyph is edited ([`after_run`]).

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::components::placed::{At, Opens, copy_at, opens, stands_alone};
use glyphcraft_engine::model::attach::used_glyph;
use glyphcraft_engine::model::{Font, Layer, LayerSide, Shape};
use glyphcraft_tools::attachment::{AttachmentKind, kind};
use glyphcraft_window::tabs::TabAct;
use serde_json::Value;

use super::commands::{Module, UiCommand};
use super::masters::shown_layer;
use super::params::{flag, quoted, string};
use crate::app::GlyphCraftApp;
use crate::app::models::components::{MAX_SMART_COMPONENTS, smart_model};
use crate::canvas::tools::scene;
use crate::places::edit::part::PartAt;

/// Most composites `glyph.showGlyphsUsingAsComponent` opens.
const MAX_SHOWN: usize = 10_000;

pub const MODULE: Module = Module { commands: COMMANDS, run };

const COMMANDS: &[UiCommand] = &[
    UiCommand {
        id: "component.editBaseGlyph",
        label: "Edit Base Glyph",
        menu: &[],
        shortcut: None,
        params: "{component?: index, glyph?: name, in?: name (default the edited glyph), layer?: id (default the layer shown), side?: \"foreground\" | \"background\" (default the side that is edited)} edit a base glyph. `in`, `layer` and `side` name the drawing that has the component. `component` is an index among its shapes; `glyph` names the base instead, for the selected component of that base, else the first; without both it is the only selected component. In Edit of the window with places the base opens where the component stands when it is a mark, but not a spacing combining one, or neither exported nor encoded; scaled to nothing, it opens alone at that place. Any other base, and one the layer has no component of, open as a letter of the text",
    },
    UiCommand {
        id: "cornerComponent.editGlyph",
        label: "Edit Corner Glyph",
        menu: &[],
        shortcut: None,
        params: "{corner?: index (in the layer's hint list), glyph?: name (default the edited glyph), layer?: id (default the edited layer)} edit the glyph of a corner or cap component; without `corner` it is the only selected one. In Edit of the window with places it opens where the copy stands when the copy is only moved, scaled, turned or mirrored, else alone, as it is drawn, with its origin at the node the copy is on. Only one whose hint names no node opens as a letter of the text",
    },
    UiCommand {
        id: "segmentComponent.editGlyph",
        label: "Edit Segment Glyph",
        menu: &[],
        shortcut: None,
        params: "{segmentComponent?: index (in the layer's hint list), glyph?: name (default the edited glyph), layer?: id (default the edited layer)} edit the glyph of a segment component; without `segmentComponent` it is the only selected one. In Edit of the window with places it opens where the copy stands when the copy is only moved, scaled, turned or mirrored, else alone, as it is drawn, with its origin at the node the copy is on. Only one whose hint names no node opens as a letter of the text",
    },
    UiCommand {
        id: "brush.editGlyph",
        label: "Edit Brush Glyph",
        menu: &[],
        shortcut: None,
        params: "{brush?: index (in the layer's hint list), glyph?: name (default the edited glyph), layer?: id (default the edited layer)} edit the glyph of a brush; without `brush` it is the only selected one. In Edit of the window with places it opens where the copy stands when the copy is only moved, scaled, turned or mirrored, else alone, as it is drawn, with its origin at the node the copy is on. Only one whose hint names no node opens as a letter of the text",
    },
    UiCommand {
        id: "glyph.showGlyphsUsingAsComponent",
        label: "Show all glyphs that use this glyph as a component",
        menu: &[],
        shortcut: None,
        params: "{glyph?: name (default the edited glyph)} open a new Edit View tab with every glyph that has a component of the glyph, in font order (glyph.listComposites); a glyph that no other glyph uses is an error",
    },
    UiCommand {
        id: "smartGlyph.showSettings",
        label: "Show Smart Glyph Settings",
        menu: &[],
        shortcut: None,
        params: "{glyph?: name (default the edited glyph), tab?: \"properties\" | \"layers\", layer?: id (the layer the Layers tab edits; default the layer the glyph shows), open?: bool (false closes the window)} open the Smart Glyph Settings of the glyph: its properties, and for every layer the end of each property's range it draws",
    },
    UiCommand {
        id: "smartComponent.showSettings",
        label: "Smart Component Settings",
        menu: &[],
        shortcut: None,
        params: "{glyph?: name, layer?: id (default the edited layer when `glyph` is the edited glyph or not given, else the layer the glyph shows: the Layers panel's pick, else its layer of the current master), side?: \"foreground\" | \"background\", components?: [indices] (default the selected smart components of the edited layer; required with `glyph`), open?: bool (false closes the window)} open the settings of the smart components: one control per property of their smart glyphs",
    },
];

/// The tabs of Smart Glyph Settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsTab {
    #[default]
    Properties,
    Layers,
}

/// What Smart Glyph Settings shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SmartGlyphView {
    pub glyph: String,
    pub tab: SettingsTab,
    /// The layer the Layers tab edits; `None`: the glyph's first layer.
    pub layer: Option<String>,
}

/// The components Smart Component Settings acts on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SmartTargets {
    pub glyph: String,
    pub layer: String,
    pub background: bool,
    /// Shape indices on the layer, ascending.
    pub components: Vec<usize>,
}

/// The view state of this module and of the component dialogs.
#[derive(Clone, Debug, Default)]
pub struct ComponentsView {
    /// The glyph picker of the component commands (`dialogs::glyph_picker`); `None` while closed.
    pub picker: Option<crate::dialogs::glyph_picker::PickerState>,
    pub smart_glyph: Option<SmartGlyphView>,
    pub smart_component: Option<SmartTargets>,
}

fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    let p = &command.params;
    match command.id.as_str() {
        "component.editBaseGlyph" => edit_base_glyph(app, p),
        "cornerComponent.editGlyph" => {
            edit_attached_glyph(app, p, ("corner", "corner or cap component"), &[AttachmentKind::Corner, AttachmentKind::Cap])
        }
        "segmentComponent.editGlyph" => edit_attached_glyph(app, p, ("segmentComponent", "segment component"), &[AttachmentKind::Segment]),
        "brush.editGlyph" => edit_attached_glyph(app, p, ("brush", "brush"), &[AttachmentKind::Brush]),
        "glyph.showGlyphsUsingAsComponent" => show_users(app, p),
        "smartGlyph.showSettings" => show_smart_glyph(app, p),
        "smartComponent.showSettings" => show_smart_component(app, p),
        other => Err(format!("no component command `{other}`")),
    }
}

/// The index at `key`; `None` when absent or null.
fn index(p: &Value, key: &str) -> Result<Option<usize>, String> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_u64().and_then(|n| usize::try_from(n).ok()).map(Some).ok_or_else(|| format!("`{key}` must be an index")),
    }
}

/// The edited glyph and the layer the canvas shows.
fn edited(app: &GlyphCraftApp) -> Result<(String, String, LayerSide), String> {
    let font = app.session.font().map_err(|e| e.to_string())?;
    let scene =
        scene(font, app.session.glyph_data().ok().as_deref(), &app.view, app.view.selected().focus.as_ref()).ok_or("no glyph is being edited")?;
    Ok((scene.glyph.clone(), scene.layer_id.clone(), scene.side))
}

/// The layer `layer` of `glyph`, else the edited one when `glyph` is the edited glyph, else the one it shows (the
/// Layers panel's pick, else its layer of the current master).
fn layer_of<'f>(app: &GlyphCraftApp, font: &'f Font, glyph: &str, layer: Option<&str>) -> Result<&'f Layer, String> {
    let g = font.glyph(glyph).ok_or_else(|| format!("no glyph is named `{}`", quoted(glyph)))?;
    if let Some(id) = layer {
        return g.layers.iter().find(|l| l.id == id).ok_or_else(|| format!("glyph `{glyph}` has no layer `{}`", quoted(id)));
    }
    let shown = edited(app).ok().filter(|(name, ..)| name == glyph).and_then(|(_, id, _)| g.layers.iter().find(|l| l.id == id));
    match shown {
        Some(l) => Ok(l),
        None => shown_layer(font, app.view.tab(), g).ok_or_else(|| format!("glyph `{glyph}` has no master layer")),
    }
}

/// Edits `glyph`. The selection of the glyph left goes with it.
fn edit(app: &mut GlyphCraftApp, glyph: String) {
    app.tab(TabAct::Glyph(glyph));
}

/// A copy of a glyph in the foreground of a layer: what a command opens the original of.
struct CopyIn {
    host: String,
    layer: String,
    at: At,
}

fn edit_base_glyph(app: &mut GlyphCraftApp, p: &Value) -> Result<(), String> {
    let (base, copy) = base_asked(app, p)?;
    open_copy(app, base, copy.as_ref());
    Ok(())
}

/// Opens `base` for editing: inside the letter that has `copy` of it, else as a letter of the text.
fn open_copy(app: &mut GlyphCraftApp, base: String, copy: Option<&CopyIn>) {
    if copy.is_some_and(|copy| open_in_letter(app, copy)) {
        return;
    }
    crate::places::frame::from_held(app);
    if !crate::places::commands::bring_behind(app, &base) {
        edit(app, base);
    }
}

/// The base glyph that `component.editBaseGlyph` names, which the font has, and the component of it that is meant, if one is.
fn base_asked(app: &GlyphCraftApp, p: &Value) -> Result<(String, Option<CopyIn>), String> {
    let font = app.session.font().map_err(|e| e.to_string())?;
    let known = |name: &str| if font.glyph(name).is_some() { Ok(name.to_string()) } else { Err(format!("no glyph is named `{}`", quoted(name))) };
    let (named, given) = (string(p, "glyph")?, index(p, "component")?);
    let (inside, on) = (string(p, "in")?, string(p, "layer")?);
    if let Some(name) = named {
        known(name)?;
    }
    let shown = edited(app);
    // A glyph that is named opens also where none is edited.
    if let (Err(_), Some(name), None, None, None) = (&shown, named, given, inside, on) {
        return Ok((name.to_string(), None));
    }
    let host = match inside {
        Some(name) => name.to_string(),
        None => shown.clone()?.0,
    };
    let layer = layer_of(app, font, &host, on)?;
    // The side that is edited, and what is selected, are of the layer that shows.
    let edits = shown.ok().filter(|(glyph, id, _)| *glyph == host && *id == layer.id).map(|(_, _, side)| side);
    let side = match string(p, "side")? {
        Some(name) => LayerSide::parse(name).ok_or("`side` is \"foreground\" or \"background\"")?,
        None => edits.unwrap_or_default(),
    };
    let shapes = layer.parts(side).shapes;
    let base_of = |i: usize| match shapes.get(i) {
        Some(Shape::Component(c)) => Some(c.glyph.as_str()),
        _ => None,
    };
    let selected: Vec<usize> =
        app.view.selected().selection.shapes.iter().copied().filter(|&i| edits == Some(side) && base_of(i).is_some()).collect();
    let component = match (given, named) {
        (Some(i), _) => {
            let base = base_of(i).ok_or_else(|| format!("shape {i} is not a component of the edited layer"))?;
            if let Some(name) = named.filter(|name| *name != base) {
                return Err(format!("component {i} is not one of `{}`", quoted(name)));
            }
            Some(i)
        }
        (None, Some(name)) => selected.into_iter().chain(0..shapes.len()).find(|&i| base_of(i) == Some(name)),
        (None, None) => match selected.as_slice() {
            [only] => Some(*only),
            _ => return Err("select exactly one component, or give `component` or `glyph`".into()),
        },
    };
    let base = match component.and_then(base_of).or(named) {
        Some(base) => known(base)?,
        None => return Err("select exactly one component, or give `component` or `glyph`".into()),
    };
    // What stands in the background is no part of the letter.
    let copy = component.filter(|_| side == LayerSide::Foreground).map(|i| CopyIn { host, layer: layer.id.clone(), at: At::Shape(i) });
    Ok((base, copy))
}

/// Opens the original of `copy` inside the glyph that has the copy: over it, where the copy stands, or alone. `false`, with nothing
/// done, where it opens in the line ([`opens`]) or stands nowhere, and in the window with panels, whose canvas shows one glyph.
fn open_in_letter(app: &mut GlyphCraftApp, copy: &CopyIn) -> bool {
    if app.places.is_none() {
        return false;
    }
    let (Ok(font), Ok(data)) = (app.session.font(), app.session.glyph_data()) else { return false };
    let Some(layer) = font.glyph(&copy.host).and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == copy.layer)) else { return false };
    let original = match opens(font, &data, layer, copy.at) {
        Opens::InPlace => copy_at(font, layer, copy.at).map(|copy| copy.glyph),
        Opens::Alone => stands_alone(font, layer, copy.at).map(|copy| copy.glyph),
        Opens::InLine => None,
    };
    let Some(original) = original else { return false };
    let wanted = PartAt { host: copy.host.as_str().into(), layer: copy.layer.clone(), at: copy.at, base: original.into() };
    crate::places::frame::open_part(app, wanted);
    true
}

/// `cornerComponent.editGlyph`, `segmentComponent.editGlyph` and `brush.editGlyph`: edits the glyph of the attachment that `key` names
/// by its index among the hints, else of the only selected one of these `kinds`, which messages call `noun`.
fn edit_attached_glyph(app: &mut GlyphCraftApp, p: &Value, (key, noun): (&str, &str), kinds: &[AttachmentKind]) -> Result<(), String> {
    let font = app.session.font().map_err(|e| e.to_string())?;
    let (shown, on) = (edited(app), string(p, "layer")?);
    let host = match string(p, "glyph")? {
        Some(name) => name.to_string(),
        None => shown.clone()?.0,
    };
    let layer = layer_of(app, font, &host, on)?;
    let fits = |hint: usize| layer.info.hints.get(hint).and_then(kind).is_some_and(|kind| kinds.contains(&kind));
    let hint = match index(p, key)? {
        Some(hint) if fits(hint) => hint,
        Some(hint) if hint < layer.info.hints.len() => return Err(format!("hint {hint} is not a {noun}")),
        Some(hint) => return Err(format!("the layer has no hint {hint}")),
        None => {
            // What is selected is on the layer that shows.
            let shows = shown.is_ok_and(|(glyph, id, _)| glyph == host && id == layer.id);
            let mut selected = app.view.selected().selection.hints.iter().copied().filter(|&hint| shows && fits(hint));
            match (selected.next(), selected.next()) {
                (Some(only), None) => only,
                _ => return Err(format!("select exactly one {noun}, or give `{key}`, its index in the layer's hint list")),
            }
        }
    };
    let (_, name) = layer.info.hints.get(hint).and_then(used_glyph).ok_or_else(|| format!("hint {hint} names no glyph"))?;
    if font.glyph(name).is_none() {
        return Err(format!("the glyph `{}` does not exist", quoted(name)));
    }
    let (base, copy) = (name.to_string(), CopyIn { host, layer: layer.id.clone(), at: At::Hint(hint) });
    open_copy(app, base, Some(&copy));
    Ok(())
}

fn show_users(app: &mut GlyphCraftApp, p: &Value) -> Result<(), String> {
    let glyph = match string(p, "glyph")? {
        Some(g) => g.to_string(),
        None => edited(app)?.0,
    };
    let listed = app.session.query("glyph.listComposites", &serde_json::json!({ "glyph": glyph })).map_err(|e| e.to_string())?;
    let glyphs: Vec<String> = listed
        .get("composites")
        .and_then(Value::as_array)
        .map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).take(MAX_SHOWN).collect())
        .unwrap_or_default();
    if glyphs.is_empty() {
        return Err(format!("no glyph uses `{}` as a component", quoted(&glyph)));
    }
    crate::shell::commands::run(app, &CommandRef::with_params("view.newTab", serde_json::json!({ "glyphs": glyphs })))
}

fn show_smart_glyph(app: &mut GlyphCraftApp, p: &Value) -> Result<(), String> {
    if flag(p, "open")? == Some(false) {
        app.view.components.smart_glyph = None;
        return Ok(());
    }
    let font = app.session.font().map_err(|e| e.to_string())?;
    let name = match string(p, "glyph")? {
        Some(n) => n.to_string(),
        None => super::masters::shown_glyph(font, &app.view).map(|g| g.name.clone()).ok_or("no glyph is being edited: give `glyph`")?,
    };
    let g = font.glyph(&name).ok_or_else(|| format!("there is no glyph `{}`", quoted(&name)))?;
    let tab = match string(p, "tab")? {
        None => None,
        Some("properties") => Some(SettingsTab::Properties),
        Some("layers") => Some(SettingsTab::Layers),
        Some(other) => return Err(format!("`tab` must be \"properties\" or \"layers\", got \"{}\"", quoted(other))),
    };
    let previous = app.view.components.smart_glyph.clone().filter(|v| v.glyph == name).unwrap_or_default();
    let layer = match string(p, "layer")? {
        Some(l) => {
            Some(g.layers.iter().find(|x| x.id == l).map(|x| x.id.clone()).ok_or_else(|| format!("glyph `{name}` has no layer `{}`", quoted(l)))?)
        }
        // The layer picked before stays picked while the same glyph shows and still has it.
        None => previous
            .layer
            .filter(|l| g.layers.iter().any(|x| &x.id == l))
            .or_else(|| super::masters::shown_layer(font, app.view.tab(), g).map(|l| l.id.clone())),
    };
    app.view.components.smart_glyph = Some(SmartGlyphView { glyph: name, tab: tab.unwrap_or(previous.tab), layer });
    Ok(())
}

fn show_smart_component(app: &mut GlyphCraftApp, p: &Value) -> Result<(), String> {
    if flag(p, "open")? == Some(false) {
        app.view.components.smart_component = None;
        return Ok(());
    }
    let font = app.session.font().map_err(|e| e.to_string())?;
    let side = match string(p, "side")? {
        None => None,
        Some("foreground") => Some(LayerSide::Foreground),
        Some("background") => Some(LayerSide::Background),
        Some(other) => return Err(format!("`side` must be \"foreground\" or \"background\", got \"{}\"", quoted(other))),
    };
    let (glyph, layer, side, selected) = match string(p, "glyph")? {
        Some(name) => (name.to_string(), layer_of(app, font, name, string(p, "layer")?)?, side.unwrap_or_default(), None),
        None => {
            let (glyph, shown, edited_side) = edited(app)?;
            let layer = layer_of(app, font, &glyph, Some(string(p, "layer")?.unwrap_or(&shown)))?;
            let selected: Vec<usize> = app.view.selected().selection.shapes.iter().copied().collect();
            (glyph, layer, side.unwrap_or(edited_side), Some(selected))
        }
    };
    let shapes = layer.parts(side).shapes;
    let components: Vec<usize> = match (p.get("components").filter(|v| !v.is_null()), selected) {
        (Some(v), _) => {
            let list = v.as_array().ok_or("`components` must be a list of shape indices")?;
            if list.len() > MAX_SMART_COMPONENTS {
                return Err(format!("`components` holds at most {MAX_SMART_COMPONENTS} indices"));
            }
            let mut out = Vec::with_capacity(list.len());
            for item in list {
                let i = item.as_u64().and_then(|i| usize::try_from(i).ok()).ok_or("`components` must be a list of shape indices")?;
                match shapes.get(i) {
                    None => return Err(format!("`components`: {i} does not resolve: the layer has {} shapes", shapes.len())),
                    Some(Shape::Component(c)) if font.glyph(&c.glyph).is_none_or(|g| g.info.parts.is_empty()) => {
                        return Err(format!("component {i} refers to `{}`, which is not a smart glyph", quoted(&c.glyph)));
                    }
                    Some(Shape::Component(_)) => out.push(i),
                    Some(_) => return Err(format!("shape {i} of glyph `{}` is not a component", quoted(&glyph))),
                }
            }
            out
        }
        (None, Some(selected)) => selected,
        (None, None) => return Err("give `components` with `glyph`".into()),
    };
    let model = smart_model(font, &glyph, layer, side, &components).ok_or("select a smart component, or give `components`")?;
    app.view.components.smart_component =
        Some(SmartTargets { glyph, layer: layer.id.clone(), background: side == LayerSide::Background, components: model.components });
    Ok(())
}

/// After Component from Selection succeeds on the edited glyph, the new glyph is edited, as the person would go on.
pub fn after_run(app: &mut GlyphCraftApp, id: &str, result: &Value) {
    // In the window with places one goes on with the part where it was drawn.
    if id != "glyph.componentFromSelection" || app.places.is_some() {
        return;
    }
    let (Some(name), Some(glyph)) = (result.get("name").and_then(Value::as_str), result.get("glyph").and_then(Value::as_str)) else { return };
    if edited(app).is_ok_and(|(edited, ..)| edited == glyph) {
        edit(app, name.to_string());
        app.view_changed();
    }
}
