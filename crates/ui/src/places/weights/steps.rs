//! Styles placed by the thickness of the letter one holds: where a style has a wanted stem, and even steps between the
//! drawings. The places are shown in the list first, and taken in one step.

use std::sync::Arc;

use craft::ui::runtime::env::WordSet as _;
use egui::Ui;
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::axis::{self, APART, Axis};
use super::edit::{batch, step};
use super::family::{Family, Style};
use super::lists::Pick;
use super::{Weights, WeightsWords, fill};
use crate::app::plain_text;
use crate::places::PlaceCx;
use crate::places::kit::number;
use crate::places::kit::panel::{Button, Section, Text, buttons, pair, row};
use crate::places::shared::weights::Weight;

/// A place for the styles that lie at `from`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Move {
    from: f64,
    pub to: f64,
    /// The stem there.
    pub stem: f64,
}

/// Places that are shown and not taken yet, for one letter of one state of the font.
pub(super) struct Proposal {
    font: Arc<Font>,
    glyph: Arc<str>,
    moves: Vec<Move>,
}

fn moves_of(steps: &Value) -> Vec<Move> {
    let number = |step: &Value, key: &str| step.get(key).and_then(Value::as_f64);
    let one = |step: &Value| Some(Move { from: number(step, "from")?, to: number(step, "to")?, stem: number(step, "reached")? });
    let list = steps.get("steps").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    list.iter().filter_map(one).filter(|m| (m.to - m.from).abs() >= APART).collect()
}

/// What to say about proposed steps, when not every style goes to one.
fn told<'w>(steps: &Value, words: &'w WeightsWords) -> Option<&'w str> {
    let list = steps.get("steps").and_then(Value::as_array);
    let some_stay = list.is_some_and(|s| s.iter().any(|s| s.get("to").is_none_or(Value::is_null)));
    match (moves_of(steps).is_empty(), some_stay) {
        (true, false) => Some(words.steps_even.as_str()),
        (true, true) => Some(words.steps_none.as_str()),
        (false, true) => Some(words.steps_some.as_str()),
        (false, false) => None,
    }
}

impl Weights {
    /// Spreads the calculated styles between the masters of the line of `weight`, so that the stem of `letter` grows by as
    /// many units from style to style.
    pub(super) fn distribute(&mut self, cx: &mut PlaceCx<'_>, letter: &str, weight: &Weight, label: &str, words: &WeightsWords) {
        let ask = json!({ "glyph": letter, "location": axis::location(&cx.view.doc, weight), "by": "units" });
        let out = match cx.query("interpolation.evenStems", &ask) {
            Ok(out) => out,
            Err(refusal) => return cx.say(plain_text::refusal(&cx.app.tongue, &refusal, Some(&cx.view.doc.font))),
        };
        let moves: Vec<Value> = moves_of(&out).iter().map(|m| json!({ "from": m.from, "to": m.to })).collect();
        if let Some(tag) = out.get("axis").filter(|_| !moves.is_empty()) {
            self.proposal = None;
            cx.edit(batch(label, vec![step("font.instance.setPlaces", json!({ "axis": tag, "moves": moves }))]));
        }
        if let Some(told) = told(&out, words) {
            cx.say(told);
        }
    }

    /// Forgets places that were proposed for another letter or another state of the font.
    pub(super) fn check_proposal(&mut self, cx: &PlaceCx<'_>) {
        let holds = |p: &Proposal| Arc::ptr_eq(&p.font, &cx.view.doc.font) && p.glyph == cx.glyph;
        if self.proposal.as_ref().is_some_and(|p| !holds(p)) {
            self.proposal = None;
        }
    }

    /// Where a calculated style is to go.
    pub(super) fn proposed(&self, family: &Family, style: &Style) -> Option<Move> {
        let proposal = self.proposal.as_ref().filter(|_| style.weight.drawn.is_none())?;
        let at = family.value(style);
        proposal.moves.iter().find(|m| (m.from - at).abs() < APART).copied()
    }

    /// The style at another place of its line.
    pub(super) fn moved(cx: &PlaceCx<'_>, family: &Family, style: &Style, to: f64) -> Weight {
        let mut weight = style.weight.clone();
        if let Some(slot) = family.along.and_then(|i| weight.location.get_mut(i)) {
            *slot = to;
        }
        if let Some(axis) = Axis::of(&cx.view.doc).filter(|_| style.row.is_some()) {
            weight.blend = axis.weight(to).blend;
        }
        weight
    }

    pub(super) fn stem_at(&self, cx: &PlaceCx<'_>, weight: &Weight) -> Option<f64> {
        self.stems.of(&cx.view.letter_at(weight, &cx.glyph), cx.view.em())
    }

    fn propose(&mut self, cx: &PlaceCx<'_>, moves: Vec<Move>) {
        self.proposal = Some(Proposal { font: Arc::clone(&cx.view.doc.font), glyph: Arc::clone(&cx.glyph), moves });
    }

    /// Proposes the place where the style's stem is `width`.
    fn seek(&mut self, cx: &mut PlaceCx<'_>, family: &Family, style: &Style, width: f64, words: &WeightsWords) {
        let ask = json!({ "glyph": &*cx.glyph, "location": axis::location(&cx.view.doc, &style.weight), "widths": [width] });
        let out = match cx.query("interpolation.stems", &ask) {
            Ok(out) => out,
            Err(refusal) => return cx.say(plain_text::refusal(&cx.app.tongue, &refusal, Some(&cx.view.doc.font))),
        };
        let place = out.pointer("/places/0");
        let value = |key: &str| place.and_then(|p| p.get(key)).and_then(Value::as_f64);
        let Some((to, stem)) = value("at").zip(value("reached")) else {
            return cx.say(fill(words.stem_nowhere.as_str(), "stem", &number(width)));
        };
        let from = family.value(style);
        if (to - from).abs() < APART {
            self.proposal = None;
        } else if family.taken(style, to) {
            cx.say(words.place_taken.as_str());
        } else {
            self.propose(cx, vec![Move { from, to, stem }]);
        }
    }

    /// Proposes places at which the letter grows evenly from drawing to drawing.
    fn even(&mut self, cx: &mut PlaceCx<'_>, style: &Style, by: &str, words: &WeightsWords) {
        let ask = json!({ "glyph": &*cx.glyph, "location": axis::location(&cx.view.doc, &style.weight), "by": by });
        match cx.query("interpolation.evenStems", &ask) {
            Err(refusal) => cx.say(plain_text::refusal(&cx.app.tongue, &refusal, Some(&cx.view.doc.font))),
            Ok(out) => {
                let moves = moves_of(&out);
                if moves.is_empty() {
                    self.proposal = None;
                } else {
                    self.propose(cx, moves);
                }
                if let Some(told) = told(&out, words) {
                    cx.say(told);
                }
            }
        }
    }

    /// The section of a style about the stem of the held letter: the style's own, and even steps for all.
    pub(super) fn stem_controls(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, family: &Family, style: &Style, words: &WeightsWords) {
        if family.along.is_none() {
            return;
        }
        self.check_proposal(cx);
        let between = |s: &Style| s.weight.drawn.is_none() && s.instance.is_some() && family.in_line(s, style);
        if family.styles.iter().any(between) {
            let title = fill(words.even_steps.as_str(), "letter", &cx.view.doc.show(&cx.glyph));
            Section::new("masters.steps", &title).show(ui, cx, |ui, cx| {
                self.stem_row(ui, cx, family, style, words);
                self.even_steps(ui, cx, family, style, words);
            });
        } else {
            Section::bare(ui, "masters.stem", |ui| self.stem_row(ui, cx, family, style, words));
        }
    }

    /// The stem of the style. Typing another one proposes the place that has it.
    fn stem_row(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, family: &Family, style: &Style, words: &WeightsWords) {
        let label = fill(words.stem_of.as_str(), "letter", &cx.view.doc.show(&cx.glyph));
        let stem = self.proposed(family, style).map(|m| m.stem).or_else(|| self.stem_at(cx, &style.weight));
        let text = stem.map_or_else(|| "–".to_string(), |v| number(v.round()));
        let moves = style.weight.drawn.is_none() && style.instance.is_some() && stem.is_some();
        let rect = row(ui, &label);
        let Some(entered) = Text::new(&label, Some(&text)).off(!moves).show(ui, rect) else { return };
        match super::styles::typed_number(&entered).filter(|v| *v > 0.0) {
            Some(width) => self.seek(cx, family, style, width, words),
            None => cx.say(words.no_number.as_str()),
        }
        // The list beside the pane shows the place in the next pass.
        ui.ctx().request_repaint();
    }

    /// The buttons that propose even steps, and those that take the proposed places or leave them.
    fn even_steps(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, family: &Family, style: &Style, words: &WeightsWords) {
        let ([units, ratio], _) = pair(ui);
        let mut by = None;
        for (kind, rect, text, tip) in
            [("units", units, &words.by_units, &words.by_units_tip), ("ratio", ratio, &words.by_ratio, &words.by_ratio_tip)]
        {
            if Button::new(text.as_str()).show(ui, rect).on_hover_text(tip.as_str()).clicked() {
                by = Some(kind);
            }
        }
        if let Some(by) = by {
            self.even(cx, style, by, words);
            ui.ctx().request_repaint();
        }
        let Some(proposal) = &self.proposal else { return };
        let moves: Vec<Value> = proposal.moves.iter().map(|m| json!({ "from": m.from, "to": m.to })).collect();
        let pressed = buttons(ui, &[Button::new(words.take_places.as_str()).main(), Button::new(words.leave_places.as_str())]);
        let Some(pressed) = pressed else { return };
        let tag = family.along.and_then(|i| cx.view.doc.font.axes.get(i)).map(|a| a.tag.clone());
        if let Some(tag) = tag.filter(|_| pressed == 0) {
            self.finish(cx);
            self.keep(style.instance.map(Pick::Style).as_ref(), cx);
            cx.edit(batch(
                WeightsWords::english().take_places.as_str(),
                vec![step("font.instance.setPlaces", json!({ "axis": tag, "moves": moves }))],
            ));
        }
        self.proposal = None;
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_that_stay_are_told_of() {
        let words = WeightsWords::english();
        let goes = json!({ "from": 300, "to": 200, "reached": 60 });
        let even = json!({ "from": 500, "to": 500, "reached": 90 });
        let stays = json!({ "from": 700, "to": null });
        let cases = [
            (json!([goes, even]), None),
            (json!([even]), Some(words.steps_even.as_str())),
            (json!([even, stays]), Some(words.steps_none.as_str())),
            (json!([goes, stays]), Some(words.steps_some.as_str())),
        ];
        for (steps, wanted) in cases {
            assert_eq!(told(&json!({ "steps": steps }), &words), wanted, "{steps}");
        }
    }
}
