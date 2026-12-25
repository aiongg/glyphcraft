//! Add Custom Parameter: the plus button beside a Custom Parameters heading opens it. A search field narrows the list
//! of parameters allowed at the tab's scope (`font.customParameters.describe`, which matches names, other spellings
//! and descriptions in any case); the list is in alphabetical order. The last selected parameter's description shows
//! under the list. Add posts `font.customParameters.add` for each selected parameter, in list order.
//!
//! The Project panel's plus (`window.project.addCustomParameter`) opens the same picker on the selected entries of a
//! project's instance list; there Add posts one `project.editInstance` per entry, adding every picked parameter.

use std::borrow::Cow;

use craft::behavior::{ColumnKey, ColumnWidth, Selection, keyed};
use craft::ui::contract::{Bind, ColumnSpec, SelectMode, Show as _, ShowCollection as _};
use craft::ui::dialog::{DialogHost, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::display::{Shade, Text};
use craft::ui::list::ListRow;
use craft::ui::patterns::form_dialogs::FormDialog;
use craft::ui::runtime::env::Env;
use craft::ui::table::Table;
use craft::ui::text::TextField;
use egui::Ui;
use glyphcraft_engine::fontinfo::Scope;
use serde_json::{Value, json};

use super::feature_picker::with_translated;
use super::windows;
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::app::{GlyphCraftApp, Msg};
use crate::shell::font_info::{InfoDialog, Target};
use crate::shell::font_info_rows::{answered, opened};

craft::ui::words! {
    /// The words of the Add Custom Parameter picker.
    pub struct ParameterPickerWords {
        title: "glyphcraftParameterPicker.title" = "Add Custom Parameter";
        add: "glyphcraftParameterPicker.add" = "Add";
        search: "glyphcraftParameterPicker.search" = "Search parameters";
        list: "glyphcraftParameterPicker.list" = "Parameters";
        name: "glyphcraftParameterPicker.name" = "Name";
        kind: "glyphcraftParameterPicker.kind" = "Kind";
        none: "glyphcraftParameterPicker.none" = "No parameter matches the search.";
    }
}

/// Longest search text, in characters.
pub const MAX_QUERY_CHARS: usize = 256;
/// Most parameters the list holds.
const MAX_PARAMETERS: usize = 2048;
/// Rows the list shows before it scrolls: the dialog body scrolls too, so the list must be capped.
const LIST_ROWS: u16 = 12;

const NAME_COLUMN: ColumnKey = ColumnKey::new("name");
const KIND_COLUMN: ColumnKey = ColumnKey::new("kind");

/// One parameter the picker offers.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamChoice {
    pub name: String,
    /// One line on what it does.
    pub summary: String,
    /// `bool`, `number`, `string`, `list`, `dict` or `localized`.
    pub kind: String,
}

/// The picker's row in the table of dialogs.
pub(super) const NAME: &str = "parameterPicker";

/// The picker: what it adds to, the search, the parameters it lists and the selected ones (positions in `choices`).
pub struct ParameterPicker {
    id: DialogId,
    pub target: Target,
    /// The project whose instances `target` names; `None`: the font's.
    pub project: Option<u64>,
    pub query: String,
    /// The search text the list was made for; `None` before the first listing.
    pub listed: Option<String>,
    /// The language the list was made in, whose words the search finds too.
    language: Option<u64>,
    pub choices: Vec<ParamChoice>,
    pub selection: Selection<usize>,
    pub error: Option<String>,
    open: bool,
}

impl ParameterPicker {
    pub fn new(target: Target) -> ParameterPicker {
        ParameterPicker {
            id: dialog_id("fontInfo.customParameterPicker"),
            target,
            project: None,
            query: String::new(),
            listed: None,
            language: None,
            choices: Vec::new(),
            selection: Selection::default(),
            error: None,
            open: true,
        }
    }

    /// The picker over the entries `instances` of the project `project`.
    pub fn for_project(project: u64, instances: Vec<usize>) -> ParameterPicker {
        let mut picker = ParameterPicker::new(Target { scope: Scope::Instance, indices: instances });
        picker.project = Some(project);
        picker
    }

    /// Whether the list is older than the search text.
    pub fn needs_listing(&self) -> bool {
        self.listed.as_deref() != Some(self.query.as_str())
    }

    /// The parameters of the `font.customParameters.describe` query that fills the list.
    pub fn query_params(&self) -> Value {
        let query: String = self.query.chars().take(MAX_QUERY_CHARS).collect();
        json!({"scope": self.target.scope.name(), "query": query})
    }

    /// Takes the query's result, sorted by name in any case. The selection keeps the names the new list holds.
    pub fn fill(&mut self, result: &Value) {
        let kept: Vec<String> = self.picked(&self.selection);
        let found = result.get("parameters").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let mut choices: Vec<ParamChoice> = found
            .iter()
            .filter_map(|p| {
                Some(ParamChoice {
                    name: p.get("name")?.as_str()?.to_string(),
                    summary: p.get("summary").and_then(Value::as_str).unwrap_or_default().to_string(),
                    kind: p.get("kind").and_then(Value::as_str).unwrap_or_default().to_string(),
                })
            })
            .take(MAX_PARAMETERS)
            .collect();
        choices.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.name.cmp(&b.name)));
        let items = choices.iter().enumerate().filter(|(_, c)| kept.contains(&c.name)).map(|(at, _)| at).collect();
        self.selection = Selection::new(items, None, None);
        self.choices = choices;
        self.listed = Some(self.query.clone());
        self.error = None;
    }

    /// The names of the selected parameters, in list order.
    pub fn picked(&self, selection: &Selection<usize>) -> Vec<String> {
        self.choices.iter().enumerate().filter(|(at, _)| selection.items.contains(at)).map(|(_, c)| c.name.clone()).collect()
    }
}

impl StackDialog for ParameterPicker {
    type Result = (Target, Option<u64>, Vec<String>);

    fn id(&self) -> DialogId {
        self.id
    }

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<Self::Result>> {
        let (words, t) = (Env::of(ui).words::<ParameterPickerWords>(), Tongue::of(ui));
        let ParameterPicker { query, choices, selection, error, open, .. } = self;
        let list: &[ParamChoice] = choices;
        let shown = FormDialog::new(words.title.clone(), Bind::bound(selection))
            .shaped(windows::form(ui, "customParameterPicker"))
            .opened(Bind::bound(open))
            .ok_label(words.add.clone())
            .show(ui, |ui, _, selection| {
                let _ = TextField::search(words.search.clone(), Bind::bound(&mut *query)).limit(MAX_QUERY_CHARS).show(ui);
                if let Some(error) = error.as_deref() {
                    Text::new(plain_text::refusal(&t, error, None)).show(ui);
                }
                let columns = vec![
                    ColumnSpec::new(NAME_COLUMN, words.name.clone(), ColumnWidth::Content),
                    ColumnSpec::new(KIND_COLUMN, words.kind.clone(), ColumnWidth::Content),
                ];
                let positions: Vec<usize> = (0..list.len()).collect();
                let source = keyed(&positions, |at| *at).with_text(|at| Cow::Owned(list.get(*at).map_or_else(String::new, |c| c.name.clone())));
                let _ = Table::<usize>::new(words.list.clone(), columns)
                    .max_rows(LIST_ROWS)
                    .select(SelectMode::Multi)
                    .selection(Bind::bound(&mut *selection))
                    .empty(words.none.clone())
                    .show_items(ui, &source, &mut |at, icx| {
                        let Some(choice) = list.get(*at) else { return ListRow::new("") };
                        ListRow::new(choice.name.clone()).cells(icx.cells()).cell(KIND_COLUMN, t.name(&choice.kind).into_owned())
                    });
                if let Some(described) = selection.items.last().and_then(|at| list.get(*at)) {
                    Text::new(t.name(&described.summary).into_owned()).shade(Shade::Muted).show(ui);
                }
                !selection.items.is_empty()
            });
        match (shown.accepted, shown.closed) {
            (Some(selection), _) => Some(DialogResult::Ok((self.target.clone(), self.project, self.picked(&selection)))),
            (None, Some(_)) => Some(DialogResult::Cancel),
            (None, None) => None,
        }
    }
}

/// Opens the picker a row asked for, lists what its search finds, and posts what Add picked.
pub fn run(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    if let Some(InfoDialog::ParameterPicker(target)) = app.view.font_info.request.clone() {
        app.view.font_info.request = None;
        opened::<ParameterPicker>(app, &target, None);
        host.open(ParameterPicker::new(target));
    }
    if let Some((project, instances)) = app.view.project.picker.take() {
        // Its answer names the project.
        app.dialog_fonts.forget(NAME);
        app.view.project.adding = Some((project, instances.clone()));
        host.open(ParameterPicker::for_project(project, instances));
    }
    if let Some(picker) = host.get_mut::<ParameterPicker>()
        && picker.language != app.tongue.generation()
    {
        (picker.language, picker.listed) = (app.tongue.generation(), None);
    }
    if let Some(picker) = host.get_mut::<ParameterPicker>()
        && picker.needs_listing()
    {
        const LIST: &str = "font.customParameters.describe";
        match app.session.query(LIST, &picker.query_params()) {
            Ok(mut found) => {
                if !app.tongue.is_english()
                    && let Ok(every) = app.session.query(LIST, &json!({"scope": picker.target.scope.name()}))
                {
                    with_translated(&app.tongue, &mut found, &every, "parameters", ("name", &["summary"]), &picker.query);
                }
                picker.fill(&found);
            }
            Err(e) => {
                picker.error = Some(e.to_string());
                picker.listed = Some(picker.query.clone());
            }
        }
    }
    let Some(result) = host.take::<ParameterPicker>() else { return };
    // A picker that a new one took the place of is cancelled, and `adding` is of the new one by then.
    if let DialogResult::Ok((_, project, names)) = result {
        if let Some(project) = project {
            let adding = app.view.project.adding.take();
            // The list can have changed while the picker was open.
            let rows = adding.filter(|(of, _)| *of == project).map(|(_, rows)| rows).unwrap_or_default();
            if rows.is_empty() && !names.is_empty() {
                app.status = "Nothing added: the instances were changed or removed meanwhile".into();
            }
            app.sent.extend(project_adds(project, &rows, &names));
            return;
        }
        let Some((target, _)) = answered::<ParameterPicker>(app) else { return };
        for name in names {
            let mut p = target.params();
            p.insert("name".into(), json!(name));
            app.sent.push(Msg::run("font.customParameters.add", Value::Object(p)));
        }
    }
}

/// One `project.editInstance` per entry of `instances`, adding each of `names` as a custom parameter.
pub fn project_adds(project: u64, instances: &[usize], names: &[String]) -> Vec<Msg> {
    if names.is_empty() {
        return Vec::new();
    }
    let adds: Vec<Value> = names.iter().map(|name| json!({"action": "add", "name": name})).collect();
    instances
        .iter()
        .map(|k| Msg::run("project.editInstance", json!({"project": project, "instance": k, "changes": {"customParameters": adds}})))
        .collect()
}
