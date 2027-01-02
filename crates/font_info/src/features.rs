//! 22.1.4 Features: features, classes and prefixes at the left; at the right the chosen one: what its rules do, and its code.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use egui::{Align, Align2, FontId, Layout, Rect, ScrollArea, Sense, Ui, UiBuilder, pos2, vec2};
use glyphcraft_kit::controls::{
    Face, button, check, clip_free, font_as, fresh, icon_button, icon_toggle, keys_free, list_row, no_cut, rename_field, words, words_as_in, words_in,
};
use glyphcraft_kit::dialog::QUESTION;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::features::EntryKind;
use glyphcraft_kit::engine::features::auto::is_generated;
use glyphcraft_kit::engine::features::registry;
use glyphcraft_kit::engine::language_name;
use glyphcraft_kit::engine::model::{Features as Entries, Font, Snippet};
use glyphcraft_kit::menu::{context_menu, menu_button, menu_line, menu_row};
use glyphcraft_kit::scrub::row_drag_given_up;
use glyphcraft_kit::state::Question;
use glyphcraft_kit::{Cx, Label, Look, Part, Room, Value, Way, fill, gap, icons, json, ours, own, size, t, told, told_as, way};
use glyphcraft_widgets::blocks::{CodeText, RuleExamples, Tabs};
use glyphcraft_widgets::code_place::{CodePlace, RuleAsked, show_rule};
use glyphcraft_widgets::fields::{Cursor, Line};
use glyphcraft_widgets::finder::{Choice, Finder};
use glyphcraft_widgets::{Asked, Beside, ChangedGlyphs, changed_sign};

use crate::code::{Code, Fault, Shown};
use crate::examples::{self, Examples};
use crate::find::Find;
use crate::forms::{self, Forms};
use crate::names::Names;
use crate::regional;
use crate::sheet::Hand;
use crate::sift::Sift;
use crate::take_in::{TakeIn, export};

const AUTOMATIC: &str = "font.features.setAutomatic";
const ROW: f32 = 32.0;
/// The list at the left, narrower in a narrow window, and the room around the page at its right.
const LIST: f32 = 246.0;
const LIST_NARROW: f32 = 200.0;
const NARROW: f32 = 560.0;
const AROUND: f32 = 20.0;
/// The name of the chosen entry.
const TITLE: f32 = 19.0;
/// The room for the note under the code.
const NOTE_LINES: usize = 4;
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
    /// How many languages have forms of their own.
    languages: usize,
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
    /// The included file that stands in the place of the chosen entry.
    file: Option<String>,
    /// The included files, and the text of the chosen one.
    files: Asked,
    file_text: Asked,
    snippets: Asked,
    /// The ready-made classes and how many glyphs each would hold.
    ready: Asked,
    examples: Examples,
    /// The entry whose examples are all shown.
    all_examples: Option<Key>,
}

impl Features {
    /// Whether code or a new name was typed that the font doesn't have yet.
    pub fn is_typing(&self) -> bool {
        self.code.is_typing() || self.naming.as_ref().is_some_and(|(key, typed)| *typed != key.name)
    }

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
            file: None,
            files: Asked::default(),
            file_text: Asked::default(),
            snippets: Asked::default(),
            ready: Asked::default(),
            examples: Examples::default(),
            all_examples: None,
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
        self.file = None;
        *self.next.borrow_mut() = Next { choose: Some(key), name: false, go: bytes.map(|bytes| (bytes, true)) };
    }

    /// Shows the page Languages with the forms of one letter.
    pub fn show_languages(&mut self, letter: String) {
        self.table = true;
        self.file = None;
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
            self.file = None;
        }
        if let Some((bytes, cursor)) = next.go {
            self.code.go_to(bytes, cursor);
        }
        let first = || self.order(all).next().or_else(|| Key::all(all).next());
        self.chosen = self.chosen.as_ref().and_then(|key| key.now(all)).or_else(first);
        self.also.retain(|key| key.entry(all).is_some());
        self.take_in.show(cx);
        self.keys(ui, cx, hand, all);
        // The last check stands until the next is there, and nothing is checked while someone types.
        let fresh = if self.code.is_typing() { None } else { self.checked.get(ui, cx, "", look_through) };
        let checked = fresh.or_else(|| self.checked.last(cx));
        let none = Checked { faults: Vec::new(), stale: false, languages: 0 };
        let checked = checked.as_deref().and_then(|checked| checked.as_ref().ok()).unwrap_or(&none);
        // The list and the page reach to the edges of the window's content.
        let room = ui.available_rect_before_wrap();
        let whole = Rect::from_min_max(room.min - vec2(gap::m(), gap::m()), room.max + vec2(gap::m(), 0.0));
        ui.allocate_rect(room, Sense::hover());
        ui.set_clip_rect(ui.clip_rect().union(whole));
        let edge = whole.left() + if whole.width() < NARROW { LIST_NARROW } else { LIST };
        let way = Way::of(whole);
        ui.painter().vline(way.x(edge - 0.5), whole.y_range(), Look::of(ui).rule());
        let list = way.rect(Rect::from_min_max(whole.min, pos2(edge, whole.bottom())).shrink(gap::s()));
        let mut side = ui.new_child(UiBuilder::new().id_salt("list").max_rect(list).layout(way::layout(Layout::top_down(Align::Min))));
        self.list(&mut side, cx, hand, all, checked);
        let page = way.rect(Rect::from_min_max(pos2(edge, whole.top()), whole.max).shrink2(vec2(AROUND, AROUND - gap::s())));
        let mut side = ui.new_child(UiBuilder::new().id_salt("page").max_rect(page).layout(way::layout(Layout::top_down(Align::Min))));
        if self.table {
            self.forms.show(&mut side, cx, hand);
        } else if let Some(name) = self.file.clone() {
            self.file_page(&mut side, cx, hand, &name, checked);
        } else {
            self.page(&mut side, cx, hand, all, checked);
        }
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
        !self.table && self.file.is_none() && (self.chosen.as_ref() == Some(key) || self.also.contains(key))
    }

    /// The entries as the list has them, those the search leaves out left out.
    fn order<'a>(&'a self, all: &'a Entries) -> impl Iterator<Item = Key> + 'a {
        let groups = [Kind::Feature, Kind::Class, Kind::Prefix];
        let keys = groups.into_iter().flat_map(move |kind| (0..kind.of(all).len()).filter_map(move |index| Key::at(kind, index, all)));
        keys.filter(|key| self.sift.has(key.kind, key.index))
    }

    /// ↑ and ↓, Copy and Paste for the list, while no field has the keys.
    fn keys(&mut self, ui: &Ui, cx: &Cx<'_>, hand: &Hand, all: &Entries) {
        if self.table || self.file.is_some() || !clip_free(ui) {
            return;
        }
        no_cut(ui);
        let (up, down) = ui.input(|input| (input.key_pressed(egui::Key::ArrowUp), input.key_pressed(egui::Key::ArrowDown)));
        if keys_free(ui) && (up || down) {
            let keys: Vec<Key> = self.order(all).collect();
            let now = keys.iter().position(|key| Some(key) == self.chosen.as_ref()).unwrap_or(0);
            let next = if up { now.checked_sub(1) } else { now.checked_add(1) };
            if let Some(next) = next.and_then(|next| keys.get(next)) {
                self.code.save(cx, hand);
                self.chosen = Some(next.clone());
                self.also.clear();
            }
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
            self.take_in.import(cx, hand, (ui.ctx().clone(), ui.ctx().viewport_id()));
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
            ui.add_space(gap::xs());
        }
        let height = (ui.available_height() - size::row(ROW) - size::control() - 2.0 * gap::s()).max(size::row(ROW));
        let room = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), height));
        let mut under = room.top();
        ScrollArea::vertical().id_salt("entries").auto_shrink(false).max_height(height).min_scrolled_height(height).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if heading(ui, "Features", |ui| icon_button(ui, "plus", "Add a feature", true)) {
                self.adding.open(ui);
            }
            self.rows(ui, cx, hand, Kind::Feature, all, checked);
            ui.add_space(gap::s());
            let mut class = None;
            heading(ui, "Classes", |ui| {
                menu_button(ui, "plus", "Add a class", true, |ui| {
                    if menu_row(ui, "New Empty Class", true) {
                        class = Some(None);
                    }
                    menu_line(ui);
                    // Those the app can write that have glyphs in this font.
                    let available = self.ready.get(ui, cx, "font.features.listAvailable", &json!({}));
                    let list = available.as_deref().and_then(|all| all.get("classes")).and_then(Value::as_array);
                    for ready in list.into_iter().flatten() {
                        let Some(name) = ready.get("name").and_then(Value::as_str) else { continue };
                        if ready.get("glyphs").and_then(Value::as_u64).unwrap_or(0) == 0 {
                            continue;
                        }
                        if menu_row(ui, own(name), !all.classes.iter().any(|class| class.name == name)) {
                            class = Some(Some(name.to_owned()));
                        }
                    }
                });
                false
            });
            match class {
                Some(Some(name)) => self.then_choose(cx, hand, "font.features.addClass", json!({"name": name, "automatic": true}), false),
                Some(None) => self.then_choose(cx, hand, "font.features.addClass", json!({}), true),
                None => {}
            }
            self.rows(ui, cx, hand, Kind::Class, all, checked);
            ui.add_space(gap::s());
            if heading(ui, "Prefix", |ui| icon_button(ui, "plus", "Add a prefix", true)) {
                self.then_choose(cx, hand, "font.features.addPrefix", json!({}), true);
            }
            self.rows(ui, cx, hand, Kind::Prefix, all, checked);
            ui.add_space(gap::s());
            self.file_list(ui, cx, hand, checked);
            self.languages_row(ui, cx, hand, checked.languages);
            under = ui.cursor().top();
        });
        // The rows have menus of their own.
        let ground = room.with_min_y(under.clamp(room.top(), room.bottom()));
        let ground = ui.interact(ground, ui.scope_id().with("ground"), Sense::click());
        let any = Key::all(all).next().is_some();
        context_menu(ui, &ground, "Features", |ui| self.file_rows(ui, cx, hand, any));
        ui.add_space(gap::s());
        ui.horizontal(|ui| {
            if icon_button(ui, "minus", "Delete", self.chosen.is_some() && !self.table && self.file.is_none()) {
                self.run(cx, hand, "font.features.remove", json!({"entries": self.targets()}));
            }
            ui.with_layout(way::from_end(Align::Center), |ui| {
                if button(ui, "Update") {
                    self.run(cx, hand, "font.features.update", json!({}));
                }
                // A font just opened can have code that is out of date, and nothing says which glyphs changed.
                let old = || checked.stale.then(|| "The code written by the app is out of date.".to_owned());
                if let Some(words) = self.changed.words(ui, cx).or_else(old) {
                    changed_sign(ui, &words);
                }
            });
        });
    }

    fn languages_row(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, count: usize) {
        let look = Look::of(ui);
        let (rect, response) = list_row(ui, "languages", self.table, size::row(ROW));
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, self.table, t("Languages")));
        let way = Way::of(rect);
        icons::paint(ui.painter(), way.pos(pos2(rect.left() + 0.5 * size::ICON, rect.center().y)), "language", size::ICON, look.quiet);
        words(ui, way.rect(rect.with_min_x(rect.left() + size::ICON + gap::s())), "Languages", look.text);
        if count > 0 {
            words_in(ui, rect, own(count.to_string()), FontId::monospace(size::SMALL), look.quiet, Align2::RIGHT_CENTER);
        }
        if response.clicked() && !self.table {
            self.code.save(cx, hand);
            self.table = true;
            self.file = None;
        }
    }

    /// The files the code includes, each a part of its own.
    fn file_list(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, checked: &Checked) {
        let look = Look::of(ui);
        let Some(answer) = self.files.get(ui, cx, "font.features.includedFiles", &json!({})) else { return };
        let Some(files) = answer.value.get("includes").and_then(Value::as_array) else { return };
        let named = |name: &str| files.iter().any(|file| file.get("include").and_then(Value::as_str) == Some(name));
        if self.file.as_deref().is_some_and(|name| !named(name)) {
            self.file = None;
        }
        if files.is_empty() {
            return;
        }
        heading(ui, "Files", |_| false);
        for (index, file) in files.iter().enumerate() {
            let Some(name) = file.get("include").and_then(Value::as_str) else { continue };
            let chosen = !self.table && self.file.as_deref() == Some(name);
            let (rect, response) = list_row(ui, ("file", index), chosen, size::row(ROW));
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, chosen, name));
            let way = Way::of(rect);
            let end = Rect::from_center_size(pos2(rect.right() - 0.5 * size::ICON, rect.center().y), vec2(size::ICON, size::row(ROW)));
            let sign = way.rect(end);
            let here = || checked.faults.iter().filter(|fault| fault.file.as_deref() == Some(name));
            let worst = here().find(|fault| fault.error).or_else(|| here().next());
            let unread = file.get("unread").and_then(Value::as_str);
            let changed = file.get("changed").and_then(Value::as_bool) == Some(true);
            let conflict = file.get("conflict").and_then(Value::as_bool) == Some(true);
            let mark = if let Some(fault) = worst {
                let (icon, ink) = if fault.error { ("error", look.bad) } else { ("warning", look.warn) };
                Some((icon, ink, fill!("Line {line}: {words}", line = fault.line, words = told_as(&fault.words)).shown().to_owned()))
            } else if let Some(why) = unread {
                Some(("error", look.bad, fill!("Not read: {why}", why = told_as(why)).shown().to_owned()))
            } else if conflict {
                Some(("warning", look.warn, t("Changed here and on disk").to_owned()))
            } else {
                None
            };
            if let Some((icon, ink, tip)) = mark {
                icons::paint(ui.painter(), sign.center(), icon, size::ICON, ink);
                ui.interact(sign, ui.scope_id().with(("file sign", index)), Sense::hover()).on_hover_text(tip);
            } else if changed {
                // The dot the window title has for unsaved changes.
                ui.painter().circle_filled(sign.center(), 3.5, look.text);
                ui.interact(sign, ui.scope_id().with(("file sign", index)), Sense::hover()).on_hover_text(t("Not written to the file yet"));
            }
            words(ui, way.rect(Rect::from_min_max(rect.min, pos2(end.left() - gap::s(), rect.bottom()))), own(name), look.text);
            if response.clicked() && !chosen {
                self.code.save(cx, hand);
                self.table = false;
                self.also.clear();
                self.file = Some(name.to_owned());
                ui.ctx().request_repaint();
            }
        }
        ui.add_space(gap::s());
    }

    /// The text of an included file, as the code of an entry is shown.
    fn file_page(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, name: &str, checked: &Checked) {
        let look = Look::of(ui);
        let Some(answer) = self.file_text.get(ui, cx, "font.features.includedFiles", &json!({ "include": name })) else { return };
        // The answer for the file chosen before can still stand here.
        let file = answer.value.get("includes").and_then(|list| list.get(0));
        let Some(file) = file.filter(|file| file.get("include").and_then(Value::as_str) == Some(name)) else { return };
        let text = |key: &str| file.get(key).and_then(Value::as_str);
        let (code, version) = (text("code").unwrap_or_default(), text("version").unwrap_or_default());
        let refused = text("unread").or_else(|| text("locked"));
        let row = vec2(ui.available_width(), size::control());
        ui.allocate_ui_with_layout(row, way::from_start(Align::Center), |ui| {
            let font = font_as(ui, Face::Bold, TITLE);
            let wide = ui.painter().layout_no_wrap(name.to_owned(), font, look.text).size().x.ceil();
            let (place, _) = ui.allocate_exact_size(vec2(wide.min(ui.available_width()), size::control()), Sense::hover());
            words_as_in(ui, place, own(name), Face::Bold, TITLE, look.text, Align2::LEFT_CENTER);
        });
        ui.add_space(gap::m());
        let key = Key { kind: Kind::Prefix, index: 0, name: name.to_owned() };
        let faults: Vec<Fault> = checked
            .faults
            .iter()
            .filter(|fault| fault.file.as_deref() == Some(name))
            .map(|fault| Fault { range: bytes_at(code, usize::try_from(fault.line).unwrap_or(0), fault.column), fix: None, ..fault.clone() })
            .collect();
        let faults: Vec<&Fault> = faults.iter().collect();
        let shown = Shown { key: &key, code, automatic: refused.is_some(), file: Some(version), faults: &faults, found: &[], here: false };
        let under = if refused.is_some() { size::control() + gap::s() } else { 0.0 };
        let height = (ui.available_height() - under).max(3.0 * size::control());
        ui.push_id(("file", name), |ui| self.code.show(ui, cx, hand, &shown, height));
        if let Some(why) = refused {
            ui.add_space(gap::s());
            let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
            words(ui, place, fill!("Can't be changed: {why}", why = told_as(why)), look.bad);
        }
    }

    fn rows(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, kind: Kind, all: &Entries, checked: &Checked) {
        let look = Look::of(ui);
        let entries = kind.of(all);
        let mut places: Vec<Rect> = Vec::with_capacity(entries.len());
        let mut dragged = None;
        for (index, entry) in entries.iter().enumerate() {
            if !self.sift.has(kind, index) {
                continue;
            }
            let key = Key { kind, index, name: entry.name.clone() };
            let chosen = self.is_chosen(&key);
            let (rect, response) = list_row(ui, (kind.id(), index), chosen, size::row(ROW));
            let shown = shown_name(kind, entry);
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, chosen, &entry.name));
            places.push(response.rect);

            // One sign: what is wrong with the code, else who writes it.
            let way = Way::of(rect);
            let end = Rect::from_center_size(pos2(rect.right() - 0.5 * size::ICON, rect.center().y), vec2(size::ICON, size::row(ROW)));
            let sign = way.rect(end);
            let here = || checked.faults.iter().filter(|fault| fault.entry.as_ref() == Some(&key));
            if let Some(worst) = here().find(|fault| fault.error).or_else(|| here().next()) {
                let click = ui.interact(sign, ui.scope_id().with((kind.id(), index, "fault")), Sense::click());
                let (icon, ink) = if worst.error { ("error", look.bad) } else { ("warning", look.warn) };
                icons::paint(ui.painter(), sign.center(), icon, size::ICON, ink);
                if click.on_hover_text(fill!("Line {line}: {words}", line = worst.line, words = told_as(&worst.words)).shown()).clicked() {
                    self.code.save(cx, hand);
                    *self.next.borrow_mut() = Next { choose: Some(key.clone()), name: false, go: Some((worst.range.clone(), true)) };
                }
            } else {
                let click = ui.interact(sign, ui.scope_id().with((kind.id(), index, "automatic")), Sense::click());
                let can = entry.automatic || is_generated(kind.engine(), &entry.name);
                icons::paint(ui.painter(), sign.center(), if entry.automatic { "refresh" } else { "tool-pencil" }, size::ICON, look.quiet);
                let tip = match (entry.automatic, can) {
                    (true, _) => "Written by the app. Click to write it yourself.",
                    (false, true) => "Your own code. Click to let the app write it.",
                    (false, false) => "Your own code.",
                };
                click.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::CheckBox, can, entry.automatic, fill!("Generate {name}", name = entry.name).shown())
                });
                if click.on_hover_text(t(tip)).clicked() && can {
                    self.set_automatic(cx, hand, &key, entry, !entry.automatic);
                }
            }

            let mut right = end.left() - gap::s();
            if kind == Kind::Feature && !entry.name.is_empty() {
                let font = FontId::monospace(size::SMALL);
                let wide = ui.painter().layout_no_wrap(entry.name.clone(), font.clone(), look.quiet).size().x.ceil();
                let tag = Rect::from_min_max(pos2(right - wide, rect.top()), pos2(right, rect.bottom()));
                words_in(ui, way.rect(tag), own(&entry.name), font, look.quiet, Align2::LEFT_CENTER);
                right = tag.left() - gap::s();
            }
            let name = way.rect(Rect::from_min_max(rect.min, pos2(right, rect.bottom())));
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
                words(ui, name, shown, if entry.disabled || entry.name.is_empty() { look.quiet } else { look.text });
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
            context_menu(ui, &response, own(&entry.name), |ui| {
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
        let Some(((from, dropped), pointer)) = dragged.filter(|_| !row_drag_given_up(ui)).zip(ui.input(|input| input.pointer.latest_pos())) else {
            return;
        };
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
            let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
            return words(ui, place, "No Features", look.quiet);
        };
        let Some(entry) = key.entry(all) else { return };
        ui.push_id(&key, |ui| {
            self.head(ui, cx, hand, &key, entry);
            if key.kind == Kind::Feature
                && let Some((command, params)) = self.names.show(ui, &key, entry)
            {
                self.run(cx, hand, command, params);
            }
            if key.kind == Kind::Feature {
                self.what_it_does(ui, cx, hand, &key, checked, !entry.automatic);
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
            let under = size::control() + gap::s() + if note { field.height() + gap::s() } else { 0.0 };
            let faults: Vec<&Fault> = checked.faults.iter().filter(|fault| fault.entry.as_ref() == Some(&key)).collect();
            let found = self.find.found(&key);
            let shown = Shown {
                key: &key,
                code: &entry.code,
                automatic: entry.automatic,
                file: None,
                faults: &faults,
                found: &found,
                here: self.find.is_open(),
            };
            let height = (ui.available_height() - under).max(3.0 * size::control());
            if let Some(fault) = self.code.show(ui, cx, hand, &shown, height) {
                self.repair(cx, hand, &key, &fault, &entry.code);
            }
            ui.add_space(gap::s());
            if note {
                // The button for the note has the same name.
                let typed = ui.push_id("note", |ui| field.show(ui, ui.available_width())).inner;
                self.note_cursor.take_if(|cursor| cursor.granted());
                if let Some(text) = typed {
                    self.run(cx, hand, "font.features.setNotes", key.with(&[("notes", json!(text))]));
                }
                ui.add_space(gap::s());
            }
            ui.horizontal(|ui| self.foot(ui, cx, hand, &key, entry, note, checked));
        });
    }

    /// The row of examples; a feature that only moves or spaces letters has none.
    fn what_it_does(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, key: &Key, checked: &Checked, own: bool) {
        let read = self.examples.get(ui, cx, key, self.code.is_typing());
        let said = read.as_ref().and_then(|read| read.as_ref().as_ref().ok()).map(|(_, said)| said);
        let drawn = said.map(|said| examples::drawn(cx, said, &checked.faults)).unwrap_or_default();
        let Some(said) = said.filter(|_| !drawn.is_empty()) else {
            // In code that is typed the room stays free: the first picture must not move what is typed.
            if own {
                ui.allocate_space(vec2(ui.available_width(), RuleExamples::HIGH));
                ui.add_space(gap::m());
            }
            return;
        };
        let em = cx.font().map_or(0.0, |font| f64::from(font.units_per_em));
        let open = self.all_examples.as_ref() == Some(key);
        let looked = RuleExamples { examples: &drawn, em, open }.show(ui);
        ui.add_space(gap::m());
        if looked.turned {
            self.all_examples = (!open).then(|| key.clone());
        }
        if let Some(one) = looked.chosen.and_then(|at| said.get(at)) {
            self.code.save(cx, hand);
            // The contextual alternates have a window of their own.
            if key.kind == Kind::Feature && one.key.name == "calt" {
                show_rule(ui, cx, RuleAsked::At { entry: one.key.json(), bytes: (one.bytes.start, one.bytes.end) });
                return;
            }
            *self.next.borrow_mut() = Next { choose: Some(one.key.clone()), name: false, go: Some((one.bytes.clone(), true)) };
            ui.ctx().request_repaint();
        }
    }

    fn head(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, key: &Key, entry: &Snippet) {
        let look = Look::of(ui);
        let row = vec2(ui.available_width(), size::control());
        ui.allocate_ui_with_layout(row, way::from_end(Align::Center), |ui| {
            if entry.automatic || is_generated(key.kind.engine(), &key.name) {
                let now = usize::from(!entry.automatic);
                if let Some(picked) = Tabs::new("Who writes the code", &["Automatic", "Own Code"], now).fitted().show(ui)
                    && picked != now
                {
                    self.set_automatic(cx, hand, key, entry, picked == 0);
                }
                ui.add_space(gap::m());
            }
            // A box takes all the room it is given.
            let words = ui.painter().layout_no_wrap(t("Active").to_owned(), FontId::proportional(size::WORDS), look.text).size().x.ceil();
            let on = ui.allocate_ui(vec2(words + size::ICON + 2.0 * gap::s(), size::control()), |ui| check(ui, "Active", !entry.disabled)).inner;
            if let Some(on) = on {
                self.run(cx, hand, "font.features.setDisabled", json!({"entries": [key.json()], "disabled": !on}));
            }
            ui.with_layout(way::from_start(Align::Center), |ui| {
                let name = shown_name(key.kind, entry);
                let tag = (key.kind == Kind::Feature && !key.name.is_empty()).then(|| {
                    let font = FontId::monospace(size::WORDS);
                    ui.painter().layout_no_wrap(key.name.clone(), font, look.text)
                });
                let chip = tag.as_ref().map_or(0.0, |tag| tag.size().x + 2.0 * gap::s() + gap::m());
                let font = font_as(ui, Face::Bold, TITLE);
                let wide = ui.painter().layout_no_wrap(name.shown().to_owned(), font, look.text).size().x.ceil();
                let wide = wide.min((ui.available_width() - chip - gap::s()).max(0.0));
                let (place, _) = ui.allocate_exact_size(vec2(wide, size::control()), Sense::hover());
                let ink = if key.name.is_empty() { look.quiet } else { look.text };
                words_as_in(ui, place, name, Face::Bold, TITLE, ink, Align2::LEFT_CENTER);
                if let Some(tag) = tag {
                    ui.add_space(gap::s());
                    let (chip, _) = ui.allocate_exact_size(tag.size() + vec2(2.0 * gap::s(), gap::s()), Sense::hover());
                    ui.painter().rect_filled(chip, size::RADIUS, look.band);
                    ui.painter().galley(chip.center() - 0.5 * tag.size(), tag, look.text);
                }
            });
        });
        ui.add_space(gap::m());
    }

    fn foot(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, key: &Key, entry: &Snippet, note: bool, checked: &Checked) {
        if icon_toggle(ui, "search", "Find and Replace", self.find.is_open()) {
            self.find.toggle();
        }
        let snippets = self.snippets.get(ui, cx, "font.features.listSnippets", &json!({}));
        let mut insert = None;
        menu_button(ui, "swap-code", "Snippets", !entry.automatic, |ui| {
            let Some(answer) = &snippets else { return };
            let titles = |of: &Value, name: &str| -> Vec<String> {
                let list = of.get(name).and_then(Value::as_array).into_iter().flatten();
                list.filter_map(|snippet| Some(snippet.get("title")?.as_str()?.to_owned())).collect()
            };
            for title in titles(answer, "builtIn") {
                if menu_row(ui, ours(&title), true) {
                    insert = Some(json!({"snippet": title}));
                }
            }
            for group in answer.get("groups").and_then(Value::as_array).into_iter().flatten() {
                let name = group.get("name").and_then(Value::as_str).unwrap_or_default();
                menu_line(ui);
                for title in titles(group, "snippets") {
                    if menu_row(ui, own(&title), true) {
                        insert = Some(json!({"snippet": title, "group": name}));
                    }
                }
            }
        });
        if let Some(snippet) = insert {
            self.code.save(cx, hand);
            self.insert_snippet(cx, hand, key, &snippet);
        }
        // A note that has words in it is always shown.
        if icon_toggle(ui, "tool-note", "Note", note) && entry.notes.is_empty() {
            self.note = !self.note;
            self.note_cursor = self.note.then(Cursor::default);
        }
        ui.with_layout(way::from_end(Align::Center), |ui| {
            let known = Some(key).filter(|key| key.kind == Kind::Feature).and_then(|key| registry::lookup(&key.name));
            if let Some(known) = known
                && icon_button(ui, "info", "Official Description", true)
            {
                ui.ctx().open_url(egui::OpenUrl::new_tab(known.spec_url()));
            }
            // What is wrong with no entry has no sign in the list.
            if let Some(fault) = checked.faults.iter().find(|fault| fault.entry.is_none() && fault.file.is_none()) {
                let ink = if fault.error { Look::of(ui).bad } else { Look::of(ui).warn };
                let (place, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
                words_in(ui, place, told_as(&fault.words), FontId::proportional(size::WORDS), ink, Align2::RIGHT_CENTER);
                response.on_hover_text(told(&fault.words));
            }
        });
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
    fn repair(&mut self, cx: &Cx<'_>, hand: &Hand, key: &Key, fault: &Fault, code: &str) {
        self.code.keep_cursor(code);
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
                name: format!("{}  {}", known.tag, ours(known.name)),
                also: known.name.to_owned(),
                what: if can(known.tag) { t("The app writes its rules from the names of the glyphs.") } else { t("You write its code.") }.to_owned(),
            })
            .collect();
        // Those the font has glyphs for come first.
        choices.sort_by_key(|choice| !can(&choice.key));
        let own = self.adding.query().trim();
        let is_tag = own.len() == 4 && own.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if is_tag && registry::lookup(own).is_none() && !all.features.iter().any(|entry| entry.name == own) {
            let what = t("A feature of your own. You write its code.").to_owned();
            choices.push(Choice { key: own.to_owned(), name: own.to_owned(), also: String::new(), what });
        }
        if let Some(tag) = self.adding.show(ui, "Add Feature", &choices) {
            let automatic = can(&tag);
            self.then_choose(cx, hand, "font.features.addFeature", json!({"tag": tag, "automatic": automatic}), false);
        }
    }
}

fn read_fault(found: &Value) -> Option<Fault> {
    // The message of a name the font lacks leaves the name out.
    let glyph = found.get("glyph").and_then(Value::as_str).map(|name| format!(": {name}")).unwrap_or_default();
    let text = |name: &str| found.get(name).and_then(Value::as_str);
    let place = |at: usize| found.get("range")?.get(at)?.as_u64().and_then(|at| usize::try_from(at).ok());
    Some(Fault {
        entry: found.get("entry").and_then(Key::read),
        error: text("severity") == Some("error"),
        file: text("file").map(str::to_owned),
        column: found.get("column").and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok()).unwrap_or(1),
        words: format!("{}{glyph}", text("message")?),
        range: place(0).unwrap_or(0)..place(1).unwrap_or(0),
        line: found.get("line").and_then(Value::as_u64).unwrap_or(0),
        fix: found.get("fixes").and_then(|fixes| fixes.get(0)?.as_str().map(str::to_owned)),
    })
}

/// Checks all the code of a copy of the font, and whether *Update* would write something else.
fn look_through(session: &mut Session) -> Result<Checked, String> {
    let before = session.font().map_err(|e| glyphcraft_kit::plain(&e))?.features.clone();
    let languages = session.font().map_or(0, forms::languages);
    if Key::all(&before).next().is_none() {
        return Ok(Checked { faults: Vec::new(), stale: false, languages });
    }
    // Only errors of a compiled font come with repairs. A font that can't be compiled still says whether its code is old.
    let _compiled = session.execute("font.features.compile", &json!({}));
    let answer = session.query("font.features.listErrors", &json!({})).map_err(|e| glyphcraft_kit::plain(&e))?;
    let mut faults: Vec<Fault> = answer.get("diagnostics").and_then(Value::as_array).into_iter().flatten().filter_map(read_fault).collect();
    faults.extend(session.font().map(unknown_languages).unwrap_or_default());
    faults.extend(empty_rules(session, &before));
    let writes = Key::all(&before).any(|key| key.entry(&before).is_some_and(|entry| entry.automatic));
    let stale = writes
        && session.execute("font.features.update", &json!({})).is_ok()
        && session.font().is_ok_and(|font| codes(&font.features) != codes(&before));
    Ok(Checked { faults, stale, languages })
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
        file: None,
        column: 1,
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
    words.map(|words| Fault { entry: None, file: None, error: false, words, range: 0..0, line: 0, column: 1, fix: None }).collect()
}

fn codes(all: &Entries) -> Vec<(&str, &str)> {
    Kind::ALL.into_iter().flat_map(|kind| kind.of(all)).map(|entry| (entry.name.as_str(), entry.code.as_str())).collect()
}

/// A gray heading of the list with what stands at its end; gives what that says.
fn heading(ui: &mut Ui, name: &'static str, add: impl FnOnce(&mut Ui) -> bool) -> bool {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), size::control()), way::from_end(Align::Center), |ui| {
        let pressed = add(ui);
        let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
        words_in(ui, place.shrink2(vec2(gap::s(), 0.0)), name, FontId::proportional(size::SMALL), Look::of(ui).quiet, Align2::LEFT_CENTER);
        pressed
    })
    .inner
}

/// What an entry is called: a class with its sign, a feature by the name its designer gave it, else by its official one.
fn shown_name(kind: Kind, entry: &Snippet) -> Label<'_> {
    if entry.name.is_empty() {
        return Label::from(NAMELESS);
    }
    match kind {
        Kind::Class => own(format!("@{}", entry.name)),
        Kind::Prefix => own(&entry.name),
        Kind::Feature => {
            let given = entry.labels.iter().find(|label| label.language == "dflt").map(|label| own(&label.value));
            given.or_else(|| registry::lookup(&entry.name).map(|known| Label::from(known.name))).unwrap_or_else(|| own(&entry.name))
        }
    }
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
    fn title(&mut self, cx: &Cx<'_>) -> Option<Label<'static>> {
        if self.about.is_none() {
            let question = cx.stand.question.as_ref().filter(|question| question.command == AUTOMATIC);
            self.about = question.and_then(|question| Key::read(&question.params));
        }
        Some(Label::from("Replace your code?"))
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
