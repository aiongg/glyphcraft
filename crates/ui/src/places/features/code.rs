//! The chosen entry: its name, its code, what is wrong with it.

use craft::ui::runtime::env::Env;
use egui::{Align2, Layout, Rect, Ui, pos2};
use serde_json::{Value, json};

use super::line::title_of;
use super::{FeaturesPlace, FeaturesWords, SIDE, fill};
use crate::app::models::font_features::{DiagnosticModel, EntryPane, FeaturesModel};
use crate::panels::font_info::code_editor::{self, Room};
use crate::places::PlaceCx;
use crate::places::kit::{self, lay_line, say};
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::shell::font_info_tabs::EntryKind;

/// The row with the name, and a row of a problem.
const HEAD: f32 = 44.0;
const PROBLEM: f32 = 22.0;
/// Most problems listed under the code; the editor marks all of them.
const PROBLEMS: usize = 4;

/// What is wrong with the code as it stands in the editor.
fn problems<'a>(model: &'a FeaturesModel, entry: &'a EntryPane) -> Vec<&'a DiagnosticModel> {
    let own: &[DiagnosticModel] = match (&entry.draft, &entry.check) {
        (Some(draft), Some((checked, found))) if draft == checked => found,
        (Some(_), _) => &[],
        (None, _) if entry.compiled => &entry.diagnostics,
        (None, _) => &[],
    };
    own.iter().chain(&model.unplaced).take(PROBLEMS).collect()
}

impl FeaturesPlace {
    pub(super) fn entry(&mut self, ui: &mut Ui, model: &FeaturesModel, room: Rect, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<FeaturesWords>();
        let look = Look::of(ui);
        let Some(entry) = &model.entry else {
            say(ui, room.center(), Align2::CENTER_CENTER, words.choose.as_str(), font(size::TITLE), look.quiet);
            return;
        };
        let inside = Rect::from_min_max(pos2(room.left() + SIDE, room.top()), pos2(room.right() - SIDE, room.bottom() - gap::M));
        let head = Rect::from_min_max(inside.min, pos2(inside.right(), inside.top() + HEAD));
        self.head(ui, model, entry, head, cx, &words);

        let list = problems(model, entry);
        let under = list.len() as f32 * PROBLEM;
        let editor =
            Rect::from_min_max(pos2(inside.left(), head.bottom()), pos2(inside.right(), (inside.bottom() - under).max(head.bottom() + 40.0)));
        let out = kit::part(ui, editor, "code", Layout::top_down(egui::Align::Min), |ui| {
            let room = Room { top: ui.cursor().min.y, height: editor.height(), under: 0.0 };
            code_editor::view(ui, entry, room)
        });
        cx.old_window().sent.extend(out.sent);
        for (i, problem) in list.iter().enumerate() {
            let y = editor.bottom() + (i as f32 + 0.5) * PROBLEM;
            // What is about no line of its own says only what is wrong.
            let line = match problem.line {
                0 => problem.message.clone(),
                at => fill(&fill(words.problem.as_str(), "line", &at.to_string()), "message", &problem.message),
            };
            lay_line(ui, pos2(inside.left(), y), &line, font(size::TEXT), if problem.error { look.bad } else { look.warn }, inside.width());
        }
    }

    /// The name of the entry, and what one can do with all of it.
    fn head(&self, ui: &mut Ui, model: &FeaturesModel, entry: &EntryPane, rect: Rect, cx: &mut PlaceCx<'_>, words: &FeaturesWords) {
        let look = Look::of(ui);
        let key = &entry.key;
        let title = if key.kind == EntryKind::Feature { title_of(model, &key.name) } else { key.name.clone() };
        let (mut remove, mut by_hand, mut update) = (false, false, false);
        let mut end = rect.right();
        kit::part(ui, rect, "entry", Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = gap::S;
            remove = kit::button(ui, words.remove.as_str(), false, true).clicked();
            if entry.automatic {
                by_hand = kit::button(ui, words.by_hand.as_str(), false, true).clicked();
                update = kit::button(ui, words.update.as_str(), false, true).clicked();
            }
            end = ui.cursor().right();
        });
        let y = rect.center().y;
        let name = say(ui, pos2(rect.left(), y), Align2::LEFT_CENTER, &title, bold(size::TITLE), look.text);
        let mut x = name.right() + gap::S;
        if title != key.name {
            x = say(ui, pos2(x, y), Align2::LEFT_CENTER, &key.name, font(size::SMALL), look.quiet).right() + gap::M;
        }
        if entry.automatic {
            lay_line(ui, pos2(x, y), words.automatic.as_str(), font(size::SMALL), look.quiet, end - x - gap::S);
        }
        if remove {
            cx.run("font.features.remove", json!({ "entries": [Value::Object(key.params())] }));
        } else if by_hand {
            cx.run("font.features.setAutomatic", key.with(&[("automatic", json!(false))]));
        } else if update {
            cx.run("font.features.updateEntry", Value::Object(key.params()));
        }
    }
}
