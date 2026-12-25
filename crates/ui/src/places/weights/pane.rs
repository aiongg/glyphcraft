//! The upper part of the right pane in the views of one glyph and of a word: where a change goes, and the thickness of the
//! glyph beside plain letters of its script. Under it stands [`super::compat`].

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Align2, Rect, Ui, pos2, vec2};
use serde_json::json;

use super::columns::Source;
use super::faults::{Fault, Flaw, What};
use super::{Weights, WeightsWords, edit, fill, step_name};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::places::edit::missing::MissingWords;
use crate::places::kit::controls::shortcut;
use crate::places::kit::{self, Way, number, press, say, way};
use crate::places::shared::doc::Doc;
use crate::places::shared::heading;
use crate::places::shared::order::Kind;
use crate::places::shared::part_names::PartWords;
use crate::places::shared::scripts;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};

/// Most drawings the table has columns for.
const DRAWINGS: usize = 5;
const ROW: f32 = 36.0;

/// What a drawing is called: its weight's name in the row, else its master's.
fn called(doc: &Doc, id: &str) -> String {
    let weight = doc.weights.iter().find(|w| w.drawn.as_deref() == Some(id)).map(|w| w.name.clone());
    weight.or_else(|| doc.font.master(id).ok().map(|m| doc.font.master_name(m).to_string())).unwrap_or_default()
}

/// [`called`], for a drawing between the weights too, which has no name of its own.
pub(super) fn named(words: &WeightsWords, doc: &Doc, id: &str) -> String {
    Some(called(doc, id)).filter(|n| !n.is_empty()).unwrap_or_else(|| words.single.as_str().to_string())
}

/// The words a fault is told in: those that every place of the window has for a cause, and the own ones of Masters.
pub struct Telling {
    pub own: Arc<WeightsWords>,
    pub missing: Arc<MissingWords>,
    pub parts: Arc<PartWords>,
    pub t: Arc<Tongue>,
}

impl Telling {
    pub fn of(ui: &Ui) -> Telling {
        let env = Env::of(ui);
        Telling { own: env.words(), missing: env.words(), parts: env.words(), t: Tongue::of(ui) }
    }

    /// In English, for the names of undo steps.
    pub fn english() -> Telling {
        let (own, missing, parts) = (WeightsWords::english(), MissingWords::english(), PartWords::english());
        Telling { own: Arc::new(own), missing: Arc::new(missing), parts: Arc::new(parts), t: Arc::default() }
    }
}

/// The fault as a sentence, with the styles that come out distorted by it.
pub fn tell(words: &Telling, doc: &Doc, fault: &Fault) -> String {
    let why = match &fault.cause {
        Some(cause) => words.missing.because(&words.parts, cause),
        None => tell_own(words, doc, fault),
    };
    if fault.breaks.is_empty() {
        return why;
    }
    // The template has the full stop between the two.
    let why = why.trim_end_matches(['.', '\u{3002}', '\u{964}']);
    words.own.and_distorts.fill(&[("why", why), ("styles", &words.missing.distorted(&fault.breaks))])
}

/// A fault that the engine names no cause for.
fn tell_own(Telling { own: words, t, .. }: &Telling, doc: &Doc, fault: &Fault) -> String {
    let name = named(words, doc, &fault.layer);
    let other = named(words, doc, &fault.against);
    let say = |text: &str| craft::i18n::fmt(text, &[("weight", &name), ("other", &other)]);
    match &fault.what {
        What::Undrawn => say(words.fault_undrawn.as_str()),
        What::Points | What::Types => say(words.fault_points.as_str()),
        What::Shapes(own, others) => craft::i18n::fmt(
            words.fault_shapes.as_str(),
            &[("weight", &name), ("count", &own.to_string()), ("other", &other), ("others", &others.to_string())],
        ),
        What::Parts => say(words.fault_parts.as_str()),
        What::Order => say(words.fault_order.as_str()),
        What::Direction => say(words.fault_reverse.as_str()),
        What::Start => say(words.fault_start.as_str()),
        What::Anchors(Some(anchor)) => fill(words.fault_anchor.as_str(), "anchor", anchor),
        What::Anchors(None) => say(words.fault_anchors.as_str()),
        What::Kink(kink) => {
            let (a, b) = &kink.between;
            let (a, b, angle) = (named(words, doc, a), named(words, doc, b), number(kink.angle.round()));
            craft::i18n::fmt(words.fault_kink.as_str(), &[("weight", &a), ("other", &b), ("angle", &angle)])
        }
        What::Broken(Flaw::Crosses) => say(words.fault_crosses.as_str()),
        What::Broken(Flaw::Closed) => say(words.fault_closed.as_str()),
        What::Broken(Flaw::Handle) => say(words.fault_handle.as_str()),
        What::Said(text) => plain_text::refusal(t, text, None),
    }
}

impl Weights {
    pub(super) fn pane(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<WeightsWords>();
        if cx.view.doc.font.glyph(&cx.glyph).is_none() {
            return;
        }
        ui.add_space(gap::M + 2.0);
        self.name(ui, cx);
        let drawn = cx.view.doc.weights.iter().filter(|w| w.drawn.is_some()).count();
        if drawn > 1 {
            inset(ui, gap::L, |ui| {
                ui.add_space(gap::L);
                heading(ui, words.goes_to.as_str());
                let tip = format!("{}  {}", words.every_tip.as_str(), shortcut(ui.ctx(), "A"));
                let choices = [(false, words.this_weight.as_str(), ""), (true, words.every_weight.as_str(), tip.as_str())];
                if let Some(all) = kit::segments(ui, self.all, &choices) {
                    self.finish(cx);
                    self.all = all;
                }
            });
            self.this_letter(ui, cx, &words);
        }
        self.thickness(ui, cx, &words);
    }

    /// The letter, its code and its mark.
    fn name(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        if let Some(color) = heading::row(ui, cx) {
            self.finish(cx);
            heading::give(cx, &color);
        }
    }

    /// What one can do with the letter over all weights.
    fn this_letter(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &WeightsWords) {
        let held = Arc::clone(&cx.glyph);
        let here = self.held_column(cx);
        let at = here.as_ref().map_or_else(|| cx.view.clone(), |column| Weights::view_at(column, cx));
        cx.section(ui, "letter", words.this_letter.as_str(), None, false, |ui, cx| {
            match here.as_ref().map(|c| (&c.source, &c.weight)) {
                Some((Source::Between, weight)) if !cx.view.doc.font.axes.is_empty() => {
                    let text = fill(words.draw_only.as_str(), "weight", &weight.name);
                    if kit::row(ui, None, &text, "", false).clicked() {
                        self.finish(cx);
                        self.draw_here(cx, weight, &step_name(WeightsWords::english().draw_only.as_str(), "weight", &weight.name));
                    }
                }
                Some((Source::Only(layer), weight)) => {
                    let text = fill(words.calculate.as_str(), "weight", &weight.name);
                    if kit::row(ui, None, &text, "", false).clicked() {
                        self.finish(cx);
                        let delete = edit::step("layers.delete", json!({ "glyphs": [&*held], "layers": [layer] }));
                        let label = step_name(WeightsWords::english().calculate.as_str(), "weight", &weight.name);
                        cx.edit(edit::batch(&label, vec![delete]));
                    }
                }
                _ => {}
            }
            let name = here.as_ref().map(|column| &column.weight).or(at.weight()).map(|w| w.name.clone()).unwrap_or_default();
            let text = fill(words.same_width.as_str(), "weight", &name);
            if kit::row(ui, None, &text, "", false).clicked() {
                self.finish(cx);
                let label = step_name(WeightsWords::english().change_of.as_str(), "letter", &cx.view.doc.show(&held));
                match edit::same_width(&at, &held, &label) {
                    Some(command) => cx.edit(command),
                    None => cx.say(words.same_already.as_str()),
                }
            }
        });
    }

    /// The plain letters `held` is judged by, kept while it is held: finding the script of a sign looks at every letter.
    fn beside(&mut self, doc: &Doc, held: &Arc<str>) -> Vec<char> {
        if let Some((_, _, letters)) = self.beside.as_ref().filter(|(font, name, _)| Arc::ptr_eq(font, &doc.font) && name == held) {
            return letters.clone();
        }
        let entry = doc.order.entry(held);
        let own = entry.and_then(|e| e.code).and_then(char::from_u32).map(String::from).unwrap_or_default();
        let letters = if entry.is_some_and(|e| e.kind.plain() == Kind::Figure) {
            vec!['0', '1', '2', '8']
        } else {
            match scripts::plain_beside(doc, &own) {
                Some(['H', 'O']) => vec!['H', 'O', 'E', 'D'],
                Some(['n', 'o']) => vec!['n', 'o', 'd', 'e'],
                Some(two) => two.to_vec(),
                None => Vec::new(),
            }
        };
        self.beside = Some((Arc::clone(&doc.font), Arc::clone(held), letters.clone()));
        letters
    }

    /// The held letter among a few that say how dark the font is, at every drawing.
    fn thickness(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &WeightsWords) {
        let held = Arc::clone(&cx.glyph);
        let doc = Rc::clone(&cx.view.doc);
        let beside = self.beside(&doc, &held);
        let mut letters = vec![Arc::clone(&held)];
        for name in beside.iter().filter_map(|c| doc.letter(*c)) {
            if !letters.contains(name) {
                letters.push(Arc::clone(name));
            }
        }
        // With many drawings the ones around the held weight.
        let drawn: Vec<usize> = doc.weights.iter().enumerate().filter(|(_, w)| w.drawn.is_some()).map(|(i, _)| i).collect();
        let selected = self.row_at(cx);
        let near = drawn.iter().position(|i| *i >= selected).unwrap_or(drawn.len());
        let first = near.saturating_sub(DRAWINGS / 2).min(drawn.len().saturating_sub(DRAWINGS));
        let shown: Vec<usize> = drawn.into_iter().skip(first).take(DRAWINGS).collect();
        if shown.is_empty() {
            return;
        }
        let mut picked = None;
        cx.section(ui, "thickness", words.thickness.as_str(), None, false, |ui, cx| {
            let look = Look::of(ui);
            let head = ui.allocate_space(vec2(ui.available_width(), 20.0)).1;
            let cell = (head.width() - 40.0) / shown.len() as f32;
            // The letter stands where one begins to read. The drawings stand along the axis in every language.
            let before = if way::from_right() { 0.0 } else { 40.0 };
            let right = |rect: Rect, i: usize| rect.left() + before + (i + 1) as f32 * cell;
            for (i, weight) in shown.iter().filter_map(|i| doc.weights.get(*i)).enumerate() {
                let galley = kit::text::lay_in(ui.painter(), &weight.name, font(size::SMALL), look.quiet, cell - 6.0);
                ui.painter().galley(Align2::RIGHT_CENTER.anchor_size(pos2(right(head, i), head.center().y), galley.size()).min, galley, look.quiet);
            }
            for name in &letters {
                let rect = ui.allocate_space(vec2(ui.available_width(), size::row(ROW))).1;
                ui.painter().hline(rect.x_range(), rect.top() + 0.5, look.rule());
                let response = press(ui, rect, ui.scope_id().with(("thickness", name)), name, true);
                if response.hovered() {
                    ui.painter().rect_filled(rect.shrink2(vec2(0.0, 1.0)), look.radius_chip, look.hover);
                }
                let letter = cx.view.get(name);
                let scale = 26.0 / cx.view.em() as f32;
                let clip = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
                let x = if way::from_right() { rect.right() - 2.0 - letter.width as f32 * scale } else { rect.left() + 2.0 };
                cx.ink.letter(&clip, &letter, pos2(x, rect.bottom() - 11.0), scale, look.ink);
                let own = *name == held;
                for (i, weight) in shown.iter().enumerate() {
                    let stem = self.stems.of(&cx.view.at(*weight).get(name), cx.view.em());
                    let text = stem.map_or_else(|| "–".to_string(), |v| number(v.round()));
                    let face = if own { bold(size::TEXT) } else { font(size::TEXT) };
                    say(ui, pos2(right(rect, i), rect.center().y), Align2::RIGHT_CENTER, &text, face, if own { look.hold } else { look.text });
                }
                if response.clicked() {
                    picked = Some(Arc::clone(name));
                }
            }
        });
        if let Some(name) = picked {
            self.finish(cx);
            cx.hold(&name);
        }
    }
}

/// The title of a part of the pane that does not fold.
fn heading(ui: &mut Ui, words: &str) {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::line(24.0))).1;
    let way = Way::of(rect);
    say(ui, way.pos(pos2(rect.left(), rect.top() + 9.0)), way.anchor(Align2::LEFT_CENTER), words, bold(size::TEXT), look.text);
}
