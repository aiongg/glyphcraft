//! Make Alternate on the canvas: the new form shows in the place of the letter it was made of, with its set on in that line
//! (`docs/ui-canvas.md` › Alternates). The section of Properties is `places::properties::alternate`.
//!
//! The engine has made the glyph and its rule when this runs. As for a ligature, the features of the line are no step of the
//! font: they follow undo and redo of that step (`super::ligature::Made`).

use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_textlayout::Item;
use serde_json::{Value, json};

use super::asked::Wish;
use super::ligature::{Before, Made, Span, is_on, with};
use super::texts::Spot;
use super::{Edit, font_step, item};
use crate::places::{Place, PlaceCx};

/// The question what a glyph is a form of.
pub const READ: &str = "glyph.alternate";

/// A glyph that stands in the place of another while a feature is on.
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub glyph: Arc<str>,
    pub of: Arc<str>,
    pub feature: String,
    /// The features that apply earlier and change `of` into something else.
    pub over: Vec<String>,
}

impl Form {
    pub fn read(form: &Value) -> Option<Form> {
        let text = |key: &str| form.get(key).and_then(Value::as_str);
        let over = form.get("over").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
        Some(Form {
            glyph: Arc::from(text("glyph")?),
            of: Arc::from(text("of")?),
            feature: text("feature")?.to_string(),
            over: over.map(str::to_string).collect(),
        })
    }

    /// `features` changed so that the form shows: its own on, and those that would hide it off.
    pub fn shown_in(&self, features: &[String]) -> Vec<String> {
        let mut out = if is_on(features, &self.feature) { features.to_vec() } else { with(features, &self.feature, true) };
        for tag in &self.over {
            if is_on(&out, tag) {
                out = with(&out, tag, false);
            }
        }
        out
    }
}

/// A form that was put into a line before one could see whether the letter becomes it there.
pub(super) struct Doubt {
    font: u64,
    /// The step that made the form.
    step: u64,
    spot: Spot,
    made: Arc<str>,
}

impl Edit {
    /// Make Alternate made `copies` (`[{glyph, copy}]`). That of the held letter shows in its place, where the letter stands. For
    /// other letters Edit goes to the first one.
    pub(super) fn alternates_made(&mut self, copies: &Value, cx: &mut PlaceCx<'_>) {
        self.begin(cx);
        self.canvas.lay(cx);
        self.ligatures.doubt = None;
        let copy = |it: &Value| Some((it.get("glyph")?.as_str()?.to_string(), it.get("copy")?.as_str()?.to_string()));
        let copies: Vec<(String, String)> = copies.as_array().into_iter().flatten().filter_map(copy).collect();
        let held = self.canvas.held().map(|(_, letter)| Arc::clone(&letter.name));
        let own = copies.iter().find(|(from, _)| held.as_deref() == Some(from.as_str()));
        if own.is_some_and(|(_, made)| self.show_alternate(made, cx)) {
            return self.settle_alternate(cx);
        }
        if let Some((_, first)) = copies.first() {
            self.lead(Wish::Bring { name: Arc::from(first.as_str()), at: None }, cx);
        }
    }

    /// Shows the form `made` of the held letter in its place, and holds it. `false` where that can't be tried.
    fn show_alternate(&mut self, made: &str, cx: &mut PlaceCx<'_>) -> bool {
        if !self.draws_letters() {
            return false;
        }
        let Some((line, letter)) = self.canvas.held().filter(|(_, letter)| letter.on.is_none() && !letter.is_around()) else { return false };
        let span = Span { text: line.text, row: line.row, items: letter.items.clone(), letters: vec![Arc::clone(&letter.name)] };
        let reply = cx.query(READ, &json!({ "glyph": made })).unwrap_or_default();
        let Some(form) = reply.get("alternate").and_then(Form::read) else { return false };
        let items = self.canvas.texts().get(span.text).and_then(|text| text.items.items().get(span.items.clone())).map(<[Item]>::to_vec);
        let Some(items) = items else { return false };
        // A form that stands in the line by itself is no letter to the rule: the letter it is a form of takes its place.
        let apart = |it: &Item| matches!(it, Item::Glyph { name, .. } if span.letters.contains(name) && *name != form.of);
        let instead = items.iter().any(apart).then(|| vec![item(&Rc::clone(&cx.view.doc), &form.of)]);
        let features = self.canvas.features_of((span.text, span.row)).to_vec();
        let shown = form.shown_in(&features);
        let before = Before { button: self.button, held: self.canvas.held_spot(), range: None, features };
        let (font, step) = (cx.view.doc.id, font_step(cx));
        let done = Made { font, span, items, instead, before, step, features: shown, undone: false };
        self.canvas.stay_before((done.span.text, done.span.row), done.span.items.start);
        if let Some(new) = done.instead.clone() {
            self.canvas.put_instead(done.span.text, done.span.items.clone(), new, cx);
        }
        self.show_ligature(&done, cx);
        self.ligatures.doubt = self.canvas.held_spot().map(|spot| Doubt { font, step, spot, made: Arc::from(made) });
        self.keep_made(done);
        true
    }

    /// Looks whether the letter became its new form, once the line is laid out with the font that has it: that font is built
    /// beside the window. Where another rule has the letter first, the line is put back as it was, and Edit goes to the form.
    pub(super) fn settle_alternate(&mut self, cx: &mut PlaceCx<'_>) {
        let Some(doubt) = self.ligatures.doubt.take() else { return };
        if cx.view.doc.id != doubt.font {
            return;
        }
        // While the step is undone, redo may bring the form back. A change that still runs belongs to no step yet.
        let runs = cx.changing() || cx.old_window().change_open;
        if runs || font_step(cx) < doubt.step || !self.canvas.whole {
            self.ligatures.doubt = Some(doubt);
            return;
        }
        // One went on to another letter.
        if self.canvas.held_spot() != Some(doubt.spot) || self.canvas.held().is_some_and(|(_, letter)| letter.name == doubt.made) {
            return;
        }
        let of_doubt = |made: &Made| made.font == doubt.font && made.step == doubt.step && !made.undone;
        let Some(at) = self.ligatures.made.iter().rposition(of_doubt) else { return };
        // Somebody switched a feature meanwhile, or wrote in the line.
        let as_made = |done: &Made| self.canvas.features_of((done.span.text, done.span.row)) == done.features.as_slice();
        if !self.ligatures.made.get(at).is_some_and(as_made) {
            return;
        }
        let mut done = self.ligatures.made.remove(at);
        done.undone = true;
        if self.turn_ligature(&done, cx) {
            // After redo Edit would go there once more.
            self.canvas.undone = None;
            self.lead(Wish::Bring { name: doubt.made, at: None }, cx);
        }
    }
}
