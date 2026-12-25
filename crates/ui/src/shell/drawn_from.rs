//! "Drawn from" of a component in every master ([`super::every_weight`]). A layer of the base glyph and a place on the axes belong to one
//! master, so `component.setInstanceLocation` is not repeated as it is: each layer gets what stands for the same thing in its own master.
//!
//! | Changed on the edited layer | Another layer |
//! |---|---|
//! | the same master | the same master |
//! | the layer of its own master | that of its own master |
//! | another layer of its own master | the one of the same name and kind in its own master |
//! | a layer of another master | stays as it is |
//! | a value on an axis | the value, where both layers stand at the same place on that axis, else it stays as it is there |
//! | a value on an axis taken away | taken away |
//!
//! An intermediate layer draws its components at its own place, which no layer of the base glyph stands for: it keeps what it has when a
//! layer is chosen. With a value on one axis it gets its own place on the others, since the command puts those at the master's.
//!
//! A layer that keeps something for want of a counterpart is named, with the reason.

use std::collections::BTreeMap;

use glyphcraft_engine::model::{Component, Font, Glyph, Layer, Shape, pinned};
use serde_json::{Map, Value, json};

pub const COMMAND: &str = "component.setInstanceLocation";

/// Why a layer keeps what its component is drawn from.
const OTHER_MASTER: &str = "a layer of another master was chosen";
const NO_COUNTERPART: &str = "the component has no such layer there";
const OTHER_PLACE: &str = "it stands elsewhere on the axis";
const BETWEEN: &str = "it is drawn between the masters";
const NOT_DRAWN: &str = "the component cannot be drawn there";

/// Two places on an axis closer than this are one.
const SAME_PLACE: f64 = 1e-9;

/// What another layer gets.
#[derive(Debug, Default, PartialEq)]
pub struct Own {
    /// The parameters for it; `None` when nothing changes there.
    pub params: Option<Map<String, Value>>,
    /// Why it keeps something the edited layer changed.
    pub left: Option<&'static str>,
}

/// What the layer `other` of `glyph` gets when `params` go to the layer `edited`.
pub fn for_layer(font: &Font, edited: &Layer, other: &Layer, params: &Map<String, Value>) -> Own {
    let mut own = params.clone();
    // The command reads `null` as nothing given.
    own.retain(|_, value| !value.is_null());
    let params = &own.clone();
    own.insert("layer".into(), json!(other.id));
    let (name, location) = (params.get("layerName").and_then(Value::as_str), params.get("location").and_then(Value::as_object));
    let parts = component(edited, params).zip(component(other, params));
    // Nothing given takes both away, in every master. What the command refuses on the edited layer needs no counterpart.
    let Some((from, to)) = parts.filter(|_| name.is_some() || location.is_some()) else { return Own { params: Some(own), left: None } };
    let mut left = None;
    if let Some(name) = name.filter(|name| !name.is_empty()) {
        match counterpart(font, (edited, from), (other, to), name) {
            Ok(id) => {
                own.insert("layerName".into(), json!(id));
            }
            Err(why) => {
                own.remove("layerName");
                left = Some(why);
            }
        }
    }
    if let Some(given) = location {
        let had = to.location().unwrap_or_default();
        let (now, kept) = place(font, (edited, from), (other, &had), given);
        if kept {
            left = left.or(Some(OTHER_PLACE));
        }
        if now == had {
            own.remove("location");
        } else if is_drawn(font, to, other, &now) {
            own.insert("location".into(), json!(now));
        } else {
            own.remove("location");
            left = left.or(Some(NOT_DRAWN));
        }
    }
    // Without either the command would take both away.
    let changes = own.contains_key("layerName") || own.contains_key("location");
    Own { params: changes.then_some(own), left }
}

/// The component `params` name on `layer`, or its only one.
fn component<'l>(layer: &'l Layer, params: &Map<String, Value>) -> Option<&'l Component> {
    let part = |shape: &'l Shape| if let Shape::Component(part) = shape { Some(part) } else { None };
    match params.get("component") {
        Some(nth) => layer.shapes.get(usize::try_from(nth.as_u64()?).ok()?).and_then(part),
        None => layer.shapes.iter().find_map(part),
    }
}

/// The layer of the base glyph that is to `other` what `name` is to `edited`; each layer comes with its component.
fn counterpart(font: &Font, (edited, from): (&Layer, &Component), (other, to): (&Layer, &Component), name: &str) -> Result<String, &'static str> {
    let chosen = font.glyph(&from.glyph).and_then(|base| named(font, base, name)).ok_or(NO_COUNTERPART)?;
    let base = font.glyph(&to.glyph).ok_or(NO_COUNTERPART)?;
    if !other.info.attrs.coordinates.is_empty() {
        return Err(BETWEEN);
    }
    if other.master == edited.master && from.glyph == to.glyph {
        return Ok(chosen.id.clone());
    }
    if chosen.master != edited.master {
        return Err(OTHER_MASTER);
    }
    if chosen.is_master_layer() {
        return base.layer(&other.master).map(|layer| layer.id.clone()).ok_or(NO_COUNTERPART);
    }
    let (called, kind) = (&chosen.info.name, &chosen.info.attrs);
    if called.as_deref().is_none_or(str::is_empty) && kind.is_empty() {
        return Err(NO_COUNTERPART);
    }
    let same = |layer: &&Layer| layer.master == other.master && !layer.is_master_layer() && layer.info.name == *called && layer.info.attrs == *kind;
    let mut found = base.layers.iter().filter(same);
    match (found.next(), found.next()) {
        (Some(layer), None) => Ok(layer.id.clone()),
        _ => Err(NO_COUNTERPART),
    }
}

/// The layer of `base` that `name` names, as the command reads it: a layer's id, else the name of a master, else that of a layer.
fn named<'g>(font: &Font, base: &'g Glyph, name: &str) -> Option<&'g Layer> {
    let by_master = || font.masters.iter().filter(|master| master.name == name).find_map(|master| base.layer(&master.id));
    let by_name = || base.layers.iter().find(|layer| !layer.is_master_layer() && layer.info.name.as_deref() == Some(name));
    base.layers.iter().find(|layer| layer.id == name).or_else(by_master).or_else(by_name)
}

/// The place on the axes for `other`, whose component is at `had`, when that of `edited` goes to `given`; and whether it keeps a
/// value of its own on an axis that changed.
fn place(
    font: &Font,
    (edited, from): (&Layer, &Component),
    (other, had): (&Layer, &BTreeMap<String, f64>),
    given: &Map<String, Value>,
) -> (BTreeMap<String, f64>, bool) {
    let before = from.location().unwrap_or_default();
    let (mut now, mut kept) = (had.clone(), false);
    for (tag, value) in given {
        let Some(value) = value.as_f64().filter(|value| before.get(tag) != Some(value)) else { continue };
        if stands(font, edited, tag).zip(stands(font, other, tag)).is_some_and(|(a, b)| (a - b).abs() < SAME_PLACE) {
            now.insert(tag.clone(), value);
        } else {
            kept |= had.get(tag) != Some(&value);
        }
    }
    now.retain(|tag, _| given.contains_key(tag) || !before.contains_key(tag));
    if now != *had {
        // The command refuses an axis the font does not have.
        now.retain(|tag, _| font.axes.iter().any(|axis| axis.tag == *tag));
        own_place(font, other, &mut now);
    }
    (now, kept)
}

/// Gives a location on an intermediate layer the layer's own place on the axes it leaves out. One that says no more than
/// where the layer stands goes away.
fn own_place(font: &Font, layer: &Layer, location: &mut BTreeMap<String, f64>) {
    if layer.info.attrs.coordinates.is_empty() || location.is_empty() {
        return;
    }
    let is_there = |(tag, value): (&String, &f64)| stands(font, layer, tag).is_some_and(|at| (at - value).abs() < SAME_PLACE);
    if location.iter().all(is_there) {
        location.clear();
        return;
    }
    for axis in font.axes.iter().filter(|axis| layer.info.attrs.coordinates.on(axis.id).copied().flatten().is_some()) {
        if let Some(at) = stands(font, layer, &axis.tag) {
            location.entry(axis.tag.clone()).or_insert(at);
        }
    }
}

/// Whether the command takes `location` for the component `part` of `layer`: what it refuses for one layer it refuses for all.
fn is_drawn(font: &Font, part: &Component, layer: &Layer, location: &BTreeMap<String, f64>) -> bool {
    if location.is_empty() {
        return true;
    }
    let mut part = part.clone();
    part.set_location(location);
    font.glyph(&part.glyph).is_some_and(|base| base.info.parts.is_empty()) && pinned::component_paths(font, &part, &layer.master).is_ok()
}

/// Where `layer` stands on the axis `tag`: an intermediate layer at its own place, any other at its master's.
fn stands(font: &Font, layer: &Layer, tag: &str) -> Option<f64> {
    let nth = font.axes.iter().position(|axis| axis.tag == tag)?;
    let own = font.axes.get(nth).and_then(|axis| layer.info.attrs.coordinates.on(axis.id)).copied().flatten();
    own.or_else(|| Some(font.masters.iter().find(|master| master.id == layer.master)?.location.design(&font.axes, nth)))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use glyphcraft_engine::model::Axis;

    use super::*;

    /// An intermediate layer draws its components at its own place. It keeps that when its master's component gets another
    /// layer, and on the axes that were not changed.
    #[test]
    fn an_intermediate_layer_keeps_its_own_place() {
        let mut s = crate::places::testing::font();
        let ids = crate::places::testing::masters(&s);
        s.execute("glyph.addComponent", &json!({"glyph": "h", "component": "o", "allMasters": true})).unwrap();
        s.edit("a second axis and a drawing between the masters", |font| {
            font.axes.edit().push(Axis { name: "Width".into(), tag: "wdth".into(), ..Axis::default() });
            let axes = font.axes.clone();
            let mut wide = font.masters[0].clone();
            wide.id = "m03".into();
            wide.name = "Wide".into();
            wide.location = axes.at([100.0, 200.0]);
            let masters = std::sync::Arc::make_mut(&mut font.masters);
            for (master, at) in masters.iter_mut().zip([100.0, 900.0]) {
                master.location = axes.at([at, 100.0]);
            }
            masters.push(wide);
            for name in ["o", "h"] {
                let mut glyph = font.glyph_mut(name)?;
                let mut layer = glyph.layers[0].clone();
                layer.id = "m03".into();
                layer.master = "m03".into();
                glyph.layers.push(layer.clone());
                layer.id = "between".into();
                layer.master.clone_from(&ids[0]);
                layer.info.attrs.coordinates = axes.at([Some(500.0), None]);
                glyph.layers.push(layer);
            }
            Ok(())
        })
        .unwrap();
        let mut font = s.font().unwrap().clone();
        let own = |font: &Font, id: &str, params: Value| {
            let layers = &font.glyph("h").unwrap().layers;
            let layer = layers.iter().find(|layer| layer.id == id).unwrap();
            for_layer(font, &layers[0], layer, params.as_object().unwrap())
        };
        let light = own(&font, "between", json!({"component": 1, "layerName": ids[0]}));
        assert_eq!(light, Own { params: None, left: Some(BETWEEN) });
        let wider = json!({"component": 1, "location": {"wdth": 150.0}});
        let place = |own: &Own| own.params.as_ref().map(|params| params["location"].clone());
        assert_eq!(place(&own(&font, "between", wider.clone())), Some(json!({"wdth": 150.0, "wght": 500.0})));
        assert_eq!(place(&own(&font, &ids[1], wider.clone())), Some(json!({"wdth": 150.0})), "Bold is as wide as Light");
        assert_eq!(own(&font, "m03", wider), Own { params: None, left: Some(OTHER_PLACE) });
        // The value taken away again leaves nothing behind.
        for layer in &mut font.glyph_mut("h").unwrap().layers {
            let at = if layer.id == "between" { vec![("wdth", 150.0), ("wght", 500.0)] } else { vec![("wdth", 150.0)] };
            let Some(Shape::Component(part)) = layer.shapes.get_mut(1) else { continue };
            part.set_location(&at.into_iter().map(|(tag, at)| (tag.to_string(), at)).collect());
        }
        assert_eq!(place(&own(&font, "between", json!({"component": 1, "location": {}}))), Some(json!({})));
    }
}
