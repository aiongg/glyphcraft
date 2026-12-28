//! What of the letter doesn't match between the masters, as the rows need it: which shape of which drawing, and the reason in
//! words.

use std::collections::HashMap;

use glyphcraft_kit::engine::model::{Layer, Shape};
use glyphcraft_kit::{Cx, Ui, Value, json};

use super::tree::{Key, Place};
use super::{Here, Layers};

pub(super) type Reasons = HashMap<Key, String>;

/// The reasons by row: a shape's, or the drawing's where no single shape is to blame.
pub(super) fn reasons(panel: &Layers, ui: &Ui, cx: &Cx<'_>, here: &Here<'_>) -> Reasons {
    let mut found = Reasons::new();
    if here.font.masters.len() < 2 {
        return found;
    }
    let question = json!({"glyphs": [here.glyph.name]});
    let Some(answer) = panel.matching.get(ui, cx, "interpolation.checkCompatibility", &question).filter(|answer| *answer.asked == question) else {
        return found;
    };
    let glyphs = answer.value.get("glyphs").and_then(Value::as_array);
    let mismatches = glyphs.into_iter().flatten().filter_map(|glyph| glyph.get("mismatches")?.as_array()).flatten();
    for wrong in mismatches {
        let of = |key: &str| wrong.get(key).and_then(Value::as_str).and_then(|id| here.layer(id));
        let (Some(a), Some(b)) = (of("layerA"), of("layerB")) else { continue };
        for (own, other, counts) in [(a, b, ("a", "b")), (b, a, ("b", "a"))] {
            let shape = wrong.get("shape").and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok()).and_then(|at| counted(own, at));
            let words = words(wrong, shape, &title(here, other), counts);
            let key = shape.map_or_else(|| Key::Layer(own.id.clone()), |at| Key::Shape(Place::front(&own.id), at));
            found.entry(key).or_insert(words);
        }
    }
    found
}

/// The place among all shapes of the shape that is number `at` when pictures aren't counted.
fn counted(layer: &Layer, at: usize) -> Option<usize> {
    layer.shapes.iter().enumerate().filter(|(_, shape)| !matches!(shape, Shape::Image(_))).nth(at).map(|(at, _)| at)
}

fn title(here: &Here<'_>, layer: &Layer) -> String {
    let master = here.font.master(&layer.master).map_or("", |master| master.name.as_str());
    let own = if layer.info.attrs.coordinates.is_empty() { master.to_owned() } else { super::tree::place_of(here, layer) };
    match super::tree::range_of(here, layer) {
        range if range.is_empty() => own,
        range => format!("{own} ({range})"),
    }
}

fn words(wrong: &Value, shape: Option<usize>, other: &str, (own, theirs): (&str, &str)) -> String {
    let number = |key: &str| wrong.get(key).and_then(Value::as_u64).unwrap_or(0);
    let name = |key: &str| wrong.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
    let path = format!("Path {}", shape.unwrap_or(0).saturating_add(1));
    match wrong.get("kind").and_then(Value::as_str) {
        Some("shapeCount") => format!("Shapes: {} here, {} in {other}", number(own), number(theirs)),
        Some("anchorCount") => format!("Anchors: {} here, {} in {other}", number(own), number(theirs)),
        Some("nodeCount") => format!("{path}: {} nodes, {other} has {}", number(own), number(theirs)),
        Some("shapeKind") => format!("A path here is a component in {other}, or the other way round"),
        Some("segmentType") => format!("{path}: other segments than in {other}, at node {}", number("node").saturating_add(1)),
        Some("componentGlyph") => format!("Component: {} here, {} in {other}", name(own), name(theirs)),
        // The engine's sentence names both drawings.
        _ => name("message"),
    }
}
