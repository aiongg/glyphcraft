//! Settings › Languages: the languages Glyphs, Marks, Release and Proof know, each with the letters it needs. One looks a
//! language up by its English name, its own name or its code, corrects it, or adds one that is missing. Every edit is a
//! command of the engine (`settings.*Language*`) and holds at once, for every font on this computer.
//!
//! | Control | Does |
//! |---|---|
//! | Search | leaves the languages whose name, own name or code holds what one types |
//! | a row | shows that language |
//! | More Languages | shows the ones below the usual ones too (`places::shared::language_list`) |
//! | Add Language | adds a language of one's own and shows it |
//! | Remove Language | deletes a language of one's own |
//! | Bring Back | takes back what one changed of a built-in language |
//! | Name, Name in the Language, Script, Letters, Marks | what the shown language is called and written with |

use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::Arc;

use craft::behavior::{Selection, SelectionChange, keyed};
use craft::ui::buttons::Button;
use craft::ui::contract::{
    Bind, CollectionEvent, Entry as Choice, FieldLayout, Props as _, SelectMode, Show as _, ShowCollection as _, ShowContainer as _, Sizing,
};
use craft::ui::display::{Shade, Text};
use craft::ui::form::{Field, FieldGroup, Help};
use craft::ui::layout_components::Row;
use craft::ui::list::{List, ListRow};
use craft::ui::pickers::Select;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, Label};
use craft::ui::style::TypeRole;
use craft::ui::text::TextField;
use egui::Ui;
use glyphcraft_engine::language_list::{Entry, MAX_NAME_CHARS, letters_of, read_letters};
use glyphcraft_model::Font;
use serde_json::{Value, json};

use crate::app::tongue::Tongue;
use crate::app::{GlyphCraftApp, Msg};
use crate::places::kit::Way;
use crate::places::shared::language_list::{self, Finder, Listing, key_of};
use crate::places::shared::languages::First;

/// The section's id in `app.settings {section}`.
pub const SECTION: &str = "languages";
/// Rows of the list of languages that show at once.
const LIST_ROWS: u16 = 8;
/// Lines of the field with the letters.
const LINES: usize = 5;
/// Most characters the field with the letters takes: more than the longest alphabet, with a space after each letter.
const MAX_TEXT: usize = 400_000;
/// The least width in which the two names stand side by side.
const SIDE_BY_SIDE: f32 = 260.0;
/// Longest text one searches for.
const MAX_SEARCH: usize = 64;

craft::ui::words! {
    /// The words of the Languages section.
    pub struct LanguagesWords {
        note: "glyphcraftLanguages.note" = "Glyphs, Marks and Export use these letters to tell what a font still lacks. What you change here holds for every font on this computer.";
        search: "glyphcraftLanguages.search" = "Search by name or code";
        languages: "glyphcraftLanguages.languages" = "Languages";
        nothing: "glyphcraftLanguages.nothing" = "No matching languages";
        added: template "glyphcraftLanguages.added" = "{script}, added by you";
        changed: template "glyphcraftLanguages.changed" = "{script}, changed";
        more: template "glyphcraftLanguages.more" = "More Languages ({count})";
        fewer: "glyphcraftLanguages.fewer" = "Fewer Languages";
        add: "glyphcraftLanguages.add" = "Add Language";
        remove: "glyphcraftLanguages.remove" = "Remove Language";
        restore: "glyphcraftLanguages.restore" = "Bring Back";
        restore_tip: "glyphcraftLanguages.restoreTip" = "The language as it came with GlyphCraft";
        name: "glyphcraftLanguages.name" = "Name";
        own_name: "glyphcraftLanguages.ownName" = "Name in the Language";
        /// The caption of the field for the name in the language, where captions stand above the fields.
        own_name_short: "glyphcraftLanguages.ownNameShort" = "Own name";
        script: "glyphcraftLanguages.script" = "Script";
        letters: "glyphcraftLanguages.letters" = "Letters";
        letters_help: "glyphcraftLanguages.lettersHelp" = "Every letter it needs, with spaces between them";
        marks: "glyphcraftLanguages.marks" = "Marks";
        marks_help: "glyphcraftLanguages.marksHelp" = "The marks on its letters";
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
    /// The font whose scripts the list is for, and what the person used last and chose for it.
    font: OfFont,
    first: First,
}

/// The active font, told from another by where it is.
#[derive(Clone, Default)]
struct OfFont(Option<Arc<Font>>);

impl PartialEq for OfFont {
    fn eq(&self, other: &OfFont) -> bool {
        self.0.as_ref().map(Arc::as_ptr) == other.0.as_ref().map(Arc::as_ptr)
    }
}

impl std::fmt::Debug for OfFont {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "OfFont({})", self.0.is_some())
    }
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
        let font = OfFont(app.session.active().map(|d| Arc::clone(&d.font)));
        let first = app.places.as_ref().map(|places| places.languages.first().clone()).unwrap_or_default();
        LanguagesModel { shown: app.view.settings.language.clone(), scripts, languages, font, first }
    }
}

/// How a language is called: in the language of the window, and in its own name. One the person added keeps its name.
pub fn title(t: &Tongue, language: &Entry) -> String {
    both_names(t, &language.name, &language.own_name, language.built_in)
}

/// `name`, which a catalog can translate when it is one of `ours`, and `own` beside it when that says something else.
pub(super) fn both_names(t: &Tongue, name: &str, own: &str, ours: bool) -> String {
    let shown = if ours { t.name(name) } else { Cow::Borrowed(name) };
    if own.is_empty() || own.to_lowercase() == shown.to_lowercase() { shown.into_owned() } else { format!("{shown} – {own}") }
}

/// The languages a search leaves, or the list of them. Kept while neither changes.
#[derive(Clone, Default)]
struct Found {
    typed: String,
    list: Option<Arc<Listing>>,
    /// The language of the window `list` is named in (`Tongue::generation`).
    tongue: Option<u64>,
    font: OfFont,
    first: First,
    finder: Finder,
    places: Arc<Vec<usize>>,
    /// How many languages stand below the usual ones; `None` when every one shows.
    more: Option<usize>,
}

impl Found {
    fn refresh(&mut self, t: &Tongue, model: &LanguagesModel, typed: &str) {
        let spoken = self.tongue == t.generation();
        let same = |list: &Arc<Listing>| spoken && Arc::ptr_eq(&list.all, &model.languages) && self.font == model.font && self.first == model.first;
        let list = self.list.take().filter(same).unwrap_or_else(|| {
            let glyphs = model.font.0.iter().flat_map(|f| f.glyphs.iter());
            let has: HashSet<u32> = glyphs.flat_map(|g| g.unicodes.iter().copied()).collect();
            Arc::new(Listing::of_in(t, Arc::clone(&model.languages), |c| has.contains(&u32::from(c)), &model.first))
        });
        self.tongue = t.generation();
        self.font = model.font.clone();
        self.first = model.first.clone();
        self.typed = typed.to_string();
        let held = model.languages.iter().find(|l| l.id == model.shown).map(|l| key_of(l));
        let rows = self.finder.rows(&list, typed, held.as_deref(), None);
        self.more = rows.iter().find_map(|r| if let language_list::Row::More(count) = r { Some(*count) } else { None });
        self.places = Arc::new(rows.iter().filter_map(|r| if let language_list::Row::Language(at) = r { Some(*at) } else { None }).collect());
        self.list = Some(list);
    }
}

pub(super) fn show_language(id: &str) -> Msg {
    Msg::Shell(CommandRef::with_params("app.settings", json!({ "section": SECTION, "language": id })))
}

/// The marks as one reads them: each on a circle.
fn marks_text(marks: &[u32]) -> String {
    let marks: Vec<String> = marks.iter().filter_map(|m| char::from_u32(*m)).map(|m| format!("\u{25CC}{m}")).collect();
    marks.join(" ")
}

pub fn section(ui: &mut Ui, model: &LanguagesModel, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<LanguagesWords>();
    note(ui);
    let shown = finder(ui, model, LIST_ROWS, sent);
    let _ = Row::new().show(ui, |ui, _| {
        add_remove(ui, model, shown, &words, sent);
        bring_back(ui, model, shown, &words, sent);
    });
    contents(ui, model, shown, false, sent);
}

/// What the letters are for.
pub(super) fn note(ui: &mut Ui) {
    let words = Env::of(ui).words::<LanguagesWords>();
    Text::new(words.note.clone()).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
}

/// What the search field leaves of the list.
pub(super) struct Searched {
    /// The places in [`LanguagesModel::languages`] of the ones the list holds.
    pub(super) places: Arc<Vec<usize>>,
    /// The place of the language that shows.
    pub(super) shown: Option<usize>,
    /// How many languages stand below the usual ones; `None` when the list has no row for them.
    more: Option<usize>,
    /// Whether those show too.
    open: bool,
    kept: egui::Id,
}

impl Searched {
    /// What the row that shows and hides the less usual languages says, when there is one.
    pub(super) fn more_row(&self, words: &LanguagesWords, t: &Tongue) -> Option<String> {
        let count = self.more?;
        Some(if self.open { words.fewer.as_str().to_string() } else { words.more.fill(&[("count", &t.count(count))]) })
    }

    /// Shows the ones below the usual ones too, or leaves them out again.
    pub(super) fn toggle(&self, ctx: &egui::Context) {
        ctx.data_mut(|data| data.get_temp_mut_or_default::<Found>(self.kept).finder.open ^= true);
        ctx.request_repaint();
    }
}

/// The search field, as wide as the room when `fill`, and what it leaves of the list.
pub(super) fn search(ui: &mut Ui, model: &LanguagesModel, fill: bool) -> Searched {
    let words = Env::of(ui).words::<LanguagesWords>();
    let kept = ui.scope_id().with("found languages");
    let mut found = ui.ctx().data(|data| data.get_temp::<Found>(kept)).unwrap_or_default();
    let mut typed = found.typed.clone();
    let field = TextField::search(words.search.clone(), Bind::bound(&mut typed)).placeholder(words.search.clone()).limit(MAX_SEARCH);
    let field = if fill { field.sizing(Sizing::FillWidth) } else { field };
    let _ = field.show(ui);
    found.refresh(&Tongue::of(ui), model, &typed);
    let places = Arc::clone(&found.places);
    let shown = model.languages.iter().position(|l| l.id == model.shown).or_else(|| places.first().copied());
    let (more, open) = (found.more, found.finder.open);
    ui.ctx().data_mut(|data| data.insert_temp(kept, found));
    Searched { places, shown, more, open, kept }
}

/// The search field and the list of languages, at most `max_rows` rows at once. Gives the place of the shown language.
fn finder(ui: &mut Ui, model: &LanguagesModel, max_rows: u16, sent: &mut Vec<Msg>) -> Option<usize> {
    let (words, t) = (Env::of(ui).words::<LanguagesWords>(), Tongue::of(ui));
    let searched = search(ui, model, false);
    if searched.places.is_empty() {
        Text::new(words.nothing.clone()).shade(Shade::Muted).show(ui);
    } else {
        list(ui, model, &searched.places, searched.shown, max_rows, &words, sent);
    }
    if let Some(title) = searched.more_row(&words, &t)
        && Button::new(title).show(ui).clicked()
    {
        searched.toggle(ui.ctx());
    }
    searched.shown
}

/// Add Language and Remove Language.
pub(super) fn add_remove(ui: &mut Ui, model: &LanguagesModel, shown: Option<usize>, words: &LanguagesWords, sent: &mut Vec<Msg>) {
    if Button::new(words.add.clone()).show(ui).clicked() {
        sent.push(Msg::run("settings.addLanguage", json!({})));
    }
    let own = shown.and_then(|at| model.languages.get(at)).filter(|l| !l.built_in);
    if Button::new(words.remove.clone()).enabled(own.is_some()).show(ui).clicked()
        && let Some(own) = own
    {
        sent.push(Msg::run("settings.removeLanguage", json!({ "language": own.id })));
    }
}

/// Bring Back, for the shown language.
pub(super) fn bring_back(ui: &mut Ui, model: &LanguagesModel, shown: Option<usize>, words: &LanguagesWords, sent: &mut Vec<Msg>) {
    let changed = shown.and_then(|at| model.languages.get(at)).filter(|l| l.changed);
    if Button::new(words.restore.clone()).tooltip(words.restore_tip.clone()).enabled(changed.is_some()).show(ui).clicked()
        && let Some(changed) = changed
    {
        sent.push(Msg::run("settings.resetLanguages", json!({ "language": changed.id })));
    }
}

/// The names, the script, the letters and the marks of the language at `shown`; `above`: as the window with places has
/// them, each caption above its control and the two names side by side.
pub(super) fn contents(ui: &mut Ui, model: &LanguagesModel, shown: Option<usize>, above: bool, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<LanguagesWords>();
    if let Some(language) = shown.and_then(|at| model.languages.get(at)) {
        fields(ui, model, language, &words, above, sent);
    }
}

fn list(ui: &mut Ui, model: &LanguagesModel, places: &[usize], shown: Option<usize>, max_rows: u16, words: &LanguagesWords, sent: &mut Vec<Msg>) {
    let (languages, t) = (&model.languages, Tongue::of(ui));
    let source = keyed(places, |at| *at).with_text(|at| Cow::Owned(languages.get(*at).map_or_else(String::new, |l| title(&t, l))));
    let mut picked = shown.map_or_else(Selection::default, Selection::single);
    let mut rows = List::<usize>::new(words.languages.clone()).max_rows(max_rows).select(SelectMode::Single).selection(Bind::bound(&mut picked));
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
        let script = t.name(script);
        let state = match (language.built_in, language.changed) {
            (false, _) => words.added.fill(&[("script", &script)]),
            (true, true) => words.changed.fill(&[("script", &script)]),
            (true, false) => script.to_string(),
        };
        ListRow::new(title(&t, language)).trailing(state)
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

/// The names, the script, the letters and the marks of the shown language. With `above` the fields explain themselves
/// by what they hold, so no line stands under them.
fn fields(ui: &mut Ui, model: &LanguagesModel, language: &Entry, words: &LanguagesWords, above: bool, sent: &mut Vec<Msg>) {
    let id = language.id.as_str();
    let mut set = |key: &str, value: Value| {
        let mut params = json!({ "language": id });
        if let Some(params) = params.as_object_mut() {
            params.insert(key.to_string(), value);
        }
        sent.push(Msg::run("settings.setLanguage", params));
    };
    let (letters, t) = (letters_of(language), Tongue::of(ui));
    let letters_text = letters.iter().map(String::as_str).collect::<Vec<_>>().join(" ");
    let _ = FieldGroup::new(words.languages.clone()).id_salt("language fields").show(ui, |ui, _| {
        let (mut name, mut own_name) = (None, None);
        let mut english = |ui: &mut Ui| name = line(ui, &words.name, &language.name, ("language name", id), above);
        let caption = if above { &words.own_name_short } else { &words.own_name };
        let mut native = |ui: &mut Ui| own_name = line(ui, caption, &language.own_name, ("language own name", id), above);
        let room = ui.available_width();
        if above && room.is_finite() && room >= SIDE_BY_SIDE {
            let turns = Way::of(ui.max_rect()).turns();
            ui.columns(2, |halves| {
                if let [left, right] = halves {
                    let (first, second) = if turns { (right, left) } else { (left, right) };
                    english(first);
                    native(second);
                }
            });
        } else {
            english(ui);
            native(ui);
        }
        if let Some(name) = name.filter(|name| !name.trim().is_empty() && name.trim() != language.name) {
            set("name", json!(name.trim()));
        }
        if let Some(name) = own_name.filter(|name| name.trim() != language.own_name) {
            set("ownName", json!(name.trim()));
        }
        let scripts: Vec<Choice<String>> = model.scripts.iter().map(|(id, name)| Choice::new(id.clone(), t.name(name).into_owned())).collect();
        let mut script = None;
        field(&words.script, above).show(ui, |ui, _| {
            let select = Select::new(words.script.clone(), Bind::given(language.script.clone()), &scripts).id_salt(("language script", id));
            let select = if above { select.sizing(Sizing::FillWidth) } else { select };
            script = select.show(ui).events.committed().cloned();
        });
        if let Some(script) = script.filter(|script| *script != language.script) {
            set("script", json!(script));
        }
        let mut typed = None;
        let letters_field = field(&words.letters, above);
        let letters_field = if above { letters_field } else { letters_field.help(Help::Text(words.letters_help.clone())) };
        letters_field.show(ui, |ui, _| {
            let field = TextField::new(words.letters.clone(), Bind::given(letters_text.clone())).lines(LINES).limit(MAX_TEXT);
            typed = field.id_salt(("language letters", id)).sizing(Sizing::FillWidth).show(ui).events.committed().cloned();
        });
        if let Some(typed) = typed.map(|typed| read_letters(&typed, &letters)).filter(|typed| *typed != letters) {
            set("letters", json!(typed));
        }
        let text = marks_text(&language.marks);
        let mut typed = None;
        let marks_field = field(&words.marks, above);
        let marks_field = if above { marks_field } else { marks_field.help(Help::Text(words.marks_help.clone())) };
        marks_field.show(ui, |ui, _| {
            let field = TextField::new(words.marks.clone(), Bind::given(text.clone())).limit(MAX_TEXT);
            typed = field.id_salt(("language marks", id)).sizing(Sizing::FillWidth).show(ui).events.committed().cloned();
        });
        if let Some(typed) = typed.filter(|typed| *typed != text) {
            // Marks run together with the circle or letter before them; each stands for itself.
            let marks: Vec<String> = typed.chars().filter(|c| !c.is_whitespace() && !c.is_control() && *c != '\u{25CC}').map(String::from).collect();
            set("marks", json!(marks));
        }
    });
}

/// A field named `label`, its caption over its control when `above`.
fn field<'a>(label: &Label, above: bool) -> Field<'a> {
    let field = Field::new(label.clone());
    if above { field.layout(FieldLayout::Above) } else { field }
}

/// A name with its label; what was typed there, once it is entered.
fn line(ui: &mut Ui, label: &Label, held: &str, salt: (&str, &str), above: bool) -> Option<String> {
    let mut typed = None;
    field(label, above).show(ui, |ui, _| {
        let field = TextField::new(label.clone(), Bind::given(held.to_string())).select_on_focus().limit(MAX_NAME_CHARS).id_salt(salt);
        let field = if above { field.sizing(Sizing::FillWidth) } else { field };
        typed = field.show(ui).events.committed().cloned();
    });
    typed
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

    use super::{Found, LanguagesModel, SECTION, Tongue, section, show_language};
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
        let field = fixture.by_label("Letters").expect("the field with the letters");
        fixture.click(&field).key(Key::A, Modifiers::COMMAND).type_text("a ng");
        // Clicking Add Language takes the focus from the field, which gives its letters first.
        let add = fixture.by_label("Add Language").expect("Add Language");
        fixture.click(&add).settle();
        let edit = Msg::run("settings.setLanguage", json!({"language": "own-1", "letters": ["a", "ng"]}));
        assert_eq!(*posted.borrow(), vec![edit.clone(), Msg::run("settings.addLanguage", json!({}))]);
        app.run_now(edit, false).unwrap();
        app.run_now(Msg::run("settings.setLanguage", json!({"language": "own-1", "name": "Zömöri"})), false).unwrap();

        let model = LanguagesModel::of(&app, SECTION);
        let languages = Arc::clone(&model.languages);
        let found = |typed: &str| -> Vec<String> {
            let mut found = Found::default();
            found.finder.open = true;
            found.refresh(&Tongue::default(), &model, typed);
            found.places.iter().filter_map(|at| languages.get(*at)).map(|l| l.id.clone()).collect()
        };
        assert_eq!(found("zomori"), ["own-1"]);
        assert!(found("deutsch").contains(&"de".to_string()) && found("ελλην").contains(&"el".to_string()));
        assert!(found("vi").contains(&"vi".to_string()) && found("  ").len() == languages.len());
    }
}
