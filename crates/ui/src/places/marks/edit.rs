//! The commands that change where marks sit. Each is one batch, so one undo step, whatever the number of letters and
//! drawings it touches; the letters built from what changes are put right by the engine.

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::components::align;
use glyphcraft_model::{Font, Layer, Shape};
use serde_json::{Value, json};

use super::known::{Known, Rules};
use super::stand::{Piece, Side};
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

/// What a move of a mark goes to, as it was before.
#[derive(Clone, Debug, PartialEq)]
pub enum Mover {
    /// An anchor. That of the mark goes the other way than the mark: `sign` is -1 for it.
    Point { held: Held, sign: f64 },
    /// One part of a ready-made letter: the drawings, and whether the font keeps it at the anchors there.
    Part { glyph: Arc<str>, index: usize, layers: Vec<(String, bool)> },
}

impl Mover {
    /// What moves `piece` by `side`; `None` when nothing does. `font` is the font as it is now.
    pub fn of(known: &Known, font: &Font, weight: &Weight, reach: Reach, piece: &Piece, side: Side) -> Option<Mover> {
        if side == Side::Only {
            let inside = piece.inside.as_ref().filter(|i| i.index > 0)?;
            let glyph = font.glyph(&inside.glyph)?;
            let sources: Vec<&str> = weight.sources().collect();
            let layers: Vec<(String, bool)> = font
                .masters
                .iter()
                .filter(|m| reach == Reach::Every || sources.contains(&m.id.as_str()))
                .filter_map(|m| glyph.layer(&m.id))
                .filter(|l| matches!(l.shapes.get(inside.index), Some(Shape::Component(c)) if *c.glyph == *piece.name && !c.info.locked))
                .map(|l| (l.id.clone(), align::aligned_components(font, l).iter().any(|(i, _)| *i == inside.index)))
                .collect();
            return (!layers.is_empty()).then(|| Mover::Part { glyph: Arc::clone(&inside.glyph), index: inside.index, layers });
        }
        if !piece.follows() {
            return None;
        }
        let point = piece.point(side, &|glyph| known.spots(weight, glyph))?;
        let held = hold(font, weight, reach, &point.glyph, &point.spot);
        (!held.at.is_empty()).then(|| Mover::Point { held, sign: if side == Side::Mark { -1.0 } else { 1.0 } })
    }

    /// The mark stands `dx` and `dy` from where it was.
    pub fn command(&self, dx: f64, dy: f64, label: &str) -> CommandRef {
        let mut steps = Vec::new();
        match self {
            Mover::Point { held, sign } => {
                for (layer, x, y) in &held.at {
                    let (x, y) = (x + sign * dx, y + sign * dy);
                    let params = json!({ "glyph": &*held.glyph, "layer": layer, "anchor": &*held.spot, "x": x, "y": y });
                    steps.push(step("anchor.setPosition", params));
                }
            }
            Mover::Part { glyph, index, layers } => {
                for (layer, aligned) in layers {
                    if *aligned {
                        let params = json!({ "glyph": &**glyph, "layer": layer, "components": [index] });
                        steps.push(step("component.disableAutomaticAlignment", params));
                    }
                    let params = json!({ "glyph": &**glyph, "layer": layer, "components": [index], "dx": dx, "dy": dy });
                    steps.push(step("component.move", params));
                }
            }
        }
        batch(label, steps)
    }
}

/// The part `index` of `glyph` goes back to the anchors in every drawing.
pub fn follow(font: &Font, glyph: &str, index: usize, label: &str) -> Option<CommandRef> {
    let drawn = font.glyph(glyph)?;
    let layers = font.masters.iter().filter_map(|m| drawn.layer(&m.id));
    let has = layers.filter(|l| matches!(l.shapes.get(index), Some(Shape::Component(c)) if !c.info.locked));
    let one = |l: &Layer| step("component.enableAutomaticAlignment", json!({ "glyph": glyph, "layer": l.id, "components": [index] }));
    let steps: Vec<Value> = has.map(one).collect();
    (!steps.is_empty()).then(|| batch(label, steps))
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
