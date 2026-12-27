//! `path.clearLayer` and `path.clearLayerForAllMasters`: empty the drawing of a glyph on one layer, or on every master.
//!
//! The paths, components and placed images go, and the hints with them, which stand on their nodes. The width, the anchors,
//! guides, annotations and the background stay. A glyph with a locked path or component on one of the layers stays as it is on
//! all of them.

use glyphcraft_model::{Font, Glyph, Shape};
use serde_json::Value;

use super::common::{COMPONENT_LOCKED, LOCKED, Outcome, Scope, each_layer, scope};
use super::*;
use crate::EngineError;
use crate::locks::LOCKED_PATH;
use crate::params::{Params, TargetKind};

const EMPTY: &str = "the layer has no drawing";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "path.clearLayer",
            "Clear Layer",
            ["Path"],
            None,
            "{glyph: name | glyphs: [names], layer?: id (default: the first master's layer) | layers?: [ids]} empty the drawing of each layer: its paths, components, images among them and hints. The width, anchors, guides, annotations and the background stay. A locked glyph, and one with a locked path or component on one of the layers, is skipped (an error with one `glyph`); refused when no layer has a drawing → {glyphs: [names], skipped: [{glyph, layer?, reason}]}",
            has_doc,
            clear_layer
        )
        .targets(&[TargetKind::Glyphs, TargetKind::Layer]),
        cmd!(
            "path.clearLayerForAllMasters",
            "Clear Layer for All Masters",
            ["Path"],
            None,
            "{glyph: name | glyphs: [names]} path.clearLayer on the layer of every master; intermediate, alternate and backup layers stay → {glyphs: [names], skipped: [{glyph, layer?, reason}]}",
            has_doc,
            clear_all_masters
        )
        .targets(&[TargetKind::Glyphs]),
    ]
}

fn clear_layer(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.clearLayer", v)?;
    let scope = scope(&p, s.font()?)?;
    clear(s, &p, "Clear Layer", scope)
}

fn clear_all_masters(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.clearLayerForAllMasters", v)?;
    if let Some(key) = ["layer", "layers"].into_iter().find(|k| p.get(k).is_some()) {
        return Err(p.bad(format!("acts on every master: `{key}` is not taken")));
    }
    let font = s.font()?;
    let mut scope = scope(&p, font)?;
    scope.layers = font.masters.iter().map(|m| m.id.clone()).collect();
    if let Some(glyph) = scope.glyphs.first().filter(|_| scope.single).and_then(|name| font.glyph(name)) {
        // A master the glyph has no layer for has nothing to clear.
        scope.layers.retain(|id| glyph.layers.iter().any(|l| l.id == *id));
    }
    clear(s, &p, "Clear Layer for All Masters", scope)
}

fn clear(s: &mut Session, p: &Params, label: &str, mut scope: Scope) -> Result<Value> {
    let mut held = Outcome::default();
    let font = s.font()?;
    if let Some(name) = scope.glyphs.first().filter(|_| scope.single) {
        let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
        if glyph.info.locked {
            return Err(EngineError::Locked(name.clone()));
        }
        if let Some(why) = holds(glyph, &scope.layers) {
            return Err(p.bad(format!("glyph `{name}`: {why}")));
        }
    }
    scope.glyphs.retain(|name| match font.glyph(name).filter(|g| !g.info.locked).and_then(|g| holds(g, &scope.layers)) {
        Some(why) => {
            held.skip(name, None, why);
            false
        }
        None => true,
    });
    let command = p.command();
    let done = s.edit(label, |font: &mut Font| {
        each_layer(font, &scope, command, |_, layer| {
            if layer.shapes.is_empty() {
                return Ok(Some(EMPTY.to_string()));
            }
            layer.shapes.clear();
            layer.info.hints.clear();
            Ok(None)
        })
    })?;
    held.glyphs = done.glyphs;
    held.skipped.extend(done.skipped);
    let for_a_lock = |v: &Value| v.get("reason").and_then(Value::as_str).is_some_and(|r| [LOCKED, LOCKED_PATH, COMPONENT_LOCKED].contains(&r));
    if held.glyphs.is_empty() && !held.skipped.iter().any(for_a_lock) {
        return Err(p.bad(EMPTY));
    }
    Ok(held.to_json())
}

/// Why the glyph has to stay as it is: a lock on a path or component of one of `layers`.
fn holds(glyph: &Glyph, layers: &[String]) -> Option<&'static str> {
    glyph.layers.iter().filter(|l| layers.contains(&l.id)).flat_map(|l| &l.shapes).find_map(|shape| match shape {
        Shape::Path(path) if path.info.locked => Some(LOCKED_PATH),
        Shape::Component(component) if component.info.locked => Some(COMPONENT_LOCKED),
        _ => None,
    })
}
