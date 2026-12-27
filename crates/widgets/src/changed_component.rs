//! Whether the selected component was changed, and how the font was before: for *Same Change in Other Glyphs…*, whose row
//! and button are gray until then.

use std::sync::Arc;

use glyphcraft_kit::Cx;
use glyphcraft_kit::engine::model::{Component, Font, Layer, Shape, ShapeId};

/// The selected component of the open letter, changed in the master one sees.
pub struct ChangedComponent {
    pub glyph: String,
    pub master: String,
    /// The glyph it shows.
    pub base: String,
    /// Its place among the shapes, now and in `before`.
    pub at: usize,
    pub was_at: usize,
    /// The font before the changes.
    pub before: Arc<Font>,
}

/// The selected component, when it was moved, resized, turned or slanted, or its axes set. The font keeps no time at which a
/// glyph was opened, so what counts goes back through Undo: to where the component came, or to the last step that changed it in
/// another glyph as well, such as an earlier Same Change or a new size for the whole font.
pub fn changed_component(cx: &Cx<'_>) -> Option<ChangedComponent> {
    let (doc, tab, master) = (cx.doc()?, cx.tab()?, cx.master()?);
    let glyph = tab.open_letter()?;
    if cx.in_background() || cx.layer() != Some(master) || tab.selection.shapes.len() != 1 {
        return None;
    }
    let at = *tab.selection.shapes.first()?;
    let component = component_at(doc.font.glyph(glyph)?.layer(master)?, at)?;
    let of = |font: &Font| {
        let layer = font.glyph(glyph)?.layer(master)?;
        let at = layer.shapes.iter().position(|shape| matches!(shape, Shape::Component(own) if own.id == component.id))?;
        component_at(layer, at).filter(|own| own.glyph == component.glyph).map(|own| (at, own.clone()))
    };
    if component.id == ShapeId::default() {
        return None;
    }
    let mut oldest = (at, component.clone());
    let mut before = &doc.font;
    for step in doc.history.undo.iter().rev() {
        let Some(older) = of(&step.font) else { break };
        if !stands_alike(&older.1, &oldest.1) && changed_elsewhere(&step.font, before, glyph, &component.glyph) {
            break;
        }
        (oldest, before) = (older, &step.font);
    }
    let changed = !stands_alike(&oldest.1, component);
    changed.then(|| ChangedComponent {
        glyph: glyph.to_owned(),
        master: master.to_owned(),
        base: component.glyph.clone(),
        at,
        was_at: oldest.0,
        before: Arc::clone(before),
    })
}

/// The component at this place among the shapes of a layer.
pub fn component_at(layer: &Layer, at: usize) -> Option<&Component> {
    match layer.shapes.get(at) {
        Some(Shape::Component(component)) => Some(component),
        _ => None,
    }
}

/// Whether two components have the same position, size, angle, slant and axis values.
pub fn stands_alike(one: &Component, other: &Component) -> bool {
    one.transform == other.transform && one.info.smart_values == other.info.smart_values && one.location() == other.location()
}

/// Whether `base` stands another way after a step in a glyph that is not `own`.
fn changed_elsewhere(before: &Font, after: &Font, own: &str, base: &str) -> bool {
    let of_base = |layer: &Layer| -> Vec<Component> {
        let components = layer.shapes.iter().filter_map(|shape| if let Shape::Component(component) = shape { Some(component) } else { None });
        components.filter(|component| component.glyph == base).cloned().collect()
    };
    after.glyphs.iter().filter(|glyph| glyph.name != own).any(|now| {
        let Some(then) = before.glyph(&now.name).filter(|then| !Arc::ptr_eq(then, now)) else { return false };
        now.layers.iter().any(|layer| {
            let Some(old) = then.layers.iter().find(|old| old.id == layer.id) else { return false };
            let (now, then) = (of_base(layer), of_base(old));
            now.len() == then.len() && now.iter().zip(&then).any(|(now, then)| !stands_alike(now, then))
        })
    })
}
