//! 22.1.4 Features: prefixes, classes and features at the left, at the right the code of the chosen one.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use egui::{FontId, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{button, check, fresh, icon_button, icon_toggle, keys_free, list_row, rename_field, words, words_in};
use glyphcraft_kit::dialog::QUESTION;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::features::EntryKind;
use glyphcraft_kit::engine::features::auto::is_generated;
use glyphcraft_kit::engine::features::registry;
use glyphcraft_kit::engine::language_name;
use glyphcraft_kit::engine::model::{Features as Entries, Font, Snippet};
use glyphcraft_kit::menu::{context_menu, menu_button, menu_line, menu_row};
use glyphcraft_kit::state::Question;
use glyphcraft_kit::{Cx, Look, Part, Room, Value, gap, icons, json, size};
use glyphcraft_widgets::blocks::CodeText;
use glyphcraft_widgets::code_place::CodePlace;
use glyphcraft_widgets::fields::{Cursor, Line};
use glyphcraft_widgets::finder::{Choice, Finder};
use glyphcraft_widgets::{Asked, Beside, ChangedGlyphs, changed_sign};

use crate::code::{Code, Fault, Shown};
use crate::find::Find;
use crate::forms::Forms;
use crate::masters::{list_plus, plus_menu};
use crate::names::Names;
use crate::regional;
use crate::sheet::{Hand, side_by_side};
use crate::sift::Sift;
use crate::take_in::{TakeIn, export};

const AUTOMATIC: &str = "font.features.setAutomatic";
const ROW: f32 = 26.0;
/// The room of a feature's tag in its row, before its name.
const TAG: f32 = 40.0;
/// The room for the note under the code.
const NOTE_LINES: usize = 4;
/// The classes the app can write, by name.
const CLASSES: &[&str] = &["All", "AllLetters", "Uppercase", "Lowercase"];
/// What stands for the name of an entry that has none, such as the code of a font that had it in one piece.
const NAMELESS: &str = "No Name";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Prefix,
    Class,
    Feature,
}

impl Kind {
    const ALL: [Kind; 3] = [Kind::Prefix, Kind::Class, Kind::Feature];

    /// Its place in the list, and in the code.
    pub fn place(self) -> usize {
        Kind::ALL.iter().position(|kind| *kind == self).unwrap_or(0)
    }

    pub fn id(self) -> &'static str {
        match self {
            Kind::Prefix => "prefix",
            Kind::Class => "class",
            Kind::Feature => "feature",
        }
    }

    fn of(self, all: &Entries) -> &[Snippet] {
        match self {
            Kind::Prefix => &all.prefixes,
            Kind::Class => &all.classes,
            Kind::Feature => &all.features,
        }
    }

    fn engine(self) -> EntryKind {
        match self {
            Kind::Prefix => EntryKind::Prefix,
            Kind::Class => EntryKind::Class,
            Kind::Feature => EntryKind::Feature,
        }
    }
}

/// One entry: its place in its group, and its name, which another one can have too.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub kind: Kind,
    pub index: usize,
    pub name: String,
}

impl Key {
    pub fn json(&self) -> Value {
        json!({"kind": self.kind.id(), "name": self.name, "index": self.index})
    }

    /// The parameters of a command about this entry.
    pub fn with(&self, more: &[(&str, Value)]) -> Value {
        crate::sheet::with(&self.json(), more)
    }

    pub fn read(value: &Value) -> Option<Key> {
        let kind = Kind::ALL.into_iter().find(|kind| value.get("kind").and_then(Value::as_str) == Some(kind.id()))?;
        let index = usize::try_from(value.get("index")?.as_u64()?).ok()?;
        Some(Key { kind, index, name: value.get("name")?.as_str()?.to_owned() })
    }

    pub fn entry<'a>(&self, all: &'a Entries) -> Option<&'a Snippet> {
        self.kind.of(all).get(self.index).filter(|entry| entry.name == self.name)
    }

    fn at(kind: Kind, index: usize, all: &Entries) -> Option<Key> {
        Some(Key { kind, index, name: kind.of(all).get(index)?.name.clone() })
    }

    /// This entry as it stands now: at its place, else the one of its name, else the one that took its place.
    fn now(&self, all: &Entries) -> Option<Key> {
        if self.entry(all).is_some() {
            return Some(self.clone());
        }
        let group = self.kind.of(all);
        let index = group.iter().position(|entry| entry.name == self.name).unwrap_or(self.index.min(group.len().saturating_sub(1)));
        Key::at(self.kind, index, all)
    }

    /// All entries, in the order of the list.
    pub fn all(all: &Entries) -> impl Iterator<Item = Key> + '_ {
        Kind::ALL.into_iter().flat_map(move |kind| (0..kind.of(all).len()).filter_map(move |index| Key::at(kind, index, all)))
    }
}

/// The word at a line and column of the code, both from 1; the end of the line when the column lies behind it.
fn bytes_at(code: &str, line: usize, column: usize) -> Range<usize> {
    let from: usize = code.split_inclusive('\n').take(line.saturating_sub(1)).map(str::len).sum();
    let text = code.get(from..).and_then(|rest| rest.lines().next()).unwrap_or_default();
    let start = text.char_indices().nth(column.saturating_sub(1)).map_or(text.len(), |(at, _)| at);
    let word = text.get(start..).unwrap_or_default();
    let long = word.find(|c: char| c.is_whitespace() || matches!(c, ';' | '[' | ']' | '{' | '}' | '\'')).unwrap_or(word.len());
    from + start..from + start + long
}

/// What a look at all the code found.
struct Checked {
    faults: Vec<Fault>,
    /// *Update* would change something.
    stale: bool,
}

/// What a command or a click left for the next frame.
#[derive(Default)]
struct Next {
    choose: Option<Key>,
    /// Its name is in editing.
    name: bool,
    /// Bytes of its code to go to, and whether the cursor goes along.
    go: Option<(Range<usize>, bool)>,
}

pub struct Features {
    chosen: Option<Key>,
    /// More entries chosen with the command key.
    also: Vec<Key>,
    take_in: TakeIn,
    next: Rc<RefCell<Next>>,
    naming: Option<(Key, String)>,
    checked: Beside<Checked>,
    changed: ChangedGlyphs,
    code: Code,
    find: Find,
    sift: Sift,
    note: bool,
    /// The field of the note gets the cursor.
    note_cursor: Option<Cursor>,
    adding: Finder,
    /// The features the app could write for this font.
    writable: Beside<Vec<String>>,
    names: Names,
    forms: Forms,
    /// The table of the languages stands in the place of the code.
    table: bool,
    snippets: Asked,
}

impl Features {
    pub fn new() -> Features {
        Features {
            chosen: None,
            also: Vec::new(),
            take_in: TakeIn::default(),
            next: Rc::default(),
            naming: None,
            checked: Beside::default(),
            changed: ChangedGlyphs::default(),
            code: Code::default(),
            find: Find::default(),
            sift: Sift::default(),
            note: false,
            note_cursor: None,
            adding: Finder::default(),
            writable: Beside::default(),
            names: Names::default(),
            forms: Forms::default(),
            table: false,
            snippets: Asked::default(),
        }
    }

    /// Gives the font what was typed, before the page goes.
    pub fn save(&mut self, cx: &Cx<'_>, hand: &Hand) {
        self.code.save(cx, hand);
    }

    /// Shows a place of the code with the next frame, the cursor in it.
    pub fn go_to(&mut self, all: &Entries, place: &CodePlace) {
        let Some(key) = Key::read(&place.entry).and_then(|key| key.now(all)) else { return };
        let bytes = key.entry(all).map(|entry| bytes_at(&entry.code, place.line, place.column));
        *self.next.borrow_mut() = Next { choose: Some(key), name: false, go: bytes.map(|bytes| (bytes, true)) };
    }

    /// Shows the page Languages with the forms of one letter.
    pub fn show_languages(&mut self, letter: String) {
        self.table = true;
        self.forms.find(letter);
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand) {
        let Some(font) = cx.font() else { return };
        let all = &*font.features;
        let next = std::mem::take(&mut *self.next.borrow_mut());
        if let Some(key) = next.choose {
            self.naming = next.name.then(|| (key.clone(), key.name.clone()));
            self.chosen = Some(key);
            self.also.clear();
            self.table = false;
        }
        if let Some((bytes, cursor)) = next.go {
            self.code.go_to(bytes, cursor);
        }
        self.chosen = self.chosen.as_ref().and_then(|key| key.now(all)).or_else(|| Key::all(all).next());
        self.also.retain(|key| key.entry(all).is_some());
        self.take_in.show(cx);
        self.keys(ui, cx, hand);
        // The last check stands until the next is there, and nothing is checked while someone types.
        let fresh = if self.code.is_typing() { None } else { self.checked.get(ui, cx, "", look_through) };
        let checked = fresh.or_else(|| self.checked.last(cx));
        let none = Checked { faults: Vec::new(), stale: false };
        let checked = checked.as_deref().and_then(|checked| checked.as_ref().ok()).unwrap_or(&none);
        side_by_side(ui, |ui, left| {
            if left {
                self.list(ui, cx, hand, all, checked);
            } else if self.table {
                self.forms.show(ui, cx, hand);
            } else {
                self.page(ui, cx, hand, all, checked);
            }
        });
        self.search_features(ui, cx, hand, all);
    }

    /// All entries that are chosen, as the commands name them.
    fn targets(&self) -> Vec<Value> {
        self.chosen.iter().chain(&self.also).map(Key::json).collect()
    }

    /// The entries a menu on `key` is about: all that are chosen when it is one of them.
    fn targets_at(&self, key: &Key) -> Vec<Value> {
        if self.is_chosen(key) { self.targets() } else { vec![key.json()] }
    }

    fn is_chosen(&self, key: &Key) -> bool {
        !self.table && (self.chosen.as_ref() == Some(key) || self.also.contains(key))
    }

    /// Copy and Paste for the list, while no field has the keys.
    fn keys(&mut self, ui: &Ui, cx: &Cx<'_>, hand: &Hand) {
        if self.table || !fresh(ui) || !keys_free(ui) {
            return;
        }
        for event in ui.input(|input| input.events.clone()) {
            match event {
                egui::Event::Copy => self.copy(ui, cx, hand, self.targets()),
                egui::Event::Paste(text) => {
                    self.code.save(cx, hand);
                    self.take_in.paste(cx, hand, text);
                }
                _ => {}
            }
        }
    }

    fn copy(&self, ui: &Ui, cx: &Cx<'_>, hand: &Hand, entries: Vec<Value>) {
        if entries.is_empty() {
            return;
        }
        let ctx = ui.ctx().clone();
        hand.work(cx, move |session| {
            let answer = session.query("font.features.copyEntries", &json!({"entries": entries})).map_err(|e| glyphcraft_kit::plain(&e))?;
            if let Some(text) = answer.get("text").and_then(Value::as_str) {
                ctx.copy_text(text.to_owned());
                // The clipboard gets it with the next frame.
                ctx.request_repaint();
            }
            Ok(())
        });
    }

    /// 21.2.19: the rows of the list's menu that are about files.
    fn file_rows(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, any: bool) {
        if menu_row(ui, "Import…", true) {
            self.code.save(cx, hand);
            self.take_in.import(cx, hand);
        }
        if menu_row(ui, "Export…", any) {
            self.code.save(cx, hand);
            export(cx, hand, false);
        }
        if menu_row(ui, "Export with Kerning…", cx.font().is_some_and(|font| !font.kerning.is_empty())) {
            self.code.save(cx, hand);
            export(cx, hand, true);
        }
    }

    /// Runs a command after what was typed is in the font, and chooses the entry its answer names.
    fn then_choose(&mut self, cx: &Cx<'_>, hand: &Hand, command: &'static str, params: Value, name: bool) {
        self.code.save(cx, hand);
        let next = Rc::clone(&self.next);
        hand.work(cx, move |session| {
            let answer = session.execute(command, &params).map_err(|e| glyphcraft_kit::plain(&e))?;
            *next.borrow_mut() = Next { choose: Key::read(&answer), name, go: None };
            Ok(())
        });
    }

    fn run(&mut self, cx: &Cx<'_>, hand: &Hand, command: &'static str, params: Value) {
        self.code.save(cx, hand);
        hand.run(cx, command, params);
    }

    fn list(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, all: &Entries, checked: &Checked) {
        if let Some(font) = cx.font() {
            self.sift.show(ui, &font.features);
            ui.add_space(gap::XS);
        }
        let height = (ui.available_height() - ROW - size::CONTROL - 2.0 * gap::S).max(ROW);
        let room = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), height));
        let mut under = room.top();
        ScrollArea::vertical().id_salt("entries").auto_shrink(false).max_height(height).min_scrolled_height(height).show(ui, |ui| {
            if list_plus(ui, "Prefix", all.prefixes.len(), "Add a prefix", |ui| self.rows(ui, cx, hand, Kind::Prefix, all, checked)) {
                self.then_choose(cx, hand, "font.features.addPrefix", json!({}), true);
            }
            let mut class = None;
            plus_menu(
                ui,
                "Classes",
                all.classes.len(),
                "Add a class",
                |ui| {
                    if menu_row(ui, "New Empty Class", true) {
                        class = Some(None);
                    }
                    menu_line(ui);
                    for name in CLASSES {
                        if menu_row(ui, name, !all.classes.iter().any(|class| class.name == *name)) {
                            class = Some(Some(*name));
                        }
                    }
                },
                |ui| self.rows(ui, cx, hand, Kind::Class, all, checked),
            );
            match class {
                Some(Some(name)) => self.then_choose(cx, hand, "font.features.addClass", json!({"name": name, "automatic": true}), false),
                Some(None) => self.then_choose(cx, hand, "font.features.addClass", json!({}), true),
                None => {}
            }
            if list_plus(ui, "Features", all.features.len(), "Add a feature", |ui| self.rows(ui, cx, hand, Kind::Feature, all, checked)) {
                self.adding.open(ui);
            }
            under = ui.cursor().top();
        });
        // The rows have menus of their own.
        let ground = room.with_min_y(under.clamp(room.top(), room.bottom()));
        let ground = ui.interact(ground, ui.scope_id().with("ground"), Sense::click());
        let any = Key::all(all).next().is_some();
        context_menu(ui, &ground, "Features", |ui| self.file_rows(ui, cx, hand, any));
        ui.add_space(gap::XS);
        let (rect, response) = list_row(ui, "languages", self.table, ROW);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, self.table, "Languages"));
        words(ui, rect, "Languages", Look::of(ui).text);
        if response.clicked() && !self.table {
            self.code.save(cx, hand);
            self.table = true;
        }
        ui.add_space(gap::XS);
        ui.horizontal(|ui| {
            if icon_button(ui, "minus", "Delete", self.chosen.is_some() && !self.table) {
                self.run(cx, hand, "font.features.remove", json!({"entries": self.targets()}));
            }
            if button(ui, "Update") {
                self.run(cx, hand, "font.features.update", json!({}));
            }
            // A font just opened can have code that is out of date, and nothing says which glyphs changed.
            let old = || checked.stale.then(|| "The code written by the app is out of date.".to_owned());
            if let Some(words) = self.changed.words(ui, cx).or_else(old) {
                changed_sign(ui, &words);
            }
        });
    }

    fn rows(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, kind: Kind, all: &Entries, checked: &Checked) {
        let look = Look::of(ui);
        let entries = kind.of(all);
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut places: Vec<Rect> = Vec::with_capacity(entries.len());
        let mut dragged = None;
        for (index, entry) in entries.iter().enumerate() {
            if !self.sift.has(kind, index) {
                continue;
            }
            let key = Key { kind, index, name: entry.name.clone() };
            let chosen = self.is_chosen(&key);
            let (rect, response) = list_row(ui, (kind.id(), index), chosen, ROW);
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, chosen, &entry.name));
            places.push(response.rect);
            let sign_at = |right: f32| Rect::from_center_size(pos2(right - 0.5 * size::ICON, rect.center().y), vec2(size::ICON, ROW));
            let mut right = rect.right();

            // Written by the app, or one's own: a click switches.
            if is_generated(kind.engine(), &entry.name) || entry.automatic {
                let place = sign_at(right);
                let over = response.contains_pointer();
                if entry.automatic || over {
                    let sign = ui.interact(place, ui.scope_id().with((kind.id(), index, "automatic")), Sense::click());
                    let ink = if entry.automatic { look.hold } else { look.quiet };
                    icons::paint(ui.painter(), place.center(), "refresh", size::ICON, ink);
                    let tip = if entry.automatic {
                        "Written by the app. Click to write it yourself."
                    } else {
                        "Your own code. Click to let the app write it."
                    };
                    sign.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, entry.automatic, format!("Generate {}", entry.name)));
                    if sign.on_hover_text(tip).clicked() {
                        self.set_automatic(cx, hand, &key, entry, !entry.automatic);
                    }
                }
                right -= size::ICON + gap::XS;
            }
            let here = || checked.faults.iter().filter(|fault| fault.entry.as_ref() == Some(&key));
            if let Some(worst) = here().find(|fault| fault.error).or_else(|| here().next()) {
                let place = sign_at(right);
                let sign = ui.interact(place, ui.scope_id().with((kind.id(), index, "fault")), Sense::click());
                icons::paint(
                    ui.painter(),
                    place.center(),
                    if worst.error { "error" } else { "warning" },
                    size::ICON,
                    if worst.error { look.bad } else { look.warn },
                );
                if sign.on_hover_text(format!("Line {}: {}", worst.line, worst.words)).clicked() {
                    self.code.save(cx, hand);
                    *self.next.borrow_mut() = Next { choose: Some(key.clone()), name: false, go: Some((worst.range.clone(), true)) };
                }
                right -= size::ICON + gap::XS;
            }
            let name = Rect::from_min_max(rect.min, pos2(right, rect.bottom()));
            if let Some((_, typed)) = self.naming.as_mut().filter(|(of, _)| *of == key) {
                if let Some(entered) = rename_field(ui, name, typed) {
                    let typed = typed.trim().to_owned();
                    self.naming = None;
                    if entered && !typed.is_empty() && typed != entry.name {
                        self.then_choose(
                            cx,
                            hand,
                            "font.features.rename",
                            key.with(&[("newName", json!(typed)), ("updateFeatureCode", json!(true))]),
                            false,
                        );
                    }
                }
            } else {
                let shown = if entry.name.is_empty() { NAMELESS } else { &entry.name };
                words(ui, name, shown, if (entry.disabled || entry.name.is_empty()) && !chosen { look.quiet } else { look.text });
                if let Some(known) = registry::lookup(&entry.name).filter(|_| kind == Kind::Feature) {
                    let rest = Rect::from_min_max(pos2(name.left() + TAG, name.top()), name.max);
                    words_in(ui, rest, known.name, FontId::proportional(size::SMALL), look.quiet, egui::Align2::LEFT_CENTER);
                }
            }
            if response.clicked() && ui.input(|input| input.modifiers.command) {
                // Of the last one the code stays in view.
                if self.also.contains(&key) && fresh(ui) {
                    self.also.retain(|other| *other != key);
                } else if !chosen && fresh(ui) {
                    self.also.push(key.clone());
                }
            } else if response.clicked() && (!chosen || !self.also.is_empty()) {
                self.code.save(cx, hand);
                *self.next.borrow_mut() = Next { choose: Some(key.clone()), name: false, go: None };
                ui.ctx().request_repaint();
            }
            if response.double_clicked() {
                self.naming = Some((key.clone(), entry.name.clone()));
            }
            if response.dragged() || response.drag_stopped() {
                dragged = Some((index, response.drag_stopped()));
            }
            context_menu(ui, &response, &entry.name, |ui| {
                if menu_row(ui, "Rename", true) {
                    self.naming = Some((key.clone(), entry.name.clone()));
                }
                if menu_row(ui, if entry.disabled { "Switch On" } else { "Switch Off" }, true) {
                    self.run(cx, hand, "font.features.setDisabled", json!({"entries": self.targets_at(&key), "disabled": !entry.disabled}));
                }
                if menu_row(ui, "Copy", true) {
                    self.copy(ui, cx, hand, self.targets_at(&key));
                }
                if menu_row(ui, "Delete", true) {
                    self.run(cx, hand, "font.features.remove", json!({"entries": self.targets_at(&key)}));
                }
                menu_line(ui);
                self.file_rows(ui, cx, hand, true);
            });
        }
        // Between rows that aren't all of them, nobody can say a place.
        if self.sift.is_on() {
            return;
        }
        let Some(((from, dropped), pointer)) = dragged.zip(ui.input(|input| input.pointer.latest_pos())) else { return };
        let to = places.iter().filter(|place| place.center().y < pointer.y).count();
        // Before itself and before its neighbor is where it already stands.
        if to == from || to == from.saturating_add(1) {
            return;
        }
        if dropped {
            let order = glyphcraft_widgets::side_list::order(entries.len(), from, to);
            let place = order.iter().position(|old| *old == from);
            self.run(cx, hand, "font.features.reorder", json!({"kind": kind.id(), "order": order}));
            if let (Some(index), Some(entry)) = (place, entries.get(from)) {
                self.chosen = Some(Key { kind, index, name: entry.name.clone() });
            }
        } else if let Some(first) = places.first() {
            let y = places.get(to).map_or_else(|| places.last().map_or(0.0, |place| place.bottom()), |place| place.top());
            ui.painter().hline(first.x_range(), y, egui::Stroke::new(2.0, look.hold));
        }
    }

    /// Lets the app write an entry, or gives it to the person. Code that would go is asked about.
    fn set_automatic(&mut self, cx: &Cx<'_>, hand: &Hand, key: &Key, entry: &Snippet, automatic: bool) {
        if automatic && !entry.code.trim().is_empty() {
            self.code.save(cx, hand);
            ask(cx, Question { command: AUTOMATIC, params: key.json(), names: Vec::new() }, "23.4.7");
        } else {
            self.run(cx, hand, AUTOMATIC, key.with(&[("automatic", json!(automatic))]));
        }
    }

    fn page(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, all: &Entries, checked: &Checked) {
        let look = Look::of(ui);
        let Some(key) = self.chosen.clone() else {
            let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
            return words(ui, place, "No features yet. Update writes them from the names of the glyphs.", look.quiet);
        };
        let Some(entry) = key.entry(all) else { return };
        ui.push_id(&key, |ui| {
            self.head(ui, cx, hand, &key, entry);
            if key.kind == Kind::Feature
                && let Some((command, params)) = self.names.show(ui, &key, entry)
            {
                self.run(cx, hand, command, params);
            }
            if self.code.wants_find() {
                self.find.open();
            }
            if let Some(go) = self.find.show(ui, cx, hand, &key, &entry.code, &mut self.code) {
                // The cursor stays in the search, so that Return goes on to the next one.
                *self.next.borrow_mut() = Next { choose: Some(go.0), name: false, go: Some((go.1, false)) };
                ui.ctx().request_repaint();
            }
            let note = self.note || !entry.notes.is_empty();
            let field = Line::new("Note", Some(&entry.notes)).lines(NOTE_LINES).cursor(self.note_cursor.clone());
            let under = size::CONTROL + gap::S + if note { field.height() + gap::S } else { 0.0 };
            let faults: Vec<&Fault> = checked.faults.iter().filter(|fault| fault.entry.as_ref() == Some(&key)).collect();
            let found = self.find.found(&key);
            let shown = Shown { key: &key, code: &entry.code, automatic: entry.automatic, faults: &faults, found: &found, here: self.find.is_open() };
            let height = (ui.available_height() - under).max(3.0 * size::CONTROL);
            if let Some(fault) = self.code.show(ui, cx, hand, &shown, height) {
                self.repair(cx, hand, &key, &fault);
            }
            ui.add_space(gap::S);
            if note {
                // The button for the note has the same name.
                let typed = ui.push_id("note", |ui| field.show(ui, ui.available_width())).inner;
                self.note_cursor.take_if(|cursor| cursor.granted());
                if let Some(text) = typed {
                    self.run(cx, hand, "font.features.setNotes", key.with(&[("notes", json!(text))]));
                }
                ui.add_space(gap::S);
            }
            ui.horizontal(|ui| self.foot(ui, cx, hand, &key, entry, note, checked));
        });
    }

    fn head(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, key: &Key, entry: &Snippet) {
        let look = Look::of(ui);
        let known = Some(key).filter(|key| key.kind == Kind::Feature).and_then(|key| registry::lookup(&key.name));
        ui.horizontal(|ui| {
            let (place, _) = ui.allocate_exact_size(vec2(ui.available_width() - size::CONTROL - gap::S, size::CONTROL), Sense::hover());
            let (name, ink) = match key.kind {
                _ if key.name.is_empty() => (NAMELESS.to_owned(), look.quiet),
                Kind::Class => (format!("@{}", key.name), look.text),
                _ => (key.name.clone(), look.text),
            };
            let strong = egui::RichText::new(name).size(size::WORDS).strong().color(ink);
            let strong = egui::WidgetText::from(strong).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body);
            let after = place.left() + strong.size().x + gap::S;
            ui.painter().galley(pos2(place.left(), place.center().y - 0.5 * strong.size().y), strong, ink);
            if let Some(known) = known {
                let rest = Rect::from_min_max(pos2(after, place.top()), place.max);
                words_in(ui, rest, known.name, FontId::proportional(size::WORDS), look.quiet, egui::Align2::LEFT_CENTER);
                if icon_button(ui, "info", "Official Description", true) {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(known.spec_url()));
                }
            }
        });
        ui.horizontal(|ui| {
            if let Some(on) = check(ui, "Active", !entry.disabled) {
                self.run(cx, hand, "font.features.setDisabled", json!({"entries": [key.json()], "disabled": !on}));
            }
            if entry.automatic || is_generated(key.kind.engine(), &key.name) {
                ui.add_space(gap::M);
                if let Some(on) = check(ui, "Generate Automatically", entry.automatic) {
                    self.set_automatic(cx, hand, key, entry, on);
                }
            }
        });
        ui.add_space(gap::XS);
    }

    fn foot(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, key: &Key, entry: &Snippet, note: bool, checked: &Checked) {
        let snippets = self.snippets.get(ui, cx, "font.features.listSnippets", &json!({}));
        let mut insert = None;
        menu_button(ui, "swap-code", "Snippets", !entry.automatic, |ui| {
            let Some(answer) = &snippets else { return };
            let titles = |of: &Value, name: &str| -> Vec<String> {
                let list = of.get(name).and_then(Value::as_array).into_iter().flatten();
                list.filter_map(|snippet| Some(snippet.get("title")?.as_str()?.to_owned())).collect()
            };
            for title in titles(answer, "builtIn") {
                if menu_row(ui, &title, true) {
                    insert = Some(json!({"snippet": title}));
                }
            }
            for group in answer.get("groups").and_then(Value::as_array).into_iter().flatten() {
                let name = group.get("name").and_then(Value::as_str).unwrap_or_default();
                menu_line(ui);
                for title in titles(group, "snippets") {
                    if menu_row(ui, &title, true) {
                        insert = Some(json!({"snippet": title, "group": name}));
                    }
                }
            }
        });
        if let Some(snippet) = insert {
            self.code.save(cx, hand);
            self.insert_snippet(cx, hand, key, &snippet);
        }
        if icon_toggle(ui, "search", "Find and Replace", self.find.is_open()) {
            self.find.toggle();
        }
        // A note that has words in it is always shown.
        if icon_toggle(ui, "tool-note", "Note", note) && entry.notes.is_empty() {
            self.note = !self.note;
            self.note_cursor = self.note.then(Cursor::default);
        }
        let errors = checked.faults.iter().filter(|fault| fault.error).count();
        let warnings = checked.faults.len().saturating_sub(errors);
        let count = |many: usize, one: &str| if many == 1 { format!("1 {one}") } else { format!("{many} {one}s") };
        let (said, ink) = match (errors, warnings) {
            (0, 0) => return,
            (0, _) => (count(warnings, "warning"), Look::of(ui).warn),
            (_, 0) => (count(errors, "error"), Look::of(ui).bad),
            _ => (format!("{}, {}", count(errors, "error"), count(warnings, "warning")), Look::of(ui).bad),
        };
        let nowhere = checked.faults.iter().find(|fault| fault.entry.is_none()).map(|fault| fault.words.clone());
        let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
        words_in(ui, place, &nowhere.unwrap_or(said), FontId::proportional(size::WORDS), ink, egui::Align2::RIGHT_CENTER);
    }

    /// Puts a snippet in place of what is selected. Behind the end of the code it starts on a line of its own.
    fn insert_snippet(&self, cx: &Cx<'_>, hand: &Hand, key: &Key, snippet: &Value) {
        let (place, key, snippet) = (self.code.selection(), key.clone(), snippet.clone());
        hand.work(cx, move |session| {
            let step = session.one_step("Insert Snippet", |session| {
                let code = key.entry(&session.font()?.features).map(|entry| entry.code.clone()).unwrap_or_default();
                let end = code.chars().count();
                let mut place = place.unwrap_or(end..end);
                if place.start >= end && !code.is_empty() && !code.ends_with('\n') {
                    session.execute("font.features.setCode", &key.with(&[("code", json!(format!("{code}\n")))]))?;
                    place = end.saturating_add(1)..end.saturating_add(1);
                }
                let at =
                    [("position", json!(place.start)), ("end", json!(place.end)), ("snippet", snippet.get("snippet").cloned().unwrap_or_default())];
                let group = snippet.get("group").map(|group| ("group", group.clone()));
                session.execute("font.features.insertSnippet", &key.with(&at.into_iter().chain(group).collect::<Vec<_>>()))?;
                Ok(())
            });
            step.map_err(|e| glyphcraft_kit::plain(&e))
        });
    }

    /// Makes the repair the engine offers for a fault: it finds it again in the code as the font has it.
    fn repair(&mut self, cx: &Cx<'_>, hand: &Hand, key: &Key, fault: &Fault) {
        self.code.save(cx, hand);
        let (key, fault) = (key.clone(), fault.clone());
        hand.work(cx, move |session| {
            let plain = |e| glyphcraft_kit::plain(&e);
            session.execute("font.features.compile", &json!({})).map_err(plain)?;
            let answer = session.query("font.features.listErrors", &key.json()).map_err(plain)?;
            let list = answer.get("diagnostics").and_then(Value::as_array).into_iter().flatten();
            let same = list.into_iter().find(|found| read_fault(found).is_some_and(|found| found == fault)).and_then(|found| found.get("id"));
            let id = same.ok_or_else(|| "This code has changed. Try again.".to_owned())?;
            session.execute("font.features.applyFix", &json!({"error": id, "fix": 0})).map(|_| ()).map_err(plain)
        });
    }

    fn search_features(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, all: &Entries) {
        if !self.adding.is_open() {
            return;
        }
        let writable = self.writable.get(ui, cx, "", |session| {
            let answer = session.query("font.features.listAvailable", &json!({})).map_err(|e| glyphcraft_kit::plain(&e))?;
            let list = answer.get("features").and_then(Value::as_array).into_iter().flatten();
            let can = list.filter(|feature| feature.get("canGenerate").and_then(Value::as_bool) == Some(true));
            Ok(can.filter_map(|feature| Some(feature.get("tag")?.as_str()?.to_owned())).collect())
        });
        let can = |tag: &str| writable.as_deref().and_then(|list| list.as_ref().ok()).is_some_and(|list| list.iter().any(|can| can == tag));
        let mut choices: Vec<Choice> = registry::search("")
            .filter(|known| !all.features.iter().any(|entry| entry.name == known.tag))
            .map(|known| Choice {
                key: known.tag.to_owned(),
                name: format!("{}  {}", known.tag, known.name),
                also: known.name.to_owned(),
                what: if can(known.tag) { "The app writes its rules from the names of the glyphs." } else { "You write its code." }.to_owned(),
            })
            .collect();
        // Those the font has glyphs for come first.
        choices.sort_by_key(|choice| !can(&choice.key));
        let own = self.adding.query().trim();
        let is_tag = own.len() == 4 && own.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if is_tag && registry::lookup(own).is_none() && !all.features.iter().any(|entry| entry.name == own) {
            let what = "A feature of your own. You write its code.".to_owned();
            choices.push(Choice { key: own.to_owned(), name: own.to_owned(), also: String::new(), what });
        }
        if let Some(tag) = self.adding.show(ui, "Add Feature", &choices) {
            let automatic = can(&tag);
            self.then_choose(cx, hand, "font.features.addFeature", json!({"tag": tag, "automatic": automatic}), false);
        }
    }
}

fn read_fault(found: &Value) -> Option<Fault> {
    let text = |name: &str| found.get(name).and_then(Value::as_str);
    let place = |at: usize| found.get("range")?.get(at)?.as_u64().and_then(|at| usize::try_from(at).ok());
    Some(Fault {
        entry: found.get("entry").and_then(Key::read),
        error: text("severity") == Some("error"),
        words: text("message")?.to_owned(),
        range: place(0).unwrap_or(0)..place(1).unwrap_or(0),
        line: found.get("line").and_then(Value::as_u64).unwrap_or(0),
        fix: found.get("fixes").and_then(|fixes| fixes.get(0)?.as_str().map(str::to_owned)),
    })
}

/// Checks all the code of a copy of the font, and whether *Update* would write something else.
fn look_through(session: &mut Session) -> Result<Checked, String> {
    let before = session.font().map_err(|e| glyphcraft_kit::plain(&e))?.features.clone();
    if Key::all(&before).next().is_none() {
        return Ok(Checked { faults: Vec::new(), stale: false });
    }
    // Only errors of a compiled font come with repairs.
    session.execute("font.features.compile", &json!({})).map_err(|e| glyphcraft_kit::plain(&e))?;
    let answer = session.query("font.features.listErrors", &json!({})).map_err(|e| glyphcraft_kit::plain(&e))?;
    let mut faults: Vec<Fault> = answer.get("diagnostics").and_then(Value::as_array).into_iter().flatten().filter_map(read_fault).collect();
    faults.extend(session.font().map(unknown_languages).unwrap_or_default());
    faults.extend(empty_rules(session, &before));
    let writes = Key::all(&before).any(|key| key.entry(&before).is_some_and(|entry| entry.automatic));
    let stale = writes
        && session.execute("font.features.update", &json!({})).is_ok()
        && session.font().is_ok_and(|font| codes(&font.features) != codes(&before));
    Ok(Checked { faults, stale })
}

/// The most rules of classes and features that are looked at for whether they match a glyph.
const MAX_RULES: usize = 200;

/// Where the rules `$[…]` stand in the code, in bytes; those in comments are left out.
fn rules_in(code: &str) -> Vec<std::ops::Range<usize>> {
    let (mut found, mut start, mut quoted, mut comment, mut before) = (Vec::new(), None, false, false, ' ');
    for (at, letter) in code.char_indices() {
        match (letter, start) {
            ('\n', _) => comment = false,
            _ if comment => {}
            ('#', None) => comment = true,
            ('[', None) if before == '$' => start = Some(at.saturating_sub(1)),
            ('"', Some(_)) => quoted = !quoted,
            (']', Some(from)) if !quoted => {
                found.push(from..at.saturating_add(1));
                start = None;
            }
            _ => {}
        }
        before = letter;
    }
    found
}

/// A warning at each rule that matches no glyph.
fn empty_rules(session: &mut Session, all: &Entries) -> Vec<Fault> {
    let codes = Key::all(all).filter_map(|key| key.entry(all).filter(|entry| !entry.disabled).map(|entry| (key, entry.code.clone())));
    let rules = codes.flat_map(|(key, code)| rules_in(&code).into_iter().map(move |range| (key.clone(), code.clone(), range)).collect::<Vec<_>>());
    let empty = rules.take(MAX_RULES).filter(|(_, code, range)| {
        let token = code.get(range.clone()).unwrap_or_default();
        let answer = session.query("font.features.evaluateToken", &json!({ "token": token }));
        answer.is_ok_and(|answer| answer.get("glyphs").and_then(Value::as_array).is_some_and(Vec::is_empty))
    });
    let fault = |(key, code, range): (Key, String, std::ops::Range<usize>)| Fault {
        entry: Some(key),
        error: false,
        words: "This rule matches no glyph".to_owned(),
        line: code.get(..range.start).map_or(0, |before| before.matches('\n').count().saturating_add(1)) as u64,
        range,
        fix: None,
    };
    empty.map(fault).collect()
}

/// A warning for each language code in the names of the glyphs that is no code of a language.
fn unknown_languages(font: &Font) -> Vec<Fault> {
    let mut seen = std::collections::BTreeSet::new();
    let forms = regional::forms(font).filter(|(.., tag)| language_name(tag).is_none());
    let first = forms.filter(|(.., tag)| seen.insert(*tag));
    let words = first.map(|(_, name, tag)| format!("{name}: no language has the code {tag}"));
    words.map(|words| Fault { entry: None, error: false, words, range: 0..0, line: 0, fix: None }).collect()
}

fn codes(all: &Entries) -> Vec<(&str, &str)> {
    Kind::ALL.into_iter().flat_map(|kind| kind.of(all)).map(|entry| (entry.name.as_str(), entry.code.as_str())).collect()
}

/// Opens the question `dialog`, which finds what it is about with the window.
pub fn ask(cx: &Cx<'_>, question: Question, dialog: &'static str) {
    cx.desk(move |_, stand| stand.question = Some(question));
    cx.open(dialog);
}

/// 23.4.7 Replace your code: the question before the app writes an entry again.
#[derive(Default)]
pub struct ReplaceCode {
    about: Option<Key>,
    hand: Hand,
}

impl Part for ReplaceCode {
    fn title(&mut self, cx: &Cx<'_>) -> Option<String> {
        if self.about.is_none() {
            let question = cx.stand.question.as_ref().filter(|question| question.command == AUTOMATIC);
            self.about = question.and_then(|question| Key::read(&question.params));
        }
        Some("Replace your code?".to_owned())
    }

    fn room(&self) -> Room {
        Room::Wide(QUESTION)
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let entry = self.about.as_ref().zip(cx.font()).and_then(|(key, font)| key.entry(&font.features));
        let lines: Vec<String> = entry.map(|entry| entry.code.trim_end().lines().map(str::to_owned).collect()).unwrap_or_default();
        CodeText::new("Your code", &lines).show(ui);
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if let Some(key) = self.about.take().filter(|_| button == "Replace") {
            self.hand.run(cx, AUTOMATIC, key.with(&[("automatic", json!(true))]));
        }
        true
    }
}
