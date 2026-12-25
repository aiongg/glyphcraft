//! The body of the Extension Manager's Indexes tab, which Settings › Extensions shows too: the Modules and Macros
//! folders with Show, the switch that also writes the extension log to standard error, the list of extension indexes
//! (address without credentials, entry count, state or error, an automatic-updates switch and Remove), the Add field
//! and Reload.
//!
//! | Control | Posts |
//! |---|---|
//! | Show | `file.showInFinder {path}`: the folder in the file manager |
//! | log switch | `settings.set addons.useSystemConsoleForScriptOutput` |
//! | Automatic updates, Remove, Add | `settings.set addons.alternatePluginRepos` with the whole list; the indexes are then read again |
//! | Reload | `pluginManager.reloadIndexes {}`: the HTTPS indexes are downloaded again |

use craft::ui::buttons::Button;
use craft::ui::choice::Checkbox;
use craft::ui::contract::{Bind, Props as _, Show as _, ShowContainer as _, Sizing};
use craft::ui::display::{Shade, Text};
use craft::ui::layout_components::Row;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::style::TypeRole;
use craft::ui::text::TextField;
use egui::Ui;
use glyphcraft_engine::extension_index::{IndexSource, MAX_INDEXES, SOURCES_SETTING, parse_sources, sources_text};
use glyphcraft_engine::file_access::Reader;
use serde_json::json;

use crate::app::Msg;
use crate::app::notices::counted;
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::shell::extension_manager::{IndexState, IndexesModel, LOG_SETTING};

craft::ui::words! {
    /// The words of the Indexes body.
    pub struct IndexesWords {
        modules_folder: template "glyphcraftExtensionIndexes.modulesFolder" = "Modules folder: {path}";
        macros_folder: template "glyphcraftExtensionIndexes.macrosFolder" = "Macros folder: {path}";
        /// Stands for the path where there is no folder.
        no_folder: "glyphcraftExtensionIndexes.noFolder" = "none in this session";
        show: "glyphcraftExtensionIndexes.show" = "Show";
        show_tip: "glyphcraftExtensionIndexes.showTip" = "Show the folder in the file manager";
        log: "glyphcraftExtensionIndexes.log" = "Also write the extension log to standard error";
        heading: "glyphcraftExtensionIndexes.heading" = "Extension indexes";
        empty: "glyphcraftExtensionIndexes.empty" = "No index yet: add a full path to an index file or an https:// URL.";
        entries: count "glyphcraftExtensionIndexes.entries" = "{n} entry" | "{n} entries";
        downloading: "glyphcraftExtensionIndexes.downloading" = "Downloading…";
        unread: "glyphcraftExtensionIndexes.unread" = "Not read yet";
        automatic: "glyphcraftExtensionIndexes.automatic" = "Automatic updates";
        automatic_tip: "glyphcraftExtensionIndexes.automaticTip" = "Install this index's updates when the indexes are read; off, they are only offered";
        remove: "glyphcraftExtensionIndexes.remove" = "Remove";
        new_index: "glyphcraftExtensionIndexes.newIndex" = "New index (/path/to/index.json or https://…)";
        add: "glyphcraftExtensionIndexes.add" = "Add";
        reload: "glyphcraftExtensionIndexes.reload" = "Reload";
        reload_tip: "glyphcraftExtensionIndexes.reloadTip" = "Read every index again and download the ones on the network again";
        full: "glyphcraftExtensionIndexes.full" = "The list is full.";
        lent: "glyphcraftExtensionIndexes.lent" = "An agent wrote this index: change it to make it yours.";
    }
}

/// Longest text the Add field takes, in characters.
pub const MAX_NEW_INDEX_CHARS: usize = 4_096;

/// The text of the Add field. The app reads the indexes of the list by itself and installs from them, so an agent may not
/// choose one: a text of its is not added before the person changes it.
#[derive(Clone, Debug, Default)]
pub struct NewIndex {
    text: String,
    /// Who typed it.
    by: Reader,
}

impl NewIndex {
    /// Draws the field with `show`, which answers whether Enter was pressed in it.
    pub fn field(&mut self, ui: &mut Ui, show: impl FnOnce(&mut Ui, &mut String) -> bool) -> bool {
        let before = self.text.clone();
        let entered = show(ui, &mut self.text);
        if self.text != before {
            self.by = crate::control::typist(ui.ctx());
        }
        entered
    }

    fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// Whether the person has to change it first.
    pub fn is_lent(&self) -> bool {
        !self.is_empty() && !self.by.is_free()
    }

    pub fn can_add(&self) -> bool {
        !self.is_empty() && self.by.is_free()
    }

    /// `sources` with what the field holds, which is empty then.
    pub fn add_to(&mut self, sources: &[IndexSource]) -> Vec<IndexSource> {
        let mut list = sources.to_vec();
        list.extend(parse_sources(&std::mem::take(&mut self.text)));
        list.truncate(MAX_INDEXES);
        list
    }
}

pub(crate) fn write_sources(sources: &[IndexSource], sent: &mut Vec<Msg>) {
    sent.push(Msg::run("settings.set", json!({ "id": SOURCES_SETTING, "value": sources_text(sources) })));
}

/// Shows the body. `new_index` is the Add field, kept by the window that shows it.
pub fn show(ui: &mut Ui, model: &IndexesModel, new_index: &mut NewIndex, sent: &mut Vec<Msg>) {
    let (words, t) = (Env::of(ui).words::<IndexesWords>(), Tongue::of(ui));
    for (label, folder, salt) in [
        (&words.modules_folder, &model.modules_folder, "glyphcraftExtensionIndexes.showModules"),
        (&words.macros_folder, &model.macros_folder, "glyphcraftExtensionIndexes.showMacros"),
    ] {
        let _ = Row::new().show(ui, |ui, _| {
            let path = folder.as_deref().unwrap_or(words.no_folder.as_str());
            Text::new(label.fill(&[("path", path)])).show(ui);
            let show = Button::new(words.show.clone()).tooltip(words.show_tip.clone()).enabled(folder.is_some()).id_salt(salt);
            if show.show(ui).clicked()
                && let Some(path) = folder
            {
                sent.push(Msg::Shell(CommandRef::with_params("file.showInFinder", json!({ "path": path }))));
            }
        });
    }
    if let Some(on) = Checkbox::new(Bind::given(model.log_to_stderr)).label(words.log.clone()).show(ui).events.committed() {
        sent.push(Msg::run("settings.set", json!({ "id": LOG_SETTING, "value": on })));
    }
    Text::new(words.heading.clone()).role(TypeRole::BodyStrong).show(ui);
    if model.rows.is_empty() {
        Text::new(words.empty.clone()).shade(Shade::Muted).show(ui);
    }
    for (at, row) in model.rows.iter().enumerate() {
        let _ = Row::new().show(ui, |ui, _| {
            Text::new(row.shown.clone()).show(ui);
            let state = match &row.state {
                IndexState::Unread => words.unread.as_str().to_string(),
                IndexState::Downloading => words.downloading.as_str().to_string(),
                IndexState::Entries(n) => counted(&t, &words.entries, usize::try_from(*n).unwrap_or(usize::MAX)),
                IndexState::Error(e) => plain_text::refusal(&t, e, None),
            };
            Text::new(state).shade(Shade::Muted).show(ui);
            let check = Checkbox::new(Bind::given(row.automatic))
                .label(words.automatic.clone())
                .tooltip(words.automatic_tip.clone())
                .id_salt(("glyphcraftExtensionIndexes.automatic", at));
            if let Some(on) = check.show(ui).events.committed() {
                let mut list = model.sources.clone();
                if let Some(source) = list.get_mut(at) {
                    source.automatic_updates = *on;
                }
                write_sources(&list, sent);
            }
            if Button::new(words.remove.clone()).id_salt(("glyphcraftExtensionIndexes.remove", at)).show(ui).clicked() {
                let list: Vec<IndexSource> = model.sources.iter().enumerate().filter(|(i, _)| *i != at).map(|(_, s)| s.clone()).collect();
                write_sources(&list, sent);
            }
        });
    }
    // Enter adds the index; without `submits` it would press the OK of the window around it.
    let entered = new_index.field(ui, |ui, text| {
        let field = TextField::new(words.new_index.clone(), Bind::bound(text)).placeholder(words.new_index.clone()).limit(MAX_NEW_INDEX_CHARS);
        field.submits().sizing(Sizing::FillWidth).show(ui).submitted
    });
    let room = model.sources.len() < MAX_INDEXES;
    let _ = Row::new().show(ui, |ui, _| {
        let can_add = room && new_index.can_add();
        let add = Button::new(words.add.clone()).enabled(can_add).id_salt("glyphcraftExtensionIndexes.add");
        if (add.show(ui).clicked() || entered) && can_add {
            write_sources(&new_index.add_to(&model.sources), sent);
        }
        let reload = Button::new(words.reload.clone()).tooltip(words.reload_tip.clone()).id_salt("glyphcraftExtensionIndexes.reload");
        if reload.show(ui).clicked() {
            sent.push(Msg::run("pluginManager.reloadIndexes", json!({})));
        }
    });
    if !room {
        Text::new(words.full.clone()).shade(Shade::Muted).show(ui);
    }
    if new_index.is_lent() {
        Text::new(words.lent.clone()).show(ui);
    }
    if let Some(problem) = &model.problem {
        Text::new(plain_text::refusal(&t, problem, None)).show(ui);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use std::cell::RefCell;
    use std::rc::Rc;

    use craft::ui::testing::Fixture;
    use egui::{Key, Modifiers};

    use super::*;
    use crate::shell::extension_manager::IndexRow;

    /// The automatic-updates switch, Remove and Enter in the Add field write the whole list, keeping the credentials the rows do not
    /// show; Show reveals the folder and Reload reads the indexes again. The model stays as it was, so each edit starts
    /// from the same list.
    #[test]
    fn extension_indexes_edit_the_list_and_show_folders() {
        let model = IndexesModel {
            modules_folder: Some("/data/Modules".into()),
            macros_folder: None,
            log_to_stderr: false,
            sources: vec![
                IndexSource { location: "https://user:pw@example.test/index.json".into(), automatic_updates: true },
                IndexSource { location: "/local/index.json".into(), automatic_updates: false },
            ],
            rows: vec![
                IndexRow { shown: "https://example.test/index.json".into(), automatic: true, state: IndexState::Entries(3) },
                IndexRow { shown: "/local/index.json".into(), automatic: false, state: IndexState::Error("not found".into()) },
            ],
            problem: None,
        };
        let posted = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&posted);
        let mut new_index = NewIndex::default();
        let mut fixture = Fixture::new(move |ui| {
            let mut sent = Vec::new();
            show(ui, &model, &mut new_index, &mut sent);
            seen.borrow_mut().extend(sent);
        });
        fixture.room(egui::vec2(900.0, 700.0)).settle();
        assert!(fixture.by_label("https://user:pw@example.test/index.json").is_none(), "credentials are never shown");
        // Repeated labels resolve to the first row.
        let automatic = fixture.by_label("Automatic updates").expect("the first row's switch");
        fixture.click(&automatic).settle();
        let remove = fixture.by_label("Remove").expect("the first row's Remove");
        fixture.click(&remove).settle();
        let field = fixture.by_label("New index (/path/to/index.json or https://…)").expect("the Add field");
        fixture.click(&field).type_text("/more/index.json").key(Key::Enter, Modifiers::NONE).settle();
        let add = fixture.by_label("Add").expect("Add");
        fixture.click(&add).settle();
        assert_eq!(posted.borrow().len(), 3, "Enter added the index and emptied the field, so Add has nothing to add");
        let show_modules = fixture.by_label("Show").expect("Show beside the Modules folder");
        fixture.click(&show_modules).settle();
        let reload = fixture.by_label("Reload").expect("Reload");
        fixture.click(&reload).settle();
        let set = |text: &str| Msg::run("settings.set", json!({"id": SOURCES_SETTING, "value": text}));
        assert_eq!(
            *posted.borrow(),
            vec![
                set("manual https://user:pw@example.test/index.json\nmanual /local/index.json"),
                set("manual /local/index.json"),
                set("https://user:pw@example.test/index.json\nmanual /local/index.json\n/more/index.json"),
                Msg::Shell(CommandRef::with_params("file.showInFinder", json!({"path": "/data/Modules"}))),
                Msg::run("pluginManager.reloadIndexes", json!({})),
            ]
        );
    }
}
