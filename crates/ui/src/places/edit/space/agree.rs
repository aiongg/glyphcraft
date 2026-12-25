//! Sides out of step: a side that follows another keeps its key when the other one or a drawing changes, and then has
//! another room than the key gives. The sign says which one that is, and a press on it sets it.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_engine::KeyInterp;
use glyphcraft_model::Font;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_spacing::{evaluate_with, glyph_metric, in_sync_with};

use super::super::Canvas;
use super::links;
use super::{Space, held, step_name};
use crate::places::PlaceCx;
use crate::places::shared::doc::Doc;
use crate::places::shared::line::Side;
use crate::places::shared::store::{View, WeightKey};
use crate::places::shared::weights::Weight;

/// The sides that were looked at, by letter and weight, each with the room it should have where that is not the one it has.
#[derive(Default)]
pub(super) struct Off {
    doc: Option<Rc<Doc>>,
    seen: HashMap<(Arc<str>, WeightKey, Side), Option<f64>>,
}

/// The room that the key of a side gives it at `weight`; `None` where it has that room, or no key.
pub fn asked(font: &Font, data: Option<&GlyphData>, weight: &Weight, name: &str, side: Side) -> Option<f64> {
    let glyph = font.glyph(name)?;
    let field = links::field(side);
    let keyed = links::keyed(font, name, side);
    let (mut off, mut room) = (false, 0.0);
    // A key on an intermediate layer reads the other letter as it is calculated at that place.
    let interp = KeyInterp::default();
    let built_in = if data.is_none() { GlyphData::new().ok() } else { None };
    let data = data.or(built_in.as_ref())?;
    // Between two drawings the room is made of theirs, and one of them out of step is enough.
    for (id, part) in links::drawings(font, weight, name) {
        let layer = links::layer(glyph, &id)?;
        let wrong = keyed.contains(&id.as_str()) && in_sync_with(font, data, Some(&interp), glyph, layer, field) == Some(false);
        let has = if wrong { evaluate_with(font, data, Some(&interp), name, &layer.id, field) } else { glyph_metric(font, glyph, layer, field) };
        off |= wrong;
        room += part * has.ok()??;
    }
    off.then_some(room)
}

impl Space {
    /// Looks at the sides in sight that follow another, and at those of the held letter in every weight.
    pub(super) fn find_off(&mut self, canvas: &Canvas, cx: &PlaceCx<'_>) {
        // While a side moves the signs stay as they are.
        if self.change.is_some() {
            return;
        }
        let doc = &cx.view.doc;
        if !self.off.doc.as_ref().is_some_and(|seen| Rc::ptr_eq(seen, doc)) {
            self.off = Off { doc: Some(Rc::clone(doc)), seen: HashMap::new() };
        }
        // Where every letter has one width, a key would change it.
        if self.mono(cx) {
            return;
        }
        let links = self.links(cx);
        let mut look = |name: &Arc<str>, weight: &Weight, key: &WeightKey| {
            for side in [Side::Left, Side::Right] {
                if links.of(name, side).is_some() {
                    self.off
                        .seen
                        .entry((Arc::clone(name), key.clone(), side))
                        .or_insert_with(|| asked(&doc.font, doc.data.as_deref(), weight, name, side));
                }
            }
        };
        for line in canvas.laid.lines.get(canvas.laid.seen(&canvas.eye)).unwrap_or_default() {
            let (Some(weight), key) = (line.view.weight(), line.view.key()) else { continue };
            for letter in line.letters.iter().filter(|l| l.stands() && l.missing.is_none()) {
                look(&letter.name, weight, &key);
            }
        }
        if let Some((line, letter)) = canvas.held().filter(|(_, l)| l.stands() && l.missing.is_none()) {
            line.view.doc.weights.iter().for_each(|weight| look(&letter.name, weight, &WeightKey::of(weight)));
        }
    }

    /// The room the side should have, where it has another one.
    pub(super) fn off(&self, name: &Arc<str>, view: &View, side: Side) -> Option<f64> {
        self.off.seen.get(&(Arc::clone(name), view.key(), side)).copied().flatten()
    }

    /// Gives a side of the held letter the room of its key, and the sides that follow it theirs.
    pub(super) fn agree(&mut self, side: Side, canvas: &Canvas, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        self.side = side;
        let Some(held) = held(canvas) else { return };
        let Some(weight) = held.view.weight() else { return };
        let links = self.links(cx);
        let label = step_name(&cx.view.doc.show(&held.name));
        let command = links::agree(&cx.view.doc.font, &links, weight, &held.name, side, &label);
        cx.edit(command);
    }
}
