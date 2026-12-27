//! Layers to draw on beside the drawing of a glyph. Such a layer is a backup layer that says so in its user data: every
//! source format keeps it with its glyph and no export writes it.

use glyphcraft_model::plist::{Str, Value as Stored};
use glyphcraft_model::{Layer, LayerAttrs};
use serde_json::{Value, json};

use super::layers::{MAX_LAYERS, new_layer_id};
use super::*;
use crate::params::{Params, TargetKind};

/// The key of a layer's user data that makes it a layer to draw on.
pub const DRAWING_LAYER: &str = "com.glyphcraft.drawingLayer";
/// The key of a layer's user data that names the group a layer to draw on is in.
pub const DRAWING_GROUP: &str = "com.glyphcraft.drawingGroup";
/// Most bytes in a layer or group name.
const MAX_NAME: usize = 255;

/// Whether `layer` is one to draw on, not a kept version of the drawing.
pub fn is_drawing_layer(layer: &Layer) -> bool {
    !layer.is_master_layer() && layer.info.attrs.is_empty() && layer.info.user_data.get(DRAWING_LAYER).is_some()
}

/// The group `layer` is in.
pub fn drawing_group(layer: &Layer) -> Option<&str> {
    layer.info.user_data.get(DRAWING_GROUP).and_then(|v| v.as_str())
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "layers.addDrawingLayer",
            "New Layer",
            [],
            None,
            "{glyph: name, master?: id (default: the first master), name: string} add an empty layer to draw on under the master. No export writes it; the source formats keep it → {glyph, layer: id, name}",
            has_doc,
            add
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            "layers.setDrawingGroup",
            "Group Layers",
            [],
            None,
            "{glyph: name, layers: [ids], group?: string (left out: in no group)} put layers to draw on into a group. A group is there while a layer is in it → {glyph, layers}",
            has_doc,
            group
        )
        .targets(&[TargetKind::Glyphs]),
    ]
}

fn add(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layers.addDrawingLayer", v)?;
    let font = s.font()?;
    let name = p.str("name")?.to_string();
    if name.trim().is_empty() || name.len() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(p.bad(format!("`name` must be a line of at most {MAX_NAME} bytes")));
    }
    let master = match p.opt_str("master")? {
        Some(id) => font.master(id).map_err(|_| p.bad(format!("there is no master `{id}`")))?.id.clone(),
        None => font.default_master()?.id.clone(),
    };
    let glyph = p.str("glyph")?.to_string();
    let held = font.glyph(&glyph).ok_or_else(|| p.bad(format!("there is no glyph `{glyph}`")))?;
    crate::check_unlocked(held)?;
    if held.layers.len() >= MAX_LAYERS {
        return Err(p.bad(format!("glyph `{glyph}` has {} layers; at most {MAX_LAYERS} are allowed", held.layers.len())));
    }
    let width = held.layer(&master).ok_or_else(|| p.bad(format!("glyph `{glyph}` has no drawing for master `{master}`")))?.width;
    let id = new_layer_id(&format!("{glyph}|{master}|draw|{}", held.layers.len()), |id| held.layers.iter().any(|l| l.id == id))
        .ok_or_else(|| p.bad("could not find a free layer id"))?;
    s.edit("New Layer", |font| {
        let mut g = font.glyph_mut(&glyph)?;
        let mut layer = Layer::new(master.clone(), width);
        layer.id = id.clone();
        layer.info.name = Some(name.clone());
        layer.info.attrs = LayerAttrs::default();
        layer.info.visible = true;
        layer.info.user_data.0.insert(DRAWING_LAYER, Stored::Bool(true));
        let at = g.layers.iter().rposition(|l| l.master == master).map_or(g.layers.len(), |i| i + 1);
        g.layers.insert(at, layer);
        Ok(())
    })?;
    Ok(json!({"glyph": glyph, "layer": id, "name": name}))
}

fn group(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layers.setDrawingGroup", v)?;
    let font = s.font()?;
    let glyph = p.str("glyph")?.to_string();
    let held = font.glyph(&glyph).ok_or_else(|| p.bad(format!("there is no glyph `{glyph}`")))?;
    crate::check_unlocked(held)?;
    let name = p.opt_str("group")?.map(str::to_string);
    if name.as_ref().is_some_and(|n| n.trim().is_empty() || n.len() > MAX_NAME || n.chars().any(char::is_control)) {
        return Err(p.bad(format!("`group` must be a line of at most {MAX_NAME} bytes")));
    }
    let list = p.get("layers").and_then(Value::as_array).ok_or_else(|| p.bad("`layers` is required"))?;
    if list.len() > MAX_LAYERS {
        return Err(p.bad(format!("`layers` has more than {MAX_LAYERS} ids")));
    }
    let ids: Vec<String> = list.iter().filter_map(Value::as_str).map(str::to_string).collect();
    if let Some(id) = ids.iter().find(|id| !held.layers.iter().any(|l| l.id == **id && is_drawing_layer(l))) {
        return Err(p.bad(format!("glyph `{glyph}` has no layer to draw on `{id}`")));
    }
    s.edit("Group Layers", |font| {
        let mut g = font.glyph_mut(&glyph)?;
        for layer in g.layers.iter_mut().filter(|l| ids.contains(&l.id)) {
            match &name {
                Some(name) => layer.info.user_data.0.insert(DRAWING_GROUP, Stored::String(Str::from(name.as_str()))),
                None => {
                    let entries = &mut layer.info.user_data.0;
                    if let Some(at) = entries.entries.iter().position(|(k, _)| k.as_str() == DRAWING_GROUP) {
                        entries.remove_at(at);
                    }
                }
            }
        }
        Ok(())
    })?;
    Ok(json!({"glyph": glyph, "layers": ids}))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use glyphcraft_engine::Session;

    #[test]
    fn a_layer_to_draw_on_comes_back_from_every_source_format() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-drawing-layer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for file in ["a.glyphcraft", "a.glyphs", "a.ufo"] {
            let mut s = Session::with_document();
            let glyph = s.font().unwrap().glyphs.first().unwrap().name.clone();
            let made = s.execute("layers.addDrawingLayer", &json!({"glyph": glyph, "name": "Layer 1"})).unwrap();
            let id = made["layer"].as_str().unwrap().to_string();
            s.execute("layers.setDrawingGroup", &json!({"glyph": glyph, "layers": [id], "group": "Stems"})).unwrap();
            let path = dir.join(file).to_string_lossy().into_owned();
            s.execute("file.saveAs", &json!({"path": path})).unwrap();
            let mut again = Session::new();
            again.execute("file.open", &json!({"path": path})).unwrap();
            let font = again.font().unwrap();
            let layer = font.glyph(&glyph).unwrap().layers.iter().find(|l| is_drawing_layer(l));
            let layer = layer.unwrap_or_else(|| panic!("{file} lost the layer {id}"));
            assert_eq!((layer.info.name.as_deref(), drawing_group(layer)), (Some("Layer 1"), Some("Stems")), "{file}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
