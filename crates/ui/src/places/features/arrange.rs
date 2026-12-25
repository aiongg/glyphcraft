//! What one does with the entries of the left pane: choosing several, their order, their names, and the menu of a right
//! click.

use std::sync::Arc;

use craft::ui::contract::overlay::Anchor;
use craft::ui::contract::{Bind, Entry as Choice, Props as _, ShowContainer as _};
use craft::ui::menu::{Menu, entry_rows};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::WordSet as _;
use craft::ui::runtime::focus::{self, FocusTarget};
use egui::{Modifiers, Pos2, Response, Ui};
use serde_json::{Value, json};

use super::due::{self, Due};
use super::included::FILES;
use super::list::name_of;
use super::{FeaturesPlace, FeaturesWords, WISH, add};
use crate::app::models::font_features::{EntryRow, FeaturesModel};
use crate::places::follow::Then;
use crate::places::kit::controls::shortcut;
use crate::places::proof::effects;
use crate::places::used::{self, Thing};
use crate::places::{Ask, PlaceCx};
use crate::shell::font_info_tabs::{EntryKey, EntryKind, PASTE_ENTRIES, select_entries};

craft::ui::words! {
    /// The words of the left pane.
    pub struct PaneWords {
        suggested: "glyphcraftFeaturesPane.suggested" = "Suggested";
        lists: "glyphcraftFeaturesPane.lists" = "Glyph lists";
        shared: "glyphcraftFeaturesPane.shared" = "Shared code";
        find: "glyphcraftFeaturesPane.find" = "Find Feature";
        nothing: "glyphcraftFeaturesPane.nothing" = "Nothing found";
        none: "glyphcraftFeaturesPane.none" = "No features";
        reading: "glyphcraftFeaturesPane.reading" = "Reading files…";
        not_read: "glyphcraftFeaturesPane.notRead" = "Files not read";
        add: "glyphcraftFeaturesPane.add" = "Add Feature…";
        /// The plus of a suggested feature.
        add_this: "glyphcraftFeaturesPane.addThis" = "Add Feature";
        add_shared: "glyphcraftFeaturesPane.addShared" = "Add Shared Code";
        add_list: "glyphcraftFeaturesPane.addList" = "Add Glyph List";
        remove: "glyphcraftFeaturesPane.remove" = "Delete Feature";
        exported: "glyphcraftFeaturesPane.exported" = "Exported";
        not_exported: "glyphcraftFeaturesPane.notExported" = "Not exported";
        /// The signs of a row.
        wrong: "glyphcraftFeaturesPane.wrong" = "Error in the code";
        outdated: "glyphcraftFeaturesPane.outdated" = "Out of date";
        /// The field over a name.
        name: "glyphcraftFeaturesPane.name" = "New name";
        /// The menu of the pane. Update changes and takes out what the app writes, and adds nothing.
        more: "glyphcraftFeaturesPane.more" = "Panel Menu";
        update_all: "glyphcraftFeaturesPane.updateAll" = "Update All Features";
        import: "glyphcraftFeaturesPane.import" = "Import Features…";
        export: "glyphcraftFeaturesPane.export" = "Export Features…";
        /// The menu of a right click.
        menu: "glyphcraftFeaturesPane.menu" = "Feature Menu";
        rename: "glyphcraftFeaturesPane.rename" = "Rename";
        turn_off: "glyphcraftFeaturesPane.turnOff" = "Exclude from Export";
        turn_on: "glyphcraftFeaturesPane.turnOn" = "Include in Export";
        update: "glyphcraftFeaturesPane.update" = "Update";
        up: "glyphcraftFeaturesPane.up" = "Move Up";
        down: "glyphcraftFeaturesPane.down" = "Move Down";
        copy: "glyphcraftFeaturesPane.copy" = "Copy";
        paste: "glyphcraftFeaturesPane.paste" = "Paste";
        delete: "glyphcraftFeaturesPane.delete" = "Delete";
    }
}

/// The groups as they stand in the pane.
pub const KINDS: [EntryKind; 3] = [EntryKind::Feature, EntryKind::Class, EntryKind::Prefix];
/// What the section of the features one can add is called where the window keeps folded ones.
pub const SUGGESTED: &str = "features.suggested";

/// The same for the section of a group; the features have none and stay open.
pub const fn section(kind: EntryKind) -> Option<&'static str> {
    match kind {
        EntryKind::Feature => None,
        EntryKind::Class => Some("features.lists"),
        EntryKind::Prefix => Some("features.shared"),
    }
}

/// What the answer to a new entry is called.
const ADDED: &str = "entry added";

/// A name that is typed over.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub key: EntryKey,
    /// The field does not have the keyboard yet.
    pub fresh: bool,
}

/// Rows that are dragged to another place of their group.
#[derive(Clone, Debug, PartialEq)]
pub struct Drag {
    pub kind: EntryKind,
    pub moved: Vec<usize>,
}

/// What the pane keeps between passes.
#[derive(Default)]
pub struct Pane {
    /// What one looks for.
    pub find: String,
    /// The field of it wants the keyboard: for so many passes.
    pub wish: u8,
    /// The field shows.
    pub finding: bool,
    pub due: Due,
    pub edit: Option<Edit>,
    pub drag: Option<Drag>,
    /// The entry to scroll to.
    pub reveal: Option<EntryKey>,
    /// The menu of the chosen entry was asked for by a key.
    pub ask_menu: bool,
    /// Where the menu of a right click hangs, and the entries it is for.
    menu: Option<(Pos2, Vec<EntryKey>)>,
}

impl Pane {
    /// Another font is in front, which may have entries with the same names in the same places.
    pub fn another_font(&mut self) {
        (self.edit, self.drag, self.reveal, self.menu) = (None, None, None, None);
        self.ask_menu = false;
    }

    pub fn searching(&self) -> bool {
        !self.find.trim().is_empty()
    }

    /// Whether the search finds something called one of `names`. A list of letters is found with its @ too.
    pub fn finds(&self, names: &[&str]) -> bool {
        let wanted = self.find.trim().trim_start_matches('@').to_lowercase();
        wanted.is_empty() || names.iter().any(|n| n.to_lowercase().contains(&wanted))
    }
}

/// A row one can choose.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Entry(EntryKey),
    /// A feature that is no entry.
    Filed(String),
    /// An included file.
    File(String),
}

/// What a press in the pane does.
pub enum Act {
    Choose(EntryKey, Modifiers),
    Filed(String),
    File(String),
    Switch(EntryKey, bool),
    /// Adds the feature the font has the shapes for.
    Add(String),
    /// The plus of a group.
    New(EntryKind),
    /// Takes the chosen entries out of the font.
    Remove,
    /// The row of the pane's menu.
    More(&'static str),
    Rename(EntryKey),
    /// The field over a name got the keyboard, gave a name, or lost the keyboard.
    Typing,
    Typed(EntryKey, String),
    Left,
    Drag(EntryKey),
    /// The dragged rows were let go in front of the row that is there now.
    Drop(usize),
    Menu(EntryKey, Pos2),
}

/// What the menu of a right click does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Do {
    Rename,
    /// Off, or on again.
    Off(bool),
    Update,
    Up,
    Down,
    Copy,
    Paste,
    Delete,
}

/// The order of `count` rows once those at `moved` stand together in front of the row now at `slot`; `None` when that is
/// the order they have.
pub fn reordered(count: usize, moved: &[usize], slot: usize) -> Option<Vec<usize>> {
    let mut moved: Vec<usize> = moved.iter().copied().filter(|i| *i < count).collect();
    moved.sort_unstable();
    moved.dedup();
    let (before, after): (Vec<usize>, Vec<usize>) = (0..count).filter(|i| moved.binary_search(i).is_err()).partition(|i| *i < slot);
    let order: Vec<usize> = before.into_iter().chain(moved).chain(after).collect();
    order.iter().enumerate().any(|(now, was)| now != *was).then_some(order)
}

/// What is chosen after a press on `key`: with Cmd (Ctrl) it comes to the others or leaves them, with Shift all from the
/// first chosen one to it are. The last one is the one that shows.
pub fn chosen_after(rows: &[Row], chosen: &[EntryKey], key: &EntryKey, mods: Modifiers) -> Vec<EntryKey> {
    let place = |k: &EntryKey| rows.iter().position(|r| matches!(r, Row::Entry(e) if e == k));
    if mods.shift
        && let Some((from, to)) = chosen.first().and_then(place).zip(place(key))
    {
        let between = rows.iter().take(from.max(to).saturating_add(1)).skip(from.min(to));
        let mut out: Vec<EntryKey> = between.filter_map(|r| if let Row::Entry(e) = r { Some(e.clone()) } else { None }).collect();
        if from > to {
            out.reverse();
        }
        return out;
    }
    if mods.command {
        let mut out = chosen.to_vec();
        match out.iter().position(|k| k == key) {
            Some(at) if out.len() > 1 => {
                out.remove(at);
            }
            Some(_) => {}
            None => out.push(key.clone()),
        }
        return out;
    }
    vec![key.clone()]
}

pub fn entries(keys: &[EntryKey]) -> Value {
    Value::Array(keys.iter().map(|k| Value::Object(k.params())).collect())
}

fn row_of<'a>(model: &'a FeaturesModel, key: &EntryKey) -> Option<&'a EntryRow> {
    model.groups.iter().find(|g| g.kind == key.kind)?.entries.get(key.index).filter(|r| r.name == key.name)
}

impl FeaturesPlace {
    /// What can be chosen in the pane, from its top to its bottom.
    fn rows(&self, model: &FeaturesModel, cx: &PlaceCx<'_>, words: &FeaturesWords) -> Vec<Row> {
        let mut out = Vec::new();
        for kind in KINDS.into_iter().filter(|k| self.pane.searching() || section(*k).is_none_or(|id| !(cx.folded)(id))) {
            for group in model.groups.iter().filter(|g| g.kind == kind) {
                for (index, row) in group.entries.iter().enumerate() {
                    if self.finds_entry(kind, row, index, cx, words) {
                        out.push(Row::Entry(EntryKey { kind, name: row.name.clone(), index }));
                    }
                }
            }
            if kind == EntryKind::Feature {
                let filed = self
                    .files
                    .list
                    .iter()
                    .filter(|f| self.pane.finds(&[f.tag.as_str(), effects::name(&f.tag), &effects::name_in(&cx.app.tongue, &f.tag)]));
                out.extend(filed.map(|f| Row::Filed(f.tag.clone())));
            }
        }
        if self.pane.searching() || !(cx.folded)(FILES) {
            let files = self.included.list.iter().map(|l| &l.file.name).filter(|name| self.pane.finds(&[name.as_str()]));
            out.extend(files.map(|name| Row::File(name.clone())));
        }
        out
    }

    /// Whether the search leaves an entry: by its tag or name, its usual name, and the name it has in this font.
    pub(super) fn finds_entry(&self, kind: EntryKind, row: &EntryRow, index: usize, cx: &PlaceCx<'_>, words: &FeaturesWords) -> bool {
        !self.pane.searching() || self.pane.finds(&[row.name.as_str(), row.title.as_str(), name_of(cx, kind, row, index, words).as_str()])
    }

    /// The chosen entries; none while a feature is chosen that is no entry, or a file shows.
    pub(super) fn chosen<'a>(&self, model: &'a FeaturesModel) -> &'a [EntryKey] {
        if self.elsewhere() { &[] } else { &model.selected }
    }

    /// Chooses the row after or before the chosen one; past the ends it stays. Gives the entries that are chosen then.
    pub(super) fn next(&mut self, by: isize, cx: &mut PlaceCx<'_>, words: &FeaturesWords) -> Vec<EntryKey> {
        let model = self.model(cx);
        let rows = self.rows(&model, cx, words);
        let now = match (&self.included.open, &self.files.chosen) {
            (Some(name), _) => rows.iter().position(|r| matches!(r, Row::File(n) if n == name)),
            (None, Some(tag)) => rows.iter().position(|r| matches!(r, Row::Filed(t) if t == tag)),
            (None, None) => model.selected.last().and_then(|key| rows.iter().position(|r| matches!(r, Row::Entry(e) if e == key))),
        };
        match now.map_or(Some(0), |i| i.checked_add_signed(by)).and_then(|index| rows.get(index)) {
            Some(Row::Entry(key)) => {
                self.choose(std::slice::from_ref(key), cx);
                vec![key.clone()]
            }
            Some(Row::Filed(tag)) => {
                self.choose_filed(tag.clone(), cx);
                Vec::new()
            }
            Some(Row::File(name)) => {
                self.open_file(name.clone(), None, cx);
                Vec::new()
            }
            None => self.chosen(&model).to_vec(),
        }
    }

    /// Chooses `keys` and scrolls to the last of them, which shows.
    pub(super) fn choose(&mut self, keys: &[EntryKey], cx: &mut PlaceCx<'_>) {
        if let Some(key) = keys.last() {
            self.rules.leave_for(key);
        }
        self.show_entries(keys, cx);
    }

    /// Shows the entries `keys`, with no pick of the person: a rule that is changed stays.
    pub(super) fn show_entries(&mut self, keys: &[EntryKey], cx: &mut PlaceCx<'_>) {
        self.leave_file(cx);
        self.files.chosen = None;
        self.pane.reveal = keys.last().cloned();
        cx.edit(select_entries(keys));
    }

    /// Puts the entries at `moved` in front of the one now at `slot`.
    fn put(&mut self, kind: EntryKind, moved: &[usize], slot: usize, cx: &mut PlaceCx<'_>) {
        let features = Arc::clone(&cx.view.doc.font.features);
        let group = kind.group(&features);
        let Some(order) = reordered(group.len(), moved, slot) else { return };
        let at = |(index, was): (usize, &usize)| {
            let entry = group.get(*was).filter(|_| moved.contains(was))?;
            Some(EntryKey { kind, name: entry.name.clone(), index })
        };
        let keys: Vec<EntryKey> = order.iter().enumerate().filter_map(at).collect();
        cx.run("font.features.reorder", json!({ "kind": kind.name(), "order": order }));
        self.choose(&keys, cx);
    }

    /// Moves `keys` one place up or down in their group. A place among the rows a search found is none in the group.
    fn shift(&mut self, keys: &[EntryKey], up: bool, cx: &mut PlaceCx<'_>) {
        let Some(kind) = one_kind(keys).filter(|_| !self.pane.searching()) else { return };
        let moved: Vec<usize> = keys.iter().map(|k| k.index).collect();
        let slot = if up { moved.iter().min().and_then(|i| i.checked_sub(1)) } else { moved.iter().max().map(|i| i.saturating_add(2)) };
        if let Some(slot) = slot {
            self.put(kind, &moved, slot, cx);
        }
    }

    /// Moves the chosen entries, by a key.
    pub(super) fn shift_chosen(&mut self, up: bool, cx: &mut PlaceCx<'_>) {
        let model = self.model(cx);
        let keys = self.chosen(&model).to_vec();
        self.shift(&keys, up, cx);
    }

    /// Opens the field over the name of the chosen entry, by a key.
    pub(super) fn rename_chosen(&mut self, cx: &mut PlaceCx<'_>) {
        let model = self.model(cx);
        if let Some(key) = self.chosen(&model).last().cloned() {
            self.rename(key, cx);
        }
    }

    fn rename(&mut self, key: EntryKey, cx: &mut PlaceCx<'_>) {
        if let Some(section) = section(key.kind).filter(|id| (cx.folded)(id)) {
            cx.asks.push(Ask::Fold { section, folded: false });
        }
        self.pane.reveal = Some(key.clone());
        self.pane.edit = Some(Edit { key, fresh: true });
    }

    /// Opens the menu of the chosen entries, by a key.
    pub(super) fn ask_menu(&mut self, cx: &mut PlaceCx<'_>) {
        let model = self.model(cx);
        self.pane.reveal = self.chosen(&model).last().cloned();
        self.pane.ask_menu = self.pane.reveal.is_some();
    }

    /// Shows the field one looks for something with.
    pub(super) fn look_for(&mut self) {
        self.pane.wish = WISH;
        self.pane.finding = true;
    }

    /// Does what was pressed in the pane.
    pub(super) fn act(&mut self, act: Act, model: &FeaturesModel, ui: &Ui, cx: &mut PlaceCx<'_>, words: &FeaturesWords) {
        match act {
            Act::Choose(key, mods) => {
                let rows = if mods.shift { self.rows(model, cx, words) } else { Vec::new() };
                let keys = chosen_after(&rows, self.chosen(model), &key, mods);
                self.leave_file(cx);
                self.files.chosen = None;
                if !keys.is_empty() {
                    used::picks(ui.ctx(), Thing::of(&keys));
                }
                cx.edit(select_entries(&keys));
                to_paper(ui, cx);
            }
            Act::Filed(tag) => {
                self.choose_filed(tag, cx);
                to_paper(ui, cx);
            }
            Act::File(name) => {
                self.open_file(name, None, cx);
                to_paper(ui, cx);
            }
            Act::Switch(key, disabled) => {
                cx.run("font.features.setDisabled", json!({ "entries": entries(&[key]), "disabled": disabled }));
            }
            Act::Add(tag) => {
                let command = CommandRef::with_params("font.features.addFeature", json!({ "tag": tag, "automatic": true }));
                cx.run_then("", command, Then::Feature);
            }
            Act::New(EntryKind::Feature) => add(cx),
            Act::New(EntryKind::Prefix) => cx.ask(ADDED, "font.features.addPrefix", json!({})),
            Act::New(EntryKind::Class) => cx.ask(ADDED, "font.features.addClass", json!({})),
            Act::Remove => {
                let keys = self.chosen(model);
                if !keys.is_empty() {
                    cx.run("font.features.remove", json!({ "entries": entries(keys) }));
                }
            }
            Act::More("import") => cx.fire(CommandRef::new("file.importFeatures")),
            Act::More("export") => cx.fire(CommandRef::new("file.exportFeatures")),
            Act::More("paste") => cx.edit(CommandRef::new(PASTE_ENTRIES)),
            Act::More("find") => self.look_for(),
            Act::More(_) => cx.run(due::UPDATE, due::params()),
            Act::Rename(key) => self.rename(key, cx),
            Act::Typing => {
                if let Some(edit) = &mut self.pane.edit {
                    edit.fresh = false;
                }
            }
            Act::Typed(key, name) => {
                self.pane.edit = None;
                let name = name.trim();
                if !name.is_empty() && name != key.name {
                    cx.run("font.features.rename", key.with(&[("newName", json!(name)), ("updateFeatureCode", json!(true))]));
                }
            }
            Act::Left => self.pane.edit = None,
            Act::Drag(key) => {
                let chosen = self.chosen(model);
                let moved =
                    if chosen.contains(&key) { chosen.iter().filter(|k| k.kind == key.kind).map(|k| k.index).collect() } else { vec![key.index] };
                self.pane.drag = Some(Drag { kind: key.kind, moved });
            }
            Act::Drop(slot) => {
                if let Some(drag) = self.pane.drag.take() {
                    self.put(drag.kind, &drag.moved, slot, cx);
                }
            }
            Act::Menu(key, at) => {
                let keys = if self.chosen(model).contains(&key) {
                    model.selected.clone()
                } else {
                    self.leave_file(cx);
                    self.files.chosen = None;
                    cx.edit(select_entries(std::slice::from_ref(&key)));
                    vec![key]
                };
                self.pane.menu = Some((at, keys));
            }
        }
        ui.ctx().request_repaint();
    }

    /// The menu of a right click. `opener` is the room of the pane.
    pub(super) fn entry_menu(&mut self, ui: &mut Ui, opener: &Response, model: &FeaturesModel, cx: &mut PlaceCx<'_>, words: &PaneWords) {
        let Some((at, keys)) = self.pane.menu.clone() else { return };
        let rows: Vec<&EntryRow> = keys.iter().filter_map(|k| row_of(model, k)).collect();
        if rows.is_empty() {
            self.pane.menu = None;
            return;
        }
        let entry = |what: Do, text: &str| Choice::new(what, text.to_string());
        let key = |keys: &str| shortcut(ui.ctx(), keys);
        let mut list = Vec::new();
        if keys.len() == 1 {
            list.push(entry(Do::Rename, words.rename.as_str()).shortcut("F2"));
        }
        let some_on = rows.iter().any(|r| !r.disabled);
        list.push(entry(Do::Off(some_on), if some_on { words.turn_off.as_str() } else { words.turn_on.as_str() }));
        if rows.iter().any(|r| r.automatic) {
            list.push(entry(Do::Update, words.update.as_str()));
        }
        if one_kind(&keys).is_some() && !self.pane.searching() {
            list.extend([
                Choice::separator(),
                entry(Do::Up, words.up.as_str()).shortcut(key("Alt ↑")),
                entry(Do::Down, words.down.as_str()).shortcut(key("Alt ↓")),
            ]);
        }
        list.extend([Choice::separator(), entry(Do::Copy, words.copy.as_str()), entry(Do::Paste, words.paste.as_str())]);
        list.extend([Choice::separator(), entry(Do::Delete, words.delete.as_str())]);
        let mut open = true;
        let shown = Menu::context(words.menu.as_str().to_string(), opener)
            .id_salt("features.entry")
            .anchor(Anchor::Point(at))
            .open(Bind::bound(&mut open))
            .show(ui, |ui, _| entry_rows(ui, &list).and_then(|i| list.get(i)).and_then(Choice::value).copied());
        let picked = shown.inner.flatten();
        if picked.is_some() || !open || shown.output.closed.is_some() {
            self.pane.menu = None;
        }
        match picked {
            Some(Do::Rename) => {
                if let Some(key) = keys.into_iter().next() {
                    self.rename(key, cx);
                }
            }
            Some(Do::Off(off)) => cx.run("font.features.setDisabled", json!({ "entries": entries(&keys), "disabled": off })),
            Some(Do::Update) => {
                let mut written: Vec<&EntryKey> = keys.iter().filter(|k| row_of(model, k).is_some_and(|r| r.automatic)).collect();
                if written.len() > 1 {
                    let step = |k: &EntryKey| json!({ "command": "font.features.updateEntry", "params": k.params() });
                    let steps: Vec<Value> = written.into_iter().map(step).collect();
                    cx.run("command.batch", json!({ "label": PaneWords::english().update.as_str(), "steps": steps }));
                } else if let Some(key) = written.pop() {
                    cx.run("font.features.updateEntry", Value::Object(key.params()));
                }
            }
            Some(Do::Up) => self.shift(&keys, true, cx),
            Some(Do::Down) => self.shift(&keys, false, cx),
            Some(Do::Copy) => cx.run("font.features.copyEntries", json!({ "entries": entries(&keys) })),
            Some(Do::Paste) => cx.edit(CommandRef::new(PASTE_ENTRIES)),
            Some(Do::Delete) => cx.run("font.features.remove", json!({ "entries": entries(&keys) })),
            None => {}
        }
    }

    /// Takes the answer to a new entry: it is chosen and gets the field over its name. `false` when the answer is for
    /// something else.
    pub(super) fn pane_answer(&mut self, tag: &str, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) -> bool {
        if tag != ADDED {
            return false;
        }
        if let Some(key) = out.as_ref().ok().and_then(EntryKey::from_json) {
            self.pane.find.clear();
            self.choose(std::slice::from_ref(&key), cx);
            self.rename(key, cx);
        }
        true
    }

    /// Drops a field over a name whose entry is gone.
    pub(super) fn check_edit(&mut self, model: &FeaturesModel) {
        if self.pane.edit.as_ref().is_some_and(|e| row_of(model, &e.key).is_none()) {
            self.pane.edit = None;
        }
    }
}

/// The group all of `keys` belong to.
fn one_kind(keys: &[EntryKey]) -> Option<EntryKind> {
    let kind = keys.first()?.kind;
    keys.iter().all(|k| k.kind == kind).then_some(kind)
}

/// Gives the keyboard back to the paper, so that the keys of the place work after a press in the pane.
fn to_paper(ui: &Ui, cx: &PlaceCx<'_>) {
    let _ = focus::request(ui.ctx(), FocusTarget::Id(cx.slot.with("canvas")));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_land_where_the_line_shows_and_one_that_stays_is_no_change() {
        assert_eq!(reordered(4, &[0], 3), Some(vec![1, 2, 0, 3]));
        assert_eq!(reordered(4, &[3], 0), Some(vec![3, 0, 1, 2]));
        assert_eq!(reordered(4, &[2, 0], 4), Some(vec![1, 3, 0, 2]), "several keep their order");
        for (moved, slot) in [(vec![1], 1), (vec![1], 2), (vec![3], 9), (vec![7], 0), (vec![], 2)] {
            assert_eq!(reordered(4, &moved, slot), None, "{moved:?} to {slot}");
        }
    }

    #[test]
    fn a_press_with_shift_or_cmd_chooses_several() {
        let key = |i: usize| EntryKey { kind: EntryKind::Class, name: format!("L{i}"), index: i };
        let rows: Vec<Row> = (0..5).map(|i| Row::Entry(key(i))).collect();
        let shift = Modifiers { shift: true, ..Modifiers::NONE };
        assert_eq!(chosen_after(&rows, &[key(3)], &key(1), shift), [key(3), key(2), key(1)], "the pressed one is last");
        assert_eq!(chosen_after(&rows, &[key(1), key(4)], &key(1), Modifiers::COMMAND), [key(4)]);
        assert_eq!(chosen_after(&rows, &[key(1)], &key(1), Modifiers::COMMAND), [key(1)], "one stays chosen");
        assert_eq!(chosen_after(&rows, &[key(1), key(4)], &key(2), Modifiers::NONE), [key(2)]);
    }
}
