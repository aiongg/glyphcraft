//! The language a text is set in: the one list of languages, with those marked that the feature code has forms for.

use std::collections::HashSet;

use egui::{Rect, ScrollArea, Ui, Vec2, vec2};

use super::{EditFeaturesWords, Features, Hand};
use crate::places::edit::Canvas;
use crate::places::kit::{self, Icon};
use crate::places::shared::language_list::{Row, key_of};
use crate::places::tokens::{gap, size};
use crate::places::{PlaceCx, inset};

/// The height of a row, that of [`kit::row`], and of the field.
const ROW: f32 = 32.0;
const FIELD: f32 = 30.0;
/// What stands beside a language the font has forms for.
const FORMS: &str = "locl";

impl Features {
    /// The list of languages in the place of the features; a press chooses one and closes it.
    pub(super) fn languages(&mut self, ui: &mut Ui, hand: &Hand, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &EditFeaturesWords) {
        self.named.sync(&cx.view.doc.font.features);
        let forms: HashSet<&str> =
            self.named.list.iter().filter(|(_, tag)| !tag.is_empty()).filter_map(|(_, tag)| glyphcraft_engine::language_name(tag)).collect();
        let list = cx.language_list();
        let now = hand.language.as_deref();
        inset(ui, gap::S, |ui| {
            let field: Rect = ui.allocate_space(vec2(ui.available_width(), size::row(FIELD))).1;
            kit::find(ui, field, cx.slot.with("features find language"), words.find_language.as_str(), &mut self.find, false);
        });
        ui.add_space(gap::XS);
        // The outer option says that something was pressed, the inner one that it was a language.
        let mut picked: Option<Option<String>> = None;
        let rows = self.finder.rows(&list, &self.find, now, None);
        // The first row leaves the language to the letters.
        let first = usize::from(self.find.trim().is_empty());
        ScrollArea::vertical().id_salt("edit languages").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            inset(ui, gap::S, |ui| {
                let high = size::row(ROW);
                let clip = ui.clip_rect();
                for at in 0..rows.len() + first {
                    let top = ui.cursor().top();
                    if top > clip.bottom() || top + high < clip.top() {
                        ui.add_space(high);
                        continue;
                    }
                    let Some(at) = at.checked_sub(first) else {
                        if kit::row(ui, None, words.automatic.as_str(), "", now.is_none()).clicked() {
                            picked = Some(None);
                        }
                        continue;
                    };
                    match rows.get(at) {
                        Some(Row::Language(place)) => {
                            let Some(one) = list.all.get(*place) else {
                                ui.add_space(high);
                                continue;
                            };
                            let key = key_of(one);
                            let on = now == Some(key.as_str());
                            let icon = on.then_some(Icon::Check);
                            let end = if forms.contains(one.name.as_str()) { FORMS } else { "" };
                            if ui.push_id(place, |ui| kit::row(ui, icon, &one.name, end, on).clicked()).inner {
                                picked = Some(Some(key));
                            }
                        }
                        Some(Row::More(count)) => self.finder.more(ui, *count),
                        Some(Row::LeftOut(_)) | None => ui.add_space(high),
                    }
                }
            });
        });
        if let Some(language) = picked {
            if let Some(key) = &language {
                cx.languages.used(key);
            }
            canvas.stack.look(hand.text, |text| text.language = language);
            self.choosing = false;
            self.find.clear();
        }
    }
}
