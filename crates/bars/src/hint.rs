//! One selected hint: its place and its width can be written.

use glyphcraft_kit::engine::model::attach::used_glyph;
use glyphcraft_kit::{Cx, Tool, Ui, Value, json};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::Num;

use crate::grid::{self, Column, Fit, Group, line};

#[derive(Clone, Copy)]
enum Field {
    Place,
    Width,
}

const COLUMNS: &Group<Field> = &[Column::two(110.0, Field::Place, Field::Width)];

#[derive(Default)]
pub struct Hint {
    asked: Asked,
    more: bool,
}

/// The corner component, cap component, segment or brush that is selected alone: its number, its kind and the name of its glyph.
pub(crate) fn attached<'a>(cx: &Cx<'a>) -> Option<(usize, &'static str, &'a str)> {
    let index = only(cx)?;
    let layer = cx.layer()?;
    let glyph = cx.font()?.glyph(cx.letter()?)?;
    let hint = glyph.layers.iter().find(|other| other.id == layer)?.info.hints.get(index)?;
    used_glyph(hint).map(|(kind, name)| (index, kind, name))
}

/// The number of the hint that is selected alone.
fn chosen(cx: &Cx<'_>) -> Option<usize> {
    only(cx).filter(|_| attached(cx).is_none())
}

fn only(cx: &Cx<'_>) -> Option<usize> {
    let selection = &cx.tab().filter(|_| !matches!(cx.tool(), Tool::Text | Tool::Note))?.selection;
    selection.hints.first().copied().filter(|_| selection.len() == 1)
}

impl Hint {
    /// `false` when something else is selected.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) -> bool {
        let (Some(index), Some(glyph), Some(layer)) = (chosen(cx), cx.letter(), cx.layer()) else { return false };
        line(ui);
        let question = json!({ "glyph": glyph, "layer": layer });
        let answer = self.asked.get(ui, cx, "hint.ps.listHints", &question).filter(|answer| *answer.asked == question);
        let hint = answer.as_ref().and_then(|answer| answer.get("hints")?.get(index));
        let read = |key: &str| hint.and_then(|hint| hint.get(key)).and_then(Value::as_f64);
        let open = hint.is_some() && cx.font().and_then(|font| font.glyph(glyph)).is_some_and(|glyph| !glyph.info.locked);
        let of = format!("{glyph} {layer} {index}");
        grid::show(ui, &[COLUMNS], Fit::default(), &mut self.more, |ui, field| {
            let (name, sign, key) = match field {
                Field::Place => ("Place of the Hint", "At", "origin"),
                Field::Width => ("Width of the Hint", "W", "size"),
            };
            let width = ui.available_width();
            if let Some(new) = Num::maybe(name, read(key)).sign(sign).rest(1).enabled(open).of(&of).show(ui, width) {
                cx.run("hint.ps.setHintValues", json!({ "glyph": glyph, "layer": layer, "hint": index, key: new }));
            }
        });
        true
    }
}
