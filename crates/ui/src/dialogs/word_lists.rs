//! Settings › Word Lists: the words that show a glyph in spacing, kerning and proofs. The lists stand above, each
//! language with its words' number; below are the words of the list one picks. The window with places lays the same out
//! in two columns (`prefs/lists.rs`). Every edit is a command of the engine
//! (`settings.*WordList*`) and holds at once, for every font on this computer.
//!
//! | Control | Does |
//! |---|---|
//! | a row | shows that list |
//! | Add List | adds a list of one's own and shows it |
//! | Remove List | deletes a list of one's own; a built-in one stays in the list and is no longer offered |
//! | Bring Back | gives a built-in list its own words back, and offers it again |
//! | Name | the name of a list of one's own |
//! | Words | the words, parted by spaces, line breaks or commas |

use std::borrow::Cow;

use craft::behavior::{Selection, SelectionChange, keyed};
use craft::ui::buttons::Button;
use craft::ui::contract::{Bind, CollectionEvent, Props as _, SelectMode, Show as _, ShowCollection as _, ShowContainer as _, Sizing};
use craft::ui::display::{Shade, Text};
use craft::ui::form::Field;
use craft::ui::layout_components::Row;
use craft::ui::list::{List, ListRow};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::style::TypeRole;
use craft::ui::text::TextField;
use egui::Ui;
use glyphcraft_engine::word_lists::{MAX_NAME_CHARS, MAX_WORD_CHARS, MAX_WORDS, WordList, all};
use serde_json::{Value, json};

use crate::app::notices::counted;
use crate::app::tongue::Tongue;
use crate::app::{GlyphCraftApp, Msg};

/// The section's id in `app.settings {section}`.
pub const SECTION: &str = "wordLists";
/// Rows of the list of lists that show at once.
const LIST_ROWS: u16 = 7;
/// Lines of the field with the words.
const LINES: usize = 6;
/// Most characters the field with the words takes.
const MAX_TEXT: usize = MAX_WORDS * (MAX_WORD_CHARS + 1);

craft::ui::words! {
    /// The words of the Word Lists section.
    pub struct WordListsWords {
        note: "glyphcraftWordLists.note" = "Words shown around the glyph you work on, in spacing, kerning and proofs. What you change here holds for every font on this computer.";
        lists: "glyphcraftWordLists.lists" = "Languages and lists";
        count: count "glyphcraftWordLists.count" = "{n} word" | "{n} words";
        /// `{count}`: how many words, such as `12 words`.
        changed: template "glyphcraftWordLists.changed" = "{count}, changed";
        removed: "glyphcraftWordLists.removed" = "removed";
        add: "glyphcraftWordLists.add" = "Add List";
        remove: "glyphcraftWordLists.remove" = "Remove List";
        restore: "glyphcraftWordLists.restore" = "Bring Back";
        restore_tip: "glyphcraftWordLists.restoreTip" = "The list as it came with GlyphCraft";
        name: "glyphcraftWordLists.name" = "Name";
        words: "glyphcraftWordLists.words" = "Words, with spaces between them";
        gone: "glyphcraftWordLists.gone" = "This list is not offered. Bring Back offers it again.";
        /// `{count}`: how many of the typed words were not taken.
        left_out: template "glyphcraftWordLists.leftOut" = "Words left out: {count}. A word has at most {longest} characters, a list at most {most} words.";
    }
}

/// What the section shows, copied from the app each pass.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WordListsModel {
    pub lists: Vec<WordList>,
    /// The place in `lists` of the one whose words show.
    pub shown: usize,
}

impl WordListsModel {
    /// The lists, read only while the section shows.
    pub fn of(app: &GlyphCraftApp, section: &str) -> WordListsModel {
        if section != SECTION {
            return WordListsModel::default();
        }
        let lists = all(app.session.settings());
        let shown = lists.iter().position(|l| l.id == app.view.settings.word_list).unwrap_or(0);
        WordListsModel { lists, shown }
    }
}

/// How a list is called: the language in English and in its own name, or the name the person gave it.
pub fn title(list: &WordList) -> String {
    if list.own_name.is_empty() || list.own_name == list.name { list.name.clone() } else { format!("{} – {}", list.name, list.own_name) }
}

/// What stands at the end of a list's row.
fn state(list: &WordList, words: &WordListsWords, t: &Tongue) -> String {
    if list.removed {
        return words.removed.as_str().to_string();
    }
    let count = counted(t, &words.count, list.words.len());
    if list.changed { words.changed.fill(&[("count", &count)]) } else { count }
}

/// The words of typed text: what stands between spaces, line breaks, commas and semicolons, within the limits, and how
/// many are beyond them.
pub fn read(text: &str) -> (Vec<&str>, usize) {
    let parts = text.split(|c: char| c.is_whitespace() || c.is_control() || c == ',' || c == ';');
    let (mut words, mut left_out) = (Vec::new(), 0usize);
    for word in parts.filter(|w| !w.is_empty()) {
        if words.len() < MAX_WORDS && word.chars().count() <= MAX_WORD_CHARS {
            words.push(word);
        } else {
            left_out = left_out.saturating_add(1);
        }
    }
    (words, left_out)
}

pub(super) fn show_list(id: &str) -> Msg {
    Msg::Shell(CommandRef::with_params("app.settings", json!({ "section": SECTION, "list": id })))
}

pub fn section(ui: &mut Ui, model: &WordListsModel, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<WordListsWords>();
    note(ui);
    lists(ui, model, LIST_ROWS, sent);
    if model.lists.get(model.shown).is_none() {
        return;
    }
    let _ = Row::new().show(ui, |ui, _| {
        add_remove(ui, model, &words, sent);
        bring_back(ui, model, &words, sent);
    });
    contents(ui, model, sent);
}

/// What the lists are for.
pub(super) fn note(ui: &mut Ui) {
    let words = Env::of(ui).words::<WordListsWords>();
    Text::new(words.note.clone()).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
}

/// The lists, at most `max_rows` rows at once.
pub(super) fn lists(ui: &mut Ui, model: &WordListsModel, max_rows: u16, sent: &mut Vec<Msg>) {
    let (words, t) = (Env::of(ui).words::<WordListsWords>(), Tongue::of(ui));
    let lists = &model.lists;
    let positions: Vec<usize> = (0..lists.len()).collect();
    let source = keyed(&positions, |at| *at).with_text(|at| Cow::Owned(lists.get(*at).map_or_else(String::new, title)));
    let mut picked = Selection::single(model.shown);
    let mut rows = List::<usize>::new(words.lists.clone()).max_rows(max_rows).select(SelectMode::Single).selection(Bind::bound(&mut picked));
    // The shown list comes into view when another one shows; after that one scrolls as one likes.
    let seen = ui.scope_id().with("shown word list");
    if ui.ctx().data(|data| data.get_temp::<usize>(seen)) != Some(model.shown) {
        ui.ctx().data_mut(|data| data.insert_temp(seen, model.shown));
        rows = rows.reveal(model.shown);
    }
    let out = rows.show_items(ui, &source, &mut |at, _| {
        let Some(list) = lists.get(*at) else { return ListRow::new("") };
        ListRow::new(title(list)).trailing(state(list, &words, &t))
    });
    for event in &out.events {
        if let CollectionEvent::Selection { change: SelectionChange::Set(keys), .. } = event
            && let Some(at) = keys.last()
            && *at != model.shown
            && let Some(list) = lists.get(*at)
        {
            sent.push(show_list(&list.id));
        }
    }
}

/// Add List and Remove List.
pub(super) fn add_remove(ui: &mut Ui, model: &WordListsModel, words: &WordListsWords, sent: &mut Vec<Msg>) {
    let Some(list) = model.lists.get(model.shown) else { return };
    if Button::new(words.add.clone()).show(ui).clicked() {
        sent.push(Msg::run("settings.addWordList", json!({})));
    }
    if Button::new(words.remove.clone()).enabled(!list.removed).show(ui).clicked() && !list.removed {
        sent.push(Msg::run("settings.removeWordList", json!({ "list": list.id })));
    }
}

/// Bring Back, for the shown list.
pub(super) fn bring_back(ui: &mut Ui, model: &WordListsModel, words: &WordListsWords, sent: &mut Vec<Msg>) {
    let Some(list) = model.lists.get(model.shown) else { return };
    let differs = list.changed || list.removed;
    if Button::new(words.restore.clone()).tooltip(words.restore_tip.clone()).enabled(differs).show(ui).clicked() && differs {
        sent.push(Msg::run("settings.resetWordLists", json!({ "list": list.id })));
    }
}

/// The name and the words of the shown list.
pub(super) fn contents(ui: &mut Ui, model: &WordListsModel, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<WordListsWords>();
    let Some(list) = model.lists.get(model.shown) else { return };
    if list.removed {
        Text::new(words.gone.clone()).shade(Shade::Muted).show(ui);
        return;
    }
    if !list.built_in {
        let mut name = None;
        Field::new(words.name.clone()).show(ui, |ui, _| {
            let field = TextField::new(words.name.clone(), Bind::given(list.name.clone())).select_on_focus().limit(MAX_NAME_CHARS);
            name = field.id_salt(("word list name", list.id.as_str())).show(ui).events.committed().cloned();
        });
        if let Some(name) = name.filter(|name| !name.trim().is_empty()) {
            sent.push(Msg::run("settings.setWordList", json!({ "list": list.id, "name": name.trim() })));
        }
    }
    let field = TextField::new(words.words.clone(), Bind::given(list.words.join(" "))).lines(LINES).limit(MAX_TEXT);
    let left_out_at = egui::Id::unique(("words left out", list.id.as_str()));
    if let Some(typed) = field.id_salt(("word list words", list.id.as_str())).sizing(Sizing::FillWidth).show(ui).events.committed() {
        let (typed, left_out) = read(typed);
        ui.ctx().data_mut(|data| data.insert_temp(left_out_at, left_out));
        // Text of which no word can be taken leaves the list as it is.
        if typed != list.words && (left_out == 0 || !typed.is_empty()) {
            sent.push(Msg::run("settings.setWordList", json!({ "list": list.id, "words": typed })));
        }
    }
    let left_out = ui.ctx().data(|data| data.get_temp::<usize>(left_out_at)).unwrap_or(0);
    if left_out > 0 {
        let [count, longest, most] = [left_out, MAX_WORD_CHARS, MAX_WORDS].map(|n| n.to_string());
        let said = words.left_out.fill(&[("count", &count), ("longest", &longest), ("most", &most)]);
        Text::new(said).role(TypeRole::Caption).show(ui);
    }
}

/// The section goes on with the list a command names. New words change nothing about what shows: they are often given by
/// the click that goes to another list.
pub fn after_run(app: &mut GlyphCraftApp, id: &str, reply: &Value) {
    if ["settings.addWordList", "settings.removeWordList", "settings.resetWordLists"].contains(&id)
        && let Some(list) = reply.get("list").and_then(Value::as_str)
    {
        app.view.settings.word_list = list.to_string();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    use craft::host::Host;
    use craft::ui::testing::Fixture;
    use egui::{Key, Modifiers};
    use glyphcraft_engine::Session;
    use serde_json::json;

    use super::{SECTION, WordListsModel, read, section, show_list};
    use crate::app::{APP, GlyphCraftApp, Msg};

    #[test]
    fn typed_text_becomes_words() {
        assert_eq!(read("Zug, Öl;\n  Tür\t\u{7} "), (vec!["Zug", "Öl", "Tür"], 0));
        assert_eq!(read(&format!("Zug {}", "a".repeat(65))), (vec!["Zug"], 1));
    }

    /// The section shows the list a command names; words typed there and the buttons change that list.
    #[test]
    fn the_shown_list_is_edited_and_brought_back() {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        app.run_now(show_list("de"), false).unwrap();
        assert!(app.run_now(show_list("xx"), false).is_err());
        let model = WordListsModel::of(&app, SECTION);
        assert_eq!(model.lists.get(model.shown).map(|l| l.name.as_str()), Some("German"));

        let posted = Rc::new(RefCell::new(Vec::<Msg>::new()));
        let seen = Rc::clone(&posted);
        let mut fixture = Fixture::new(move |ui| {
            let mut sent = Vec::new();
            section(ui, &model, &mut sent);
            seen.borrow_mut().extend(sent);
        });
        fixture.settle();
        let field = fixture.by_label("Words, with spaces between them").expect("the field with the words");
        fixture.click(&field).key(Key::A, Modifiers::COMMAND).type_text("Zug Tür");
        // Clicking Add List takes the focus from the field, which gives its words first.
        let add = fixture.by_label("Add List").expect("Add List");
        fixture.click(&add).settle();
        let edit = Msg::run("settings.setWordList", json!({"list": "de", "words": ["Zug", "Tür"]}));
        assert_eq!(*posted.borrow(), vec![edit.clone(), Msg::run("settings.addWordList", json!({}))]);

        app.run_now(show_list("pl"), false).unwrap();
        app.run_now(edit, false).unwrap();
        assert_eq!(app.view.settings.word_list, "pl", "the words given on the way to another list do not lead back");
        app.run_now(Msg::run("settings.addWordList", json!({})), false).unwrap();
        let model = WordListsModel::of(&app, SECTION);
        assert!(model.lists.iter().any(|l| l.id == "de" && l.changed && l.words == ["Zug", "Tür"]));
        assert_eq!(model.lists.get(model.shown).map(|l| l.name.as_str()), Some("New List"), "the added list shows");
    }
}
