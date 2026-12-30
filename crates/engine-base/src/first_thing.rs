//! The first thing on a layer the glyph does not have in that master yet: the commands that add one make the layer with it, in
//! the same undo step. The commands that draw a path (`path.addPath` and those like it) do so themselves.

use std::collections::HashSet;

use glyphcraft_components::undrawn::stand_in;
use glyphcraft_model::Layer;
use serde_json::Value;

use crate::cmd::CommandSpec;
use crate::{Result, Session, check_unlocked};

/// The commands that put something on the layer they are given.
const ADDS: [&str; 7] = ["annotation.add", "anchor.add", "edit.paste", "glyph.addComponent", "glyph.addImage", "glyph.createComposite", "guide.add"];

/// Runs `spec`, on a layer made for it in each glyph that has none. One that nothing came onto goes again.
pub(crate) fn run(s: &mut Session, spec: &CommandSpec, params: &Value) -> Result<Value> {
    let missing = missing(s, spec, params);
    if missing.is_empty() {
        return (spec.run)(s, params);
    }
    s.one_step(spec.label, |s| {
        s.edit(spec.label, |font| {
            for (glyph, made) in &missing {
                let mut glyph = font.glyph_mut(glyph)?;
                check_unlocked(&glyph)?;
                glyph.layers.push(made.clone());
            }
            Ok(())
        })?;
        let reply = (spec.run)(s, params)?;
        let font = s.font()?;
        let empty: Vec<&(String, Layer)> =
            missing.iter().filter(|(glyph, made)| font.glyph(glyph).is_some_and(|glyph| glyph.layers.contains(made))).collect();
        if !empty.is_empty() {
            s.edit(spec.label, |font| {
                for (glyph, made) in empty {
                    font.glyph_mut(glyph)?.layers.retain(|layer| layer != made);
                }
                Ok(())
            })?;
        }
        Ok(reply)
    })
}

/// The glyphs `params` name that have no layer in the master they name, each with the empty layer for it. Of several glyphs the
/// locked ones are left out, as the commands do.
fn missing(s: &Session, spec: &CommandSpec, params: &Value) -> Vec<(String, Layer)> {
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let (Some(layer), Ok(font), true) = (text("layer"), s.font(), ADDS.contains(&spec.id)) else { return Vec::new() };
    let listed = params.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    let listed = listed.filter_map(|name| font.glyph(name)).filter(|glyph| !glyph.info.locked);
    let data = s.glyph_data().ok();
    let mut named = HashSet::new();
    text("glyph")
        .and_then(|name| font.glyph(name))
        .into_iter()
        .chain(listed)
        .filter(|glyph| named.insert(glyph.name.clone()))
        .filter_map(|glyph| Some((glyph.name.clone(), stand_in(font, data.as_deref(), glyph, layer)?)))
        .collect()
}
