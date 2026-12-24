//! What differs beside the letters and their kerning: names, heights, weights, styles and the code of the features.

use egui::{Align, Align2, Layout, Rect, Ui, pos2, vec2};
use serde_json::json;

use super::found::About;
use super::{Compare, CompareWords};
use crate::places::PlaceCx;
use crate::places::kit::{self, say};
use crate::places::tokens::{Look, bold, font, gap, size};

/// A row, and the title of a group.
const ROW: f32 = 28.0;
const TITLE: f32 = 40.0;

impl About {
    fn title(self, words: &CompareWords) -> &str {
        match self {
            About::Name => words.names.as_str(),
            About::Height => words.heights.as_str(),
            About::Weight => words.weights.as_str(),
            About::Style => words.styles.as_str(),
            About::Feature => words.features.as_str(),
            About::Class => words.classes.as_str(),
            About::Code => words.code.as_str(),
        }
    }
}

impl Compare {
    pub(super) fn more_page(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, room: Rect, words: &CompareWords) {
        let look = Look::of(ui);
        let (then_name, now_name) = self.sides(words);
        let Some(answer) = &self.answer else { return };
        let facts = &answer.found.facts;
        if facts.is_empty() {
            say(ui, room.center(), Align2::CENTER_CENTER, words.same_more.as_str(), font(size::TITLE), look.quiet);
            return;
        }
        let has = |abouts: &[About]| facts.iter().any(|f| abouts.contains(&f.about));
        let (names, rules) = (has(&[About::Name, About::Height, About::Style]), has(&[About::Feature, About::Class, About::Code]));
        let (mut release, mut features) = (false, false);
        kit::part(ui, room, "compare.more", Layout::top_down(Align::Min), |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                let mut about = None;
                for fact in facts {
                    if about.replace(fact.about) != Some(fact.about) {
                        let rect = ui.allocate_space(vec2(ui.available_width(), TITLE)).1;
                        if ui.is_rect_visible(rect) {
                            let y = rect.bottom() - 14.0;
                            say(ui, pos2(rect.left() + gap::XL, y), Align2::LEFT_CENTER, fact.about.title(words), bold(size::TEXT), look.text);
                            let third = (rect.width() - 2.0 * gap::XL) / 3.0;
                            for (i, name) in [(1.0, then_name), (2.0, now_name)] {
                                let at = pos2(rect.left() + gap::XL + i * third, y);
                                say(ui, at, Align2::LEFT_CENTER, name, font(size::SMALL), look.quiet);
                            }
                        }
                    }
                    let rect = ui.allocate_space(vec2(ui.available_width(), size::row(ROW))).1;
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    let left = rect.left() + gap::XL;
                    let third = (rect.width() - 2.0 * gap::XL) / 3.0;
                    let y = rect.center().y;
                    ui.painter().hline(left..=rect.right() - gap::XL, rect.top(), look.rule());
                    kit::lay_line(ui, pos2(left, y), &fact.what, font(size::TEXT), look.text, third - gap::M);
                    for (i, value) in [(1.0, &fact.then), (2.0, &fact.now)] {
                        let text = value.as_deref().unwrap_or("–");
                        let colour = if value.is_some() { look.text } else { look.quiet };
                        kit::lay_line(ui, pos2(left + i * third, y), text, font(size::TEXT), colour, third - gap::M);
                    }
                }
                ui.add_space(gap::XL);
                let rect = ui.allocate_space(vec2(ui.available_width(), size::control() + 2.0)).1;
                let inside = Rect::from_min_max(pos2(rect.left() + gap::XL, rect.top()), rect.max);
                kit::part(ui, inside, "compare.lead", Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = gap::S;
                    release = names && kit::button(ui, words.in_release.as_str(), false, true).clicked();
                    features = rules && kit::button(ui, words.in_features.as_str(), false, true).clicked();
                });
                ui.add_space(gap::XL);
            });
        });
        if release {
            cx.go(crate::places::release::DEF.id, json!({ "page": "names" }));
        }
        if features {
            cx.go(crate::places::features::DEF.id, json!({}));
        }
    }
}
