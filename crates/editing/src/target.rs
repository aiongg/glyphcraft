//! What the tools edit: the edited glyph's active layer on the edited side (`docs/spec/03a` § 4 "Addressing").

use glyphcraft_engine::Session;
use glyphcraft_engine::model::glyphdata::GlyphData;
use glyphcraft_engine::model::{Font, Layer, LayerSide, Master};
use glyphcraft_engine::view_state::ViewSwitches;
use glyphcraft_tools::Scene;
use glyphcraft_tools::extra_nodes::{MAX_CROSSING_POINT_WORK, extra_nodes_within};

/// The glyph, layer, side and path focus an editor asks to edit. Names that do not resolve fall back as each field
/// says, so a stale target still edits something sensible.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EditTarget {
    /// The glyph asked for; the font's first glyph when `None` or not in the font.
    pub glyph: Option<String>,
    /// The active layer's id: a master, special or backup layer of the glyph. `None`, or an id the glyph does not
    /// have: the glyph's layer of the current master.
    pub layer: Option<String>,
    /// The current master's id; the font's first master when `None` or not in the font.
    pub master: Option<String>,
    /// The edited side of the layer.
    pub side: LayerSide,
    /// The paths whose nodes alone show and take the selection (`path.focusOnSelectedPath`).
    pub focus: Option<Vec<usize>>,
}

/// What the scene of [`scene`] shows. The default is the bare edited side: its nodes, anchors and annotations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneOptions {
    /// The background shows behind the foreground (it can be hit and snapped to).
    pub background: bool,
    /// Guides show.
    pub guides: bool,
    /// Extra nodes (where paths cross) show and can be selected.
    pub extra_nodes: bool,
    /// The nodes and handles of the edited side show.
    pub nodes: bool,
    /// Its anchors show.
    pub anchors: bool,
    /// Its annotations show.
    pub annotations: bool,
}

impl Default for SceneOptions {
    fn default() -> Self {
        Self { background: false, guides: false, extra_nodes: false, nodes: true, anchors: true, annotations: true }
    }
}

impl SceneOptions {
    /// The scene as the session's view switches show it.
    pub fn of(switches: &ViewSwitches) -> Self {
        Self {
            background: switches.background,
            guides: switches.guides,
            extra_nodes: switches.extra_nodes,
            nodes: switches.nodes,
            anchors: switches.anchors,
            annotations: switches.annotations,
        }
    }

    /// The options for the tool `id`. Only the tools that select leave hidden nodes alone: the others draw and change
    /// outlines by them.
    pub fn for_tool(self, id: &str) -> Self {
        Self { nodes: self.nodes || !matches!(id, "select" | "lasso" | glyphcraft_tools::all_layers::ID), ..self }
    }
}

/// What a selection belongs to: an [`EditTarget`] resolved against a font.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// The session id of the document the glyph is in: two open fonts can have the same glyph and layer ids. `None` when it
    /// was resolved against a font alone ([`resolve`]).
    pub document: Option<u64>,
    pub glyph: String,
    pub layer: String,
    pub side: LayerSide,
}

impl Target {
    /// The target's layer: a master, special or backup layer. [`Glyph::layer`](glyphcraft_engine::model::Glyph::layer)
    /// finds master layers only.
    pub fn layer_in<'f>(&self, font: &'f Font) -> Option<&'f Layer> {
        font.glyph(&self.glyph)?.layers.iter().find(|l| l.id == self.layer)
    }
}

/// The edited glyph: the one asked for, else the font's first.
pub fn edited_glyph<'f>(font: &'f Font, target: &EditTarget) -> Option<&'f str> {
    match target.glyph.as_deref().and_then(|name| font.glyphs.get(name)) {
        Some(glyph) => Some(glyph.name.as_str()),
        None => font.glyphs.first().map(|g| g.name.as_str()),
    }
}

/// The current master: the one asked for, else the font's first.
pub fn current_master<'f>(font: &'f Font, target: &EditTarget) -> Option<&'f Master> {
    target.master.as_deref().and_then(|id| font.masters.iter().find(|m| m.id == id)).or_else(|| font.masters.first())
}

/// The active layer: the edited glyph's layer asked for, else its layer of the current master.
pub fn active_layer<'f>(font: &'f Font, target: &EditTarget) -> Option<&'f Layer> {
    let glyph = font.glyph(edited_glyph(font, target)?)?;
    if let Some(id) = target.layer.as_deref()
        && let Some(layer) = glyph.layers.iter().find(|l| l.id == id)
    {
        return Some(layer);
    }
    glyph.layer(&current_master(font, target)?.id)
}

/// The id of the active layer, also where the glyph has none in that master yet: the first thing drawn there makes it.
fn active_layer_id<'f>(font: &'f Font, target: &EditTarget) -> Option<&'f str> {
    let master = target.layer.as_deref().and_then(|id| font.masters.iter().find(|m| m.id == id));
    let glyph = font.glyph(edited_glyph(font, target)?)?;
    let open = master.filter(|master| !glyph.layers.iter().any(|l| l.id == master.id));
    match (open, active_layer(font, target)) {
        (None, Some(layer)) => Some(layer.id.as_str()),
        (Some(master), _) => Some(master.id.as_str()),
        (None, None) => current_master(font, target).map(|master| master.id.as_str()),
    }
}

/// The active layer's master, else the current master: its metric lines, zones and curve tension apply.
pub fn active_master<'f>(font: &'f Font, target: &EditTarget) -> Option<&'f Master> {
    let glyph = edited_glyph(font, target).and_then(|name| font.glyph(name));
    let id = active_layer_id(font, target);
    let layer = glyph.zip(id).and_then(|(glyph, id)| glyph.layers.iter().find(|l| l.id == id));
    let master = layer.map(|layer| layer.master.as_str()).or(id);
    font.masters.iter().find(|m| Some(m.id.as_str()) == master).or_else(|| current_master(font, target))
}

/// What `target` edits in `font`: the edited glyph's active layer, on the edited side.
pub fn resolve(font: &Font, target: &EditTarget) -> Option<Target> {
    let glyph = edited_glyph(font, target)?;
    let layer = active_layer_id(font, target)?;
    Some(Target { document: None, glyph: glyph.to_string(), layer: layer.to_string(), side: target.side })
}

/// What `target` edits in the active document of `session`. What is selected, picked or dragged is kept with this one, so that
/// it ends when another document becomes active.
pub fn resolve_active(session: &Session, target: &EditTarget) -> Option<Target> {
    let doc = session.active()?;
    Some(Target { document: Some(doc.id), ..resolve(&doc.font, target)? })
}

/// [`scene`] of the session's font, without the shapes that are hidden.
pub fn shown_scene<'s>(session: &'s Session, target: &EditTarget, options: SceneOptions) -> Option<Scene<'s>> {
    let mut scene = scene(session.font().ok()?, session.glyph_data().ok().as_deref(), target, options)?;
    scene.hide_shapes(&session.hidden_shapes);
    Some(scene)
}

/// The scene the tools work on: the edited side of the edited glyph's active layer, with `target`'s path focus.
/// `data` is the session's glyph data, so the snapped metric lines are the drawn ones.
pub fn scene<'f>(font: &'f Font, data: Option<&GlyphData>, target: &EditTarget, options: SceneOptions) -> Option<Scene<'f>> {
    let glyph = edited_glyph(font, target)?;
    let mut scene = Scene::from_font_side(font, data, glyph, active_layer_id(font, target), target.side)?;
    scene.focus = target.focus.clone();
    scene.background_shown = options.background;
    scene.guides_shown = options.guides;
    scene.nodes_shown = options.nodes;
    scene.anchors_shown = options.anchors;
    scene.annotations_shown = options.annotations;
    if options.guides
        && let (Some(data), Some(glyph)) = (data, font.glyph(glyph))
        && let Some(master) = active_master(font, target)
    {
        scene.hidden_global_guides = glyphcraft_engine::cmd::guide::out_of_scope(font, data, glyph, master);
    }
    if options.extra_nodes {
        scene.extra_nodes = extra_nodes_within(&scene.layer, MAX_CROSSING_POINT_WORK);
    }
    Some(scene)
}
