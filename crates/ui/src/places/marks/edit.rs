//! The commands that change where marks sit. Each is one batch, so one undo step, whatever the number of letters and
//! drawings it touches; the letters built from what changes are put right by the engine.

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::components::propagate::effective_anchors_with;
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::known::{Known, Rules, live};
use crate::places::shared::weights::Weight;

fn step(command: &str, params: Value) -> Value {
    json!({ "command": command, "params": params })
}

pub fn batch(label: &str, steps: Vec<Value>) -> CommandRef {
    CommandRef::with_params("command.batch", json!({ "label": label, "steps": steps }))
}

/// An anchor of one glyph in the drawings of a weight, as it was before a change. A drawing in which the glyph has it
/// only from a part gets one of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Grab {
    pub glyph: Arc<str>,
    pub spot: Arc<str>,
    /// Where it shows at the weight.
    pub x: f64,
    pub y: f64,
    /// The drawing, the coordinates there, and whether the glyph has the anchor itself.
    at: Vec<(String, f64, f64, bool)>,
}

impl Grab {
    /// `every`: all masters that have the anchor, not the drawings of `weight` alone.
    pub fn of(known: &Known, font: &Font, weight: &Weight, glyph: &Arc<str>, spot: &Arc<str>, every: bool) -> Option<Grab> {
        let shown = live(font, &known.data, weight, glyph).into_iter().find(|s| s.name == *spot)?;
        let drawn = font.glyph(glyph)?;
        let mut at = Vec::new();
        let ids: Vec<&str> = if every { font.masters.iter().map(|m| m.id.as_str()).collect() } else { weight.sources().collect() };
        for id in ids {
            let Some(layer) = drawn.layer(id) else { continue };
            if let Some(a) = layer.anchors.iter().rfind(|a| a.name == **spot) {
                at.push((id.to_string(), a.x, a.y, true));
                continue;
            }
            let passed = effective_anchors_with(font, Some(&known.data), glyph, id).unwrap_or_default();
            if let Some(a) = passed.iter().find(|a| a.name == **spot) {
                at.push((id.to_string(), a.x, a.y, false));
            }
        }
        (!at.is_empty()).then(|| Grab { glyph: Arc::clone(glyph), spot: Arc::clone(spot), x: shown.x, y: shown.y, at })
    }

    /// The anchor stands `dx` and `dy` from where it was.
    pub fn moved(&self, dx: f64, dy: f64, label: &str) -> CommandRef {
        let steps = self.at.iter().map(|(layer, x, y, own)| {
            let (x, y) = (x + dx, y + dy);
            if *own {
                step("anchor.setPosition", json!({ "glyph": &*self.glyph, "layer": layer, "anchor": &*self.spot, "x": x, "y": y }))
            } else {
                step("anchor.add", json!({ "glyph": &*self.glyph, "layer": layer, "name": &*self.spot, "x": x, "y": y }))
            }
        });
        batch(label, steps.collect())
    }
}

/// Gives each of `glyphs` the place `spot` in every drawing that lacks it, where their kin have it. `None` when none
/// lacks it.
pub fn give(known: &Known, glyphs: &[Arc<str>], spot: &str, label: &str) -> Option<CommandRef> {
    let mut rules = Rules::default();
    let mut steps = Vec::new();
    for name in glyphs {
        let Some(glyph) = known.font.glyph(name) else { continue };
        for master in known.font.masters.iter() {
            let Some(layer) = glyph.layer(&master.id) else { continue };
            if layer.anchors.iter().any(|a| a.name == *spot) {
                continue;
            }
            let (x, y) = known.proposal(&mut rules, &master.id, name, spot);
            steps.push(step("anchor.add", json!({ "glyph": &**name, "layer": layer.id, "name": spot, "x": x, "y": y })));
        }
    }
    (!steps.is_empty()).then(|| batch(label, steps))
}

/// Takes the place `spot` off `glyph` in every drawing that has it.
pub fn remove(font: &Font, glyph: &str, spot: &str, label: &str) -> Option<CommandRef> {
    let has = |id: &str| font.glyph(glyph).and_then(|g| g.layer(id)).is_some_and(|l| l.anchors.iter().any(|a| a.name == spot));
    let steps: Vec<Value> = font
        .masters
        .iter()
        .filter(|m| has(&m.id))
        .map(|m| step("anchor.remove", json!({ "glyph": glyph, "layer": m.id, "anchors": [spot] })))
        .collect();
    (!steps.is_empty()).then(|| batch(label, steps))
}
