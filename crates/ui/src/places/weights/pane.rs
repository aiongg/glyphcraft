//! The right pane of Weights: where a change goes, what is wrong with the letter and what puts it right, its thickness
//! beside plain letters of its script, the letters to repair and those to look at.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Rect, Ui, pos2, vec2};
use serde_json::{Value, json};

use super::again::{self, Again};
use super::columns::{self, Source};
use super::faults::{Fault, Kink, What};
use super::{Weights, WeightsWords, edit, fill};
use crate::places::kit::{self, Chip, number, press, say};
use crate::places::shared::doc::Doc;
use crate::places::shared::letters::{LetterWords, MARK_LABELS, mark_of};
use crate::places::shared::order::Kind;
use crate::places::shared::scripts;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, Seen, inset};

/// Most letters to repair, and to look at, that the pane shows.
const CHIPS: usize = 40;
/// Most drawings the table has columns for.
const DRAWINGS: usize = 5;
const ROW: f32 = 36.0;

/// What a drawing is called: its weight's name in the row, else its master's.
fn called(doc: &Doc, id: &str) -> String {
    let weight = doc.weights.iter().find(|w| w.drawn.as_deref() == Some(id)).map(|w| w.name.clone());
    weight.or_else(|| doc.font.master(id).ok().map(|m| doc.font.master_name(m).to_string())).unwrap_or_default()
}

/// [`called`], for a drawing between the weights too, which has no name of its own.
fn named(words: &WeightsWords, doc: &Doc, id: &str) -> String {
    Some(called(doc, id)).filter(|n| !n.is_empty()).unwrap_or_else(|| words.single.as_str().to_string())
}

/// The fault in words.
pub fn tell(words: &WeightsWords, doc: &Doc, fault: &Fault) -> String {
    let name = named(words, doc, &fault.layer);
    let other = named(words, doc, &fault.against);
    let say = |text: &str| fill(&fill(text, "weight", &name), "other", &other);
    match &fault.what {
        What::Points => say(words.fault_points.as_str()),
        What::Shapes(own, others) => fill(&fill(&say(words.fault_shapes.as_str()), "count", &own.to_string()), "others", &others.to_string()),
        What::Parts => say(words.fault_parts.as_str()),
        What::Mixed | What::Order(_) => say(words.fault_order.as_str()),
        What::Start { reverse: true, .. } => say(words.fault_reverse.as_str()),
        What::Start { .. } => say(words.fault_start.as_str()),
        What::Anchors(Some(anchor)) => fill(words.fault_anchor.as_str(), "anchor", anchor),
        What::Anchors(None) => say(words.fault_anchors.as_str()),
        What::Kink(kink) => {
            let (a, b) = &kink.between;
            let text = fill(&fill(words.fault_kink.as_str(), "weight", &named(words, doc, a)), "other", &named(words, doc, b));
            fill(&text, "angle", &number(kink.angle.round()))
        }
        What::Said(text) => text.clone(),
    }
}

/// `text` over several lines from the cursor on.
fn paragraph(ui: &mut Ui, text: &str, colour: egui::Color32) {
    let galley = ui.painter().layout(text.to_string(), font(size::TEXT), colour, ui.available_width());
    let rect = ui.allocate_space(vec2(ui.available_width(), galley.size().y)).1;
    ui.painter().galley(rect.min, galley, colour);
}

impl Weights {
    pub(super) fn pane(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<WeightsWords>();
        if cx.view.doc.font.glyph(&cx.focus.glyph).is_none() {
            return;
        }
        ui.add_space(gap::M + 2.0);
        self.name(ui, cx);
        if let Some(fault) = self.faults.of(&cx.focus.glyph) {
            inset(ui, gap::L, |ui| self.fault(ui, cx, &fault, &words));
        }
        let drawn = cx.view.doc.weights.iter().filter(|w| w.drawn.is_some()).count();
        if drawn > 1 {
            inset(ui, gap::L, |ui| {
                ui.add_space(gap::L);
                heading(ui, words.goes_to.as_str());
                let choices = [(false, words.this_weight.as_str(), ""), (true, words.every_weight.as_str(), words.every_tip.as_str())];
                if let Some(all) = kit::segments(ui, self.all, &choices) {
                    self.finish(cx);
                    self.all = all;
                }
            });
            self.this_letter(ui, cx, &words);
        }
        self.thickness(ui, cx, &words);
        self.to_repair(ui, cx, &words);
        self.to_look(ui, cx, &words);
    }

    /// The letter, its code and its mark.
    fn name(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let look = Look::of(ui);
        let marks = Env::of(ui).words::<LetterWords>();
        let held = Arc::clone(&cx.focus.glyph);
        let entry = cx.view.doc.order.entry(&held).cloned();
        let now = cx.view.doc.font.glyph(&held).and_then(|g| mark_of(g.info.color.as_ref()));
        let mut set = None;
        inset(ui, gap::L, |ui| {
            let rect = ui.allocate_space(vec2(ui.available_width(), size::line(24.0))).1;
            let dots = Rect::from_min_max(pos2(rect.right() - 80.0, rect.top()), rect.max);
            let code = entry.and_then(|e| e.code).map(|c| format!("U+{c:04X}")).unwrap_or_default();
            let code_wide = kit::lay(ui.painter(), &code, font(size::SMALL), look.quiet).size().x;
            let room = dots.left() - rect.left() - code_wide - 2.0 * gap::S;
            let galley = kit::text::lay_in(ui.painter(), &cx.view.doc.show(&held), bold(size::TITLE), look.text, room);
            let end = rect.left() + galley.size().x + gap::S;
            ui.painter().galley(Align2::LEFT_CENTER.anchor_size(rect.left_center(), galley.size()).min, galley, look.text);
            say(ui, pos2(end, rect.center().y), Align2::LEFT_CENTER, &code, font(size::SMALL), look.quiet);
            kit::part(ui, dots, "marks", egui::Layout::left_to_right(egui::Align::Center), |ui| {
                if kit::dot(ui, marks.no_mark.as_str(), None, now.is_none()) {
                    set = Some(Value::Null);
                }
                for (i, (colour, label)) in look.marks.iter().zip(MARK_LABELS).enumerate() {
                    if kit::dot(ui, marks.mark(i), Some(*colour), now == Some(i)) {
                        set = Some(json!(label));
                    }
                }
            });
        });
        if let Some(color) = set {
            self.finish(cx);
            cx.run("glyph.setColorLabel", json!({ "glyphs": [&*held], "color": color }));
        }
    }

    /// What is wrong with the held letter, and what puts it right.
    fn fault(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, fault: &Fault, words: &WeightsWords) {
        let look = Look::of(ui);
        let doc = Rc::clone(&cx.view.doc);
        let held = Arc::clone(&cx.focus.glyph);
        ui.add_space(gap::L);
        let kink = if let What::Kink(kink) = &fault.what { Some(kink) } else { None };
        let blends = self.faults.blends(fault);
        let title = match kink {
            Some(_) => words.fault_between.as_str(),
            None if blends => words.may_turn.as_str(),
            None => words.fault.as_str(),
        };
        heading(ui, title);
        paragraph(ui, &tell(words, &doc, fault), if blends { look.text } else { look.warn });
        if blends && kink.is_none() {
            paragraph(ui, words.may_turn_note.as_str(), look.quiet);
        }
        ui.add_space(gap::S);
        if blends {
            self.show_button(ui, cx, fault, if kink.is_some() { words.show_kink.as_str() } else { words.show_between.as_str() });
        }
        if let Some(command) = fault.repair(&held, words) {
            if kit::button(ui, fault.label(words), true, true).clicked() {
                self.finish(cx);
                cx.edit(command);
            }
            ui.add_space(gap::XS);
        } else if fault.begins_again() {
            self.begin_again(ui, cx, fault, words);
        }
        if let Some(kink) = kink {
            self.kink(ui, cx, kink, words);
        }
        if kit::button(ui, words.open_draw.as_str(), true, true).clicked() {
            self.finish(cx);
            let layer = kink.map_or(&fault.layer, |k| &k.between.0);
            cx.hold_drawing(layer);
            let seen = Seen { layer: Some(layer.clone()), ..self.as_seen(cx) };
            cx.open_in_edit(seen);
        }
    }

    /// The button that begins the drawing again from the others. Where it would be a mere copy, that is said and asked
    /// first.
    fn begin_again(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, fault: &Fault, words: &WeightsWords) {
        let doc = Rc::clone(&cx.view.doc);
        let held = Arc::clone(&cx.focus.glyph);
        let Some(glyph) = doc.font.glyph(&held) else { return };
        let known = self.again.as_ref().filter(|(font, name, layer, _)| Arc::ptr_eq(font, &doc.font) && *name == held && *layer == fault.layer);
        let how = match known {
            Some((.., how)) => Rc::clone(how),
            None => {
                let how = Rc::new(again::of(&doc, glyph, &fault.layer));
                self.again = Some((Arc::clone(&doc.font), Arc::clone(&held), fault.layer.clone(), Rc::clone(&how)));
                how
            }
        };
        let asked = self.asked.as_ref() == Some(&held);
        let mut go = false;
        match &*how {
            Again::Copy { of, .. } if asked => {
                let text = fill(&fill(words.copy_note.as_str(), "weight", &named(words, &doc, &fault.layer)), "other", &named(words, &doc, of));
                paragraph(ui, &text, Look::of(ui).text);
                ui.add_space(gap::S);
                go = kit::button(ui, words.copy_go.as_str(), true, true).clicked();
                ui.add_space(gap::XS);
                if go || kit::button(ui, words.copy_leave.as_str(), true, true).clicked() {
                    self.asked = None;
                }
            }
            _ => {
                self.asked = None;
                if kit::button(ui, words.repair_again.as_str(), true, true).clicked() {
                    match &*how {
                        Again::Copy { .. } => self.asked = Some(held),
                        Again::Follows(_) => go = true,
                    }
                }
            }
        }
        if go {
            self.finish(cx);
            cx.edit(how.command(words.repair_again.as_str()));
        }
        ui.add_space(gap::XS);
    }

    /// What one can do about a point that breaks between the drawings.
    fn kink(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, kink: &Kink, words: &WeightsWords) {
        let held = Arc::clone(&cx.focus.glyph);
        match self.faults.smoothing(cx, &held, kink) {
            Some(units) => {
                if kit::button(ui, words.smooth.as_str(), true, true).clicked() {
                    self.finish(cx);
                    cx.run("interpolation.repairKinks", json!({ "glyph": &*held, "point": [kink.shape, kink.node] }));
                }
                ui.add_space(gap::XS);
                paragraph(ui, &fill(words.smooth_by.as_str(), "units", &number(units)), Look::of(ui).quiet);
            }
            None => paragraph(ui, words.smooth_not.as_str(), Look::of(ui).quiet),
        }
        ui.add_space(gap::S);
    }

    /// The button that shows the held letter between the two drawings, unless it stands there already.
    fn show_button(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, fault: &Fault, label: &str) {
        let held = Arc::clone(&cx.focus.glyph);
        let there = cx.view.doc.font.glyph(&held).and_then(|glyph| fault.place(&cx.view.doc, glyph));
        if there.is_none() || self.place_shown() == there {
            return;
        }
        if kit::button(ui, label, true, true).clicked() {
            self.finish(cx);
            self.show_fault(cx, &held);
        }
        ui.add_space(gap::XS);
    }

    /// What one can do with the letter over all weights.
    fn this_letter(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &WeightsWords) {
        let held = Arc::clone(&cx.focus.glyph);
        let here = columns::of(cx, false, None, None).into_iter().find(|c| c.row == Some(cx.focus.weight));
        cx.section(ui, "letter", words.this_letter.as_str(), None, false, |ui, cx| {
            match here.as_ref().map(|c| (&c.source, &c.weight)) {
                Some((Source::Between, weight)) if !cx.view.doc.font.axes.is_empty() => {
                    let text = fill(words.draw_only.as_str(), "weight", &weight.name);
                    if kit::row(ui, None, &text, "", false).clicked() {
                        self.finish(cx);
                        self.draw_here(cx, weight);
                    }
                }
                Some((Source::Only(layer), weight)) => {
                    let text = fill(words.calculate.as_str(), "weight", &weight.name);
                    if kit::row(ui, None, &text, "", false).clicked() {
                        self.finish(cx);
                        cx.run("layers.delete", json!({ "glyphs": [&*held], "layers": [layer] }));
                    }
                }
                _ => {}
            }
            let name = cx.view.weight().map(|w| w.name.clone()).unwrap_or_default();
            let text = fill(words.same_width.as_str(), "weight", &name);
            if kit::row(ui, None, &text, "", false).clicked() {
                self.finish(cx);
                let label = fill(words.change_of.as_str(), "letter", &cx.view.doc.show(&held));
                match edit::same_width(&cx.view, &held, &label) {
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
        let held = Arc::clone(&cx.focus.glyph);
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
        let near = drawn.iter().position(|i| *i >= cx.focus.weight).unwrap_or(drawn.len());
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
            let right = |rect: Rect, i: usize| rect.left() + 40.0 + (i + 1) as f32 * cell;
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
                cx.ink.letter(&clip, &letter, pos2(rect.left() + 2.0, rect.bottom() - 11.0), scale, look.ink);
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

    /// The letters whose drawings do not blend.
    fn to_repair(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &WeightsWords) {
        let bad = self.faults.list();
        if bad.is_empty() {
            return;
        }
        let mut picked = None;
        let mut all = None;
        cx.section(ui, "repair", words.to_repair.as_str(), Some(bad.len()), false, |ui, cx| {
            picked = letters(ui, cx, "repair", &bad);
            if let Some((command, count)) = self.faults.repair_all(words.repair_all_step.as_str()) {
                ui.add_space(gap::S);
                let text = fill(words.repair_all.as_str(), "count", &count.to_string());
                if kit::button(ui, &text, true, true).on_hover_text(words.repair_all_tip.as_str()).clicked() {
                    all = Some(command);
                }
            }
        });
        if let Some(name) = picked {
            self.hold_fault(cx, &name);
        }
        if let Some(command) = all {
            self.finish(cx);
            cx.edit(command);
        }
    }

    /// The letters that blend and may still turn between the drawings.
    fn to_look(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &WeightsWords) {
        let look = self.faults.to_look();
        if look.is_empty() {
            return;
        }
        let mut picked = None;
        cx.section(ui, "look", words.to_look.as_str(), Some(look.len()), false, |ui, cx| {
            paragraph(ui, words.to_look_note.as_str(), Look::of(ui).quiet);
            ui.add_space(gap::S);
            picked = letters(ui, cx, "look", &look);
        });
        if let Some(name) = picked {
            self.hold_fault(cx, &name);
        }
    }
}

/// The first of `names` as chips; the one that is pressed.
fn letters(ui: &mut Ui, cx: &mut PlaceCx<'_>, id: &str, names: &[Arc<str>]) -> Option<Arc<str>> {
    let held = |n: &Arc<str>| Chip { name: Arc::clone(n), held: *n == cx.focus.glyph, ..Chip::default() };
    let list: Vec<Chip> = names.iter().take(CHIPS).map(held).collect();
    kit::chips(ui, id, &cx.view, cx.ink, &list, 32.0, |_| ())
}

/// The title of a part of the pane that does not fold.
fn heading(ui: &mut Ui, words: &str) {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::line(24.0))).1;
    say(ui, pos2(rect.left(), rect.top() + 9.0), Align2::LEFT_CENTER, words, bold(size::TEXT), look.text);
}
