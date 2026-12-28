//! Layers to draw on beside the drawing of a glyph. Such a layer is a backup layer that says so in its user data: every
//! source format keeps it with its glyph and no export writes it.

pub use glyphcraft_model::backgrounds::{DRAWING_GROUP, DRAWING_LAYER};

use glyphcraft_model::backgrounds::{BACKGROUND_NAME, SHAPE_NAME};
use glyphcraft_model::plist::{Str, Value as Stored};
use glyphcraft_model::{AxisRule, Background, Font, Glyph, Layer, PerAxis};
use serde_json::{Value, json};

use super::layers::{MAX_LAYERS, layer_name, new_layer_id};
use super::*;
use crate::params::{Params, TargetKind};
use crate::stated_placement::Copies;

/// Most bytes in a group name.
const MAX_NAME: usize = 255;

/// Whether `layer` is one to draw on, not a kept version of the drawing.
pub fn is_drawing_layer(layer: &Layer) -> bool {
    layer.is_background_layer()
}

/// The group `layer` is in.
pub fn drawing_group(layer: &Layer) -> Option<&str> {
    layer.info.user_data.get(DRAWING_GROUP).and_then(|v| v.as_str())
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "layers.addDrawingLayer",
            "New Background",
            [],
            None,
            "{glyph: name, master?: id (default: the first master), allMasters?: bool (default: false), name?: string (default: Background, Background 2 and so on)} add an empty background behind the drawings of the master, or behind those of all masters. It is a layer of its own; the background a layer holds itself is another one. No export writes it; the source formats keep it → {glyph, layer: id, name}",
            has_doc,
            add
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            "layers.moveBackground",
            "Move Background",
            [],
            None,
            "{glyph: name, layer: id, side?: \"background\" (the background the layer holds itself; left out: `layer` is a background), master?: id | allMasters?: true, copy?: bool (default: false)} put a background behind the drawings of another master or behind those of all masters, or a copy of it there. The background of `side` becomes a layer of its own → {glyph, layer: id of the background, name}",
            has_doc,
            place
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            "layers.nameShape",
            "Rename Alternate Shape",
            [],
            None,
            "{glyph: name, layer: id, name: string (at most 255 bytes, no control characters; empty removes the name)} name the shape that `layer` draws, in every master: all layers with the same axis rules, or the master layers for a layer without any → {glyph, layers: [ids], name: string | null}",
            has_doc,
            name_shape
        )
        .targets(&[TargetKind::Layer]),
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

fn drawn<'f>(p: &Params, font: &'f Font, glyph: &str) -> Result<&'f Glyph> {
    let held = font.glyph(glyph).ok_or_else(|| p.bad(format!("there is no glyph `{glyph}`")))?;
    crate::check_unlocked(held)?;
    Ok(held)
}

fn has_room(p: &Params, held: &Glyph) -> Result<()> {
    if held.layers.len() >= MAX_LAYERS {
        return Err(p.bad(format!("glyph `{}` has {} layers; at most {MAX_LAYERS} are allowed", held.name, held.layers.len())));
    }
    Ok(())
}

/// The width of the drawing for `master`.
fn width_in(p: &Params, held: &Glyph, master: &str) -> Result<f64> {
    Ok(held.layer(master).ok_or_else(|| p.bad(format!("glyph `{}` has no drawing for master `{master}`", held.name)))?.width)
}

/// The next name nobody gave: Background, then Background 2 and so on. The background a layer holds itself goes by the first.
fn next_name(glyph: &Glyph) -> String {
    let further = glyph.layers.iter().filter(|l| l.is_background_layer()).filter_map(|l| l.info.name.as_deref());
    let own = glyph.layers.iter().filter(|l| l.info.background.as_ref().is_some_and(|b| !b.is_empty()));
    let number = |name: &str| match name.strip_prefix("Background")? {
        "" => Some(1),
        rest => rest.strip_prefix(' ')?.parse::<u32>().ok(),
    };
    let last = further.chain(own.map(|l| l.own_text(BACKGROUND_NAME).unwrap_or("Background"))).filter_map(number).max();
    last.map_or_else(|| "Background".to_owned(), |last| format!("Background {}", last.saturating_add(1)))
}

/// Puts `layer` after the others of its master.
fn append(glyph: &mut Glyph, layer: Layer) {
    let at = glyph.layers.iter().rposition(|l| l.master == layer.master).map_or(glyph.layers.len(), |i| i.saturating_add(1));
    glyph.layers.insert(at.min(glyph.layers.len()), layer);
}

fn add(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layers.addDrawingLayer", v)?;
    let font = s.font()?;
    let master = match p.opt_str("master")? {
        Some(id) => font.master(id).map_err(|_| p.bad(format!("there is no master `{id}`")))?.id.clone(),
        None => font.default_master()?.id.clone(),
    };
    let for_all = p.bool_or("allMasters", false)?;
    let glyph = p.str("glyph")?.to_string();
    let held = drawn(&p, font, &glyph)?;
    has_room(&p, held)?;
    let name = layer_name(&p, "name")?.unwrap_or_else(|| next_name(held));
    let width = width_in(&p, held, &master)?;
    let id = new_layer_id(&format!("{glyph}|{master}|draw|{}", held.layers.len()), |id| held.layers.iter().any(|l| l.id == id))
        .ok_or_else(|| p.bad("could not find a free layer id"))?;
    s.edit("New Background", |font| {
        let mut g = font.glyph_mut(&glyph)?;
        let mut layer = Layer::new(master.clone(), width);
        layer.id = id.clone();
        layer.info.name = Some(name.clone());
        layer.info.visible = true;
        layer.make_background(for_all);
        append(&mut g, layer);
        Ok(())
    })?;
    Ok(json!({"glyph": glyph, "layer": id, "name": name}))
}

/// The background a layer holds itself as a layer of its own.
fn standing_alone(background: Background, master: &str) -> Layer {
    let Background { shapes, anchors, guides, hints, annotations, image, extra } = background;
    let mut layer = Layer::new(master, 0.0);
    (layer.shapes, layer.anchors, layer.extra) = (shapes, anchors, extra);
    let info = &mut *layer.info;
    (info.guides, info.hints, info.annotations, info.image, info.visible) = (guides, hints, annotations, image, true);
    layer
}

fn place(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layers.moveBackground", v)?;
    let font = s.font()?;
    let glyph = p.str("glyph")?.to_string();
    let from = p.str("layer")?.to_string();
    let copies = p.bool_or("copy", false)?;
    let held = drawn(&p, font, &glyph)?;
    let missing = || p.bad(format!("glyph `{glyph}` has no layer `{from}`"));
    let source = held.layers.iter().find(|l| l.id == from).ok_or_else(missing)?;
    let own = match p.opt_str("side")? {
        None => false,
        Some("background") => true,
        Some(side) => return Err(p.bad(format!("`side` must be \"background\", got \"{side}\""))),
    };
    let (master, for_all) = match (p.opt_str("master")?, p.bool_or("allMasters", false)?) {
        (Some(id), false) => (font.master(id).map_err(|_| p.bad(format!("there is no master `{id}`")))?.id.clone(), false),
        (None, true) => (source.master.clone(), true),
        _ => return Err(p.bad("takes either `master` or `allMasters`")),
    };
    let width = width_in(&p, held, &master)?;
    let empty = || p.bad(format!("layer `{from}` of glyph `{glyph}` has no background"));
    if own {
        source.info.background.as_ref().filter(|b| !b.is_empty()).ok_or_else(empty)?;
    } else if !source.is_background_layer() {
        return Err(p.bad(format!("layer `{from}` of glyph `{glyph}` is not a background")));
    }
    let name = match source.info.name.as_deref().filter(|_| !own).or_else(|| source.own_text(BACKGROUND_NAME).filter(|_| own)) {
        Some(name) => name.to_owned(),
        // It counts itself, and a moved one is the only one of its name.
        None if copies => next_name(held),
        None => "Background".to_owned(),
    };
    let id = if own || copies {
        has_room(&p, held)?;
        new_layer_id(&format!("{glyph}|{from}|{master}|behind|{}", held.layers.len()), |id| held.layers.iter().any(|l| l.id == id))
            .ok_or_else(|| p.bad("could not find a free layer id"))?
    } else {
        from.clone()
    };
    let data = s.glyph_data()?;
    s.edit(if copies { "Copy Background" } else { "Move Background" }, |font| {
        let mut held = Copies::new(font, font, &data);
        let mut g = font.glyph_mut(&glyph)?;
        let at = g.layers.iter().position(|l| l.id == from).ok_or_else(missing)?;
        let source = g.layers.get_mut(at).ok_or_else(missing)?;
        let mut layer = if own {
            let background = if copies { source.info.background.clone() } else { source.info.background.take() };
            if !copies {
                source.set_own_text(BACKGROUND_NAME, None);
            }
            let mut layer = standing_alone(background.ok_or_else(empty)?, &master);
            if copies {
                layer.forget_ids();
            }
            layer
        } else if copies {
            let mut layer = source.clone();
            held.place(&glyph, [&*source], &mut layer);
            layer
        } else {
            g.layers.remove(at)
        };
        (layer.id, layer.master, layer.width) = (id.clone(), master.clone(), width);
        layer.info.name = Some(name.clone());
        layer.make_background(for_all);
        append(&mut g, layer);
        Ok(())
    })?;
    Ok(json!({"glyph": glyph, "layer": id, "name": name}))
}

fn name_shape(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layers.nameShape", v)?;
    let font = s.font()?;
    let glyph = p.str("glyph")?.to_string();
    let id = p.str("layer")?;
    let name = match p.str("name")? {
        "" => None,
        _ => layer_name(&p, "name")?,
    };
    let held = drawn(&p, font, &glyph)?;
    let of = held.layers.iter().find(|l| l.id == id).ok_or_else(|| p.bad(format!("glyph `{glyph}` has no layer `{id}`")))?;
    // An axis without a rule and one with an open rule are the same.
    let rules = |rules: &PerAxis<AxisRule>| {
        let mut own = rules.in_order(&font.axes).into_owned();
        own.resize(own.len().max(font.axes.len()), AxisRule::default());
        own
    };
    let (range, plain) = (rules(&of.info.attrs.axis_rules), of.info.attrs.axis_rules.is_empty());
    let own = |l: &&Layer| {
        let own = &l.info.attrs.axis_rules;
        if plain { l.is_master_layer() && own.is_empty() } else { !own.is_empty() && rules(own) == range }
    };
    let ids: Vec<String> = held.layers.iter().filter(own).map(|l| l.id.clone()).collect();
    s.edit("Rename Alternate Shape", |font| {
        let mut g = font.glyph_mut(&glyph)?;
        for layer in g.layers.iter_mut().filter(|l| ids.contains(&l.id)) {
            layer.set_own_text(SHAPE_NAME, name.as_deref());
        }
        Ok(())
    })?;
    Ok(json!({"glyph": glyph, "layers": ids, "name": name}))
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
