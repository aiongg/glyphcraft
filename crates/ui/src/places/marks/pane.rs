//! The right pane of Places: the places of the letter with their numbers, who follows it, what the font could build
//! with it, and the letters that lack the held place.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::{Entry as Choice, Trigger};
use craft::ui::menu::Menu;
use egui::{Align, Align2, Layout, Rect, Ui, pos2, vec2};
use serde_json::json;

use super::known::{Known, Spot};
use super::paper::draw;
use super::ready::Unbuilt;
use super::{Axis, Marks, MarksWords, edit, fill};
use crate::places::kit::{self, Chip, number, press, say};
use crate::places::shared::heading;
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, font, gap, size};
use crate::places::{PlaceCx, inset};

/// Most letters a section shows.
const SHOWN: usize = 42;
/// The size of a letter in the pane.
const LETTER: f32 = 32.0;
/// The room of a letter one can build.
const CELL: egui::Vec2 = vec2(36.0, 44.0);
const FIELD: f32 = 84.0;

/// Quiet words over the width of the pane, on as many lines as they take.
pub fn note(ui: &mut Ui, text: &str) {
    let look = Look::of(ui);
    let galley = ui.painter().layout(text.to_string(), font(size::SMALL), look.quiet, ui.available_width());
    let rect = ui.allocate_space(vec2(ui.available_width(), galley.size().y + gap::S)).1;
    ui.painter().galley(rect.min, galley, look.quiet);
}

impl Marks {
    pub(super) fn pane(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let Some(weight) = cx.view.weight().cloned() else { return };
        let Some(known) = self.known(cx) else { return };
        let held = Arc::clone(&cx.focus.glyph);
        let spots = Self::spots(cx, &known, &weight);
        ui.add_space(gap::M + 2.0);
        heading::show(ui, cx);
        self.its_places(ui, cx, &known, &spots, words);
        self.unbuilt_here(ui, cx, &known, &weight, words);
        let following = known.following(&held);
        if !following.is_empty() {
            let mut picked = None;
            cx.section(ui, "marks follow", words.follow.as_str(), Some(following.len()), false, |ui, cx| {
                let list: Vec<Chip> = following.iter().take(SHOWN).map(|n| Chip { name: Arc::clone(n), ..Chip::default() }).collect();
                picked = kit::chips(ui, "marks follow", &cx.view, cx.ink, &list, LETTER, |_| ());
            });
            if let Some(name) = picked {
                self.finish(cx);
                cx.hold(&name);
            }
        }
        self.without(ui, cx, &known, words);
    }

    /// The places of the letter; under the held one its numbers and what one can do with it.
    fn its_places(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, known: &Rc<Known>, spots: &[Spot], words: &MarksWords) {
        let held = Arc::clone(&cx.focus.glyph);
        cx.section(ui, "marks places", words.its_places.as_str(), None, false, |ui, cx| {
            if spots.is_empty() {
                note(ui, words.no_places.as_str());
            }
            for spot in spots {
                let on = self.spot.as_ref() == Some(&spot.name);
                let at = if on { String::new() } else { number(spot.y) };
                if kit::row(ui, None, &words.place(&spot.name), &at, on).clicked() && !on {
                    self.finish(cx);
                    self.spot = Some(Arc::clone(&spot.name));
                    self.typing = None;
                    self.only = None;
                }
                if !on {
                    continue;
                }
                ui.add_space(gap::XS);
                match &spot.from {
                    None => self.numbers(ui, cx, known, spots, spot, words),
                    Some(part) => {
                        let part_shown = cx.view.doc.show(part);
                        note(ui, &fill(words.comes.as_str(), "letter", &part_shown));
                        if kit::button(ui, &fill(words.go_to.as_str(), "letter", &part_shown), true, true).clicked() {
                            self.finish(cx);
                            cx.hold(part);
                        }
                        ui.add_space(gap::S);
                        if kit::button(ui, words.own.as_str(), true, true).clicked() {
                            self.finish(cx);
                            let label = Self::label(words.added.as_str(), &spot.name, cx, words);
                            let weights = Rc::clone(&cx.view.doc.weights);
                            if let Some(command) = edit::own(known, &weights, &held, &spot.name, &label) {
                                cx.edit(command);
                            }
                        }
                    }
                }
                ui.add_space(gap::S);
            }
            self.add_place(ui, cx, known, words);
        });
    }

    fn numbers(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, known: &Known, spots: &[Spot], spot: &Spot, words: &MarksWords) {
        let look = Look::of(ui);
        for (axis, name, value) in [(Axis::Height, words.height.as_str(), spot.y), (Axis::Across, words.across.as_str(), spot.x)] {
            let rect = ui.allocate_space(vec2(ui.available_width(), size::CONTROL + 2.0)).1;
            say(ui, pos2(rect.left() + gap::S, rect.center().y), Align2::LEFT_CENTER, name, font(size::SMALL), look.quiet);
            let field = Rect::from_min_max(pos2(rect.right() - FIELD, rect.top() + 1.0), pos2(rect.right(), rect.bottom() - 1.0));
            let typed = kit::typed(ui, field, cx.slot.with(("marks field", axis)), name, &number(value), "", false);
            if let Some(text) = typed.entered {
                self.enter(axis, &text, spots, cx, words);
            }
        }
        ui.add_space(gap::XS);
        if kit::button(ui, words.remove.as_str(), true, true).clicked() {
            self.finish(cx);
            let label = Self::label(words.removed.as_str(), &spot.name, cx, words);
            let held = Arc::clone(&cx.focus.glyph);
            if let Some(command) = edit::remove(&known.font, &held, &spot.name, &label) {
                cx.edit(command);
            }
        }
    }

    /// The places the letter does not have, by name.
    fn add_place(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, known: &Known, words: &MarksWords) {
        let held = Arc::clone(&cx.focus.glyph);
        let places: Vec<Arc<str>> = known.places_for(&held).into_iter().filter(|n| super::for_marks(n)).collect();
        if places.is_empty() {
            return;
        }
        ui.add_space(gap::XS);
        let response = kit::button(ui, words.add.as_str(), true, true);
        let choices: Vec<Choice<String>> = places.iter().map(|n| Choice::new(n.to_string(), words.place(n))).collect();
        let picked = Menu::new(words.add.as_str().to_string()).opened_by(&response, Trigger::Click).pick(ui, &choices).picked;
        if let Some(name) = picked {
            self.finish(cx);
            let label = Self::label(words.added.as_str(), &name, cx, words);
            if let Some(command) = edit::give(known, &[held], &name, &label) {
                cx.edit(command);
                self.spot = Some(name.as_str().into());
                self.only = None;
            }
        }
    }

    /// The letters that lack the held place.
    fn without(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, known: &Rc<Known>, words: &MarksWords) {
        let Some(spot) = self.spot.clone() else { return };
        let lack = self.lacking(known, &spot);
        if lack.is_empty() {
            return;
        }
        let place = words.place(&spot);
        let head = fill(words.lack.as_str(), "place", &place);
        let mut picked = None;
        let mut all = false;
        cx.section(ui, "marks lack", &head, Some(lack.len()), false, |ui, cx| {
            note(ui, words.lack_text.as_str());
            let held = Arc::clone(&cx.focus.glyph);
            let list: Vec<Chip> = lack.iter().take(SHOWN).map(|n| Chip { name: Arc::clone(n), held: *n == held, ..Chip::default() }).collect();
            picked = kit::chips(ui, "marks lack", &cx.view, cx.ink, &list, LETTER, |_| ());
            ui.add_space(gap::S);
            all = kit::button(ui, &fill(words.give.as_str(), "count", &lack.len().to_string()), true, true).clicked();
        });
        if let Some(name) = picked {
            self.finish(cx);
            cx.hold(&name);
        } else if all {
            self.finish(cx);
            let label = fill(&fill(words.gave.as_str(), "place", &place), "count", &lack.len().to_string());
            if let Some(command) = edit::give(known, &lack, &spot, &label) {
                cx.edit(command);
            }
        }
    }

    /// The letters with marks the font could have with the held letter, in pale; all of the font at once below.
    fn unbuilt_here(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, known: &Rc<Known>, weight: &Weight, words: &MarksWords) {
        let all = self.unbuilt(known, cx);
        let held = Arc::clone(&cx.focus.glyph);
        let here: Vec<&Unbuilt> = all.iter().filter(|u| u.letter == held || u.parts.contains(&held)).collect();
        if here.is_empty() {
            return;
        }
        let mut names: Vec<&str> = Vec::new();
        cx.section(ui, "marks unbuilt", words.unbuilt.as_str(), Some(here.len()), false, |ui, cx| {
            note(ui, words.unbuilt_text.as_str());
            let wide = ui.available_width();
            let area = Rect::from_min_max(ui.cursor().min, pos2(ui.cursor().left() + wide, f32::INFINITY));
            let layout = Layout::left_to_right(Align::Min).with_main_wrap(true);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(layout).id_salt("marks unbuilt"));
            child.spacing_mut().item_spacing = vec2(2.0, 2.0);
            for one in here.iter().take(SHOWN) {
                if cell(&mut child, cx, known, weight, one) {
                    names = vec![&*one.name];
                }
            }
            let used = child.min_rect().height();
            ui.allocate_space(vec2(wide, used + gap::S));
            if here.len() > 1 && kit::button(ui, &fill(words.build_all.as_str(), "count", &here.len().to_string()), true, true).clicked() {
                names = here.iter().map(|u| &*u.name).collect();
            }
            if all.len() > here.len() {
                ui.add_space(gap::S);
                if kit::button(ui, &fill(words.build_font.as_str(), "count", &all.len().to_string()), true, true).clicked() {
                    names = all.iter().map(|u| &*u.name).collect();
                }
            }
        });
        if !names.is_empty() {
            self.build(&names, cx);
        }
    }
}

/// A letter the font could have, put together from its parts. Returns whether it was pressed.
fn cell(ui: &mut Ui, cx: &PlaceCx<'_>, known: &Known, weight: &Weight, one: &Unbuilt) -> bool {
    let look = Look::of(ui);
    let rect = ui.allocate_space(CELL).1;
    let sign = char::from_u32(one.code).map(String::from).unwrap_or_default();
    let title = format!("{sign} {}", one.name);
    let response = press(ui, rect, ui.scope_id().with(("unbuilt", one.code)), &title, true);
    if response.hovered() {
        ui.painter().rect_filled(rect, look.radius_chip, look.hover);
    }
    if let Some(puts) = known.compose(weight, &one.parts) {
        let scale = LETTER / (cx.view.em() as f32 * 1.14);
        let wide = one.parts.first().map_or(0.0, |n| cx.view.get(n).width) as f32 * scale;
        let colour = if response.hovered() { look.hold } else { look.between };
        draw(ui, cx, &puts, pos2(rect.center().x - wide / 2.0, rect.top() + CELL.y * 0.68), scale, colour);
    }
    response.on_hover_text(title).clicked()
}
