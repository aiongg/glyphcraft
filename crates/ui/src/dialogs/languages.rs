//! Settings › Languages: the languages Glyphs, Marks, Release and Proof know, each with the letters it needs. One looks a
//! language up by its English name, its own name or its code, corrects it, or adds one that is missing. Every edit is a
//! command of the engine (`settings.*Language*`) and holds at once, for every font on this computer.
//!
//! | Control | Does |
//! |---|---|
//! | Search | leaves the languages whose name, own name or code holds what one types |
//! | a row | shows that language |
//! | Add Language | adds a language of one's own and shows it |
//! | Remove Language | deletes a language of one's own |
//! | Bring Back | takes back what one changed of a built-in language |
//! | Name, Name in the Language, Script, Letters, Marks | what the shown language is called and written with |

use std::borrow::Cow;
use std::sync::Arc;

use craft::behavior::{Selection, SelectionChange, keyed};
use craft::ui::buttons::Button;
use craft::ui::contract::{Bind, CollectionEvent, Entry as Choice, Props as _, SelectMode, Show as _, ShowCollection as _, ShowContainer as _};
use craft::ui::display::{Shade, Text};
use craft::ui::layout_components::Row;
use craft::ui::list::{List, ListRow};
use craft::ui::pickers::Select;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::style::TypeRole;
use craft::ui::text::TextField;
use egui::Ui;
use glyphcraft_engine::language_list::{Entry, MAX_NAME_CHARS, finds, folded, letters_of, read_letters};
use serde_json::{Value, json};

use crate::app::{GlyphCraftApp, Msg};

/// The section's id in `app.settings {section}`.
pub const SECTION: &str = "languages";
/// Rows of the list of languages that show at once.
const LIST_ROWS: u16 = 8;
/// Lines of the field with the letters.
const LINES: usize = 5;
/// Most characters the field with the letters takes: more than the longest alphabet, with a space after each letter.
const MAX_TEXT: usize = 400_000;
/// Longest text one searches for.
const MAX_SEARCH: usize = 64;

craft::ui::words! {
    /// The words of the Languages section.
    pub struct LanguagesWords {
        note: "glyphcraftLanguages.note" = "Glyphs, Marks and Release use these letters to tell what a font still lacks. What you change here holds for every font on this computer.";
        search: "glyphcraftLanguages.search" = "Search by name or code";
        languages: "glyphcraftLanguages.languages" = "Languages";
        nothing: "glyphcraftLanguages.nothing" = "No language has this name. Add Language adds it.";
        added: "glyphcraftLanguages.added" = "{script}, added by you";
        changed: "glyphcraftLanguages.changed" = "{script}, changed";
        add: "glyphcraftLanguages.add" = "Add Language";
        remove: "glyphcraftLanguages.remove" = "Remove Language";
        restore: "glyphcraftLanguages.restore" = "Bring Back";
        restore_tip: "glyphcraftLanguages.restoreTip" = "The language as it came with GlyphCraft";
        name: "glyphcraftLanguages.name" = "Name";
        own_name: "glyphcraftLanguages.ownName" = "Name in the Language";
        script: "glyphcraftLanguages.script" = "Script";
        letters: "glyphcraftLanguages.letters" = "Letters it needs, with spaces between them";
        marks: "glyphcraftLanguages.marks" = "Marks on its letters";
    }
}

/// What the section shows, copied from the app each pass.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LanguagesModel {
    pub languages: Arc<Vec<Entry>>,
    /// The id of the language whose letters show; the first one while there is none with it.
    pub shown: String,
    /// The scripts of the languages, each with its name.
    pub scripts: Vec<(String, String)>,
}

impl LanguagesModel {
    /// The languages, read only while the section shows.
    pub fn of(app: &GlyphCraftApp, section: &str) -> LanguagesModel {
        if section != SECTION {
            return LanguagesModel::default();
        }
        let languages = app.session.languages().unwrap_or_default();
        let mut ids: Vec<&str> = languages.iter().map(|l| l.script.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        let data = app.session.glyph_data_without_document().ok();
        let name = |id: &str| data.as_ref().map_or_else(|| id.to_string(), |d| d.script_display_name(id));
        let mut scripts: Vec<(String, String)> = ids.into_iter().map(|id| (id.to_string(), name(id))).collect();
        scripts.sort_by(|a, b| a.1.cmp(&b.1));
        LanguagesModel { shown: app.view.settings.language.clone(), scripts, languages }
    }
}

/// How a language is called: in English, and in its own name.
pub fn title(language: &Entry) -> String {
    if language.own_name.is_empty() || language.own_name == language.name {
        language.name.clone()
    } else {
        format!("{} – {}", language.name, language.own_name)
    }
}

/// The languages a search leaves, by name. Kept while neither the search nor the list changes.
#[derive(Clone, Default)]
struct Found {
    typed: String,
    of: Option<Arc<Vec<Entry>>>,
    places: Arc<Vec<usize>>,
}

impl Found {
    fn refresh(&mut self, languages: &Arc<Vec<Entry>>, typed: &str) {
        if self.typed == typed && self.of.as_ref().is_some_and(|of| Arc::ptr_eq(of, languages)) {
            return;
        }
        let query = folded(typed);
        let mut found: Vec<(usize, &Entry)> = languages.iter().enumerate().filter(|(_, l)| finds(l, &query)).collect();
        found.sort_by(|(_, a), (_, b)| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        self.places = Arc::new(found.into_iter().map(|(at, _)| at).collect());
        self.typed = typed.to_string();
        self.of = Some(Arc::clone(languages));
    }
}

fn show_language(id: &str) -> Msg {
    Msg::Shell(CommandRef::with_params("app.settings", json!({ "section": SECTION, "language": id })))
}

/// The marks as one reads them: each on a circle.
fn marks_text(marks: &[u32]) -> String {
    let marks: Vec<String> = marks.iter().filter_map(|m| char::from_u32(*m)).map(|m| format!("\u{25CC}{m}")).collect();
    marks.join(" ")
}

pub fn section(ui: &mut Ui, model: &LanguagesModel, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<LanguagesWords>();
    Text::new(words.note.clone()).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
    let kept = ui.scope_id().with("found languages");
    let mut found = ui.ctx().data(|data| data.get_temp::<Found>(kept)).unwrap_or_default();
    let field = TextField::search(words.search.clone(), Bind::given(found.typed.clone())).show(ui);
    let typed: String = field.events.value().map_or_else(|| found.typed.clone(), |t| t.chars().take(MAX_SEARCH).collect());
    found.refresh(&model.languages, &typed);
    let places = Arc::clone(&found.places);
    ui.ctx().data_mut(|data| data.insert_temp(kept, found));

    let languages = &model.languages;
    let shown = languages.iter().position(|l| l.id == model.shown).or_else(|| places.first().copied());
    if places.is_empty() {
        Text::new(words.nothing.clone()).shade(Shade::Muted).show(ui);
    } else {
        list(ui, model, &places, shown, &words, sent);
    }
    let language = shown.and_then(|at| languages.get(at));
    let _ = Row::new().show(ui, |ui, _| {
        if Button::new(words.add.clone()).show(ui).clicked() {
            sent.push(Msg::run("settings.addLanguage", json!({})));
        }
        let own = language.filter(|l| !l.built_in);
        if Button::new(words.remove.clone()).enabled(own.is_some()).show(ui).clicked()
            && let Some(own) = own
        {
            sent.push(Msg::run("settings.removeLanguage", json!({ "language": own.id })));
        }
        let changed = language.filter(|l| l.changed);
        if Button::new(words.restore.clone()).tooltip(words.restore_tip.clone()).enabled(changed.is_some()).show(ui).clicked()
            && let Some(changed) = changed
        {
            sent.push(Msg::run("settings.resetLanguages", json!({ "language": changed.id })));
        }
    });
    if let Some(language) = language {
        fields(ui, model, language, &words, sent);
    }
}

fn list(ui: &mut Ui, model: &LanguagesModel, places: &[usize], shown: Option<usize>, words: &LanguagesWords, sent: &mut Vec<Msg>) {
    let languages = &model.languages;
    let source = keyed(places, |at| *at).with_text(|at| Cow::Owned(languages.get(*at).map_or_else(String::new, title)));
    let mut picked = shown.map_or_else(Selection::default, Selection::single);
    let mut rows = List::<usize>::new(words.languages.clone()).max_rows(LIST_ROWS).select(SelectMode::Single).selection(Bind::bound(&mut picked));
    // The shown language comes into view when another one shows; after that one scrolls as one likes.
    let seen = ui.scope_id().with("shown language");
    if let Some(at) = shown.filter(|at| places.contains(at))
        && ui.ctx().data(|data| data.get_temp::<usize>(seen)) != Some(at)
    {
        ui.ctx().data_mut(|data| data.insert_temp(seen, at));
        rows = rows.reveal(at);
    }
    let out = rows.show_items(ui, &source, &mut |at, _| {
        let Some(language) = languages.get(*at) else { return ListRow::new("") };
        let script = model.scripts.iter().find(|(id, _)| *id == language.script).map_or(language.script.as_str(), |(_, name)| name.as_str());
        let state = match (language.built_in, language.changed) {
            (false, _) => words.added.as_str().replace("{script}", script),
            (true, true) => words.changed.as_str().replace("{script}", script),
            (true, false) => script.to_string(),
        };
        ListRow::new(title(language)).trailing(state)
    });
    for event in &out.events {
        if let CollectionEvent::Selection { change: SelectionChange::Set(keys), .. } = event
            && let Some(at) = keys.last()
            && Some(*at) != shown
            && let Some(language) = languages.get(*at)
        {
            sent.push(show_language(&language.id));
        }
    }
}

/// The names, the script, the letters and the marks of the shown language.
fn fields(ui: &mut Ui, model: &LanguagesModel, language: &Entry, words: &LanguagesWords, sent: &mut Vec<Msg>) {
    let id = language.id.as_str();
    let mut set = |key: &str, value: Value| {
        let mut params = json!({ "language": id });
        if let Some(params) = params.as_object_mut() {
            params.insert(key.to_string(), value);
        }
        sent.push(Msg::run("settings.setLanguage", params));
    };
    let name = TextField::new(words.name.clone(), Bind::given(language.name.clone())).limit(MAX_NAME_CHARS).id_salt(("language name", id));
    if let Some(name) = name.show(ui).events.committed()
        && !name.trim().is_empty()
        && name.trim() != language.name
    {
        set("name", json!(name.trim()));
    }
    let own_name =
        TextField::new(words.own_name.clone(), Bind::given(language.own_name.clone())).limit(MAX_NAME_CHARS).id_salt(("language own name", id));
    if let Some(name) = own_name.show(ui).events.committed()
        && name.trim() != language.own_name
    {
        set("ownName", json!(name.trim()));
    }
    let scripts: Vec<Choice<String>> = model.scripts.iter().map(|(id, name)| Choice::new(id.clone(), name.clone())).collect();
    let script = Select::new(words.script.clone(), Bind::given(language.script.clone()), &scripts).id_salt(("language script", id));
    if let Some(script) = script.show(ui).events.committed()
        && *script != language.script
    {
        set("script", json!(script));
    }
    let letters = letters_of(language);
    let text = letters.iter().map(String::as_str).collect::<Vec<_>>().join(" ");
    let field = TextField::new(words.letters.clone(), Bind::given(text)).lines(LINES).limit(MAX_TEXT).id_salt(("language letters", id));
    if let Some(typed) = field.show(ui).events.committed() {
        let typed = read_letters(typed, &letters);
        if typed != letters {
            set("letters", json!(typed));
        }
    }
    let text = marks_text(&language.marks);
    let field = TextField::new(words.marks.clone(), Bind::given(text.clone())).limit(MAX_TEXT).id_salt(("language marks", id));
    if let Some(typed) = field.show(ui).events.committed()
        && *typed != text
    {
        // Marks run together with the circle or letter before them; each stands for itself.
        let marks: Vec<String> = typed.chars().filter(|c| !c.is_whitespace() && !c.is_control() && *c != '\u{25CC}').map(String::from).collect();
        set("marks", json!(marks));
    }
}

/// The section goes on with the language a command names. A change of the shown language says nothing about what shows: it
/// is often given by the click that goes to another one.
pub fn after_run(app: &mut GlyphCraftApp, id: &str, reply: &Value) {
    if ["settings.addLanguage", "settings.removeLanguage"].contains(&id)
        && let Some(language) = reply.get("language").and_then(Value::as_str)
    {
        app.view.settings.language = language.to_string();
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

    use super::{Found, LanguagesModel, SECTION, section, show_language};
    use crate::app::{APP, GlyphCraftApp, Msg};

    /// The section shows the language a command names, and a language added there is found and changed.
    #[test]
    fn a_language_is_added_named_and_found() {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        assert!(app.run_now(show_language("no-such"), false).is_err());
        app.run_now(Msg::run("settings.addLanguage", json!({"letters": ["a", "b"]})), false).unwrap();
        let model = LanguagesModel::of(&app, SECTION);
        assert_eq!(model.shown, "own-1", "the added language shows");

        let posted = Rc::new(RefCell::new(Vec::<Msg>::new()));
        let seen = Rc::clone(&posted);
        let mut fixture = Fixture::new(move |ui| {
            let mut sent = Vec::new();
            section(ui, &model, &mut sent);
            seen.borrow_mut().extend(sent);
        });
        fixture.settle();
        let field = fixture.by_label("Letters it needs, with spaces between them").expect("the field with the letters");
        fixture.click(&field).key(Key::A, Modifiers::COMMAND).type_text("a ng");
        // Clicking Add Language takes the focus from the field, which gives its letters first.
        let add = fixture.by_label("Add Language").expect("Add Language");
        fixture.click(&add).settle();
        let edit = Msg::run("settings.setLanguage", json!({"language": "own-1", "letters": ["a", "ng"]}));
        assert_eq!(*posted.borrow(), vec![edit.clone(), Msg::run("settings.addLanguage", json!({}))]);
        app.run_now(edit, false).unwrap();
        app.run_now(Msg::run("settings.setLanguage", json!({"language": "own-1", "name": "Házi"})), false).unwrap();

        let languages = LanguagesModel::of(&app, SECTION).languages;
        let found = |typed: &str| -> Vec<String> {
            let mut found = Found::default();
            found.refresh(&languages, typed);
            found.places.iter().filter_map(|at| languages.get(*at)).map(|l| l.id.clone()).collect()
        };
        assert_eq!(found("hazi"), ["own-1"]);
        assert!(found("deutsch").contains(&"de".to_string()) && found("ελλην").contains(&"el".to_string()));
        assert!(found("vi").contains(&"vi".to_string()) && found("  ").len() == languages.len());
    }
}
