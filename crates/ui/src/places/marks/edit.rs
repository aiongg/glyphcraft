//! The commands that change where marks sit. Each is one batch, so one undo step, whatever the number of letters and
//! drawings it touches; the letters built from what changes are put right by the engine.

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::known::{Known, Rules};
use crate::places::shared::weights::Weight;

/// Which drawings a change goes to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reach {
    /// The held weight: its drawing, or the ones it lies between.
    #[default]
    Weight,
    Every,
}

/// A place at the drawings a change goes to, as it was before.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub glyph: Arc<str>,
    pub spot: Arc<str>,
    /// The drawing and the coordinates there.
    pub at: Vec<(String, f64, f64)>,
}

fn step(command: &str, params: Value) -> Value {
    json!({ "command": command, "params": params })
}

pub fn batch(label: &str, steps: Vec<Value>) -> CommandRef {
    CommandRef::with_params("command.batch", json!({ "label": label, "steps": steps }))
}

/// The drawings of `glyph` with a place `spot` of its own, among those `reach` names.
pub fn hold(font: &Font, weight: &Weight, reach: Reach, glyph: &Arc<str>, spot: &Arc<str>) -> Held {
    let sources: Vec<&str> = weight.sources().collect();
    let on = |id: &str| reach == Reach::Every || sources.contains(&id);
    let own = |id: &str| font.glyph(glyph)?.layer(id)?.anchors.iter().find(|a| a.name == **spot).map(|a| (a.x, a.y));
    let at = font.masters.iter().filter(|m| on(&m.id)).filter_map(|m| own(&m.id).map(|(x, y)| (m.id.clone(), x, y))).collect();
    Held { glyph: Arc::clone(glyph), spot: Arc::clone(spot), at }
}

/// The place `held` stands `dx` and `dy` from where it was.
pub fn shift(held: &Held, dx: f64, dy: f64, label: &str) -> CommandRef {
    let steps = held
        .at
        .iter()
        .map(|(layer, x, y)| {
            let params = json!({ "glyph": &*held.glyph, "layer": layer, "anchor": &*held.spot, "x": x + dx, "y": y + dy });
            step("anchor.setPosition", params)
        })
        .collect();
    batch(label, steps)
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

/// Gives `glyph` a place of its own where one of its parts brings it, at the same spot in every drawing.
pub fn own(known: &Known, weights: &[Weight], glyph: &str, spot: &str, label: &str) -> Option<CommandRef> {
    let mut steps = Vec::new();
    for weight in weights {
        let Some(master) = &weight.drawn else { continue };
        if let Some(at) = known.spots(weight, glyph).iter().find(|s| *s.name == *spot && s.from.is_some()) {
            steps.push(step("anchor.add", json!({ "glyph": glyph, "layer": master, "name": spot, "x": at.x, "y": at.y })));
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
