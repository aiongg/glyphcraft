//! What the component part of the Info box says beyond the transform: which of the selected components can be locked,
//! aligned, decomposed or flattened, and what a component selected alone is drawn from; and the position expressions of
//! an anchor selected alone. The controls are in `panels::info_box_component_state` and `panels::info_box_anchor`.

use std::collections::{BTreeSet, HashSet};

use craft::ui::contract::PlainData;
use glyphcraft_engine::components::align::aligned_components_with;
use glyphcraft_engine::components::describe::is_nested;
use glyphcraft_engine::components::expressions::anchor_expressions;
use glyphcraft_engine::interp::labels::{brace_label, bracket_label};
use glyphcraft_engine::model::glyphdata::GlyphData;
use glyphcraft_engine::model::{Component, Font, Glyph, Layer, Shape};
use glyphcraft_tools::Selection;

/// Most layers of a base glyph the Drawn From menu lists.
const MAX_SOURCE_LAYERS: usize = 1024;

/// What the selected components are and what can be done to them, by shape index.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct ComponentState {
    /// How many components are selected.
    pub count: usize,
    pub locked: Vec<usize>,
    pub aligned: Vec<usize>,
    /// Neither locked nor aligned: `component.lock` takes them.
    pub lockable: Vec<usize>,
    /// Unlocked and not aligned, in a font that aligns components: `component.enableAutomaticAlignment` takes them.
    pub alignable: Vec<usize>,
    /// Unlocked components of glyphs made of components only.
    pub nested: Vec<usize>,
    /// What the component is drawn from, when it is selected alone and its glyph exists.
    pub source: Option<ComponentSource>,
}

/// The layer or the location a component draws its base glyph from.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct ComponentSource {
    pub component: usize,
    /// The id of the layer it is pinned to; empty while it follows the layer it is on.
    pub pinned: String,
    /// The layers of the base glyph.
    pub layers: Vec<SourceLayer>,
    /// The font's axes; none for a smart glyph, which its smart values draw.
    pub axes: Vec<SourceAxis>,
}

#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct SourceLayer {
    pub id: String,
    pub label: String,
}

#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct SourceAxis {
    pub tag: String,
    pub name: String,
    /// The component's own design coordinate on the axis.
    pub value: Option<f64>,
}

/// The position expressions of the anchor selected alone on the foreground.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct AnchorBox {
    pub glyph: String,
    pub layer: String,
    pub anchor: String,
    /// Empty while the coordinate is a number.
    pub x: String,
    pub y: String,
    pub locked: bool,
}

/// The state of the `components` of `layer`, one of the glyph called `glyph`.
pub fn component_state(font: &Font, data: Option<&GlyphData>, glyph: &str, layer: &Layer, components: &[usize]) -> ComponentState {
    let aligned: BTreeSet<usize> = aligned_components_with(font, data, glyph, layer).into_iter().map(|(i, _)| i).collect();
    let alignment_off = font.info.settings.disables_automatic_alignment == Some(true);
    let mut state = ComponentState::default();
    for &i in components {
        let Some(Shape::Component(c)) = layer.shapes.get(i) else { continue };
        state.count += 1;
        if aligned.contains(&i) {
            state.aligned.push(i);
        }
        if c.info.locked {
            state.locked.push(i);
            continue;
        }
        if !aligned.contains(&i) {
            state.lockable.push(i);
            if !alignment_off {
                state.alignable.push(i);
            }
        }
        if is_nested(font, layer, c) {
            state.nested.push(i);
        }
    }
    if let [only] = components
        && let Some(Shape::Component(c)) = layer.shapes.get(*only)
        && let Some(base) = font.glyph(&c.glyph)
    {
        state.source = Some(source(font, base, c, *only));
    }
    state
}

fn source(font: &Font, base: &Glyph, c: &Component, component: usize) -> ComponentSource {
    let layers = source_layers(font, base);
    let location = c.location().unwrap_or_default();
    let axes = if base.info.parts.is_empty() {
        font.axes.iter().map(|a| SourceAxis { tag: a.tag.clone(), name: a.name.clone(), value: location.get(&a.tag).copied() }).collect()
    } else {
        Vec::new()
    };
    ComponentSource { component, pinned: c.info.master_id.clone().unwrap_or_default(), layers, axes }
}

/// The layers of `base`. Where several have one name, those that are no master layer have the name of their master with it.
fn source_layers(font: &Font, base: &Glyph) -> Vec<SourceLayer> {
    let labels: Vec<(&Layer, String)> = base.layers.iter().take(MAX_SOURCE_LAYERS).map(|l| (l, layer_label(font, l))).collect();
    let mut seen = HashSet::new();
    let twice: HashSet<&str> = labels.iter().map(|(_, label)| label.as_str()).filter(|label| !seen.insert(*label)).collect();
    let told = |l: &Layer, label: &str| match font.master(&l.master) {
        Ok(m) if !l.is_master_layer() && twice.contains(label) => format!("{label} ({})", font.master_label(m)),
        _ => label.to_string(),
    };
    labels.iter().map(|(l, label)| SourceLayer { id: l.id.clone(), label: told(l, label) }).collect()
}

/// The name a layer shows: its master's for a master layer, else its own, else the places it applies to.
fn layer_label(font: &Font, l: &Layer) -> String {
    if l.is_master_layer()
        && let Ok(m) = font.master(&l.master)
    {
        return m.name.clone();
    }
    let named = l.info.name.clone().filter(|name| !name.is_empty());
    named.or_else(|| brace_label(font, l)).or_else(|| bracket_label(font, l)).unwrap_or_else(|| l.id.clone())
}

/// The expressions part for the anchor of `layer` selected alone; `None` with anything else selected.
pub fn anchor_box(glyph: &str, layer: &Layer, selection: &Selection) -> Option<AnchorBox> {
    let name = selection.anchors.first().filter(|_| selection.len() == 1)?;
    let a = layer.anchors.iter().rfind(|a| a.name == *name)?;
    let e = anchor_expressions(a).unwrap_or_default();
    Some(AnchorBox {
        glyph: glyph.to_string(),
        layer: layer.id.clone(),
        anchor: name.clone(),
        x: e.x.unwrap_or_default(),
        y: e.y.unwrap_or_default(),
        locked: a.info.locked,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::places::testing::started;

    /// Layers with one name in several masters can be told apart in the list; a name that stands there once stays as it is.
    #[test]
    fn layers_of_one_name_say_their_master() {
        let mut t = started();
        t.app
            .session
            .edit("layers of o", |font| {
                let masters: Vec<String> = font.masters.iter().map(|m| m.id.clone()).collect();
                let mut o = font.glyph_mut("o")?;
                for (id, master, name) in [("wide-l", 0, "Wide"), ("wide-b", 1, "Wide"), ("only", 1, "Only"), ("as-master", 0, "Bold")] {
                    let mut layer = o.layer(&masters[master]).cloned().unwrap();
                    (layer.id, layer.info.name) = (id.into(), Some(name.into()));
                    o.layers.push(layer);
                }
                Ok(())
            })
            .unwrap();
        let font = t.app.session.font().unwrap();
        let labels: Vec<String> = source_layers(font, font.glyph("o").unwrap()).into_iter().map(|l| l.label).collect();
        assert_eq!(labels, ["Regular", "Bold", "Wide (Regular)", "Wide (Bold)", "Only", "Bold (Regular)"]);
    }
}
