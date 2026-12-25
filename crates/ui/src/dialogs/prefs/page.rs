//! The body of the shown section, and the rows and sections a search finds.

use craft::i18n::WordSet as _;
use craft::theme::variant::Tone;
use craft::theme_store::AppearanceAction;
use craft::ui::contract::{Gap, Props as _, Show as _, ShowContainer as _};
use craft::ui::layout_components::Stack;
use craft::ui::notices::{Notice, NoticeAction, NoticeLayout};
use craft::ui::runtime::env::Env;
use egui::{Layout, Rect, Ui, pos2, vec2};
use serde_json::json;

use super::model::Model;
use super::table::{Item, Page};
use super::words::PrefsWords;
use super::{Asked, Local, canvas, lists, other, pick, rows, shell, theme};
use crate::app::Msg;
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::dialogs::settings_look::LookWords;
use crate::dialogs::settings_shortcuts::ShortcutSettingsWords;
use crate::dialogs::settings_text;
use crate::places::kit::panel::{Button, Row, RowTurn};
use crate::places::kit::{self, Way};
use crate::places::tokens::{Look, font, part};

pub fn show(ui: &mut Ui, model: &Model, local: &mut Local, w: &PrefsWords, sent: &mut Vec<Msg>, asked: &mut Vec<Asked>) {
    if !local.find.trim().is_empty() {
        found(ui, model, local, w, sent, asked);
        return;
    }
    match model.page {
        Page::Keys => keys(ui, model, local, w, sent),
        Page::SampleTexts => lists::sample_texts(ui, model, sent),
        Page::WordLists => lists::word_lists(ui, model, sent),
        Page::Languages => lists::languages(ui, model, sent),
        Page::Devices => other::devices(ui, model, w, sent),
        #[cfg(not(target_arch = "wasm32"))]
        Page::Agents => super::agents::show(ui, model, w, sent, asked),
        #[cfg(target_arch = "wasm32")]
        Page::Agents => {}
        Page::Extensions => other::extensions(ui, model, local, w, sent),
        page => {
            if page == Page::Theme {
                theme_notices(ui, model, asked);
            }
            let items: Vec<Item> = Item::ALL.into_iter().filter(|item| item.page() == page).collect();
            grouped(ui, model, local, w, &items, sent, asked);
        }
    }
}

/// craft's own controls, stacked as its windows stack them.
fn family(ui: &mut Ui, salt: &'static str, mut add: impl FnMut(&mut Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(part::M, part::M);
        let _ = Stack::new().id_salt(salt).fill_width().gap(Gap::Stack).show(ui, |ui, _| add(ui));
    });
}

/// The rows `items`, under the headings of their groups.
fn grouped(ui: &mut Ui, model: &Model, local: &mut Local, w: &PrefsWords, items: &[Item], sent: &mut Vec<Msg>, asked: &mut Vec<Asked>) {
    let mut group = "";
    for item in items.iter().copied().filter(|item| item.shows(&model.state)) {
        if item.group(w) != group {
            group = item.group(w);
            rows::heading(ui, group);
        }
        item_row(ui, item, model, local, w, sent, asked);
    }
}

/// One row, with the line that goes under it.
fn item_row(ui: &mut Ui, item: Item, model: &Model, local: &mut Local, w: &PrefsWords, sent: &mut Vec<Msg>, asked: &mut Vec<Asked>) {
    match item {
        Item::Crash => {
            let cells = rows::cells(ui, rows::ROW);
            rows::label(ui, cells.label, item.title(w), None);
            let look = Look::of(ui);
            let at = cells.control;
            kit::lay_line(ui, at.left_center(), w.crash_value.as_str(), font(part::TEXT), look.text, at.width());
        }
        Item::AllSettings => {
            let cells = rows::cells(ui, rows::ROW);
            rows::label(ui, cells.label, item.title(w), None);
            // The text window acts on the open font.
            if button_at(ui, cells.control, w.edit_as_text.as_str(), !model.has_font) && model.has_font {
                sent.push(shell("dialog.open", json!({ "dialog": settings_text::ID })));
            }
        }
        Item::ImportTheme => {
            let cells = rows::cells(ui, rows::ROW);
            rows::label(ui, cells.label, item.title(w), None);
            if button_at(ui, cells.control, w.import_theme.as_str(), false) {
                asked.push(Asked::Library(AppearanceAction::Import));
            }
        }
        Item::LightTheme | Item::DarkTheme => theme::show(ui, &local.tiles, item, &model.state, w, sent, asked),
        Item::Colors => canvas::colors(ui, model, w, sent),
        _ => rows::row(ui, item, &model.state, w, &mut local.drag, sent, asked),
    }
    match item {
        Item::Versions => rows::note(ui, w.versions_note.as_str()),
        Item::AppliesTo if model.stays_here => rows::note(ui, w.stays_here.as_str()),
        _ => {}
    }
}

/// A button with words at the side of `at` where one begins to read.
pub fn button_at(ui: &mut Ui, at: Rect, words: &str, off: bool) -> bool {
    let button = Button::new(words).off(off);
    let wide = button.width(ui).min(at.width());
    let left = if Way::of(at).turns() { at.right() - wide } else { at.left() };
    button.show(ui, Rect::from_min_size(pos2(left, at.top()), vec2(wide, at.height()))).clicked()
}

/// What another app did to the theme, or why ours could not be kept.
fn theme_notices(ui: &mut Ui, model: &Model, asked: &mut Vec<Asked>) {
    if !model.conflict && model.failure.is_none() {
        return;
    }
    let (words, t) = (Env::of(ui).words::<LookWords>(), Tongue::of(ui));
    family(ui, "prefs.notices", |ui| {
        if model.conflict {
            let notice = Notice::new(Tone::Warn, words.conflict.clone()).layout(NoticeLayout::Inline);
            let notice = notice.action(NoticeAction::new(words.apply_mine.clone())).action(NoticeAction::new(words.dismiss.clone()));
            asked.extend(notice.show(ui).action.map(|at| if at == 0 { Asked::ApplyMine } else { Asked::Dismiss }));
        }
        if let Some(why) = &model.failure {
            let notice = Notice::new(Tone::Bad, words.not_kept.fill(&[("why", &plain_text::reason(&t, why, None))])).layout(NoticeLayout::Inline);
            let notice = notice.action(NoticeAction::new(words.retry.clone())).action(NoticeAction::new(words.dismiss.clone()));
            asked.extend(notice.show(ui).action.map(|at| if at == 0 { Asked::Retry } else { Asked::Dismiss }));
        }
    });
}

/// The Keyboard Shortcuts page, with Import and Export below it.
fn keys(ui: &mut Ui, model: &Model, local: &mut Local, w: &PrefsWords, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<ShortcutSettingsWords>();
    let room = ui.available_rect_before_wrap();
    ui.allocate_rect(room, egui::Sense::hover());
    let bar = part::field() + 2.0 * part::S;
    let below = Rect::from_min_max(pos2(room.left(), (room.bottom() - bar).max(room.top())), room.max);
    // The command a reset just took a shortcut from is named under the table.
    let note = if model.lost_shortcut.is_empty() { 0.0 } else { part::field() };
    let above = Rect::from_min_max(room.min, pos2(room.right(), (below.top() - note).max(room.top())));
    if !model.lost_shortcut.is_empty() {
        let t = Tongue::of(ui);
        let said = match model.lost_shortcut.as_slice() {
            [command] => w.lost_shortcut.fill(&[("command", &t.name(command))]),
            commands => {
                let names: Vec<String> = commands.iter().map(|command| t.name(command).into_owned()).collect();
                w.lost_shortcuts.fill(&[("commands", &names.join(", "))])
            }
        };
        let line = Rect::from_min_max(pos2(room.left(), above.bottom()), pos2(room.right(), below.top()));
        let look = Look::of(ui);
        kit::lay_line(ui, line.left_center(), &said, font(part::TEXT), look.text, line.width());
    }
    kit::part(ui, above, "prefs.keys", Layout::top_down(egui::Align::Min), |ui| {
        ui.spacing_mut().item_spacing = vec2(part::S, part::S);
        sent.extend(local.shortcuts.show(ui, model.places));
    });
    let way = Way::of(below);
    let line = Rect::from_center_size(below.center(), vec2(below.width(), part::field()));
    let mut left = line.left();
    for (name, command) in [(words.import.as_str(), "settings.importShortcuts"), (words.export.as_str(), "settings.exportShortcuts")] {
        let button = Button::new(name);
        let wide = button.width(ui);
        let at = Rect::from_min_size(pos2(left, line.top()), vec2(wide, line.height()));
        if button.show(ui, way.rect(at)).clicked() {
            sent.push(Msg::run(command, json!({})));
        }
        left += wide + part::M;
    }
}

/// Whether every word of `find`, which is in lower case, stands in one of `places`.
fn holds(find: &str, places: &[&str]) -> bool {
    let all = places.join(" ").to_lowercase();
    find.split_whitespace().all(|word| all.contains(word))
}

/// The rows a search finds, each section under its name; a section that holds a list is found as a whole.
fn found(ui: &mut Ui, model: &Model, local: &mut Local, w: &PrefsWords, sent: &mut Vec<Msg>, asked: &mut Vec<Asked>) {
    let english = PrefsWords::english();
    let find = local.find.to_lowercase();
    let mut any = false;
    for page in Page::listed() {
        let matches = |item: &Item| {
            let item = *item;
            let section = [page.title(w), page.title(&english)].join(" ");
            let places = [item.title(w), item.group(w), item.keywords(), item.title(&english), item.group(&english), section.as_str()];
            item.page() == page && item.shows(&model.state) && holds(&find, &places)
        };
        let items: Vec<Item> = Item::ALL.into_iter().filter(matches).collect();
        let as_a_whole = !page.keywords().is_empty() && holds(&find, &[page.title(w), page.title(&english), page.keywords()]);
        if items.is_empty() && !as_a_whole {
            continue;
        }
        any = true;
        if items.is_empty() {
            let row = Row::new(("prefs.found", page), page.title(w)).plain().show(ui);
            if matches!(row.1, Some(RowTurn::Press(_) | RowTurn::Open)) {
                local.find.clear();
                sent.push(pick(page));
                return;
            }
        } else {
            rows::found_heading(ui, page.title(w));
            grouped(ui, model, local, w, &items, sent, asked);
        }
    }
    if !any {
        rows::note(ui, w.nothing.as_str());
    }
}
