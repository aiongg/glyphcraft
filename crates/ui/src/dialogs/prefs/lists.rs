//! Sample Texts, Word Lists and Languages, built alike: the list at the left with its buttons below it, what the shown one
//! holds at the right.

use std::borrow::Cow;

use craft::behavior::{Selection, SelectionChange, keyed};
use craft::ui::buttons::Button;
use craft::ui::contract::{Bind, CollectionEvent, Gap, Props as _, SelectMode, Show as _, ShowCollection as _, ShowContainer as _, Sizing};
use craft::ui::layout_components::{Row, Stack};
use craft::ui::list::{List, ListRow};
use craft::ui::runtime::env::Env;
use craft::ui::text::TextField;
use egui::{Layout, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use serde_json::json;

use super::model::Model;
use super::shell;
use crate::app::Msg;
use crate::dialogs::languages::{self, LanguagesWords};
use crate::dialogs::settings::SettingsWords;
use crate::dialogs::settings_rows::note;
use crate::dialogs::word_lists::{self, WordListsWords};
use crate::places::kit::{self, Way};
use crate::places::tokens::part;

/// The most the list takes of the width.
const LIST_WIDE: f32 = 220.0;
/// About the height of one row of a list, and of what stands around the rows.
const LIST_ROW: f32 = 28.0;
const AROUND: f32 = 120.0;

/// The room of the list and of its contents, and how many rows the list may show.
fn halves(ui: &mut Ui) -> (Rect, Rect, u16) {
    let room = ui.available_rect_before_wrap();
    ui.allocate_rect(room, Sense::hover());
    let way = Way::of(room);
    let wide = (room.width() * 0.42).min(LIST_WIDE);
    let list = Rect::from_min_size(room.min, vec2(wide, room.height()));
    let rest = Rect::from_min_max(pos2((list.right() + part::L).min(room.right()), room.top()), room.max);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let rows = ((room.height() - AROUND) / LIST_ROW).clamp(3.0, 16.0) as u16;
    (way.rect(list), way.rect(rest), rows)
}

/// One of the two sides, which scrolls by itself.
fn column(ui: &mut Ui, at: Rect, salt: &'static str, mut add: impl FnMut(&mut Ui)) {
    kit::part(ui, at, salt, Layout::top_down(egui::Align::Min), |ui| {
        ScrollArea::vertical().id_salt(salt).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(part::M, part::M);
            let _ = Stack::new().id_salt(salt).fill_width().gap(Gap::Stack).show(ui, |ui, _| add(ui));
        });
    });
}

pub fn sample_texts(ui: &mut Ui, model: &Model, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<SettingsWords>();
    let (list, contents, max_rows) = halves(ui);
    let shown = model.group.min(model.groups.len().saturating_sub(1));
    column(ui, list, "prefs.samples.list", |ui| {
        if model.groups.is_empty() {
            note(ui, &words.no_groups);
        } else {
            let positions: Vec<usize> = (0..model.groups.len()).collect();
            let name = |at: usize| model.groups.get(at).map_or_else(String::new, |g| g.name.clone());
            let source = keyed(&positions, |at| *at).with_text(|at| Cow::Owned(name(*at)));
            let mut picked = Selection::single(shown);
            let rows = List::<usize>::new(words.groups.clone()).max_rows(max_rows).select(SelectMode::Single).selection(Bind::bound(&mut picked));
            let out = rows.show_items(ui, &source, &mut |at, _| ListRow::new(name(*at)));
            for event in &out.events {
                if let CollectionEvent::Selection { change: SelectionChange::Set(keys), .. } = event
                    && let Some(at) = keys.last()
                    && *at != shown
                {
                    sent.push(shell("app.settings", json!({ "group": at })));
                }
            }
        }
        let _ = Row::new().show(ui, |ui, _| {
            if Button::new(words.add_group.clone()).show(ui).clicked() {
                sent.push(shell("settings.addSampleStringGroup", json!({})));
            }
            let can_remove = !model.groups.is_empty();
            if Button::new(words.remove_group.clone()).enabled(can_remove).show(ui).clicked() && can_remove {
                sent.push(shell("settings.removeSampleStringGroup", json!({ "group": shown })));
            }
        });
        if Button::new(words.defaults.clone()).show(ui).clicked() {
            sent.push(shell("settings.resetSampleStrings", json!({})));
        }
    });
    column(ui, contents, "prefs.samples.contents", |ui| {
        let Some(group) = model.groups.get(shown) else { return };
        let text = group.strings.join("\n");
        let lines = group.strings.len().clamp(8, 16);
        let field = TextField::new(words.strings.clone(), Bind::given(text)).lines(lines).id_salt(("prefs.strings", shown));
        if let Some(typed) = field.sizing(Sizing::FillWidth).show(ui).events.committed() {
            let strings: Vec<&str> = typed.lines().filter(|l| !l.is_empty()).collect();
            sent.push(shell("settings.setSampleStrings", json!({ "group": shown, "strings": strings })));
        }
    });
}

pub fn word_lists(ui: &mut Ui, model: &Model, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<WordListsWords>();
    ui.scope(word_lists::note);
    let (list, contents, max_rows) = halves(ui);
    let lists = &model.word_lists;
    column(ui, list, "prefs.words.list", |ui| {
        word_lists::lists(ui, lists, max_rows, sent);
        let _ = Row::new().show(ui, |ui, _| word_lists::add_remove(ui, lists, &words, sent));
    });
    column(ui, contents, "prefs.words.contents", |ui| {
        word_lists::bring_back(ui, lists, &words, sent);
        word_lists::contents(ui, lists, sent);
    });
}

pub fn languages(ui: &mut Ui, model: &Model, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<LanguagesWords>();
    ui.scope(languages::note);
    let (list, contents, max_rows) = halves(ui);
    let languages = &model.languages;
    let mut shown = None;
    column(ui, list, "prefs.languages.list", |ui| {
        shown = languages::finder(ui, languages, max_rows, sent);
        let _ = Row::new().show(ui, |ui, _| languages::add_remove(ui, languages, shown, &words, sent));
    });
    column(ui, contents, "prefs.languages.contents", |ui| {
        languages::bring_back(ui, languages, shown, &words, sent);
        languages::contents(ui, languages, shown, sent);
    });
}
