//! The commands that change a letter in one weight or in every weight.

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::columns::{Column, Source};
use crate::places::edit::space::links::{self, Links};
use crate::places::shared::doc::Doc;
use crate::places::shared::line::Side;
use crate::places::shared::store::View;
use crate::places::shared::weights::Weight;

pub(super) fn step(command: &str, params: Value) -> Value {
    json!({ "command": command, "params": params })
}

pub(super) fn batch(label: &str, steps: Vec<Value>) -> CommandRef {
    CommandRef::with_params("command.batch", json!({ "label": craft::i18n::strip_isolates(label), "steps": steps }))
}

/// The masters of the row that draw `glyph`.
pub fn drawings(doc: &Doc, glyph: &str) -> Vec<String> {
    let Some(glyph) = doc.font.glyph(glyph) else { return Vec::new() };
    doc.weights.iter().filter_map(|w| w.drawn.clone()).filter(|id| glyph.layer(id).is_some()).collect()
}

/// A change of one letter: where it goes, and what the undo step is called.
pub struct Edit<'a> {
    pub doc: &'a Doc,
    pub links: &'a Links,
    pub column: &'a Column,
    /// It goes to every drawing of the row, not only to the column's.
    pub all: bool,
    pub glyph: &'a str,
    pub label: &'a str,
}

impl Edit<'_> {
    /// The weight the change goes to: the column's drawing, or every drawing of the row.
    fn target(&self) -> Weight {
        let mut weight = self.column.weight.clone();
        if self.all {
            weight.drawn = None;
            weight.blend = drawings(self.doc, self.glyph).into_iter().map(|id| (id, 1.0)).collect();
            // Without a place, the change goes to every drawing at the masters listed, intermediate layers too.
            weight.location.clear();
        }
        weight
    }

    /// Moves a side by `delta` units, with the sides that follow it.
    pub fn shift(&self, side: Side, delta: f64) -> Option<CommandRef> {
        self.shift_with(self.links, side, delta)
    }

    fn shift_with(&self, links: &Links, side: Side, delta: f64) -> Option<CommandRef> {
        match &self.column.source {
            Source::Only(layer) if !self.all => {
                let command = match side {
                    Side::Left => "spacing.increaseLeftSidebearing",
                    Side::Right => "spacing.increaseRightSidebearing",
                };
                let params = json!({ "glyphs": [self.glyph], "layer": layer, "amount": delta, "keepComposites": true });
                Some(batch(self.label, vec![step(command, params)]))
            }
            Source::Between if !self.all => None,
            _ => Some(links::shift(&self.doc.font, links, &self.target(), self.glyph, side, delta, self.label)),
        }
    }

    /// Gives a side a room of its own, `delta` units more than it has: one that followed another side no longer does.
    pub fn set_side(&self, side: Side, delta: f64) -> Option<CommandRef> {
        let single = !self.all && matches!(self.column.source, Source::Only(_));
        if single || self.links.of(self.glyph, side).is_none() {
            return self.shift(side, delta);
        }
        let font = &self.doc.font;
        let mut free = links::release(font, self.links, &self.target(), &[(self.glyph.into(), side)], |n, m, s| room(font, n, m, s), self.label);
        let moved = self.shift_with(&self.links.without(self.glyph, side), side, delta)?;
        if let (Some(Value::Array(steps)), Some(Value::Array(more))) = (free.params.get_mut("steps"), moved.params.get("steps")) {
            steps.extend(more.iter().cloned());
        }
        Some(free)
    }

    /// Makes every upright stroke `amount` units thicker.
    pub fn thicken(&self, amount: f64) -> Option<CommandRef> {
        let layers = if self.all { drawings(self.doc, self.glyph) } else { vec![self.column.layer()?.to_string()] };
        let steps = layers.iter().map(|id| step("filter.changeWeight", json!({ "glyph": self.glyph, "layer": id, "amount": amount })));
        Some(batch(self.label, steps.collect()))
    }
}

/// The room of a side at a master.
fn room(font: &Font, glyph: &str, master: &str, side: Side) -> Option<f64> {
    let glyph = font.glyph(glyph)?;
    glyphcraft_spacing::glyph_metric(font, glyph, links::layer(glyph, master)?, links::field(side)).ok().flatten()
}

/// Gives every drawing of `glyph` the width it has in `view`'s weight, half of the difference on either side.
pub fn same_width(view: &View, glyph: &str, label: &str) -> Option<CommandRef> {
    let doc = &view.doc;
    let width = view.get(glyph).width.round();
    let mut steps = Vec::new();
    for (i, weight) in doc.weights.iter().enumerate() {
        let Some(master) = weight.drawn.as_ref().filter(|id| doc.font.glyph(glyph).is_some_and(|g| g.layer(id).is_some())) else { continue };
        let more = width - view.at(i).get(glyph).width;
        if more.abs() < 1e-6 {
            continue;
        }
        steps.push(step(
            "spacing.increaseLeftSidebearing",
            json!({ "glyphs": [glyph], "layer": master, "amount": (more / 2.0).round(), "keepComposites": true }),
        ));
        steps.push(step("spacing.setWidth", json!({ "glyphs": [glyph], "layer": master, "value": width })));
    }
    (!steps.is_empty()).then(|| batch(label, steps))
}
