//! 22.2.2 Settings: for the app on this computer. A choice counts as soon as it is made.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use craft::behavior::GesturePhase;
use craft::color_ui::ui::{ColorPopover, PickedColor};
use craft::theme::Srgba;
use craft::ui::contract::Bind;
use egui::{Align, Align2, Color32, Event, FontId, Key, Layout, ScrollArea, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{button, button_if, check, icon_button, list_row, search, words, words_in};
use glyphcraft_kit::dialog::{Button, Dialog, Given, QUESTION};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::menu::{menu_row, menu_words};
use glyphcraft_kit::{Cx, FilePick, Look, Part, Value, accent, gap, json, key_sets, plain, size};
use glyphcraft_widgets::blocks::moved_keys;
use glyphcraft_widgets::blocks::segments;
use glyphcraft_widgets::color_pick::{hex, paint_swatch, parse};
use glyphcraft_widgets::page_tabs::page_tabs;
use glyphcraft_widgets::{Asked, asked, form};

use crate::sample_texts::SampleTexts;

const SECTIONS: [&str; 3] = ["Appearance", "Shortcuts", "Sample Texts"];
/// Another part asks for a page by putting its name under this key of egui's memory before it opens the window.
const PAGE: &str = "22.2.2.page";

const MODE: &str = "appearance.mode";
const MODES: [(&str, &str); 3] = [("As the Computer", "system"), ("Light", "light"), ("Dark", "dark")];
const ACCENT: &str = "appearance.accent";
const LETTER_LIGHT: &str = "appearance.alwaysLightModeEditView";
const GLYPHS_LIGHT: &str = "appearance.alwaysLightModeFontView";
const TEXT_SIZE: (&str, [(&str, &str); 3]) = ("appearance.textSize", [("Normal", "normal"), ("Large", "large"), ("Larger", "larger")]);
const HANDLE_SIZE: (&str, [(&str, &str); 3]) = ("appearance.handleSize", [("Small", "small"), ("Regular", "regular"), ("Large", "large")]);
const CONTRAST: &str = "appearance.highContrast";
const MOTION: &str = "appearance.lessMotion";
const COLOR: &str = "appearance.color.";
/// The width of a column of swatches.
const SWATCHES: f32 = 64.0;
/// The width of the question about keys that are in use.
const IN_USE: f32 = 440.0;

const SHOWN: [&str; 3] = ["All", "Changed", "Clashes"];

/// The keys that were pressed belong to another command.
#[derive(Clone)]
struct Taken {
    command: String,
    params: Value,
    shortcut: String,
    others: String,
    /// The name of the command that gets them.
    name: String,
}

#[derive(Default)]
struct Told {
    words: String,
    taken: Option<Taken>,
    /// The set that waits for a yes, because it replaces keys of the person's own.
    starting: Option<KeySet>,
}

/// The keys a person can start from (12.2.1).
#[derive(Clone, Copy)]
enum KeySet {
    Default,
    DesignCraft,
}

impl KeySet {
    fn name(self) -> &'static str {
        match self {
            KeySet::Default => "Default",
            KeySet::DesignCraft => "DesignCraft",
        }
    }

    /// Puts the set in place of all keys; what went wrong, in words.
    fn put(self, session: &mut Session) -> String {
        let reply = match self {
            KeySet::Default => session.execute("settings.resetShortcut", &json!({})),
            KeySet::DesignCraft => session.execute("settings.importShortcuts", &json!({ "shortcuts": key_sets::designcraft(), "keepParams": true })),
        };
        asked::settings_changed();
        reply.err().map(|e| plain(&e)).unwrap_or_default()
    }
}

#[derive(Default)]
pub struct Settings {
    section: usize,
    samples: SampleTexts,
    values: Asked,
    list: Asked,
    find: String,
    shown: usize,
    /// The color setting whose picker is open, and the color a drag in it is at.
    picking: Option<String>,
    dragged: Option<PickedColor>,
    /// The command waiting for its keys.
    recording: Option<String>,
    /// The name of that command.
    recorded: String,
    told: Rc<RefCell<Told>>,
}

impl Part for Settings {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if let Some(page) = ui.data_mut(|data| data.remove_temp::<String>(egui::Id::unique(PAGE)))
            && let Some(at) = SECTIONS.iter().position(|name| *name == page)
        {
            self.section = at;
        }
        if let Some(at) = page_tabs(ui, &SECTIONS, self.section) {
            self.section = at;
            self.recording = None;
            self.picking = None;
            self.told.borrow_mut().words.clear();
        }
        ui.add_space(gap::S);
        let room = vec2(ui.available_width(), form::listing_room(ui, 0.0));
        ui.allocate_ui_with_layout(room, Layout::top_down(Align::Min), |ui| match self.section {
            0 => self.appearance(ui, cx),
            1 => self.shortcuts(ui, cx),
            _ => self.samples.show(ui, cx),
        });
        self.ask_to_take_over(ui, cx);
        self.ask_to_start(ui, cx);
    }
}

impl Settings {
    fn appearance(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(answer) = self.values.get(ui, cx, "settings.schema", &json!({})) else { return };
        let all: Vec<&Value> = answer.get("settings").and_then(Value::as_array).into_iter().flatten().collect();
        let value = |id: &str| all.iter().find(|one| text(one, "id") == id).and_then(|one| one.get("value"));
        ScrollArea::vertical().id_salt("appearance").auto_shrink(false).show(ui, |ui| {
            choice(ui, cx, "Mode", MODE, &MODES, value(MODE), 360.0);
            for (label, id) in [("Drawing Area Always Light", LETTER_LIGHT), ("Glyphs Always Light", GLYPHS_LIGHT)] {
                switch(ui, cx, label, id, value(id));
            }
            self.accent(ui, cx, value(ACCENT));
            choice(ui, cx, "Text Size", TEXT_SIZE.0, &TEXT_SIZE.1, value(TEXT_SIZE.0), 270.0);
            choice(ui, cx, "Handle Size", HANDLE_SIZE.0, &HANDLE_SIZE.1, value(HANDLE_SIZE.0), 270.0);
            switch(ui, cx, "High Contrast", CONTRAST, value(CONTRAST));
            switch(ui, cx, "Less Motion", MOTION, value(MOTION));
            ui.add_space(gap::M);
            self.colors(ui, cx, &all);
        });
    }

    /// 12.2.11: one of the ready colors, or a color of one's own, which the swatch beside them changes.
    fn accent(&mut self, ui: &mut Ui, cx: &Cx<'_>, value: Option<&Value>) {
        let value = value.and_then(Value::as_str).unwrap_or_default();
        let [r, g, b, _] = parse(value);
        let ready = accent::READY.iter().position(|(_, color)| *color == Color32::from_rgb(r, g, b));
        let own = accent::READY.len();
        let now = ready.filter(|_| self.picking.as_deref() != Some(ACCENT)).unwrap_or(own);
        form::row(ui, "Accent Color", |ui| {
            let names: Vec<&str> = accent::READY.iter().map(|(name, _)| *name).chain(["Custom"]).collect();
            if let Some(at) = segments(ui, "Accent Color", now, &names, 330.0) {
                match accent::READY.get(at) {
                    Some((_, color)) => {
                        self.picking = None;
                        let [r, g, b, a] = color.to_array();
                        set(cx, ACCENT, json!(hex([r, g, b, a])));
                    }
                    None => (self.picking, self.dragged) = (Some(ACCENT.to_owned()), None),
                }
            }
            self.swatch(ui, cx, ACCENT, "Custom Accent Color", value, false);
        });
    }

    /// Each color of the drawing, for the light and for the dark appearance.
    fn colors(&mut self, ui: &mut Ui, cx: &Cx<'_>, all: &[&Value]) {
        let colors: Vec<&Value> = all.iter().copied().filter(|one| text(one, "id").starts_with(COLOR)).collect();
        let quiet = Look::of(ui).quiet;
        form::row(ui, "Colors", |ui| {
            for name in ["Light", "Dark"] {
                let (rect, _) = ui.allocate_exact_size(vec2(SWATCHES, size::CONTROL), Sense::hover());
                words_in(ui, rect, name, FontId::proportional(size::WORDS), quiet, Align2::LEFT_CENTER);
            }
        });
        for light in colors.iter().filter(|one| text(one, "id").ends_with(".light")) {
            let Some(stem) = text(light, "id").strip_suffix(".light") else { continue };
            let label = text(light, "label");
            let label = label.rsplit_once(", ").map_or(label, |(label, _)| label);
            form::row(ui, label, |ui| {
                for side in [".light", ".dark"] {
                    let id = format!("{stem}{side}");
                    if let Some(one) = colors.iter().find(|one| text(one, "id") == id) {
                        self.swatch(ui, cx, &id, text(one, "label"), text(one, "value"), true);
                    }
                }
            });
        }
        let changed: Vec<String> =
            colors.iter().filter(|one| one.get("isSet").and_then(Value::as_bool) == Some(true)).map(|one| text(one, "id").to_owned()).collect();
        form::row(ui, "", |ui| {
            if button_if(ui, "Reset Colors", !changed.is_empty()) {
                for id in changed {
                    set(cx, id, Value::Null);
                }
            }
        });
    }

    /// A color to click for its picker; `clear` when light can go through it.
    fn swatch(&mut self, ui: &mut Ui, cx: &Cx<'_>, id: &str, label: &str, value: &str, clear: bool) {
        let (cell, _) = ui.allocate_exact_size(vec2(SWATCHES, size::CONTROL), Sense::hover());
        let rect = egui::Rect::from_min_size(cell.min, vec2(SWATCHES - gap::L, cell.height())).shrink(2.0);
        let response = ui.interact(rect, ui.scope_id().with(id), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        let picking = self.picking.as_deref() == Some(id);
        let dragged = self.dragged.filter(|_| picking);
        paint_swatch(ui, rect, dragged.map_or_else(|| parse(value), |picked| bytes(&picked)));
        let look = Look::of(ui);
        ui.painter().rect_stroke(rect, size::RADIUS, look.rule(), egui::StrokeKind::Inside);
        if response.clicked() {
            self.picking = (!picking).then(|| id.to_owned());
            self.dragged = None;
        }
        if self.picking.as_deref() != Some(id) {
            return;
        }
        let [r, g, b, a] = parse(value).map(|part| f32::from(part) / 255.0);
        let now = dragged.unwrap_or_else(|| PickedColor::rgb(Srgba::new(r, g, b, a)));
        // Return closes it. From what the window system sent: a field of the picker takes the key out of the events.
        let entered = ui.input(|input| input.raw.events.iter().any(|event| matches!(event, Event::Key { key: Key::Enter, pressed: true, .. })));
        let mut open = true;
        let shown = ColorPopover::new("Change Color", Bind::given(now))
            .picker(|picker| picker.alpha(clear))
            .anchor(&response, Bind::bound(&mut open))
            .show(ui);
        for event in shown.events.iter() {
            let Some(picked) = event.value().copied() else { continue };
            self.dragged = Some(picked);
            // A drag is written once, when it ends.
            if matches!(event.phase(), None | Some(GesturePhase::Commit)) {
                set(cx, id.to_owned(), json!(hex(bytes(&picked))));
            }
        }
        if !open || entered {
            self.picking = None;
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
            menu_words(ui, "Start From", "Start From", 110.0, |ui| {
                for set in [KeySet::Default, KeySet::DesignCraft] {
                    if menu_row(ui, set.name(), true) {
                        self.start_from(cx, set);
                    }
                }
            });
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
            text(row, "label").trim_end_matches('…').clone_into(&mut self.recorded);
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
                // A key that only modifies others is not one to give a command.
                Event::Key { key, .. } if modifier(*key) => false,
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
        let named = (command.to_owned(), params, self.recorded.clone());
        give(cx, Rc::clone(&self.told), named, shortcut, false);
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

    /// Replaces all keys by a set. The person is asked first when keys of their own would go.
    fn start_from(&self, cx: &Cx<'_>, set: KeySet) {
        let told = Rc::clone(&self.told);
        told.borrow_mut().words.clear();
        cx.work(move |session, _, _| {
            let of_a_set = key_sets::designcraft();
            let known = |row: &Value| {
                let same = |one: &Value| text(one, "command") == text(row, "command") && text(one, "shortcut") == text(row, "shortcut");
                of_a_set.as_array().is_some_and(|all| all.iter().any(same))
            };
            match session.query("settings.listShortcuts", &json!({ "scope": "customized" })) {
                Ok(changed) if changed.get("shortcuts").and_then(Value::as_array).is_some_and(|all| !all.iter().all(known)) => {
                    told.borrow_mut().starting = Some(set);
                }
                Ok(_) => told.borrow_mut().words = set.put(session),
                Err(e) => told.borrow_mut().words = plain(&e),
            }
            None
        });
    }

    fn ask_to_start(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(set) = self.told.borrow().starting else { return };
        let buttons = vec![Button::cancel(), Button::action("Replace")];
        let given = cx.dialog(ui, &Dialog::new("replaceShortcuts", "Replace Your Shortcuts", QUESTION, buttons), |ui| {
            let said = format!("{} replaces the shortcuts you changed. Save them first with Save Set to keep them.", set.name());
            ui.add(egui::Label::new(said).wrap());
        });
        if given == Given::Nothing {
            return;
        }
        self.told.borrow_mut().starting = None;
        if given == Given::Button(1) {
            let told = Rc::clone(&self.told);
            cx.work(move |session, _, _| {
                told.borrow_mut().words = set.put(session);
                None
            });
        }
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
        let buttons = vec![Button::cancel(), Button::action("Use Here")];
        let keys = spoken(&taken.shortcut);
        let title = format!("{keys} is already in use");
        let given = cx.dialog(ui, &Dialog::question("shortcutInUse", title, IN_USE, buttons), |ui| {
            moved_keys(ui, &keys, &taken.others, &taken.name);
        });
        if given == Given::Nothing {
            return;
        }
        self.told.borrow_mut().taken = None;
        if given == Given::Button(1) {
            let named = (taken.command, taken.params, taken.name);
            give(cx, Rc::clone(&self.told), named, taken.shortcut, true);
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

/// A setting of three choices, each by its word and its value.
fn choice(ui: &mut Ui, cx: &Cx<'_>, label: &str, id: &'static str, choices: &[(&str, &str)], value: Option<&Value>, width: f32) {
    let value = value.and_then(Value::as_str).unwrap_or_default();
    let now = choices.iter().position(|one| one.1 == value).unwrap_or(0);
    form::row(ui, label, |ui| {
        let names: Vec<&str> = choices.iter().map(|one| one.0).collect();
        if let Some((_, value)) = segments(ui, label, now, &names, width).and_then(|at| choices.get(at)) {
            set(cx, id, json!(value));
        }
    });
}

fn switch(ui: &mut Ui, cx: &Cx<'_>, label: &str, id: &'static str, value: Option<&Value>) {
    form::row(ui, "", |ui| {
        if let Some(on) = check(ui, label, value.and_then(Value::as_bool).unwrap_or(false)) {
            set(cx, id, json!(on));
        }
    });
}

fn bytes(picked: &PickedColor) -> [u8; 4] {
    let color = picked.color;
    [color.r, color.g, color.b, color.a].map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn set(cx: &Cx<'_>, id: impl Into<String> + 'static, value: Value) {
    cx.work(move |session, _, _| {
        let id: String = id.into();
        let refused = session.execute("settings.set", &json!({ "id": id, "value": value })).err();
        asked::settings_changed();
        refused.map(|e| plain(&e))
    });
}

/// Gives `command` the keys. When another command has them, the person is asked first.
fn give(cx: &Cx<'_>, told: Rc<RefCell<Told>>, (command, params, name): (String, Value, String), shortcut: String, replace: bool) {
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
                    told.taken = Some(Taken { command, params, shortcut, others: names(&reply), name });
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

fn modifier(key: Key) -> bool {
    matches!(
        key,
        Key::ShiftLeft | Key::ShiftRight | Key::ControlLeft | Key::ControlRight | Key::AltLeft | Key::AltRight | Key::SuperLeft | Key::SuperRight
    )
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
