//! 22.2.2 Settings: for the app on this computer. A choice counts as soon as it is made.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use craft::ui::contract::{Bind, ShowContainer as _};
use craft::ui::dialog::Dialog;
use craft::ui::sections::{DialogRole, FooterButton};
use egui::{Align, Align2, Event, FontId, Key, Layout, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{button, check, icon_button, list_row, search, segments, words, words_in};
use glyphcraft_kit::{Cx, FilePick, Look, Part, Value, gap, json, plain, size};
use glyphcraft_widgets::{Asked, asked, form};

const SECTIONS: [&str; 2] = ["Appearance", "Shortcuts"];
const SECTIONS_WIDE: f32 = 150.0;

const MODE: &str = "appearance.mode";
const MODES: [(&str, &str); 3] = [("As the Computer", "system"), ("Light", "light"), ("Dark", "dark")];
const LETTER_LIGHT: &str = "appearance.alwaysLightModeEditView";
const GLYPHS_LIGHT: &str = "appearance.alwaysLightModeFontView";

const SHOWN: [&str; 3] = ["All", "Changed", "Clashes"];

/// The keys that were pressed belong to another command.
#[derive(Clone)]
struct Taken {
    command: String,
    params: Value,
    shortcut: String,
    others: String,
}

#[derive(Default)]
struct Told {
    words: String,
    taken: Option<Taken>,
}

#[derive(Default)]
pub struct Settings {
    section: usize,
    values: Asked,
    list: Asked,
    find: String,
    shown: usize,
    /// The command waiting for its keys.
    recording: Option<String>,
    told: Rc<RefCell<Told>>,
}

impl Part for Settings {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let height = form::listing_room(ui, 0.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(SECTIONS_WIDE, height), Layout::top_down(Align::Min), |ui| {
                ui.set_width(SECTIONS_WIDE);
                for (at, name) in SECTIONS.iter().enumerate() {
                    let chosen = at == self.section;
                    let (rect, response) = list_row(ui, ("section", at), chosen, size::CONTROL);
                    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, chosen, *name));
                    let look = Look::of(ui);
                    words(ui, rect, name, if chosen { look.hold } else { look.text });
                    if response.clicked() {
                        self.section = at;
                        self.recording = None;
                        self.told.borrow_mut().words.clear();
                    }
                }
            });
            let (rule, _) = ui.allocate_exact_size(vec2(gap::L, height), Sense::hover());
            ui.painter().vline(rule.center().x, rule.y_range(), Look::of(ui).rule());
            ui.allocate_ui_with_layout(vec2(ui.available_width(), height), Layout::top_down(Align::Min), |ui| match self.section {
                0 => self.appearance(ui, cx),
                _ => self.shortcuts(ui, cx),
            });
        });
        self.ask_to_take_over(ui, cx);
    }
}

impl Settings {
    fn appearance(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(answer) = self.values.get(ui, cx, "settings.get", &json!({})) else { return };
        let all = answer.get("settings");
        let value = |id: &str| all.and_then(|all| all.get(id));
        let mode = value(MODE).and_then(Value::as_str).unwrap_or("system");
        let now = MODES.iter().position(|one| one.1 == mode).unwrap_or(0);
        form::row(ui, "Mode", |ui| {
            let names: Vec<&str> = MODES.iter().map(|one| one.0).collect();
            if let Some((_, mode)) = segments(ui, "Mode", now, &names, 360.0).and_then(|at| MODES.get(at)) {
                set(cx, MODE, json!(mode));
            }
        });
        for (label, id) in [("Drawing Area Always Light", LETTER_LIGHT), ("Glyphs Always Light", GLYPHS_LIGHT)] {
            form::row(ui, "", |ui| {
                let on = value(id).and_then(Value::as_bool).unwrap_or(false);
                if let Some(on) = check(ui, label, on) {
                    set(cx, id, json!(on));
                }
            });
        }
    }

    fn shortcuts(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.record(ui, cx);
        ui.horizontal(|ui| {
            search(ui, "Find command", &mut self.find, false, 200.0);
            if let Some(at) = segments(ui, "Show", self.shown, &SHOWN, 220.0) {
                self.shown = at;
            }
        });
        ui.add_space(gap::S);
        let answer = self.list.get(ui, cx, "settings.listShortcuts", &json!({ "search": self.find }));
        let told = self.told.borrow().words.clone();
        if !told.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(told).size(size::WORDS).color(Look::of(ui).warn)).wrap());
        }
        // The buttons stay at the foot: the list takes what they leave.
        let rows = answer.as_ref().and_then(|answer| answer.get("shortcuts")?.as_array()).map(|all| shown(all, self.shown));
        let lines = rows.as_deref().map(under_headings).unwrap_or_default();
        let count = lines.len();
        if rows.is_some() && count == 0 {
            let none = if self.shown == 0 { "No command found." } else { "None." };
            ui.label(egui::RichText::new(none).size(size::WORDS).color(Look::of(ui).quiet));
        }
        let (list, row) = form::listing_above(ui, size::CONTROL + gap::S + ui.spacing().item_spacing.y * 2.0, size::CONTROL, count);
        list.id_salt("shortcuts").show_rows(ui, row, count, |ui, seen| {
            for line in lines.iter().take(seen.end).skip(seen.start) {
                match *line {
                    Line::Heading(name) => heading(ui, name),
                    Line::Command(path, one) => self.row(ui, cx, path, one),
                }
            }
        });
        ui.add_space(gap::S);
        ui.horizontal(|ui| {
            if button(ui, "Reset All") {
                self.run(cx, "settings.resetShortcut", json!({}));
            }
            if button(ui, "Save Set…") {
                self.pick(cx, true, "Save Shortcuts", "settings.exportShortcuts");
            }
            if button(ui, "Load Set…") {
                self.pick(cx, false, "Load Shortcuts", "settings.importShortcuts");
            }
        });
    }

    fn row(&mut self, ui: &mut Ui, cx: &Cx<'_>, path: &str, row: &Value) {
        let look = Look::of(ui);
        let command = text(row, "command");
        let params = row.get("params").cloned().unwrap_or(Value::Null);
        let key = format!("{command} {params}");
        let fixed = row.get("fixed").and_then(Value::as_bool).unwrap_or(false);
        let recording = !fixed && self.recording.as_ref() == Some(&key);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
        let buttons = 2.0 * size::CONTROL + gap::XS;
        let keys =
            egui::Rect::from_min_max(pos2(rect.right() - buttons - gap::S - 130.0, rect.top()), pos2(rect.right() - buttons - gap::S, rect.bottom()));
        let name = egui::Rect::from_min_max(pos2(rect.left() + gap::M, rect.top()), pos2(keys.left() - gap::S, rect.bottom()));
        match path {
            "" => words(ui, name, text(row, "label"), look.text),
            path => words(ui, name, &format!("{path} › {}", text(row, "label")), look.text),
        }
        let shortcut = text(row, "display");
        let press = if fixed { Sense::hover() } else { Sense::click() };
        let response = ui.interact(keys, ui.scope_id().with(("keys", &key, fixed)), press);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, !fixed, format!("Keys of {}", text(row, "label"))));
        if recording {
            ui.painter().rect_filled(keys, size::RADIUS, look.soft);
        } else if !fixed && response.hovered() {
            ui.painter().rect_filled(keys, size::RADIUS, look.hover);
        }
        let (said, ink) = match recording {
            true => ("Press keys…", look.hold),
            false => (shortcut, if fixed { look.quiet } else { look.text }),
        };
        words_in(ui, keys, said, FontId::proportional(size::WORDS), ink, Align2::CENTER_CENTER);
        if response.clicked() {
            self.recording = (!recording).then_some(key);
            self.told.borrow_mut().words.clear();
        }
        // The buttons show on the row under the pointer alone.
        if fixed || !ui.rect_contains_pointer(rect) {
            return;
        }
        let place = egui::Rect::from_min_max(pos2(keys.right() + gap::S, rect.top()), rect.max);
        // A child that takes no room in the list: the row has its room already, with buttons or without.
        let mut buttons = ui.new_child(egui::UiBuilder::new().max_rect(place).layout(Layout::left_to_right(Align::Center)).id_salt((
            "row",
            command,
            params.to_string(),
        )));
        {
            let ui = &mut buttons;
            ui.spacing_mut().item_spacing.x = gap::XS;
            let changed = row.get("customized").and_then(Value::as_bool).unwrap_or(false);
            let mut of = json!({ "command": command });
            if !params.is_null() {
                insert(&mut of, "params", params.clone());
            }
            if !shortcut.is_empty() && icon_button(ui, "close", "Remove the shortcut", true) {
                self.run(cx, "settings.removeShortcut", of.clone());
            }
            if changed && icon_button(ui, "reset", "Reset to the start value", true) {
                self.run(cx, "settings.resetShortcut", of);
            }
        }
    }

    /// Takes the next combination for the command that waits for one. Esc keeps the old one.
    fn record(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(key) = self.recording.clone() else { return };
        if glyphcraft_kit::controls::escape(ui) {
            self.recording = None;
            return;
        }
        let pressed = ui.input_mut(|input| {
            let mut found = None;
            input.events.retain(|event| match event {
                Event::Key { key, pressed: true, modifiers, .. } if *key != Key::Escape => {
                    found.get_or_insert_with(|| chord(*key, *modifiers));
                    false
                }
                Event::Text(_) | Event::Copy | Event::Cut => false,
                _ => true,
            });
            found
        });
        let Some(shortcut) = pressed else { return };
        self.recording = None;
        let Some((command, params)) = key.split_once(' ') else { return };
        let params = serde_json::from_str(params).unwrap_or(Value::Null);
        give(cx, Rc::clone(&self.told), command.to_owned(), params, shortcut, false);
    }

    fn run(&mut self, cx: &Cx<'_>, command: &'static str, params: Value) {
        let told = Rc::clone(&self.told);
        told.borrow_mut().words.clear();
        cx.work(move |session, _, _| {
            match session.execute(command, &params) {
                Ok(reply) => {
                    if reply.get("conflicts").and_then(Value::as_array).is_some_and(|all| !all.is_empty()) && command == "settings.resetShortcut" {
                        told.borrow_mut().words = format!("Not reset: {} has these keys now.", names(&reply));
                    }
                }
                Err(e) => told.borrow_mut().words = plain(&e),
            }
            asked::settings_changed();
            None
        });
    }

    fn pick(&self, cx: &Cx<'_>, saves: bool, title: &str, command: &'static str) {
        let told = Rc::clone(&self.told);
        let pick = FilePick {
            saves,
            title: title.to_owned(),
            kinds: vec![("Shortcuts".to_owned(), vec!["json"])],
            name: saves.then(|| "shortcuts.json".to_owned()),
        };
        cx.pick(pick, move |session, path| {
            let reply = session.execute(command, &json!({ "path": path }));
            asked::settings_changed();
            told.borrow_mut().words = match reply {
                Ok(reply) => {
                    let problems = reply.get("problems").and_then(Value::as_array);
                    problems.into_iter().flatten().filter_map(Value::as_str).take(3).collect::<Vec<_>>().join("\n")
                }
                Err(e) => plain(&e),
            };
            None
        });
    }

    /// 23.7.6 Shortcut in use.
    fn ask_to_take_over(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(taken) = self.told.borrow().taken.clone() else { return };
        let buttons = vec![FooterButton::new("Cancel", DialogRole::Cancel), FooterButton::new("Take Over", DialogRole::Accept)];
        let mut open = true;
        let shown = Dialog::new("Shortcut in Use".to_owned()).opened(Bind::bound(&mut open)).buttons(buttons).show(ui, |ui, _| {
            ui.set_width(320.0);
            ui.add(egui::Label::new(format!("{} is the shortcut of {}.", spoken(&taken.shortcut), taken.others)).wrap());
        });
        if shown.picked.is_none() && shown.closed.is_none() {
            return;
        }
        self.told.borrow_mut().taken = None;
        if shown.picked == Some(1) {
            give(cx, Rc::clone(&self.told), taken.command, taken.params, taken.shortcut, true);
        }
    }
}

/// A line of the list of shortcuts.
enum Line<'a> {
    Heading(&'a str),
    /// The submenus on the way to the command, and its row.
    Command(&'a str, &'a Value),
}

/// The rows, each run of one menu under its name. A section names the menu, then the submenus: `File › Import`.
fn under_headings<'a>(rows: &[&'a Value]) -> Vec<Line<'a>> {
    let mut lines = Vec::new();
    let mut now = "";
    for &row in rows {
        let section = text(row, "section");
        let (menu, path) = section.split_once(" › ").unwrap_or((section, ""));
        if menu != now {
            now = menu;
            lines.push(Line::Heading(now));
        }
        lines.push(Line::Command(path, row));
    }
    lines
}

fn heading(ui: &mut Ui, name: &str) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, name));
    words_in(ui, rect, name, FontId::proportional(size::WORDS), Look::of(ui).quiet, Align2::LEFT_CENTER);
}

fn set(cx: &Cx<'_>, id: &'static str, value: Value) {
    cx.work(move |session, _, _| {
        let refused = session.execute("settings.set", &json!({ "id": id, "value": value })).err();
        asked::settings_changed();
        refused.map(|e| plain(&e))
    });
}

/// Gives `command` the keys. When another command has them, the person is asked first.
fn give(cx: &Cx<'_>, told: Rc<RefCell<Told>>, command: String, params: Value, shortcut: String, replace: bool) {
    cx.work(move |session, _, _| {
        let mut asked_for = json!({ "command": command, "shortcut": shortcut, "replace": replace });
        if !params.is_null() {
            insert(&mut asked_for, "params", params.clone());
        }
        let reply = session.execute("settings.setShortcut", &asked_for);
        asked::settings_changed();
        let mut told = told.borrow_mut();
        match reply {
            Err(e) => told.words = plain(&e),
            Ok(reply) if reply.get("set").and_then(Value::as_bool) == Some(false) => {
                let all = reply.get("conflicts").and_then(Value::as_array);
                let fixed = all.into_iter().flatten().any(|one| one.get("fixed").and_then(Value::as_bool) == Some(true));
                if let Some(reason) = reply.get("system").and_then(Value::as_str) {
                    told.words = format!("{} is taken by the system: {reason}", spoken(&shortcut));
                } else if fixed {
                    told.words = format!("{} is a fixed key of {}.", spoken(&shortcut), names(&reply));
                } else {
                    told.taken = Some(Taken { command, params, shortcut, others: names(&reply) });
                }
            }
            Ok(_) => {}
        }
        None
    });
}

/// The commands a reply names as having the keys.
fn names(reply: &Value) -> String {
    let all = reply.get("conflicts").and_then(Value::as_array);
    let labels = all.into_iter().flatten().filter_map(|one| one.get("label").and_then(Value::as_str));
    labels.map(|label| label.trim_end_matches('…')).collect::<Vec<_>>().join(", ")
}

/// A combination as this computer's keys are called.
fn spoken(shortcut: &str) -> String {
    if cfg!(target_os = "macos") { shortcut.to_owned() } else { shortcut.replace("Cmd+", "Ctrl+") }
}

/// A combination as the engine reads it: `Cmd` is Ctrl outside the Mac.
fn chord(key: Key, held: egui::Modifiers) -> String {
    let mut out = String::new();
    for (on, name) in [(held.command, "Cmd+"), (held.ctrl && (held.mac_cmd || !held.command), "Ctrl+"), (held.alt, "Alt+"), (held.shift, "Shift+")] {
        if on {
            out.push_str(name);
        }
    }
    out.push_str(key.name());
    out
}

/// The rows of this view: all, those the user changed, or those whose keys another command has as well.
fn shown(all: &[Value], view: usize) -> Vec<&Value> {
    let changed = |row: &Value| row.get("customized").and_then(Value::as_bool).unwrap_or(false);
    match view {
        1 => all.iter().filter(|row| changed(row)).collect(),
        2 => {
            let mut holders: HashMap<(&str, &str), Vec<&Value>> = HashMap::new();
            for row in all.iter().filter(|row| !text(row, "display").is_empty()) {
                holders.entry((text(row, "display"), text(row, "when"))).or_default().push(row);
            }
            let clashes = |row: &Value| {
                holders.get(&(text(row, "display"), text(row, "when"))).is_some_and(|same| {
                    same.iter().any(|other| text(other, "command") != text(row, "command")) && same.iter().any(|one| changed(one))
                })
            };
            all.iter().filter(|row| row.get("system").is_some_and(|v| !v.is_null()) || clashes(row)).collect()
        }
        _ => all.iter().collect(),
    }
}

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn insert(params: &mut Value, key: &str, value: Value) {
    if let Some(map) = params.as_object_mut() {
        map.insert(key.to_owned(), value);
    }
}
