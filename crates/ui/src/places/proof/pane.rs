//! The right pane of Proof: the pages, the text of the one that shows, the features.

use std::sync::Arc;

use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::runtime::env::Env;
use craft::ui::runtime::focus::{self, FocusRequest};
use craft::ui::text::TextField;
use craft_ext::ui::text::ClickCaret;
use egui::{Align2, Color32, Rect, Ui, pos2, vec2};

use super::effects::{self, Sample};
use super::{Page, Proof, ProofWords, page, texts};
use crate::places::PlaceCx;
use crate::places::kit::{self, lay_line, press_on, say};
use crate::places::shared::ink::Ink;
use crate::places::shared::mine::Shelf;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, font, gap, size};

/// The rows of the field of the text, at first and at most.
const LINES: usize = 5;
const MOST_LINES: usize = 16;
/// The height of a feature's row, and the size of its letters.
const ROW: f32 = 36.0;
const LETTERS: f32 = 22.0;
/// How wide an example may be.
const EXAMPLE: f32 = 104.0;

/// The knob and track of a switch, in `rect`.
pub fn track(ui: &Ui, rect: Rect, on: bool) {
    let look = Look::of(ui);
    ui.painter().rect_filled(rect, rect.height() / 2.0, if on { look.hold } else { look.track });
    let radius = rect.height() / 2.0;
    let knob = pos2(if on { rect.right() - radius } else { rect.left() + radius }, rect.center().y);
    ui.painter().circle_filled(knob, radius - 2.0, look.paper);
}

/// The size of [`track`].
pub const TRACK: egui::Vec2 = vec2(26.0, 16.0);

/// Draws an example from `at` on, the middle of its left end, no wider than `most`; returns how wide it is.
pub fn example(ui: &Ui, view: &View, ink: &Ink, sample: &Sample, at: egui::Pos2, (letters, most): (f32, f32), colour: Color32) -> f32 {
    let look = Look::of(ui);
    let arrow = if sample.after.is_empty() { 0.0 } else { 26.0 };
    let one = letters / view.em() as f32;
    let [before, after] = sample.standing(&view.doc.order);
    let wide = effects::width(view, &before, one) + effects::width(view, &after, one);
    // Wide letters are drawn smaller, so that both sides show.
    let scale = one * ((most - arrow) / wide.max(1.0)).clamp(0.2, 1.0);
    let y = at.y + letters * 0.33;
    let painter = ui.painter().clone();
    let x = effects::draw(&painter, view, ink, &before, (at.x, y), scale, colour);
    if sample.after.is_empty() {
        return x - at.x;
    }
    say(ui, pos2(x + arrow / 2.0, at.y), Align2::CENTER_CENTER, "→", font(size::SMALL), look.quiet);
    effects::draw(&painter, view, ink, &after, (x + arrow, y), scale, colour) - at.x
}

/// How wide [`example`] draws `sample`.
fn example_width(view: &View, sample: &Sample) -> f32 {
    let one = LETTERS / view.em() as f32;
    let arrow = if sample.after.is_empty() { 0.0 } else { 26.0 };
    (effects::width(view, &sample.before, one) + effects::width(view, &sample.after, one) + arrow).min(EXAMPLE)
}

impl Proof {
    pub(super) fn pane(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<ProofWords>();
        cx.section(ui, "proofPages", words.pages.as_str(), None, false, |ui, cx| {
            for page in Page::ALL {
                if kit::row(ui, None, page.name(&words), "", page == self.page).clicked() {
                    self.turn_to(page);
                    // An empty page of one's own waits for a text.
                    if page == Page::Own && self.text(cx).is_empty() {
                        self.wish = super::WISH;
                    }
                }
            }
        });
        if self.page != Page::Letters {
            cx.section(ui, "proofText", words.text.as_str(), None, false, |ui, cx| self.text_field(ui, cx, &words));
        }
        cx.section(ui, "proofFeatures", words.features.as_str(), None, false, |ui, cx| self.switches(ui, cx, &words));
    }

    fn text_field(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ProofWords) {
        let before = self.text(cx);
        let mut text = before.clone();
        let id = page::field(cx.slot, self.page);
        let mut click = ClickCaret::begin(ui.ctx(), id, &before);
        let mut field = TextField::new(words.text_field.as_str().to_string(), Bind::bound(&mut text))
            .lines(LINES)
            .max_lines(MOST_LINES)
            .limit(texts::MAX_TEXT)
            .escape_keeps()
            .id_salt(id)
            .sizing(Sizing::FillWidth);
        if let Some(at) = click.caret() {
            field = field.caret(Bind::bound(at));
        }
        if self.wish > 0 {
            field = field.request_focus(FocusRequest::Take);
            ui.ctx().request_repaint();
        }
        let out = field.show(ui);
        click.end(ui, &out.response);
        if out.response.has_focus() || focus::has(ui.ctx(), out.response.id) {
            self.wish = 0;
        } else if text == before {
            self.kept.rest(cx);
        }
        let (font_now, key) = (Arc::clone(&cx.view.doc.font), self.page.id());
        if text != before {
            let in_font = self.kept.shelf(&font_now, key) == Shelf::Font;
            // The same text on this computer goes along.
            if !in_font || self.own.get(&self.page) == Some(&before) {
                self.own.insert(self.page, text.clone());
            }
            if in_font {
                self.kept.typed(cx, key, &text, words.text.as_str());
            }
            self.mark = None;
        }
        ui.add_space(gap::XS);
        let look = Look::of(ui);
        let rect = ui.allocate_space(vec2(ui.available_width(), 20.0)).1;
        lay_line(ui, rect.left_center(), words.text_note.as_str(), font(size::SMALL), look.quiet, rect.width());
        let mine = self.own.contains_key(&self.page);
        if mine || self.kept.shelf(&font_now, key) == Shelf::Font {
            ui.add_space(gap::XS);
            if let Some(own) = self.kept.choice(ui, cx, key, &text, mine) {
                self.own.insert(self.page, own);
            }
            ui.add_space(gap::XS);
            if kit::button(ui, words.first.as_str(), true, true).clicked() {
                self.own.remove(&self.page);
                if self.kept.shelf(&font_now, key) == Shelf::Font {
                    self.kept.keep(cx, key, None, words.first.as_str());
                }
                self.mark = None;
            }
        }
    }

    /// The features a reader switches: first those that change something on this page.
    fn switches(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ProofWords) {
        let look = Look::of(ui);
        let weight = cx.focus.weight;
        let setting = self.shapers.of(cx, weight);
        let quiet = |ui: &mut Ui, words: &str| {
            let rect = ui.allocate_space(vec2(ui.available_width(), size::line(24.0))).1;
            lay_line(ui, rect.left_center(), words, font(size::TEXT), look.quiet, rect.width());
        };
        let Some(shaper) = setting.shaper() else {
            quiet(ui, if setting.error.is_some() { words.no_features.as_str() } else { words.reading.as_str() });
            return;
        };
        let mut tags: Vec<String> = shaper.features().iter().map(|t| t.to_string()).filter(|t| effects::optional(t)).collect();
        tags.sort();
        tags.dedup();
        if tags.is_empty() {
            quiet(ui, words.no_features.as_str());
            return;
        }
        let blocks = self.blocks(cx);
        let text: Vec<&str> = blocks.iter().map(|b| b.text.as_str()).collect();
        if self.effects.step(&cx.view, &setting, &text.join(" "), &tags) || self.effects.by_rules(cx) {
            ui.ctx().request_repaint();
        }
        let ink = cx.ink;
        let view = cx.view.clone();
        let here = |tag: &String| self.effects.of(tag).is_some_and(|s| s.here) || self.features.contains_key(tag);
        let (first, rest): (Vec<String>, Vec<String>) = tags.into_iter().partition(here);
        let count = rest.len();
        let shown: Vec<String> = if self.more || first.is_empty() { first.iter().chain(&rest).cloned().collect() } else { first.clone() };
        let mut switched = None;
        for tag in &shown {
            let on = self.features.get(tag).copied().unwrap_or(effects::ON.contains(&tag.as_str()));
            let rect = ui.allocate_space(vec2(ui.available_width(), size::row(ROW))).1;
            let area = rect.expand2(vec2(gap::S, 0.0));
            let name = effects::title(&view.doc, tag);
            let response = press_on(ui, area, ui.scope_id().with(("feature", tag)), &format!("{name} {tag}"), true, on);
            if response.hovered() {
                ui.painter().rect_filled(area, look.radius, look.hover);
            }
            kit::controls::focus_ring(ui, &response, area, look);
            track(ui, Rect::from_min_size(pos2(rect.left(), rect.center().y - TRACK.y / 2.0), TRACK), on);
            let sample = self.effects.of(tag);
            let wide = sample.map_or(0.0, |s| example_width(&view, s));
            let from = rect.left() + TRACK.x + gap::S;
            lay_line(ui, pos2(from, rect.center().y), &name, font(size::TEXT), look.text, rect.right() - wide - gap::S - from);
            if let Some(sample) = sample {
                example(ui, &view, ink, sample, pos2(rect.right() - wide, rect.center().y), (LETTERS, EXAMPLE), look.ink);
            }
            if response.on_hover_text(format!("{name}  {tag}")).clicked() {
                switched = Some((tag.clone(), !on));
            }
        }
        if let Some((tag, on)) = switched {
            // What applications do by themselves needs no switch of its own.
            if on == effects::ON.contains(&tag.as_str()) {
                self.features.remove(&tag);
            } else {
                self.features.insert(tag, on);
            }
        }
        if count > 0 && !first.is_empty() {
            let label = if self.more { words.less.as_str().to_string() } else { words.more.as_str().replace("{count}", &count.to_string()) };
            ui.add_space(gap::XS);
            if kit::row(ui, None, &label, "", false).clicked() {
                self.more = !self.more;
            }
        }
    }
}
