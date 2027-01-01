//! Part of `cmd::targets`: what more than one area uses of it.

use std::collections::{HashMap, HashSet};

use glyphcraft_tools::{Scene, Selection};
use serde_json::{Map, Value, json};

use super::*;
use crate::model::{Font, LayerSide};
use crate::params::Params;
use crate::selection_targets::{selection_targets, takes_param};

/// Most glyph entries one call may pass, and most steps one batch gets.
pub const MAX_GLYPHS: usize = glyphcraft_model::MAX_GLYPHS;

/// What is in front.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Front {
    FontView,
    EditView,
    Text,
}

/// Glyphs a command acts on in one of their layers: the layer has the same id in every one.
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphLayers {
    pub layer: String,
    pub master: String,
    pub glyphs: Vec<String>,
}

/// What the caller says is in front and selected.
pub struct Chosen<'v> {
    pub front: Front,
    /// Font View's selection or the text selection, grouped by layer.
    pub groups: Vec<GlyphLayers>,
    /// The current master.
    pub master: String,
    /// The edited glyph, when the font has it.
    pub edited: Option<&'v str>,
    pub layer: Option<&'v str>,
    pub side: LayerSide,
    selection: Option<&'v Value>,
    image: bool,
}

impl Chosen<'_> {
    /// Whether the person chose what a fired command acts on: glyphs in Font View, or an edited glyph elsewhere.
    pub fn any(&self) -> bool {
        match self.front {
            Front::FontView => !self.groups.is_empty(),
            Front::EditView | Front::Text => self.edited.is_some(),
        }
    }
}

/// What `p` says is in front and chosen, in the keys of [`CHOICE_KEYS`].
pub fn chosen<'v>(p: &Params<'v>, font: &Font) -> Result<Chosen<'v>> {
    let front = match p.str("front")? {
        "fontView" => Front::FontView,
        "editView" => Front::EditView,
        "text" => Front::Text,
        other => return Err(p.bad(format!("`front` is \"fontView\", \"editView\" or \"text\", not \"{other}\""))),
    };
    let side = match p.opt_str("side")? {
        None | Some("foreground") => LayerSide::Foreground,
        Some("background") => LayerSide::Background,
        Some(other) => return Err(p.bad(format!("`side` is \"foreground\" or \"background\", not \"{other}\""))),
    };
    let image = p.bool_or("image", false)?;
    let master = match p.opt_str("master")? {
        Some(m) => font.masters.iter().find(|x| x.id == m).ok_or_else(|| p.bad(format!("there is no master `{m}`")))?.id.clone(),
        None => font.masters.first().map(|m| m.id.clone()).ok_or_else(|| p.bad("the font has no master"))?,
    };
    let edited = p.opt_str("editedGlyph")?.filter(|name| font.glyph(name).is_some());
    let layer = p.opt_str("layer")?;
    let entries = glyph_entries(p)?;
    let groups = group(font, &entries, &master, front);
    Ok(Chosen { front, groups, master, edited, layer, side, selection: p.get("selection"), image })
}

/// The `glyphs` entries: names with an optional layer.
fn glyph_entries<'v>(p: &Params<'v>) -> Result<Vec<(&'v str, Option<&'v str>)>> {
    let Some(list) = p.opt_array("glyphs")? else { return Ok(Vec::new()) };
    if list.len() > MAX_GLYPHS {
        return Err(p.bad(format!("`glyphs` holds {} entries; at most {MAX_GLYPHS} are allowed", list.len())));
    }
    list.iter()
        .map(|entry| match entry {
            Value::String(name) => Ok((name.as_str(), None)),
            Value::Object(m) => {
                let name = m.get("glyph").and_then(Value::as_str).ok_or_else(|| p.bad("each `glyphs` entry names its `glyph`"))?;
                let layer = match m.get("layer") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(l)) => Some(l.as_str()),
                    Some(_) => return Err(p.bad("a `glyphs` entry's `layer` is a layer id")),
                };
                Ok((name, layer))
            }
            _ => Err(p.bad("`glyphs` holds glyph names or {glyph, layer?} objects")),
        })
        .collect()
}

/// The chosen glyphs grouped by the layer they act on, both in the order given, each glyph once per layer. Glyphs the
/// font lacks are left out. Font View's glyphs act on the current master; a text item on the layer it shows (its
/// master's layer when it names none or one the glyph lacks).
fn group(font: &Font, entries: &[(&str, Option<&str>)], master: &str, front: Front) -> Vec<GlyphLayers> {
    let mut groups: Vec<GlyphLayers> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for (name, layer) in entries {
        let Some(glyph) = font.glyph(name) else { continue };
        let shown = match (front, layer) {
            (Front::Text, Some(id)) => glyph.layers.iter().find(|l| l.id == *id),
            _ => None,
        };
        let (layer, of) = shown.map_or((master, master), |l| (l.id.as_str(), l.master.as_str()));
        if !seen.insert((glyph.name.clone(), layer.to_string())) {
            continue;
        }
        let index = *at.entry(layer.to_string()).or_insert_with(|| {
            groups.push(GlyphLayers { layer: layer.to_string(), master: of.to_string(), glyphs: Vec::new() });
            groups.len().saturating_sub(1)
        });
        if let Some(g) = groups.get_mut(index) {
            g.glyphs.push(glyph.name.clone());
        }
    }
    groups
}

/// The targets the canvas selection gives `spec` on the edited glyph `glyph`.
pub fn canvas_targets(font: &Font, spec: &CommandSpec, glyph: &str, chosen: &Chosen, p: &Params) -> Result<Map<String, Value>> {
    let scene = Scene::from_font_side(font, None, glyph, chosen.layer, chosen.side)
        .ok_or_else(|| p.bad(format!("glyph `{glyph}` has no layer `{}`", chosen.layer.unwrap_or("of the first master"))))?;
    let selection = match chosen.selection {
        Some(v) => Selection::from_value(v).map_err(|e| p.bad(format!("`selection`: {e}")))?,
        None => Selection::new(),
    };
    let mut targets = selection_targets(&scene, &selection, spec);
    if chosen.image && takes_param(spec, "image?: bool") {
        targets.insert("image".into(), json!(true));
    }
    Ok(targets)
}
