//! The page Shortcuts: a row for each command with its menu and its keys. A click on the keys, then the new ones.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use craft::keymap::{Chord, Key as FrameKey, Mods};
use craft::ui::runtime::keys;
use egui::{Align, Align2, Event, FontId, Key, Rect, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{icon_button, longer, search, words, words_in};
use glyphcraft_kit::dialog::{Button, Dialog, Given, QUESTION};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::menu::{menu_row, menu_words};
use glyphcraft_kit::tongue::{self, Tongue};
use glyphcraft_kit::{Cx, FilePick, Label, Look, Value, Way, fill, gap, json, key_sets, ours, own, plain, size, t, told, way};
use glyphcraft_widgets::blocks::{moved_keys, segments};
use glyphcraft_widgets::{Asked, asked};

use super::text;

/// The width of the question about keys that are in use.
const IN_USE: f32 = 440.0;
/// A row of the list, a keycap, and the room of the two buttons behind the keys.
const ROW: f32 = 28.0;
const CAP: f32 = 22.0;
fn buttons_wide() -> f32 {
    2.0 * size::control() + gap::xs()
}

/// The keys that were pressed belong to another command.
#[derive(Clone)]
struct Taken {
    command: String,
    params: Value,
    shortcut: String,
    others: Vec<String>,
    /// The name of the command that gets them.
    name: String,
}

#[derive(Default)]
struct Told {
    /// Kept in English.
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
    fn name(self) -> Label<'static> {
        match self {
            KeySet::Default => "Default".into(),
            KeySet::DesignCraft => own("DesignCraft"),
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
pub struct Shortcuts {
    /// The rows that fit what is searched for, and all rows.
    list: Asked,
    all: Asked,
    find: String,
    shown: usize,
    /// The command waiting for its keys.
    recording: Option<String>,
    /// The name of that command.
    recorded: String,
    /// The command whose row was clicked last.
    chosen: Option<String>,
    told: Rc<RefCell<Told>>,
}

impl Shortcuts {
    /// Another page is shown.
    pub fn leave(&mut self) {
        self.recording = None;
        self.told.borrow_mut().words.clear();
    }

    /// Whether a command waits for its keys.
    pub fn recording(&self) -> bool {
        self.recording.is_some()
    }

    /// Esc: `true` when a command that waited for its keys keeps the old ones.
    pub fn escape(&mut self) -> bool {
        self.recording.take().is_some()
    }

    /// The questions that wait for an answer.
    pub fn ask(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.ask_to_take_over(ui, cx);
        self.ask_to_start(ui, cx);
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.record(ui, cx);
        let look = Look::of(ui);
        let all = self.all.get_of_app(ui, cx, "settings.listShortcuts", &json!({ "search": "" }));
        let answer = self.list.get_of_app(ui, cx, "settings.listShortcuts", &json!({ "search": self.find }));
        let all: &[Value] = all.as_ref().and_then(|all| all.get("shortcuts")?.as_array()).map_or(&[], Vec::as_slice);
        let clashing: HashSet<String> = shown(all, 2).into_iter().map(key_of).collect();
        let looked = (self.find.clone(), self.shown);
        self.head(ui, cx, all, clashing.len());
        // A note belongs to the list it was given at.
        if looked != (self.find.clone(), self.shown) {
            self.told.borrow_mut().words.clear();
        }
        ui.add_space(gap::s());
        let words = told(&self.told.borrow().words);
        if !words.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(words).size(size::WORDS).color(look.warn)).wrap());
        }
        let rows: Option<&Vec<Value>> = answer.as_ref().and_then(|answer| answer.get("shortcuts")?.as_array());
        let rows: Option<Vec<&Value>> = rows.map(|found| {
            let found = self.with_shown_names(found, all);
            match self.shown {
                0 => found,
                1 => found.into_iter().filter(|row| changed(row)).collect(),
                _ => found.into_iter().filter(|row| clashing.contains(&key_of(row))).collect(),
            }
        });
        if rows.as_ref().is_some_and(Vec::is_empty) {
            let none = if self.shown == 0 { t("No command found.") } else { t("None.") };
            ui.label(egui::RichText::new(none).size(size::WORDS).color(look.quiet));
        }
        let rows = rows.unwrap_or_default();
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().id_salt("shortcuts").auto_shrink(false).show_rows(ui, size::row(ROW), rows.len(), |ui, seen| {
            for one in rows.iter().take(seen.end).skip(seen.start) {
                self.row(ui, cx, one, clashing.contains(&key_of(one)));
            }
        });
    }

    /// What the engine found, which knows the English names, and the rows of `all` whose name as it shows has the words.
    fn with_shown_names<'v>(&self, found: &'v [Value], all: &'v [Value]) -> Vec<&'v Value> {
        let words = self.find.to_lowercase();
        if words.is_empty() || tongue::with(Tongue::is_english) {
            return found.iter().collect();
        }
        let known: HashSet<String> = found.iter().map(key_of).collect();
        all.iter().filter(|row| name_of(row).shown().to_lowercase().contains(&words) || known.contains(&key_of(row))).collect()
    }

    /// Find, the three views, the set, and the two files.
    fn head(&mut self, ui: &mut Ui, cx: &Cx<'_>, all: &[Value], clashes: usize) {
        let names: [Label<'_>; 3] = ["All".into(), "Changed".into(), fill!("Clashes  {count}", count = clashes)];
        let more = names.len() as f32 * longer(ui, &names);
        let narrow = ui.available_width() - more < 600.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap::s();
            search(ui, "Find command", &mut self.find, false, if narrow { 110.0 } else { 180.0 });
            if let Some(at) = segments(ui, "Show", self.shown, &names, 228.0 + more) {
                self.shown = at;
            }
            ui.with_layout(way::from_end(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = gap::xs();
                if icon_button(ui, "export", "Save Set…", true) {
                    self.pick(cx, true, "Save Shortcuts", "settings.exportShortcuts");
                }
                if icon_button(ui, "folder", "Load Set…", true) {
                    self.pick(cx, false, "Load Shortcuts", "settings.importShortcuts");
                }
                let width = ui.available_width().min(160.0);
                if width >= 60.0 {
                    menu_words(ui, "Start From", set_of(all), width, |ui| {
                        for set in [KeySet::Default, KeySet::DesignCraft] {
                            if menu_row(ui, set.name(), true) {
                                self.start_from(cx, set);
                            }
                        }
                    });
                }
            });
        });
    }

    fn row(&mut self, ui: &mut Ui, cx: &Cx<'_>, row: &Value, clashes: bool) {
        let look = Look::of(ui);
        let name = name_of(row);
        let command = text(row, "command");
        let params = row.get("params").cloned().unwrap_or(Value::Null);
        let key = key_of(row);
        let fixed = row.get("fixed").and_then(Value::as_bool).unwrap_or(false);
        let recording = !fixed && self.recording.as_ref() == Some(&key);
        let chosen = self.chosen.as_ref() == Some(&key);
        let (rect, over) = ui.allocate_exact_size(vec2(ui.available_width(), size::row(ROW)), Sense::click());
        let under = ui.rect_contains_pointer(rect);
        if over.clicked() {
            self.chosen = Some(key.clone());
        }
        if under || chosen {
            ui.painter().rect_filled(rect, size::RADIUS, look.hover);
        }
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, look.rule());

        let way = Way::of(rect);
        let section = text(row, "section");
        let (menu, path) = section.split_once(" › ").unwrap_or((section, ""));
        let whole = match path {
            "" => name.shown().to_owned(),
            path => path.split(" › ").map(|part| ours(part).shown().to_owned()).chain([name.shown().to_owned()]).collect::<Vec<_>>().join(" › "),
        };
        let shortcut = text(row, "display");
        let caps = caps(shortcut);
        let keys_right = rect.right() - buttons_wide() - gap::s();
        let at_menu = rect.left() + (rect.width() * 0.55).min(rect.width() - buttons_wide() - 190.0);
        let keys = Rect::from_min_max(pos2((keys_right - 120.0).max(at_menu + 66.0), rect.top()), pos2(keys_right, rect.bottom()));
        let named = Rect::from_min_max(pos2(rect.left() + gap::s(), rect.top()), pos2(at_menu - gap::s(), rect.bottom()));
        words(ui, way.rect(named), own(whole), look.text);
        let menu_room = Rect::from_min_max(pos2(at_menu, rect.top()), pos2(keys.left() - gap::xs(), rect.bottom()));
        words(ui, way.rect(menu_room), ours(menu), look.quiet);

        let place = Rect::from_min_max(pos2(keys.right() + gap::s(), rect.top() + (size::row(ROW) - size::control()) / 2.0), rect.max);
        let (keys, place) = (way.rect(keys), way.rect(place));
        let press = if fixed { Sense::hover() } else { Sense::click() };
        let response = ui.interact(keys, ui.scope_id().with(("keys", &key, fixed)), press);
        response.widget_info(|| WidgetInfo::labeled(Role::Button, !fixed, fill!("Keys of {label}", label = name).shown()));
        if recording {
            ui.painter().rect_filled(keys, size::RADIUS, look.soft);
            words_in(ui, keys, "Press keys…", FontId::proportional(size::WORDS), look.hold, Align2::CENTER_CENTER);
        } else {
            if !fixed && response.hovered() {
                ui.painter().rect_filled(keys, size::RADIUS, look.band);
            }
            let ink = match (clashes, fixed) {
                (true, _) => look.bad,
                (false, true) => look.quiet,
                (false, false) => look.text,
            };
            keycaps(ui, keys, &caps, ink, clashes);
        }
        if response.clicked() {
            self.recording = (!recording).then(|| key.clone());
            self.chosen = Some(key.clone());
            text(row, "label").trim_end_matches('…').clone_into(&mut self.recorded);
            self.told.borrow_mut().words.clear();
        }
        // The buttons show on the row under the pointer and on the chosen one.
        if fixed || !(under || chosen) {
            return;
        }
        let mut buttons = ui.new_child(UiBuilder::new().max_rect(place).layout(way::from_start(Align::Min)).id_salt(("row", &key)));
        buttons.spacing_mut().item_spacing.x = gap::xs();
        let mut of = json!({ "command": command });
        if !params.is_null() {
            insert(&mut of, "params", params);
        }
        if !shortcut.is_empty() && icon_button(&mut buttons, "close", "Remove the shortcut", true) {
            self.run(cx, "settings.removeShortcut", of.clone());
        }
        if changed(row) && icon_button(&mut buttons, "reset", "Reset to the start value", true) {
            self.run(cx, "settings.resetShortcut", of);
        }
    }

    /// Takes the next combination for the command that waits for one. Esc keeps the old one.
    fn record(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(key) = self.recording.clone() else { return };
        if glyphcraft_kit::controls::escape(ui) {
            self.recording = None;
            return;
        }
        // From what the window system sent: a key the window has a use of its own for, such as F6, gets the same answer.
        // The frame moves between panes and onto the menu bar with these, and takes them before anything sees them: they are
        // claimed while a command waits.
        let owner = egui::Id::new("recording keys");
        let mut claimed = None;
        for (mods, function, name) in [(Mods::NONE, FrameKey::F6, "F6"), (Mods::SHIFT, FrameKey::F6, "Shift+F6"), (Mods::NONE, FrameKey::F10, "F10")]
        {
            let chord = Chord::new(mods, function);
            keys::capture(ui.ctx(), owner, chord);
            if keys::take_claimed(ui.ctx(), owner, chord) {
                claimed = Some(name.to_owned());
            }
        }
        let pressed = ui.input(|input| {
            input.raw.events.iter().find_map(|event| match event {
                // A key that only modifies others is not one to give a command.
                Event::Key { key, pressed: true, modifiers, .. } if *key != Key::Escape && !modifier(*key) => Some(chord(*key, *modifiers)),
                _ => None,
            })
        });
        ui.input_mut(|input| input.events.retain(|event| !matches!(event, Event::Key { .. } | Event::Text(_) | Event::Copy | Event::Cut)));
        let Some(shortcut) = claimed.or(pressed) else { return };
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
                        told.borrow_mut().words = format!("Not reset: {} has these keys now.", names(&reply).join(", "));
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
            let said = fill!("{set} replaces the shortcuts you changed. Save them first with Save Set to keep them.", set = set.name());
            ui.add(egui::Label::new(said.shown()).wrap());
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

    fn pick(&self, cx: &Cx<'_>, saves: bool, title: &'static str, command: &'static str) {
        let told = Rc::clone(&self.told);
        let pick = FilePick {
            saves,
            title: t(title).to_owned(),
            kinds: vec![(t("Shortcuts").to_owned(), vec!["json"])],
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
        let title = fill!("{keys} is already in use", keys);
        let given = cx.dialog(ui, &Dialog::question("shortcutInUse", title, IN_USE, buttons), |ui| {
            let others: Vec<String> = taken.others.iter().map(|name| ours(name).shown().to_owned()).collect();
            moved_keys(ui, &keys, own(others.join(", ")), called(Some(&taken.params), &taken.name));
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
                    told.words = format!("{} is a fixed key of {}.", spoken(&shortcut), names(&reply).join(", "));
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
fn names(reply: &Value) -> Vec<String> {
    let all = reply.get("conflicts").and_then(Value::as_array);
    let labels = all.into_iter().flatten().filter_map(|one| one.get("label").and_then(Value::as_str));
    labels.map(|label| label.trim_end_matches('…').to_owned()).collect()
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

/// Whether the person gave the command its keys.
fn changed(row: &Value) -> bool {
    row.get("customized").and_then(Value::as_bool).unwrap_or(false)
}

/// The rows of this view: all, those the user changed, or those whose keys another command has as well.
fn shown(all: &[Value], view: usize) -> Vec<&Value> {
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

fn insert(params: &mut Value, key: &str, value: Value) {
    if let Some(map) = params.as_object_mut() {
        map.insert(key.to_owned(), value);
    }
}

fn key_of(row: &Value) -> String {
    let params = row.get("params").cloned().unwrap_or(Value::Null);
    format!("{} {params}", text(row, "command"))
}

/// What the command of a row is called.
fn name_of(row: &Value) -> Label<'_> {
    called(row.get("params"), text(row, "label"))
}

/// What a command is called. One with parameters runs a macro or a module, which has the name somebody gave it.
fn called<'a>(params: Option<&Value>, label: &'a str) -> Label<'a> {
    if params.is_some_and(|params| !params.is_null()) { own(label) } else { ours(label) }
}

/// The name of the set the keys are those of.
fn set_of(all: &[Value]) -> Label<'static> {
    let changed: Vec<&Value> = shown(all, 1);
    if changed.is_empty() {
        return KeySet::Default.name();
    }
    let of_a_set = key_sets::designcraft();
    let known: HashMap<&str, &str> = of_a_set.as_array().into_iter().flatten().map(|one| (text(one, "command"), text(one, "shortcut"))).collect();
    match changed.iter().all(|row| known.get(text(row, "command")) == Some(&text(row, "shortcut"))) {
        true => KeySet::DesignCraft.name(),
        false => "Your Own".into(),
    }
}

/// The keys of a combination as the engine writes it for this system: `⇧⌘Z`, or `Ctrl+Shift+Z`.
fn caps(shortcut: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = shortcut;
    loop {
        let cut = ["⌃", "⌥", "⇧", "⌘", "Ctrl+", "Alt+", "Shift+", "Cmd+"].iter().find_map(|mark| Some((*mark, rest.strip_prefix(mark)?)));
        match cut {
            Some((mark, after)) if !after.is_empty() => {
                out.push(mark.trim_end_matches('+').to_owned());
                rest = after;
            }
            _ => break,
        }
    }
    if !rest.is_empty() {
        out.push(rest.to_owned());
    }
    out
}

/// The keys as keycaps, at the end of `room`. They keep the order they are written in, also from the right.
fn keycaps(ui: &Ui, room: Rect, caps: &[String], ink: egui::Color32, bad: bool) {
    let look = Look::of(ui);
    let painter = ui.painter();
    let laid = caps.iter().map(|cap| painter.layout_no_wrap(cap.clone(), FontId::proportional(size::WORDS), ink));
    let laid: Vec<_> = laid.map(|galley| ((galley.size().x + 10.0).max(CAP), galley)).collect();
    let all = laid.iter().map(|(wide, _)| wide + gap::xs()).sum::<f32>() - gap::xs();
    let mut right = if way::from_right() { room.left() + all } else { room.right() };
    for (wide, galley) in laid.into_iter().rev() {
        let rect = Rect::from_min_size(pos2(right - wide, room.center().y - CAP / 2.0), vec2(wide, CAP));
        let edge = if bad { look.bad } else { look.edge };
        painter.rect(rect, 5.0, look.paper, Stroke::new(1.0, edge), StrokeKind::Inside);
        painter.hline(rect.left() + 3.0..=rect.right() - 3.0, rect.bottom() - 1.5, Stroke::new(1.0, edge));
        painter.galley(rect.center() - galley.size() / 2.0, galley, ink);
        right = rect.left() - gap::xs();
    }
}
