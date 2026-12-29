//! Copies within a glyph: a layer beside itself, and paths and components of one layer into another or again into their own.
//! What a drag in Layers needs: moving a path to another layer is its copy and then its deletion, in one batch.

use std::collections::HashMap;

use glyphcraft_model::attach::is_attachment;
use glyphcraft_model::corner::is_corner;
use glyphcraft_model::{Hint, Layer, LayerSide, MAX_LAYER_HINTS, Shape};
use serde_json::{Value, json};

use super::drawing_layers::{DRAWING_GROUP, is_drawing_layer};
use super::layers::{MAX_LAYERS, new_layer_id};
use super::shared::remap_hint;
use super::*;
use crate::params::{MAX_TARGETS, Params, TargetKind, Targets};
use crate::stated_placement::Copies;

/// Most bytes in a layer or group name.
const MAX_NAME: usize = 255;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "layers.copy",
            "Copy Layer",
            [],
            None,
            "{glyph: name, layer: id, toIndex?: place among the master's layers below its master layer, the first in the font's order at 0 (default: the end, which the layer rows show first), name?: string (default: that of `layer`), group?: string | null (a layer to draw on alone: the group of the copy, null for none; left out: that of `layer`)} add a copy of a layer that is no master layer, with everything it has, under the same master → {glyph, layer: id of the copy}",
            has_doc,
            copy_layer
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            "layers.copyShapes",
            "Copy Paths to Layer",
            [],
            None,
            "{glyph: name, layer: id, side?: \"foreground\" | \"background\", shapes: [indices], to: layer id of the same glyph, which can be `layer`, toSide?: \"foreground\" | \"background\", at?: index there (default: the end)} copy paths and components into a layer, in the order they have, before the shape at `at`. Corner, cap and segment components and brushes on them go along → {glyph, layer: `to`, shapes: [indices of the copies]}",
            has_doc,
            copy_shapes
        )
        .targets(&[TargetKind::Layer, TargetKind::Shapes]),
    ]
}

fn copy_layer(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layers.copy", v)?;
    let glyph = p.str("glyph")?.to_string();
    let from = p.str("layer")?.to_string();
    let font = s.font()?;
    let held = font.glyph(&glyph).ok_or_else(|| p.bad(format!("there is no glyph `{glyph}`")))?;
    crate::check_unlocked(held)?;
    let source = held.layers.iter().find(|l| l.id == from).ok_or_else(|| p.bad(format!("glyph `{glyph}` has no layer `{from}`")))?;
    if source.is_master_layer() {
        return Err(p.bad("a master layer has no copy beside it"));
    }
    if held.layers.len() >= MAX_LAYERS {
        return Err(p.bad(format!("glyph `{glyph}` has {} layers; at most {MAX_LAYERS} are allowed", held.layers.len())));
    }
    let to = p.opt_int("toIndex", 0, MAX_LAYERS as i64)?.and_then(|to| usize::try_from(to).ok());
    let fits = |name: &str| !name.trim().is_empty() && name.len() <= MAX_NAME && !name.chars().any(char::is_control);
    let name = p.opt_str("name")?.map(str::to_string);
    if name.as_deref().is_some_and(|n| !fits(n)) {
        return Err(p.bad(format!("`name` must be a line of at most {MAX_NAME} bytes")));
    }
    // `params` reads a null as left out.
    let group = match v.get("group") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(group)) if fits(group) => Some(Some(group.clone())),
        Some(_) => return Err(p.bad(format!("`group` must be null or a line of at most {MAX_NAME} bytes"))),
    };
    if group.is_some() && !is_drawing_layer(source) {
        return Err(p.bad("`group` is for a layer to draw on"));
    }
    let id = new_layer_id(&format!("{glyph}|{from}|copy|{}", held.layers.len()), |id| held.layers.iter().any(|l| l.id == id))
        .ok_or_else(|| p.bad("could not find a free layer id"))?;
    let data = s.glyph_data()?;
    s.edit("Copy Layer", |font| {
        let mut copies = Copies::new(font, font, &data);
        let mut g = font.glyph_mut(&glyph)?;
        let source = g.layers.iter().find(|l| l.id == from).ok_or_else(|| p.bad(format!("glyph `{glyph}` has no layer `{from}`")))?;
        let mut layer: Layer = source.clone();
        copies.place(&glyph, [source], &mut layer);
        layer.id = id.clone();
        if let Some(name) = &name {
            layer.info.name = Some(name.clone());
        }
        match &group {
            Some(Some(group)) => layer.info.user_data.0.insert(DRAWING_GROUP, group_value(group)),
            Some(None) => {
                let entries = &mut layer.info.user_data.0;
                if let Some(at) = entries.entries.iter().position(|(k, _)| k.as_str() == DRAWING_GROUP) {
                    entries.remove_at(at);
                }
            }
            None => {}
        }
        let under: Vec<usize> =
            g.layers.iter().enumerate().filter(|(_, l)| l.master == layer.master && !l.is_master_layer()).map(|(i, _)| i).collect();
        let at = match to.and_then(|to| under.get(to)) {
            Some(&at) => at,
            None => g.layers.iter().rposition(|l| l.master == layer.master).map_or(g.layers.len(), |i| i + 1),
        };
        let len = g.layers.len();
        g.layers.insert(at.min(len), layer);
        Ok(())
    })?;
    Ok(json!({"glyph": glyph, "layer": id}))
}

fn group_value(group: &str) -> glyphcraft_model::plist::Value {
    glyphcraft_model::plist::Value::String(glyphcraft_model::plist::Str::from(group))
}

fn copy_shapes(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layers.copyShapes", v)?;
    let t = Targets::parse(&p)?;
    if t.shapes.is_empty()
        || !(t.points.is_empty() && t.segments.is_empty() && t.anchors.is_empty() && t.guides.is_empty() && t.annotations.is_empty())
    {
        return Err(p.bad("takes `shapes`, and no other target list"));
    }
    let to = p.str("to")?.to_string();
    let to_side = match p.opt_str("toSide")? {
        Some(side) => LayerSide::parse(side).ok_or_else(|| p.bad(format!("`toSide` must be \"foreground\" or \"background\", got \"{side}\"")))?,
        None => LayerSide::Foreground,
    };
    let font = s.font()?;
    let source = t.resolve(font)?;
    crate::check_unlocked(source.glyph)?;
    let target = source.glyph.layers.iter().find(|l| l.id == to).ok_or_else(|| p.bad(format!("glyph `{}` has no layer `{to}`", t.glyph)))?;
    let count = target.parts(to_side).shapes.len();
    let at = match p.opt_int("at", 0, i64::MAX)? {
        Some(at) => usize::try_from(at).ok().filter(|at| *at <= count).ok_or_else(|| p.bad(format!("`at` must be at most {count}")))?,
        None => count,
    };
    let mut picked = t.shapes.clone();
    picked.sort_unstable();
    picked.dedup();
    if count.saturating_add(picked.len()) > MAX_TARGETS {
        return Err(p.bad(format!("a layer holds at most {MAX_TARGETS} shapes here")));
    }
    // Within one layer and side the originals stay: a copy gives up the identifier, which names one thing there.
    let beside = source.layer.id == to && t.side == to_side;
    let mut shapes: Vec<Shape> = picked
        .iter()
        .filter_map(|&i| source.parts.shapes.get(i))
        .map(|shape| {
            // One of its own, so that the corners and hints of the original stay with the original.
            let mut copy = shape.clone().anew();
            if beside {
                match &mut copy {
                    Shape::Path(path) if path.info.identifier.is_some() => path.info.identifier = None,
                    Shape::Component(c) if c.info.identifier.is_some() => c.info.identifier = None,
                    _ => {}
                }
            }
            copy
        })
        .collect();
    super::shared::name_copies(target.parts(to_side).shapes, &mut shapes);
    let places: HashMap<usize, usize> = picked.iter().enumerate().map(|(n, &from)| (from, at + n)).collect();
    let hints: &[Hint] = match t.side {
        LayerSide::Foreground => &source.layer.info.hints,
        LayerSide::Background => source.layer.info.background.as_ref().map(|b| b.hints.as_slice()).unwrap_or_default(),
    };
    let attached: Vec<Hint> = hints
        .iter()
        .filter(|hint| is_corner(hint) || is_attachment(hint))
        .filter_map(|hint| remap_hint(hint, &|shape| places.get(&shape).copied()).filter(|_| on_any(hint, &places)))
        .collect();
    let copied: Vec<usize> = (at..at + shapes.len()).collect();
    let glyph = t.glyph.clone();
    s.edit("Copy Paths", |font| {
        let mut g = font.glyph_mut(&glyph)?;
        let layer = g.layers.iter_mut().find(|l| l.id == to).ok_or_else(|| p.bad(format!("glyph `{glyph}` has no layer `{to}`")))?;
        let parts = layer.parts_mut(to_side);
        let at = at.min(parts.shapes.len());
        parts.shapes.splice(at..at, shapes);
        if !attached.is_empty() {
            let hints = match to_side {
                LayerSide::Foreground => &mut layer.info.hints,
                LayerSide::Background => &mut layer.info.background.get_or_insert_with(Default::default).hints,
            };
            let room = MAX_LAYER_HINTS.saturating_sub(hints.len());
            // Each is a new one, not the one it was copied from.
            hints.extend(attached.into_iter().take(room).map(|hint| Hint::new(hint.family, hint.value)));
        }
        Ok(())
    })?;
    Ok(json!({"glyph": glyph, "layer": to, "shapes": copied}))
}

/// Whether `hint` points at one of the copied shapes. One that names no shape stays where it is.
fn on_any(hint: &Hint, places: &HashMap<usize, usize>) -> bool {
    super::shared::hint_shapes(hint).iter().any(|shape| places.contains_key(shape))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use glyphcraft_model::{Node, NodeKind, Path};

    use super::*;
    use glyphcraft_engine::Session;

    #[test]
    fn copies_of_paths_and_layers_stand_where_they_were_put() {
        let mut s = Session::with_document();
        // A glyph of its own: the first one of a new font has paths already.
        let n = "drawn";
        s.execute("glyph.newGlyph", &json!({"name": n})).unwrap();
        for x in [0, 100] {
            s.execute("path.addRectangle", &json!({"glyph": n, "x": x, "y": 0, "width": 50, "height": 50})).unwrap();
        }
        let master = s.font().unwrap().default_master().unwrap().id.clone();
        let layer = s.execute("layers.addDrawingLayer", &json!({"glyph": n, "name": "Sketch"})).unwrap()["layer"].clone();
        let shapes = |s: &Session, id: &str| s.font().unwrap().glyph(n).unwrap().layers.iter().find(|l| l.id == id).unwrap().shapes.clone();
        let layer_id = layer.as_str().unwrap().to_string();

        s.execute("layers.copyShapes", &json!({"glyph": n, "layer": master, "shapes": [1], "to": layer})).unwrap();
        s.execute("layers.copyShapes", &json!({"glyph": n, "layer": master, "shapes": [0], "to": layer, "at": 0})).unwrap();
        assert_eq!(shapes(&s, &layer_id).len(), 2);
        assert_eq!(shapes(&s, &layer_id)[0].clone(), shapes(&s, &master)[0].clone());
        assert_eq!(shapes(&s, &master).len(), 2, "the originals stay");
        assert!(s.execute("layers.copyShapes", &json!({"glyph": n, "layer": master, "shapes": [2], "to": layer})).is_err());
        assert!(s.execute("layers.copyShapes", &json!({"glyph": n, "layer": master, "shapes": [0], "to": layer, "at": 3})).is_err());

        let copy = s.execute("layers.copy", &json!({"glyph": n, "layer": layer, "toIndex": 0, "group": "Stems"})).unwrap()["layer"].clone();
        let glyph = s.font().unwrap().glyph(n).unwrap();
        let under: Vec<&Layer> = glyph.layers.iter().filter(|l| !l.is_master_layer()).collect();
        assert_eq!(under.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), [copy.as_str().unwrap(), layer_id.as_str()]);
        assert_eq!((under[0].info.name.as_deref(), under[0].shapes.len()), (Some("Sketch"), 2));
        assert_eq!(super::super::drawing_group(under[0]), Some("Stems"));
        assert!(s.execute("layers.copy", &json!({"glyph": n, "layer": master})).is_err());

        let out = s.execute("layers.copy", &json!({"glyph": n, "layer": copy, "group": null})).unwrap()["layer"].clone();
        let glyph = s.font().unwrap().glyph(n).unwrap();
        let out = glyph.layers.iter().find(|l| l.id == out.as_str().unwrap()).unwrap();
        assert_eq!(super::super::drawing_group(out), None, "null is out of every group");
    }

    #[test]
    fn a_copy_before_a_path_with_a_corner_leaves_the_corner_with_the_path() {
        let mut s = Session::with_document();
        let n = s.font().unwrap().glyphs.first().unwrap().name.clone();
        s.execute("path.addRectangle", &json!({"glyph": n, "x": 100, "y": 0, "width": 300, "height": 500})).unwrap();
        s.execute("glyph.newGlyph", &json!({"name": "_corner.one"})).unwrap();
        let master = s.font().unwrap().default_master().unwrap().id.clone();
        let line = [(0.0, 50.0), (-50.0, 50.0), (-50.0, 0.0), (25.0, 0.0)].map(|(x, y)| Node::new(x, y, NodeKind::Line));
        s.edit("a corner shape", |font| {
            font.glyph_mut("_corner.one")?.layers[0].shapes = vec![Shape::Path(Path::new(false, line.to_vec()))];
            Ok(())
        })
        .unwrap();
        s.execute("cornerComponent.add", &json!({"glyph": n, "points": [[0, 0]], "corner": "_corner.one"})).unwrap();

        s.execute("layers.copyShapes", &json!({"glyph": n, "layer": master, "shapes": [0], "to": master, "at": 0})).unwrap();
        let hints = &s.font().unwrap().glyph(&n).unwrap().layers[0].info.hints;
        let mut on: Vec<usize> = hints.iter().filter(|h| is_corner(h)).flat_map(super::super::shared::hint_shapes).collect();
        on.sort_unstable();
        assert_eq!(on, [0, 1], "one corner each");
    }
}
