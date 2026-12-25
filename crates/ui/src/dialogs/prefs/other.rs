//! Device Preview and Extensions, in rows like the other sections.

use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::runtime::env::Env;
use craft::ui::text::TextField;
use egui::{Layout, Rect, Ui, pos2, vec2};
use glyphcraft_engine::cmd::sharing::ENABLE_SETTING;
use glyphcraft_engine::extension_index::{IndexSource, MAX_INDEXES, parse_sources};
use serde_json::json;

use super::model::Model;
use super::page::button_at;
use super::words::PrefsWords;
use super::{Local, rows, shell};
use crate::app::notices::counted;
use crate::app::tongue::Tongue;
use crate::app::{Msg, plain_text};
use crate::dialogs::extension_indexes::{IndexesWords, MAX_NEW_INDEX_CHARS, write_sources};
use crate::dialogs::settings::SettingsWords;
use crate::dialogs::settings_rows::set;
use crate::places::kit::panel::{self, Button};
use crate::places::kit::{self, Icon, Way};
use crate::places::tokens::{Look, font, part};
use crate::shell::extension_manager::{IndexState, LOG_SETTING};

/// A row with a name and a switch.
fn switch_row(ui: &mut Ui, salt: &'static str, name: &str, on: bool) -> bool {
    let cells = rows::cells(ui, rows::ROW);
    rows::label(ui, cells.label, name, None);
    let id = ui.scope_id().with(salt);
    rows::switch(ui, cells.control, id, name, on)
}

/// Two buttons beside each other at the start of `at`: the first one, then the main one.
fn two_buttons(ui: &mut Ui, at: Rect, first: &str, second: &str) -> (bool, bool) {
    let way = Way::of(at);
    let at = way.rect(at);
    let (first, second) = (Button::new(first), Button::new(second).main());
    let wide = first.width(ui);
    let left = Rect::from_min_size(at.min, vec2(wide, at.height()));
    let right = Rect::from_min_size(pos2(left.right() + part::M, at.top()), vec2(second.width(ui), at.height()));
    (first.show(ui, way.rect(left)).clicked(), second.show(ui, way.rect(right)).clicked())
}

pub fn devices(ui: &mut Ui, model: &Model, w: &PrefsWords, sent: &mut Vec<Msg>) {
    let (sharing, t) = (&model.sharing, Tongue::of(ui));
    let words = Env::of(ui).words::<SettingsWords>();
    rows::heading(ui, w.browser.as_str());
    if switch_row(ui, "prefs.sharing", w.show_devices.as_str(), sharing.enabled) {
        sent.push(set(ENABLE_SETTING, json!(!sharing.enabled)));
    }
    rows::note(ui, w.same_network.as_str());
    if sharing.enabled {
        let cells = rows::cells(ui, rows::ROW);
        rows::label(ui, cells.label, w.address.as_str(), None);
        match &sharing.address {
            Some(address) => {
                let way = Way::of(cells.control);
                let at = way.rect(cells.control);
                let side = rows::SLOT;
                let copy = Rect::from_min_size(pos2(at.right() - side, at.center().y - side / 2.0), vec2(side, side));
                let wide = (at.width() - side - part::M).max(1.0);
                let look = Look::of(ui);
                let start = if way.turns() { cells.control.right() - wide } else { cells.control.left() };
                kit::lay_line(ui, pos2(start, at.center().y), address, font(part::TEXT), look.text, wide);
                if panel::IconButton::new(Icon::Copy, w.copy_address.as_str()).show(ui, way.rect(copy)).clicked() {
                    ui.ctx().copy_text(address.clone());
                }
            }
            None => rows::note(ui, words.not_served.as_str()),
        }
    }
    if let Some(problem) = &sharing.problem {
        rows::note(ui, &plain_text::refusal(&t, problem, None));
    }
    if sharing.enabled && !sharing.pending.is_empty() {
        rows::heading(ui, w.waiting.as_str());
        for device in &sharing.pending {
            let cells = rows::cells(ui, rows::ROW);
            rows::label(ui, cells.label, device, None);
            let (refused, allowed) =
                panel::salted(ui, ("prefs.device", device), |ui| two_buttons(ui, cells.control, words.refuse.as_str(), w.allow.as_str()));
            if refused || allowed {
                sent.push(Msg::run("sharing.answerDevice", json!({ "device": device, "trust": allowed })));
            }
        }
    }
    if !sharing.trusted.is_empty() {
        rows::heading(ui, w.allowed.as_str());
        for device in &sharing.trusted {
            let cells = rows::cells(ui, rows::ROW);
            rows::label(ui, cells.label, device, None);
            let way = Way::of(cells.control);
            let at = way.rect(cells.control);
            let side = rows::SLOT;
            let trash = Rect::from_min_size(pos2(at.right() - side, at.center().y - side / 2.0), vec2(side, side));
            let remove = panel::IconButton::new(Icon::Trash, w.remove_device.as_str());
            if panel::salted(ui, ("prefs.trusted", device), |ui| remove.show(ui, way.rect(trash)).clicked()) {
                sent.push(Msg::run("settings.resetTrustedDevices", json!({ "device": device })));
            }
        }
        let cells = rows::cells(ui, rows::ROW);
        if button_at(ui, cells.control, w.remove_devices.as_str(), false) {
            sent.push(Msg::run("settings.resetTrustedDevices", json!({})));
        }
    }
}

pub fn extensions(ui: &mut Ui, model: &Model, local: &mut Local, w: &PrefsWords, sent: &mut Vec<Msg>) {
    let (indexes, t) = (&model.indexes, Tongue::of(ui));
    let words = Env::of(ui).words::<IndexesWords>();
    rows::heading(ui, w.on_computer.as_str());
    let cells = rows::cells(ui, rows::ROW);
    rows::label(ui, cells.label, w.installed.as_str(), None);
    if button_at(ui, cells.control, w.manager.as_str(), false) {
        sent.push(shell("window.pluginManager", json!({})));
    }
    for (name, folder) in [(w.scripts_folder.as_str(), &indexes.macros_folder), (w.modules_folder.as_str(), &indexes.modules_folder)] {
        let cells = rows::cells(ui, rows::ROW);
        // The "i" says where the folder is.
        rows::label(ui, cells.label, name, folder.as_deref());
        let id = kit::key(ui, name);
        let pressed = panel::salted(ui, ("prefs.folder", id), |ui| button_at(ui, cells.control, w.show_folder.as_str(), folder.is_none()));
        if pressed && let Some(path) = folder {
            sent.push(shell("file.showInFinder", json!({ "path": path })));
        }
    }
    if switch_row(ui, "prefs.log", w.log_terminal.as_str(), indexes.log_to_stderr) {
        sent.push(set(LOG_SETTING, json!(!indexes.log_to_stderr)));
    }

    rows::heading(ui, w.sources.as_str());
    if indexes.rows.is_empty() {
        rows::note(ui, w.no_sources.as_str());
    }
    let look = Look::of(ui);
    for (nth, row) in indexes.rows.iter().enumerate() {
        let line = ui.allocate_space(vec2(ui.available_width(), rows::ROW)).1;
        let way = Way::of(line);
        let side = rows::SLOT;
        let [switch_wide, _] = part::SWITCH;
        let trash = Rect::from_min_size(pos2(line.right() - side, line.center().y - side / 2.0), vec2(side, side));
        let auto = Rect::from_min_size(pos2(trash.left() - part::L - switch_wide, line.top()), vec2(switch_wide, line.height()));
        let state = match &row.state {
            IndexState::Unread => words.unread.as_str().to_string(),
            IndexState::Downloading => words.downloading.as_str().to_string(),
            IndexState::Entries(n) => counted(&t, &words.entries, usize::try_from(*n).unwrap_or(usize::MAX)),
            IndexState::Error(e) => plain_text::refusal(&t, e, None),
        };
        let room = (auto.left() - part::L - line.left()).max(1.0);
        let state_room = (room * 0.4).min(160.0);
        let text = |ui: &Ui, left: f32, words: &str, colour, wide: f32| {
            let start = if way.turns() { way.x(left) - wide } else { left };
            kit::lay_line(ui, pos2(start, line.center().y), words, font(part::TEXT), colour, wide);
        };
        text(ui, line.left(), &row.shown, look.text, (room - state_room - part::M).max(1.0));
        text(ui, line.left() + room - state_room, &state, look.quiet, state_room);
        let id = ui.scope_id().with(("prefs.source", nth));
        let name = format!("{}: {}", words.automatic.as_str(), row.shown);
        if rows::switch(ui, way.rect(auto), id, &name, row.automatic) {
            let mut list = indexes.sources.clone();
            if let Some(source) = list.get_mut(nth) {
                source.automatic_updates = !row.automatic;
            }
            write_sources(&list, sent);
        }
        ui.interact(way.rect(auto), id.with("tip"), egui::Sense::hover()).on_hover_text(words.automatic_tip.as_str());
        let name = format!("{}: {}", w.remove_source.as_str(), row.shown);
        let pressed = panel::salted(ui, ("prefs.source.remove", nth), |ui| panel::IconButton::new(Icon::Trash, &name).show(ui, way.rect(trash)));
        if pressed.clicked() {
            let list: Vec<IndexSource> = indexes.sources.iter().enumerate().filter(|(i, _)| *i != nth).map(|(_, s)| s.clone()).collect();
            write_sources(&list, sent);
        }
    }

    // The field for a new source, with its button.
    let room = indexes.sources.len() < MAX_INDEXES;
    let line = ui.allocate_space(vec2(ui.available_width(), rows::ROW + part::M)).1;
    let way = Way::of(line);
    let add = Button::new(w.add_source.as_str()).off(!room || local.new_index.trim().is_empty());
    let wide = add.width(ui);
    let button = Rect::from_min_size(pos2(line.right() - wide, line.center().y - part::field() / 2.0), vec2(wide, part::field()));
    let field = Rect::from_min_max(pos2(line.left(), line.top() + part::S), pos2((button.left() - part::M).max(line.left()), line.bottom()));
    let entered = kit::part(ui, way.rect(field), "prefs.source.new", Layout::top_down(egui::Align::Min), |ui| {
        let field = TextField::new(w.source_field.clone(), Bind::bound(&mut local.new_index)).placeholder(w.source_field.clone());
        field.limit(MAX_NEW_INDEX_CHARS).submits().sizing(Sizing::FillWidth).show(ui).submitted
    });
    let pressed = add.show(ui, way.rect(button)).clicked();
    if (pressed || entered) && room && !local.new_index.trim().is_empty() {
        let mut list = indexes.sources.clone();
        list.extend(parse_sources(&local.new_index));
        list.truncate(MAX_INDEXES);
        local.new_index.clear();
        write_sources(&list, sent);
    }
    let line = ui.allocate_space(vec2(ui.available_width(), rows::ROW)).1;
    if button_at(ui, Rect::from_center_size(line.center(), vec2(line.width(), part::field())), w.read_sources.as_str(), false) {
        sent.push(Msg::run("pluginManager.reloadIndexes", json!({})));
    }
    if !room {
        rows::note(ui, words.full.as_str());
    }
    if let Some(problem) = &indexes.problem {
        let look = Look::of(ui);
        let why = plain_text::refusal(&t, problem, None);
        let laid = kit::lay_lines(ui.painter(), &why, font(part::TEXT), look.text, ui.available_width());
        let row = ui.allocate_space(vec2(ui.available_width(), laid.size().y)).1;
        let at = Way::of(row).rect(Rect::from_min_size(row.min, laid.size()));
        ui.painter().galley(at.min, laid, look.text);
    }
}
