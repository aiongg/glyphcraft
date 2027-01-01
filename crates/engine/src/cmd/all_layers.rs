//! `layer.displayAllLayers`: what the canvas draws while the Select All Layers tool is in use (M3.28): the outline of
//! every master, intermediate and alternate layer of the glyph over one another, the colour each master gives its
//! outline, whether the layer takes the edits of the edited one, and where the selected points lie on it.
//!
//! Whether a layer takes the edits is [`layer_match`]'s answer, the one `matchLayers` works from.

pub use super::node::{LayerMatch, Takers, layer_match, takers};

use glyphcraft_interp::labels::layer_title;
use glyphcraft_model::{Font, Glyph, Layer, LayerSide, Node};
use serde_json::{Value, json};

use super::layer_display::{canvas_outline, resolved};
use super::layers::{kind, palette_order};
use super::masters::stroke_colors;
use super::*;
use crate::params::{Params, TargetKind, Targets};

/// Most layers the query describes; `complete` is false when there are more.
pub const MAX_LAYERS: usize = 256;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "layer.displayAllLayers",
            "Describe All Layers Display",
            [],
            None,
            "{glyph: name, layer?: id (the edited layer; default the first master's), side?: \"foreground\" | \"background\", points?: [[shape, node]] (the selected points, by the edited layer's addresses)} what the canvas draws while the Select All Layers tool is in use: the edited layer and every master, intermediate and alternate layer of the glyph, in the Layers panel's order; positions are font units and outlines SVG path data → {glyph, layer, side, complete: bool (false when the glyph has more than 256 such layers), layers: [{layer, master, title, kind: \"master\" | \"intermediate\" | \"alternate\" | \"color\" | \"backup\" | \"other\", edited: bool, matched: bool (the edits made with the tool also change it), reason: null | string (why it is neither edited nor matched), stroke: null | [r, g, b, a] (its master's Master Stroke Color, 0 to 255), strokeDark: null | [r, g, b, a], width, outline, points: null | [[x, y]] (the given points on this layer, in the order given; null on a layer that is neither edited nor matched)}]}",
            has_doc,
            display_all_layers
        )
        .targets(&[TargetKind::Layer, TargetKind::Points]),
    ]
}

/// The edited layer and the glyph's master, intermediate and alternate layers, in the Layers panel's order, each with
/// what an edit of `side` of `edited` does with it.
pub fn layers<'f>(font: &Font, glyph: &'f Glyph, edited: &Layer, side: LayerSide) -> Vec<(&'f Layer, LayerMatch)> {
    let shown = palette_order(font, glyph).into_iter().filter(|l| l.id == edited.id || l.is_source_layer());
    shown.map(|l| (l, layer_match(l, edited, side))).collect()
}

fn display_all_layers(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layer.displayAllLayers", v)?;
    let t = Targets::parse(&p)?;
    if !(t.segments.is_empty() && t.shapes.is_empty() && t.anchors.is_empty() && t.guides.is_empty() && t.annotations.is_empty()) {
        return Err(p.bad("takes no target list but `points`"));
    }
    let font = s.font()?;
    let r = t.resolve(font)?;
    let all = layers(font, r.glyph, r.layer, t.side);
    let list: Vec<Value> = all.iter().take(MAX_LAYERS).map(|(layer, state)| layer_json(font, layer, state, &t)).collect();
    Ok(json!({
        "glyph": r.glyph.name,
        "layer": r.layer.id,
        "side": t.side.as_str(),
        "complete": all.len() <= MAX_LAYERS,
        "layers": list,
    }))
}

fn layer_json(font: &Font, layer: &Layer, state: &LayerMatch, t: &Targets) -> Value {
    let parts = layer.parts(t.side);
    let outline = match t.side {
        LayerSide::Foreground => canvas_outline(font, layer),
        LayerSide::Background | LayerSide::Mask | LayerSide::BackgroundMask => resolved(font, parts.shapes, &layer.master),
    };
    let reason = match state {
        LayerMatch::LeftAlone { reason, .. } => Some(reason.as_str()),
        LayerMatch::Edited | LayerMatch::Matched => None,
    };
    let place = |&(shape, node): &(usize, usize)| parts.path(shape).and_then(|path| path.nodes.get(node)).map(Node::point);
    // Every address resolves on a matching layer.
    let points: Option<Vec<[f64; 2]>> = reason.is_none().then(|| t.points.iter().filter_map(place).map(|q| [q.x, q.y]).collect());
    let (stroke, stroke_dark) = font.masters.iter().find(|m| m.id == layer.master).map(stroke_colors).unwrap_or_default();
    json!({
        "layer": layer.id,
        "master": layer.master,
        "title": layer_title(font, layer),
        "kind": kind(layer),
        "edited": *state == LayerMatch::Edited,
        "matched": *state == LayerMatch::Matched,
        "reason": reason,
        "stroke": stroke,
        "strokeDark": stroke_dark,
        "width": layer.width,
        "outline": outline.to_svg(),
        "points": points,
    })
}
