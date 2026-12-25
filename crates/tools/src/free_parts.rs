//! Moving a component that automatic alignment sets beside the others: a drag or an arrow key frees it and moves it, in one undo
//! step (`components.autoAlignedCannotMove`).
//!
//! A component an anchor holds stays with that anchor, and one that is alone on its layer keeps giving it its width:
//! `component.disableAutomaticAlignment` frees those.

use std::collections::BTreeSet;

use glyphcraft_components::align::{Standing, standing};
use glyphcraft_model::signature::signature;
use glyphcraft_model::{Glyph, Layer, LayerSide, Shape};
use serde_json::{Value, json};

use crate::output::Invocation;
use crate::scene::Scene;
use crate::selection::Selection;

/// What a drag or an arrow key frees.
#[derive(Clone, Debug)]
pub(crate) struct Freed {
    /// The shapes it takes out of automatic alignment.
    pub shapes: BTreeSet<usize>,
    /// What is moved: the selection without the components that anchors hold, which follow what holds them.
    pub moves: Selection,
    steps: Vec<Value>,
}

impl Freed {
    /// What moving `selection` frees, with `every` also on the other layers of the glyph that are built the same;
    /// `None` when that is nothing.
    pub fn of(scene: &Scene, selection: &Selection, every: bool) -> Option<Self> {
        if scene.side != LayerSide::Foreground || selection.shapes.is_empty() {
            return None;
        }
        let font = scene.font()?;
        let glyph = font.glyph(&scene.glyph)?;
        let layer = glyph.layers.iter().find(|l| l.id == scene.layer_id)?;
        let mut shapes = beside(scene, glyph, layer);
        shapes.retain(|shape| selection.shapes.contains(shape));
        if shapes.is_empty() {
            return None;
        }
        let mut steps = vec![step(glyph, layer, &shapes)];
        if every && crate::all_layers::reaches_others(scene) {
            // Only the layers the move itself reaches: the same shapes and node types.
            let built = signature(layer.parts(LayerSide::Foreground));
            let matched = |l: &&Layer| l.id != layer.id && l.is_source_layer() && signature(l.parts(LayerSide::Foreground)) == built;
            for other in glyph.layers.iter().filter(matched) {
                let mut there = beside(scene, glyph, other);
                there.retain(|shape| shapes.contains(shape));
                if !there.is_empty() {
                    steps.push(step(glyph, other, &there));
                }
            }
        }
        let held: BTreeSet<usize> = standing(font, glyph, layer).ok()?.into_iter().map(|(shape, _)| shape).filter(|s| !shapes.contains(s)).collect();
        let mut moves = selection.clone();
        moves.shapes.retain(|shape| !held.contains(shape));
        Some(Self { shapes, moves, steps })
    }

    /// `inv`, a move, after the components are free.
    pub fn before(&self, inv: Invocation) -> Invocation {
        let mut steps = self.steps.clone();
        match inv.params.get("steps").and_then(Value::as_array) {
            Some(more) => steps.extend(more.iter().cloned()),
            None => steps.push(json!({ "command": inv.id, "params": inv.params })),
        }
        Invocation::new("command.batch", json!({ "label": "Move", "steps": steps }))
    }
}

/// The unlocked components of `layer` that alignment only sets beside others.
fn beside(scene: &Scene, glyph: &Glyph, layer: &Layer) -> BTreeSet<usize> {
    let unlocked = |shape: usize| matches!(layer.shapes.get(shape), Some(Shape::Component(c)) if !c.info.locked);
    let all = scene.font().and_then(|font| standing(font, glyph, layer).ok()).unwrap_or_default();
    all.into_iter().filter(|(shape, why)| *why == Standing::Beside && unlocked(*shape)).map(|(shape, _)| shape).collect()
}

fn step(glyph: &Glyph, layer: &Layer, shapes: &BTreeSet<usize>) -> Value {
    json!({ "command": "component.disableAutomaticAlignment", "params": { "glyph": glyph.name, "layer": layer.id, "components": shapes } })
}
