//! The first thing on a layer the glyph does not have in that master yet: the commands that add one make the layer with it, in
//! the same undo step. The commands that draw a path (`path.addPath` and those like it) do so themselves.

use glyphcraft_components::undrawn::stand_in;
use glyphcraft_model::Layer;
use serde_json::Value;

use crate::cmd::CommandSpec;
use crate::{Result, Session, check_unlocked};

/// The commands that put something on the layer they are given.
const ADDS: [&str; 6] = ["annotation.add", "anchor.add", "edit.paste", "glyph.addComponent", "glyph.addImage", "guide.add"];

/// Runs `spec`, on a layer made for it where the glyph has none. That one goes again when nothing came onto it.
pub(crate) fn run(s: &mut Session, spec: &CommandSpec, params: &Value) -> Result<Value> {
    let Some((glyph, made)) = missing(s, spec, params) else { return (spec.run)(s, params) };
    s.one_step(spec.label, |s| {
        s.edit(spec.label, |font| {
            let mut glyph = font.glyph_mut(&glyph)?;
            check_unlocked(&glyph)?;
            glyph.layers.push(made.clone());
            Ok(())
        })?;
        let reply = (spec.run)(s, params)?;
        if s.font()?.glyph(&glyph).is_some_and(|glyph| glyph.layers.contains(&made)) {
            s.edit(spec.label, |font| {
                font.glyph_mut(&glyph)?.layers.retain(|layer| *layer != made);
                Ok(())
            })?;
        }
        Ok(reply)
    })
}

/// The glyph `params` name and the empty layer for the master they name, where the glyph has none in it.
fn missing(s: &Session, spec: &CommandSpec, params: &Value) -> Option<(String, Layer)> {
    if !ADDS.contains(&spec.id) {
        return None;
    }
    let name = |key: &str| params.get(key).and_then(Value::as_str);
    let font = s.font().ok()?;
    let glyph = font.glyph(name("glyph")?)?;
    let made = stand_in(font, s.glyph_data().ok().as_deref(), glyph, name("layer")?)?;
    Some((glyph.name.clone(), made))
}
