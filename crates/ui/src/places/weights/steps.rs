//! Styles placed by the thickness of the letter one holds: where a style has a wanted stem, and even steps between the
//! drawings. The places are shown in the list first, and taken in one step.

use std::sync::Arc;

use egui::{Align2, Rect, Ui, pos2, vec2};
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::axis::{self, APART, Axis};
use super::edit::{batch, step};
use super::family::{Family, Style};
use super::{Weights, WeightsWords, fill};
use crate::places::PlaceCx;
use crate::places::kit::{self, number, say};
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, bold, font, gap, size};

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

impl Weights {
    /// Spreads the calculated styles between the masters of the line of `weight`, so that the stem of `letter` grows by as
    /// many units from style to style.
    pub(super) fn distribute(&mut self, cx: &mut PlaceCx<'_>, letter: &str, weight: &Weight, label: &str, words: &WeightsWords) {
        let ask = json!({ "glyph": letter, "location": axis::location(&cx.view.doc, weight), "by": "units" });
        let out = match cx.query("interpolation.evenStems", &ask) {
            Ok(out) => out,
            Err(refusal) => return cx.say(refusal),
        };
        let moves: Vec<Value> = moves_of(&out).iter().map(|m| json!({ "from": m.from, "to": m.to })).collect();
        match out.get("axis") {
            Some(tag) if !moves.is_empty() => {
                self.proposal = None;
                cx.edit(batch(label, vec![step("font.instance.setPlaces", json!({ "axis": tag, "moves": moves }))]));
            }
            _ => cx.say(words.steps_even.as_str()),
        }
    }

    /// Forgets places that were proposed for another letter or another state of the font.
    pub(super) fn check_proposal(&mut self, cx: &PlaceCx<'_>) {
        let holds = |p: &Proposal| Arc::ptr_eq(&p.font, &cx.view.doc.font) && p.glyph == cx.focus.glyph;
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
        self.stems.of(&cx.view.letter_at(weight, &cx.focus.glyph), cx.view.em())
    }

    fn propose(&mut self, cx: &PlaceCx<'_>, moves: Vec<Move>) {
        self.proposal = Some(Proposal { font: Arc::clone(&cx.view.doc.font), glyph: Arc::clone(&cx.focus.glyph), moves });
    }

    /// Proposes the place where the style's stem is `width`.
    fn seek(&mut self, cx: &mut PlaceCx<'_>, family: &Family, style: &Style, width: f64, words: &WeightsWords) {
        let ask = json!({ "glyph": &*cx.focus.glyph, "location": axis::location(&cx.view.doc, &style.weight), "widths": [width] });
        let out = match cx.query("interpolation.stems", &ask) {
            Ok(out) => out,
            Err(refusal) => return cx.say(refusal),
        };
        let place = out.pointer("/places/0");
        let number = |key: &str| place.and_then(|p| p.get(key)).and_then(Value::as_f64);
        let Some((to, stem)) = number("at").zip(number("reached")) else {
            return cx.say(fill(words.stem_nowhere.as_str(), "stem", &kit::number(width)));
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
        let ask = json!({ "glyph": &*cx.focus.glyph, "location": axis::location(&cx.view.doc, &style.weight), "by": by });
        match cx.query("interpolation.evenStems", &ask) {
            Err(refusal) => cx.say(refusal),
            Ok(out) => {
                let moves = moves_of(&out);
                let lost = out.pointer("/steps").and_then(Value::as_array).is_some_and(|s| s.iter().any(|s| s.get("to").is_none_or(Value::is_null)));
                if moves.is_empty() {
                    self.proposal = None;
                    cx.say(if lost { words.steps_none.as_str() } else { words.steps_even.as_str() });
                } else {
                    self.propose(cx, moves);
                }
            }
        }
    }

    /// The part of the pane about the stem of the held letter: the style's own, and even steps for all.
    pub(super) fn stem_controls(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, family: &Family, style: &Style, words: &WeightsWords) {
        if family.along.is_none() {
            return;
        }
        self.check_proposal(cx);
        let look = Look::of(ui);
        let letter = cx.view.doc.show(&cx.focus.glyph);
        let label = fill(words.stem_of.as_str(), "letter", &letter);
        let proposed = self.proposed(family, style);
        let stem = proposed.map(|m| m.stem).or_else(|| self.stem_at(cx, &style.weight));
        let text = stem.map_or_else(|| "–".to_string(), |v| number(v.round()));
        ui.add_space(gap::XS);
        let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
        let room = rect.width() - super::styles::FIELD - gap::S;
        kit::text::lay_line(ui, rect.left_center(), &label, font(size::TEXT), look.text, room);
        let at = Rect::from_min_max(pos2(rect.right() - super::styles::FIELD, rect.top()), rect.max);
        if style.weight.drawn.is_none() && style.instance.is_some() && stem.is_some() {
            let id = cx.slot.with(("stem of style", style.instance));
            if let Some(entered) = kit::typed(ui, at, id, &label, &text, "", false).entered {
                match super::styles::typed_number(&entered).filter(|v| *v > 0.0) {
                    Some(width) => self.seek(cx, family, style, width, words),
                    None => cx.say(words.no_number.as_str()),
                }
                // The list beside the pane shows the place in the next pass.
                ui.ctx().request_repaint();
            }
        } else {
            say(ui, at.left_center() + vec2(gap::S, 0.0), Align2::LEFT_CENTER, &text, font(size::TEXT), look.quiet);
        }
        let between = |s: &Style| s.weight.drawn.is_none() && s.instance.is_some() && family.in_line(s, style);
        if !family.styles.iter().any(between) {
            return;
        }
        ui.add_space(gap::M);
        let rect = ui.allocate_space(vec2(ui.available_width(), 22.0)).1;
        let title = fill(words.even_steps.as_str(), "letter", &letter);
        kit::text::lay_line(ui, rect.left_center(), &title, bold(size::TEXT), look.text, rect.width());
        let mut by = None;
        ui.horizontal(|ui| {
            for (kind, text, tip) in [("units", &words.by_units, &words.by_units_tip), ("ratio", &words.by_ratio, &words.by_ratio_tip)] {
                if kit::button(ui, text.as_str(), false, true).on_hover_text(tip.as_str()).clicked() {
                    by = Some(kind);
                }
                ui.add_space(gap::S);
            }
        });
        if let Some(by) = by {
            self.even(cx, style, by, words);
            ui.ctx().request_repaint();
        }
        let Some(proposal) = &self.proposal else { return };
        let moves: Vec<Value> = proposal.moves.iter().map(|m| json!({ "from": m.from, "to": m.to })).collect();
        ui.add_space(gap::S);
        let take = kit::button(ui, words.take_places.as_str(), true, true).clicked();
        ui.add_space(gap::XS);
        let leave = kit::button(ui, words.leave_places.as_str(), true, true).clicked();
        if let Some(tag) = family.along.and_then(|i| cx.view.doc.font.axes.get(i)).map(|a| a.tag.clone()).filter(|_| take) {
            self.finish(cx);
            cx.edit(batch(words.take_places.as_str(), vec![step("font.instance.setPlaces", json!({ "axis": tag, "moves": moves }))]));
        }
        if take || leave {
            self.proposal = None;
            ui.ctx().request_repaint();
        }
    }
}
