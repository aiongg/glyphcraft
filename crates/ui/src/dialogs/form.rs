//! The open dialog: its state in the app layer and what OK, Cancel and every edit do to the engine.
//!
//! Opening a [`Mode::Preview`] dialog begins an interaction (`Session::begin`); every change of a field previews the
//! command with the dialog's parameters on the font as it was when the dialog opened. OK commits the last preview as
//! one undo step; Cancel puts back the very font the dialog opened on. A [`Mode::RunOnOk`] dialog runs nothing while
//! it is open; OK runs the command once and a failure keeps the dialog open with its message. Agents can skip the
//! dialog and run the command with the same parameters: the result is the same font.
//!
//! The state lives in [`GlyphCraftApp::dialogs`] so the window and the control channel act on the same dialog: the
//! window's view (`host.rs`) shows it and turns what the person does into calls here; `control/dialogs.rs` calls the
//! same functions. These are the only calls outside `drain` that drive the engine: the interaction calls and the run
//! of OK, whose result decides whether the dialog stays open.

use craft::host::{PickId, PickRequest, Picked};
use glyphcraft_engine::cmd::every_master::Open;
use glyphcraft_engine::doc_ref;
use glyphcraft_engine::file_access::{self, Reader, Scope};
use serde_json::{Map, Value, json};

use std::collections::{HashMap, HashSet};

use super::fields::{self, Field, Kind, Needed, format_value, lock_key};
use super::lent::{self, Lent};
use super::spec::{Action, DialogSpec, Fields, Mode, Shaped, Tab, TargetedFields, Third};
use crate::app::GlyphCraftApp;
use crate::app::about::About;
use crate::app::notices;
use crate::shell::{every_master, every_weight, masters};
use craft::ui::runtime::commands::CommandRef;

/// The dialog state the app keeps: the open dialog and the folder chooser it waits for.
#[derive(Default)]
pub struct DialogState {
    /// The dialog that is open.
    pub open: Option<OpenDialog>,
    /// Counts the dialogs opened, so the window knows a dialog from the one before it.
    opened: u64,
    /// The place that asked for a picker of Font Info, until the picker opens in the same pass and keeps it.
    pub picking: Option<crate::places::Question>,
    /// The command that adds a style without a name yet, until the question for it opens in the same pass and keeps it.
    pub naming: Option<crate::places::Question>,
    /// The folder chooser asked for a field: its pick, the dialog's serial, the field, and whether OK follows the
    /// answer.
    choosing: Option<(PickId, u64, String, bool)>,
    /// Text an action put out for the system clipboard, until the window copies it.
    pub clipboard: Option<String>,
    /// Whether a modal dialog showed over the main window in the last frame: any dialog on the window's host, this
    /// module's or another, that blocks the window.
    pub modal: bool,
    /// The values of each filter dialog's last OK, by dialog id: the dialog opens with them again for the rest of the
    /// session.
    remembered: HashMap<String, Map<String, Value>>,
}

/// Most dialogs whose values [`DialogState`] keeps.
const MAX_REMEMBERED: usize = 256;

impl DialogState {
    /// Keeps `values` as the last OK of the dialog `id`.
    fn remember(&mut self, id: String, values: Map<String, Value>) {
        if self.remembered.len() < MAX_REMEMBERED || self.remembered.contains_key(&id) {
            self.remembered.insert(id, values);
        }
    }
}

/// A dialog that is open, with what its fields hold.
#[derive(Clone, Debug)]
pub struct OpenDialog {
    pub id: String,
    pub title: String,
    /// What makes the fields again at OK, for a [`Mode::RunOnOk`] dialog whose lists come from the font, and what it made
    /// them from ([`list_moved`]).
    listed: Option<(TargetedFields, Map<String, Value>)>,
    /// The master it keeps to, once it does ([`keep_to`]).
    pub only: Option<Only>,
    pub command: String,
    pub mode: Mode,
    pub buttons: [&'static str; 2],
    pub third: Option<Third>,
    pub message: &'static str,
    pub fields: Vec<Field>,
    /// Each field's value, by key.
    pub values: Map<String, Value>,
    /// What the command acts on (glyph, glyphs, layer, points…), fixed when the dialog opened.
    pub targets: Map<String, Value>,
    /// The other targets, when the command runs once for each: glyphs of a text selection shown in several layers. The
    /// runs are one step.
    pub also: Vec<Map<String, Value>>,
    /// The text field taking the keyboard of the control channel (`ui.dialog.click`, then `ui.text` and `ui.key`).
    pub editing: Option<Editing>,
    /// Why the last preview failed (OK waits until a preview succeeds), or, in [`Mode::RunOnOk`], why OK's run failed
    /// (until a field changes).
    pub error: Option<String>,
    /// Whose it is: who may look at its values, which can name files, and change them ([`mine`]). A tab shown is whose showed it.
    reader: Reader,
    /// The values that requests gave it, which nobody changed since: it runs with their rights.
    lent: Lent,
    pub actions: &'static [Action],
    /// How the field values become the command's parameters, for a [`Fields::Shaped`] dialog.
    pub shaped: Option<Shaped>,
    /// The tabs, when the dialog is one tab of several.
    pub tabs: Option<Tabs>,
    /// The font that was in front when it opened: what OK runs on.
    pub about: Option<About>,
    /// Which dialog this is among those opened; a tab shown keeps it.
    pub serial: u64,
    /// Moves with every change, so the window shows the values the app holds.
    pub revision: u64,
    /// A filter dialog: its values at OK are kept for the next time it opens ([`DialogState::remember`]).
    pub remember: bool,
    /// Fills the fields that show what OK will do ([`super::spec::Annotate`]).
    pub annotate: Option<super::spec::Annotate>,
    /// What the last preview says beside having worked: weights that did not take the change, a part it took out of its
    /// place.
    pub said: Option<notices::Told>,
    /// What it does to the masters, said after OK (`shell::every_master`).
    pub told: Option<crate::shell::every_master::Told>,
    /// The switch in Edit asks for every weight, and OK changes one ([`every_weight::says_alone`]).
    pub alone: bool,
    /// The place that opened it and waits for the reply of the command OK runs. It hears nothing when the dialog goes without.
    pub asked: Option<crate::places::Question>,
}

/// The master a dialog keeps to, by name, and the title without it.
#[derive(Clone, Debug)]
pub struct Only {
    pub title: String,
    pub master: String,
}

/// The tabs of an open dialog.
#[derive(Clone, Debug)]
pub struct Tabs {
    pub list: &'static [Tab],
    /// The tab showing.
    pub active: usize,
    /// The values of the tabs shown before, by the tab's dialog id.
    pub saved: Map<String, Value>,
}

/// The text field taking the keyboard and its text.
#[derive(Clone, Debug)]
pub struct Editing {
    pub field: String,
    pub text: String,
    /// Typing replaces the text: the field's text is selected when Tab or a click brings the keyboard to it.
    pub replace: bool,
    /// Who types it.
    by: Reader,
}

/// A key a dialog takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogKey {
    Return,
    Escape,
    Tab,
    Up,
    Down,
}

impl DialogKey {
    /// The key named `name` as the control channel names keys.
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "Return" | "Enter" => Self::Return,
            "Escape" | "Esc" => Self::Escape,
            "Tab" => Self::Tab,
            "ArrowUp" | "Up" => Self::Up,
            "ArrowDown" | "Down" => Self::Down,
            _ => return None,
        })
    }
}

impl OpenDialog {
    /// The command's parameters: the targets and every field's value (shaped, for a [`Fields::Shaped`] dialog). An
    /// empty folder or file field and a list that only shows its rows are left out.
    pub fn params(&self) -> Value {
        self.params_on(&self.targets)
    }

    /// The command's parameters on `targets`.
    fn params_on(&self, targets: &Map<String, Value>) -> Value {
        let values: Map<String, Value> = self
            .values
            .iter()
            .filter(|(k, v)| !self.fields.iter().any(|f| f.key == **k && (f.only_shows() || f.is_empty_path(v))))
            .filter(|(k, _)| !self.fields.iter().any(|f| f.same_as.is_some() && lock_key(&f.key) == **k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut m = targets.clone();
        m.extend(match &self.shaped {
            Some(s) => (s.params)(&values),
            None => values,
        });
        Value::Object(m)
    }

    /// What OK and the preview run: the command, or one `command.batch` of it on every set of targets.
    fn run(&self) -> CommandRef {
        let Some(spec) = glyphcraft_engine::find_command(&self.command).filter(|_| !self.also.is_empty()) else {
            return CommandRef::with_params(self.command.clone(), self.params());
        };
        let sets = std::iter::once(&self.targets).chain(&self.also).filter_map(|targets| match self.params_on(targets) {
            Value::Object(m) => Some(m),
            _ => None,
        });
        crate::app::targets::batch(spec, sets)
    }

    /// Gives the field `key` the checked `value`, for the one this thread works for, and brings linked fields in step.
    fn put(&mut self, key: &str, value: Value) {
        let before = self.values.clone();
        self.values.insert(key.to_string(), value);
        self.take_file(key);
        if let Some(s) = &self.shaped {
            (s.link)(&mut self.values, key);
        }
        self.sync_locks();
        self.lent.given(&self.id, key, &before, &self.values);
        // A field with a closed lock is a copy of this one.
        let copies: Vec<String> =
            self.fields.iter().filter(|f| f.same_as.as_deref() == Some(key) && self.locked(&f.key)).map(|f| f.key.clone()).collect();
        for copy in &copies {
            self.lent.given(&self.id, copy, &before, &self.values);
        }
        self.revision += 1;
    }

    /// Whether the value of `key` goes into what OK runs.
    fn counts(&self, key: &str) -> bool {
        self.fields.iter().any(|f| f.key == key && !f.only_shows())
    }

    /// The scope in which it runs for the one this thread works for ([`Lent::scope`]).
    fn scope(&self) -> Scope {
        self.lent.scope(&self.id, |key| self.counts(key))
    }

    /// `error` of a run in [`Self::scope`]. The person is told what of the dialog is an agent's.
    fn explained(&self, error: String) -> String {
        if !file_access::is_refusal(&error) || !Reader::here().is_free() || self.lent.reader(&self.id, |key| self.counts(key)).is_none() {
            return error;
        }
        let labels: Vec<String> =
            self.fields.iter().filter(|f| self.counts(&f.key) && self.lent.keys(&self.id).any(|key| key == f.key)).map(|f| f.label.clone()).collect();
        lent::explained(&error, &labels, self.lent.is_beyond())
    }

    /// A file given in the field `key` is what OK takes: the list of sources the field belongs to goes to its file.
    fn take_file(&mut self, key: &str) {
        let Some(field) = self.fields.iter().find(|f| f.key == key) else { return };
        let Kind::File { needed: Needed::While { key: source, is }, .. } = field.kind else { return };
        let given = self.values.get(key).is_some_and(|value| !field.is_empty_path(value));
        // A text field that stands in for the file keeps its text.
        if given && self.fields.iter().any(|f| f.key == source && !f.is_text()) {
            self.values.insert(source.to_string(), json!(is));
            if Reader::here().is_free() {
                self.lent.free(&self.id, source);
            }
        }
    }

    /// Gives every field whose lock is closed the value of the field it is the same as.
    fn sync_locks(&mut self) {
        for f in &self.fields {
            let Some(other) = &f.same_as else { continue };
            if self.locked(&f.key)
                && let Some(value) = self.values.get(other).cloned()
            {
                self.values.insert(f.key.clone(), value);
            }
        }
    }

    /// Shows `fields` in place of the ones shown: what the person chose stays where the new field takes it.
    fn take_fields(&mut self, fields: Vec<Field>) {
        let mut values = self.values.clone();
        for old in &self.fields {
            values.remove(&old.key);
        }
        for f in &fields {
            let chosen = self.values.get(&f.key).filter(|_| !f.only_shows()).and_then(|v| match (&f.kind, v.as_array(), f.default.as_array()) {
                // Of a list of the dialog's own, as the differences to merge: what went takes only itself with it, and
                // nothing is selected for the person.
                (Kind::Custom { .. }, Some(old), Some(offered)) => {
                    let offered: HashSet<&str> = offered.iter().filter_map(Value::as_str).collect();
                    let kept = old.iter().filter(|id| id.as_str().is_some_and(|id| offered.contains(id))).cloned().collect();
                    f.check(&Value::Array(kept)).ok()
                }
                _ => f.check(v).ok(),
            });
            values.insert(f.key.clone(), chosen.unwrap_or_else(|| f.default.clone()));
        }
        self.fields = fields;
        self.values = values;
        self.sync_locks();
    }

    /// Whether field `key` is tied to its `same_as` field by its closed lock.
    pub fn locked(&self, key: &str) -> bool {
        self.fields.iter().any(|f| f.key == key && f.same_as.is_some()) && self.values.get(&lock_key(key)).and_then(Value::as_bool).unwrap_or(false)
    }

    /// The third button, while the dialog has the field it answers.
    pub fn third(&self) -> Option<Third> {
        self.third.filter(|t| self.fields.iter().any(|f| f.key == t.key))
    }

    /// The caption of the third button.
    pub fn third_caption(&self) -> Option<&str> {
        let third = self.third()?;
        if !third.caption.is_empty() {
            return Some(third.caption);
        }
        match &self.fields.iter().find(|f| f.key == third.key)?.kind {
            Kind::Choice { choices, labels } => labels.get(choices.iter().position(|choice| choice == third.value)?).map(String::as_str),
            _ => None,
        }
    }

    /// The OK button's caption; empty for the common OK.
    pub fn ok_caption(&self) -> &'static str {
        self.third().and_then(|t| t.ok_caption).unwrap_or(self.buttons[0])
    }

    /// Whether OK can be pressed: a preview that failed leaves nothing to keep, a file to read has to be chosen,
    /// and a clean-up that finds nothing to change has nothing to apply.
    pub fn can_confirm(&self) -> bool {
        self.missing_file().is_none() && !self.fields.iter().any(|f| f.blocks_ok) && (self.error.is_none() || self.mode == Mode::RunOnOk)
    }

    /// The label of the file field OK waits for.
    pub fn missing_file(&self) -> Option<&str> {
        self.fields.iter().find(|f| f.needs_file(&self.values)).map(|f| f.label.as_str())
    }

    pub fn field(&self, key: &str) -> Result<&Field, String> {
        self.fields.iter().find(|f| f.key == key).ok_or_else(|| {
            let keys: Vec<&str> = self.fields.iter().map(|f| f.key.as_str()).collect();
            format!("the dialog has no field `{key}`; its fields are {}", keys.join(", "))
        })
    }
}

/// Most characters of the title a caller gives a dialog.
const MAX_TITLE: usize = 80;

/// The `title` in `params`: the words of the button that opens a dialog, without the … after them.
pub fn given_title(params: &Value) -> Option<String> {
    let title = params.get("title").and_then(Value::as_str)?.trim_end_matches('…').trim();
    (!title.is_empty()).then(|| title.chars().take(MAX_TITLE).collect())
}

/// `dialog.open {dialog | command, params?, title?, only?}`: opens a command's dialog → the `ui.dialog.inspect` reply. `title`
/// stands over it in place of its own: the words of the button that opened it. `only: true` keeps it to the master in use.
pub fn open_command(app: &mut GlyphCraftApp, params: &Value) -> Result<Value, String> {
    let given = match params.get("params") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(m)) => m.clone(),
        Some(_) => return Err("`params` must be a JSON object".into()),
    };
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let spec = match (text("dialog"), text("command")) {
        (Some(d), None) => super::find(d).ok_or_else(|| format!("no dialog `{d}`"))?,
        (None, Some(c)) => super::for_command(c).ok_or_else(|| format!("`{c}` has no dialog"))?,
        _ => return Err("give `dialog` or `command`".into()),
    };
    let mut opened = open(app, &spec, &given)?;
    if params.get("only") == Some(&Value::Bool(true)) {
        let master = every_master::in_use(app);
        keep_to(app, master.as_ref().map(|(id, name)| (id.as_str(), name.as_str())));
        opened = inspect(app);
    }
    let Some((title, dialog)) = given_title(params).zip(app.dialogs.open.as_mut()) else { return Ok(opened) };
    dialog.title = title;
    dialog.only = None;
    Ok(inspect(app))
}

/// Opens `spec`: the first values from `given` or the defaults, the targets from `given` or the selection, and the
/// first preview. A dialog with tabs opens on its first tab; a tab opens with its siblings.
pub fn open(app: &mut GlyphCraftApp, spec: &DialogSpec, given: &Map<String, Value>) -> Result<Value, String> {
    if let Fields::Tabs(list) = spec.fields {
        return open_tab(app, list, 0, given, &Map::new());
    }
    if let Some((list, index)) = tab_of(spec.id) {
        return open_tab(app, list, index, given, &Map::new());
    }
    open_one(app, spec, given, None, None)
}

/// The tab list that holds the dialog `id`, and its index there.
fn tab_of(id: &str) -> Option<(&'static [Tab], usize)> {
    super::SPECS.iter().flat_map(|specs| specs.iter()).find_map(|d| match d.fields {
        Fields::Tabs(list) => list.iter().position(|t| t.dialog.id == id).map(|i| (list, i)),
        _ => None,
    })
}

/// Opens the tab `index` of `list`. `saved`: the values of the tabs shown before ([`Tabs::saved`]).
fn open_tab(
    app: &mut GlyphCraftApp,
    list: &'static [Tab],
    index: usize,
    given: &Map<String, Value>,
    saved: &Map<String, Value>,
) -> Result<Value, String> {
    open_tab_as(app, list, index, given, saved, None)
}

/// The dialog of which another tab shows.
struct Goes {
    serial: u64,
    reader: Reader,
    lent: Lent,
}

fn open_tab_as(
    app: &mut GlyphCraftApp,
    list: &'static [Tab],
    index: usize,
    given: &Map<String, Value>,
    saved: &Map<String, Value>,
    goes_on: Option<Goes>,
) -> Result<Value, String> {
    let tab = list.get(index).ok_or_else(|| format!("the dialog has no tab {index}"))?;
    if let Fields::Tabs(_) = tab.dialog.fields {
        return Err(format!("the tab `{}` holds tabs of its own", tab.id));
    }
    open_one(app, &tab.dialog, given, Some(Tabs { list, active: index, saved: saved.clone() }), goes_on)
}

/// The key of [`Tabs::saved`] that holds the values of the tab shown last, for a tab shown for the first time.
const CARRY: &str = "";

fn open_one(
    app: &mut GlyphCraftApp,
    spec: &DialogSpec,
    given: &Map<String, Value>,
    tabs: Option<Tabs>,
    goes_on: Option<Goes>,
) -> Result<Value, String> {
    if let Some(d) = &app.dialogs.open {
        return Err(format!("the dialog `{}` is open: confirm or cancel it first", d.title));
    }
    let mut shaped = None;
    let mut listed = None;
    let asked: Vec<String> = given.iter().filter(|(_, value)| !value.is_null()).map(|(key, _)| key.clone()).collect();
    let mut given = given.clone();
    if let Some(window) = spec.window {
        for (key, value) in window(app) {
            given.entry(key).or_insert(value);
        }
    }
    doc_ref::settle(&app.session, spec.command, &mut given)?;
    let fields = match spec.fields {
        Fields::Filter => fields::filter_fields(&super::filter_entry(spec.command).ok_or_else(|| format!("`{}` is not a filter", spec.command))?)?,
        Fields::Fixed(list) => list(&app.session),
        Fields::Targeted(list) | Fields::TargetedShaped(list, _) => {
            if let Fields::TargetedShaped(_, params) = spec.fields {
                shaped = Some(Shaped { fields: |_| Vec::new(), given: |_, given| Ok(given.clone()), params, link: |_, _| {} });
            }
            let mut targets = given.clone();
            if !targets.contains_key("glyph") && !targets.contains_key("glyphs") {
                targets.extend(selection_targets(app, spec.command).into_iter().next().unwrap_or_default());
            }
            let fields = list(&mut app.session, &targets)?;
            if spec.mode == Mode::RunOnOk {
                listed = Some((list, targets));
            }
            fields
        }
        Fields::Shaped(s) => {
            shaped = Some(s);
            given = (s.given)(&app.session, &given)?;
            (s.fields)(&app.session)
        }
        Fields::Tabs(_) => return Err(format!("`{}` has tabs: open one of them", spec.title)),
    };
    if fields.len() > fields::MAX_FIELDS {
        return Err(format!("a dialog has at most {} fields", fields::MAX_FIELDS));
    }
    let mut values = fields::initial_values(&fields, &given)?;
    let mut targets: Map<String, Value> = given.iter().filter(|(k, _)| !values.contains_key(*k)).map(|(k, v)| (k.clone(), v.clone())).collect();
    let id = if spec.id.is_empty() { super::generated_id(spec.command) } else { spec.id.to_string() };
    // A filter dialog opens with the values of its last OK, where they still fit.
    let remember = matches!(spec.fields, Fields::Filter);
    if remember && let Some(last) = app.dialogs.remembered.get(&id) {
        for f in &fields {
            if given.get(&f.key).is_some_and(|v| !v.is_null()) {
                continue;
            }
            if let Some(v) = last.get(&f.key).and_then(|v| f.check(v).ok()) {
                values.insert(f.key.clone(), v);
            }
        }
    }
    let mut also = Vec::new();
    if targets.is_empty() {
        let mut sets = selection_targets(app, spec.command).into_iter();
        targets = sets.next().unwrap_or_default();
        also.extend(sets);
    }
    glyphcraft_engine::dialog::filters::first_values(&app.session, spec.command, &given, &targets, &mut values);
    // A tab shown before gets its values back; one shown first takes the values of the fields it shares with the tab
    // shown before it.
    if let Some(t) = &tabs {
        let earlier = t.saved.get(spec.id).and_then(Value::as_object).or_else(|| t.saved.get(CARRY).and_then(Value::as_object));
        for f in &fields {
            if given.contains_key(&f.key) {
                continue;
            }
            if let Some(v) = earlier.and_then(|m| m.get(&f.key)).and_then(|v| f.check(v).ok()) {
                values.insert(f.key.clone(), v);
            }
        }
    }
    // A master field opens on the master the window shows, unless it was given or the tab shown before had one.
    let carried = tabs
        .as_ref()
        .is_some_and(|t| t.saved.get(spec.id).or_else(|| t.saved.get(CARRY)).and_then(Value::as_object).is_some_and(|m| m.contains_key("master")));
    if !given.contains_key("master")
        && !carried
        && let Some(field) = fields.iter().find(|f| f.key == "master")
        && let Some(v) = app.session.font().ok().and_then(|f| masters::panel_master(f, &app.view)).and_then(|m| field.check(&json!(m.id)).ok())
    {
        values.insert("master".into(), v);
    }
    if spec.mode == Mode::Preview && targets.is_empty() {
        return Err(format!("{}: select a glyph first", spec.title));
    }
    match spec.mode {
        Mode::Preview => app.session.begin(spec.title).map_err(|e| e.to_string())?,
        // The command acts on the active document as a whole.
        Mode::RunOnOk => {
            app.session.doc().map_err(|e| e.to_string())?;
        }
    }
    let Goes { serial, reader, mut lent } = goes_on.unwrap_or_else(|| {
        app.dialogs.opened += 1;
        let mut lent = Lent::default();
        for key in &asked {
            // A shaped dialog has other keys than the command: what became of the parameter is not known.
            if values.contains_key(key) && shaped.is_none() { lent.given(&id, key, &Map::new(), &Map::new()) } else { lent.given_beyond() }
        }
        Goes { serial: app.dialogs.opened, reader: Reader::here(), lent }
    });
    if spec.command == "script.saveActionSet" {
        // Its steps come from the Actions window.
        app.view.actions.rights_of_set().run(|| lent.given_beyond());
    }
    let mut dialog = OpenDialog {
        id,
        listed,
        title: if app.catalog.in_places() { crate::app::names::step(spec.title).into_owned() } else { spec.title.to_string() },
        only: None,
        command: spec.command.to_string(),
        mode: spec.mode,
        buttons: spec.buttons,
        third: spec.third,
        message: spec.message,
        fields,
        values,
        targets,
        also,
        editing: None,
        error: None,
        reader,
        lent,
        actions: spec.actions,
        shaped,
        tabs,
        about: About::active(&app.session),
        serial,
        revision: 0,
        remember,
        annotate: spec.annotate,
        said: None,
        told: None,
        alone: false,
        asked: None,
    };
    if let Some(s) = dialog.shaped {
        (s.link)(&mut dialog.values, "");
    }
    dialog.sync_locks();
    app.dialogs.open = Some(dialog);
    preview(app);
    Ok(inspect(app))
}

/// Shows the tab `index` of the open dialog: the tab showing is put away as Cancel would, and its values are kept for
/// when it shows again.
pub fn switch_tab(app: &mut GlyphCraftApp, index: usize) -> Result<Value, String> {
    mine(app)?;
    let d = app.dialogs.open.as_ref().ok_or("no dialog is open")?;
    let Some(tabs) = &d.tabs else { return Err(format!("`{}` has no tabs", d.title)) };
    if index == tabs.active {
        return Ok(inspect(app));
    }
    let list = tabs.list;
    if list.get(index).is_none() {
        return Err(format!("the dialog has no tab {index}"));
    }
    own_font(app)?;
    commit_edit(app)?;
    let d = app.dialogs.open.take().ok_or("no dialog is open")?;
    if d.mode == Mode::Preview && app.session.interaction().is_some() {
        app.session.cancel().map_err(|e| e.to_string())?;
    }
    let mut saved = d.tabs.as_ref().map(|t| t.saved.clone()).unwrap_or_default();
    saved.insert(d.id.clone(), Value::Object(d.values.clone()));
    saved.insert(CARRY.into(), Value::Object(d.values.clone()));
    // Several sets of targets are read from the selection again.
    let given = if d.also.is_empty() { d.targets.clone() } else { Map::new() };
    let mut lent = d.lent.clone();
    if let Some(tab) = list.get(index).filter(|tab| d.tabs.as_ref().is_none_or(|tabs| !tabs.saved.contains_key(tab.dialog.id))) {
        lent.carry(&d.id, tab.dialog.id);
    }
    // The fields of the tab may be read from the files that the values name.
    let scope = lent.scope(list.get(index).map_or("", |tab| tab.dialog.id), |_| true);
    let goes_on = Goes { serial: d.serial, reader: d.reader.clone(), lent };
    match crate::control::for_reader(app, &scope, |app| open_tab_as(app, list, index, &given, &saved, Some(goes_on))) {
        Ok(_) => {
            // The window draws a dialog anew when its revision moves, and a tab's dialog starts at zero.
            if let Some(tab) = app.dialogs.open.as_mut() {
                tab.revision += d.revision + 1;
                tab.asked = d.asked;
            }
            Ok(inspect(app))
        }
        Err(e) => {
            // The tab showing stays, unless putting its preview away already closed it.
            if d.mode == Mode::RunOnOk {
                app.dialogs.open = Some(d);
            }
            app.status = e.clone();
            Err(e)
        }
    }
}

/// What the command acts on when the dialog names nothing, one set of parameters per run: when the person chose glyphs
/// ([`GlyphCraftApp::targets_chosen`]), what a fired command takes ([`GlyphCraftApp::with_targets`]: Font View's selection
/// while Font View shows with glyphs selected, else the text selection, else the canvas selection), else the glyph the
/// glyph panels show, as `glyph` with its shown layer for a command that acts on one layer and as `glyphs` for one that
/// acts on glyphs.
fn selection_targets(app: &mut GlyphCraftApp, command: &str) -> Vec<Map<String, Value>> {
    use glyphcraft_engine::params::TargetKind;
    if !app.targets_chosen() {
        return Vec::new();
    }
    let targeted = app.with_targets(CommandRef::new(command));
    let sets = crate::app::targets::target_sets(&targeted, command);
    if !sets.is_empty() {
        return sets;
    }
    let mut m = Map::new();
    let (Some(spec), Ok(font)) = (glyphcraft_engine::find_command(command), app.session.font()) else { return Vec::new() };
    let Some(glyph) = masters::shown_glyph(font, &app.view) else { return Vec::new() };
    if spec.targets.contains(&TargetKind::Layer) {
        m.insert("glyph".into(), json!(glyph.name));
        if let Some(layer) = masters::panel_layer(font, &app.view) {
            m.insert("layer".into(), json!(layer.id));
        }
    } else if spec.targets.contains(&TargetKind::Glyphs) {
        m.insert("glyphs".into(), json!([glyph.name]));
    } else {
        return Vec::new();
    }
    vec![m]
}

/// Runs the dialog's command on the font as it was when the dialog opened, with the rights of who gave the values. A dialog
/// that runs on OK only forgets the failure of the last OK.
fn preview(app: &mut GlyphCraftApp) {
    let scope = app.dialogs.open.as_ref().map_or_else(file_access::scope, OpenDialog::scope);
    crate::control::for_reader(app, &scope, preview_in);
    if scope == file_access::scope() {
        return;
    }
    if let Some(d) = app.dialogs.open.as_mut()
        && let Some(error) = d.error.take()
    {
        let error = d.explained(error);
        app.status.clone_from(&error);
        d.error = Some(error);
    }
}

fn preview_in(app: &mut GlyphCraftApp) {
    let alone = app.dialogs.open.as_ref().is_some_and(|d| every_weight::says_alone(app, &d.command));
    let Some(d) = app.dialogs.open.as_mut() else { return };
    d.revision += 1;
    d.alone = alone;
    if let Some(annotate) = d.annotate {
        let shown = annotate(&app.session, &d.params());
        d.values.extend(shown);
    }
    if d.mode == Mode::RunOnOk {
        d.error = None;
        return;
    }
    let asked = d.run();
    let (run, left_out) = for_every_weight(app, asked.clone());
    let result = app.session.preview(&run.id, &run.params);
    let fonts = app.session.interaction_start().zip(app.session.font().ok()).filter(|_| app.places.is_some());
    let told = result.as_ref().ok().zip(fonts).and_then(|(reply, (before, font))| {
        every_master::message_in(&app.tongue, (before, font), doc_of(app), &Open::of(&app.session), &asked, reply)
    });
    let said = result.as_ref().ok().and_then(|reply| app.notice(&run.id, reply)).or(left_out);
    if let Some(d) = app.dialogs.open.as_mut() {
        d.told = told;
        d.said = said;
        d.error = result.err().map(|e| e.to_string());
        if let Some(e) = &d.error {
            app.status = e.clone();
        }
    }
}

/// The font as the window with places reads it.
fn doc_of(app: &GlyphCraftApp) -> Option<&crate::places::shared::doc::Doc> {
    app.places.as_ref()?.doc.as_deref()
}

/// The fields that ask which masters a change is for; a dialog that keeps to one master has none of them.
const ASKS_FOR_MASTERS: [&str; 2] = ["masters", "unlike"];

/// Has the open dialog change the master in use alone, `master` by its id and its name, or the layers it was opened for.
pub fn keep_to(app: &mut GlyphCraftApp, master: Option<(&str, &str)>) {
    if mine(app).is_err() {
        return;
    }
    let Some(d) = app.dialogs.open.as_mut() else { return };
    for targets in std::iter::once(&mut d.targets).chain(&mut d.also).chain(d.listed.as_mut().map(|(_, from)| from)) {
        every_master::keep_params(targets, master.map(|(id, _)| id));
    }
    // What asks for the masters, as in Component from Selection.
    for key in ASKS_FOR_MASTERS {
        d.fields.retain(|field| field.key != key);
        d.values.remove(key);
    }
    if let Some((_, name)) = master {
        let title = d.title.trim_end_matches('…').to_string();
        d.title = format!("{title} {}", every_master::only_in(name));
        d.only = Some(Only { title, master: name.to_string() });
        // The history calls the step so as well.
        let title = d.title.clone();
        if app.session.interaction().is_some() && app.session.cancel().and_then(|_| app.session.begin(&title)).is_err() {
            app.status = title;
        }
    }
    preview(app);
}

/// `run`, a dialog's command, for every weight while the switch in Edit is on and the dialog is about a master's drawing, and
/// which weights do not take it. While Snap to Grid is off it leaves the grid aside, as an edit on the canvas does.
fn for_every_weight(app: &GlyphCraftApp, run: CommandRef) -> (CommandRef, Option<notices::Told>) {
    let (mut run, left_out) = match every_weight::for_dialog(app, &run) {
        Some(every) => {
            let left_out = every.told(&app.tongue);
            (every.command, left_out)
        }
        None => (run, None),
    };
    crate::canvas::tools::options::off_grid(app, &run.id, &mut run.params);
    (run, left_out)
}

/// Why a request may not work on the open dialog.
pub const NOT_YOURS: &str = "the open dialog is the person's at the computer: they confirm it, and ui.dialog.cancel puts it away";

/// Whether this thread may work on the open dialog: the person on any, which makes it theirs, a confined request on its own.
/// The values a request gave stay the request's until they are changed ([`Lent`]). Whatever reads or changes its values asks here first. Anybody may cancel it.
pub fn mine(app: &mut GlyphCraftApp) -> Result<(), String> {
    let Some(d) = app.dialogs.open.as_mut() else { return Ok(()) };
    if !d.reader.tells_here() {
        return Err(NOT_YOURS.into());
    }
    d.reader = Reader::here();
    Ok(())
}

/// `ui.dialog.set`: gives a field a value and previews it → the `ui.dialog.inspect` reply.
pub fn set(app: &mut GlyphCraftApp, key: &str, value: &Value) -> Result<Value, String> {
    mine(app)?;
    let d = app.dialogs.open.as_mut().ok_or("no dialog is open")?;
    let mut one = Map::from_iter([(key.to_string(), value.clone())]);
    doc_ref::settle(&app.session, &d.command, &mut one)?;
    let checked = d.field(key)?.check(one.get(key).unwrap_or(value))?;
    d.put(key, checked);
    if d.editing.as_ref().is_some_and(|e| e.field == key) {
        d.editing = None;
    }
    preview(app);
    Ok(inspect(app))
}

/// Takes the text of the field being edited as its value. A text that is not a value puts the field back and is the
/// error.
fn commit_edit(app: &mut GlyphCraftApp) -> Result<(), String> {
    let Some(d) = app.dialogs.open.as_mut() else { return Ok(()) };
    let Some(editing) = d.editing.take() else { return Ok(()) };
    d.revision += 1;
    let field = d.field(&editing.field)?;
    let current = d.values.get(&editing.field).map(format_value).unwrap_or_default();
    if editing.text.trim() == current {
        return Ok(());
    }
    let value = field.check(&json!(editing.text)).inspect_err(|e| app.status = e.clone())?;
    // Whoever ends the typing: the text is whose typed it.
    editing.by.scope().run(|| d.put(&editing.field, value));
    preview(app);
    Ok(())
}

/// A button that answers the third button's question: gives its field `value`, then confirms.
fn answer(app: &mut GlyphCraftApp, value: Option<&'static str>, person: bool) -> Result<Value, String> {
    mine(app)?;
    if let Some((key, value)) = app.dialogs.open.as_ref().and_then(OpenDialog::third).zip(value).map(|(t, v)| (t.key, v)) {
        commit_edit(app)?;
        set(app, key, &json!(value))?;
    }
    confirm_by(app, person)
}

/// OK in the window or `Return` there: may ask for a missing folder.
pub fn confirm_by_person(app: &mut GlyphCraftApp) -> Result<Value, String> {
    answer(app, app.dialogs.open.as_ref().and_then(OpenDialog::third).map(|t| t.ok), true)
}

/// The third button in the window.
pub fn third_by_person(app: &mut GlyphCraftApp) -> Result<Value, String> {
    answer(app, app.dialogs.open.as_ref().and_then(OpenDialog::third).map(|t| t.value), true)
}

/// `ui.dialog.confirm`: OK over the control channel.
pub fn confirm(app: &mut GlyphCraftApp) -> Result<Value, String> {
    confirm_by(app, false)
}

/// The pass that notes which dialog waits comes later: what closed holds the window no longer.
fn released(app: &mut GlyphCraftApp) {
    app.dialogs.modal &= app.dialogs.open.is_some();
}

/// Puts the font the open dialog is about in front. Once that font was closed, the dialog closes with it.
fn own_font(app: &mut GlyphCraftApp) -> Result<(), String> {
    let Some(about) = app.dialogs.open.as_ref().and_then(|d| d.about.clone()) else { return Ok(()) };
    if !about.is_open(&app.session) {
        app.dialogs.open = None;
        released(app);
    }
    about.show(app)
}

/// OK: the last preview becomes one undo step, or, in [`Mode::RunOnOk`], the command runs. `person`: the OK button or
/// `Return` in the window, which may ask for a missing folder.
fn confirm_by(app: &mut GlyphCraftApp, person: bool) -> Result<Value, String> {
    // With no dialog of this kind open, what holds the window is another's to release.
    if app.dialogs.open.is_none() {
        return Err("no dialog is open".into());
    }
    mine(app)?;
    let reply = accept_as_lent(app, person);
    released(app);
    reply
}

/// OK with the rights of who gave the values.
fn accept_as_lent(app: &mut GlyphCraftApp, person: bool) -> Result<Value, String> {
    own_font(app)?;
    commit_edit(app)?;
    let scope = app.dialogs.open.as_ref().map_or_else(file_access::scope, OpenDialog::scope);
    if scope == file_access::scope() {
        return accept(app, person);
    }
    let shown = app.dialogs.open.clone();
    crate::control::for_reader(app, &scope, |app| accept(app, person)).map_err(|error| {
        let error = shown.map_or(error.clone(), |d| d.explained(error));
        if let Some(d) = app.dialogs.open.as_mut().filter(|d| d.error.is_some()) {
            d.error = Some(error.clone());
            d.revision += 1;
        }
        app.status.clone_from(&error);
        error
    })
}

fn accept(app: &mut GlyphCraftApp, person: bool) -> Result<Value, String> {
    let Some(d) = &app.dialogs.open else { return Err("no dialog is open".into()) };
    if let Some(label) = d.missing_file() {
        return Err(format!("{}: choose a file for {label} first", d.title));
    }
    if super::scope::lacks_glyphs(&d.values, &d.params()) {
        return Err(format!("{}: select glyphs first, or turn Selected Glyphs off", d.title));
    }
    if d.mode == Mode::RunOnOk {
        return run_on_ok(app, person);
    }
    if let Some(e) = &d.error {
        return Err(format!("{}: the preview failed, so OK has nothing to keep: {e}", d.title));
    }
    let (title, mut said, mut told) = (d.title.clone(), d.said.clone(), d.told.clone());
    let kept = d.remember.then(|| (d.id.clone(), d.values.clone()));
    let asked = d.run();
    let (CommandRef { id: command, params }, left_out) = for_every_weight(app, asked.clone());
    let before = app.session.interaction_start().filter(|_| app.places.is_some()).cloned();
    let changed = app.session.commit().map_err(|e| e.to_string())?;
    // OK ran the command once more, with a check the preview had left out: it can have left a master as it was.
    let checked = app.session.committed().cloned();
    if let Some(reply) = &checked {
        told = before
            .zip(app.session.font().ok())
            .and_then(|(before, font)| every_master::message_in(&app.tongue, (&before, font), doc_of(app), &Open::of(&app.session), &asked, reply));
        said = app.notice(&command, reply).or(left_out);
    }
    if let Some((id, values)) = kept {
        app.dialogs.remember(id, values);
    }
    app.dialogs.open = None;
    match told {
        Some(told) => app.tell(told),
        None => match said {
            Some(said) => app.notify(said),
            None => app.status = format!("{title}: done"),
        },
    }
    let mut out = json!({"confirmed": true, "changed": changed, "command": command, "params": params});
    if let (Some(result), Some(out)) = (checked, out.as_object_mut()) {
        out.insert("result".into(), result);
    }
    Ok(out)
}

/// A dialog that runs on OK shows what OK will change, and the font and the files that was read from may have changed
/// since (another command, a script, an edit of a file on disk). So the lists made from them are made again: where one
/// comes out different, the new one is shown in its place and this returns true. A list the dialog was opened with, such
/// as Find Outline's matches, is not made from anything here and stands.
fn list_moved(app: &mut GlyphCraftApp) -> Result<bool, String> {
    let Some(d) = app.dialogs.open.as_mut() else { return Ok(false) };
    let mut moved = false;
    if let Some(annotate) = d.annotate {
        let shown = annotate(&app.session, &d.params());
        moved = shown.iter().any(|(key, value)| d.values.get(key) != Some(value));
        d.values.extend(shown);
    }
    if let Some((list, from)) = &d.listed {
        let mut fields = list(&mut app.session, from)?;
        if d.only.is_some() {
            fields.retain(|f| !ASKS_FOR_MASTERS.contains(&f.key.as_str()));
        }
        if !read_alike(&d.fields, &fields) {
            moved = true;
            d.take_fields(fields);
        }
    }
    Ok(moved)
}

/// Whether the two read the same: the same fields under the same labels, with the same rows in the lists that only show
/// and in those a dialog draws itself.
fn read_alike(shown: &[Field], now: &[Field]) -> bool {
    fn read(f: &Field) -> (&str, &str, bool, Option<&Value>) {
        let rows = match &f.kind {
            // A list of the dialog's own drawing, as the differences to merge.
            Kind::Custom { data, .. } => Some(data),
            _ => f.only_shows().then_some(&f.default),
        };
        (&f.key, &f.label, f.blocks_ok, rows)
    }
    shown.iter().map(read).eq(now.iter().map(read))
}

/// OK of a [`Mode::RunOnOk`] dialog: runs the command once, then opens the question its result asks for, as after a
/// menu item's run. A failure keeps the dialog open with the message. An empty folder field asks the folder chooser
/// when the person pressed OK, and OK follows the folder chosen; over the control channel it is an error.
fn run_on_ok(app: &mut GlyphCraftApp, person: bool) -> Result<Value, String> {
    let Some(d) = &app.dialogs.open else { return Err("no dialog is open".into()) };
    let missing = d.fields.iter().find(|f| f.needs_destination(d.values.get(&f.key).unwrap_or(&Value::Null))).map(|f| f.key.clone());
    if let Some(key) = missing {
        if person {
            ask_path(app, &key, true)?;
            return Ok(inspect(app));
        }
        let message = format!("`{key}` needs a folder: set it with ui.dialog.set");
        let title = d.title.clone();
        if let Some(d) = app.dialogs.open.as_mut() {
            d.error = Some(message.clone());
            d.revision += 1;
        }
        app.status = message.clone();
        return Err(format!("{title}: {message}"));
    }
    let title = d.title.clone();
    let refused = match list_moved(app) {
        Ok(false) => None,
        Ok(true) => Some("the list has changed since it was shown: read it, then press again".to_string()),
        Err(e) => Some(e),
    };
    if let Some(message) = refused {
        if let Some(d) = app.dialogs.open.as_mut() {
            d.error = Some(message.clone());
            d.revision += 1;
        }
        // Why the list cannot be made may name the dialog already.
        app.status = if message.starts_with(&title) { message } else { format!("{title}: {message}") };
        return Err(app.status.clone());
    }
    let Some(d) = &app.dialogs.open else { return Err("no dialog is open".into()) };
    let kept = d.remember.then(|| (d.id.clone(), d.values.clone()));
    let asked = d.run();
    let (CommandRef { id: command, params }, left_out) = for_every_weight(app, asked.clone());
    // A command of the window changes nothing in the font, so nothing follows from its result.
    if crate::shell::commands::find(&command).is_some() {
        return match crate::shell::commands::run(app, &CommandRef::with_params(command.clone(), params.clone())) {
            Ok(()) => {
                app.dialogs.open = None;
                app.status = format!("{title}: done");
                Ok(json!({"confirmed": true, "command": command, "params": params}))
            }
            Err(e) => {
                if let Some(d) = app.dialogs.open.as_mut() {
                    d.error = Some(e.clone());
                    d.revision += 1;
                }
                app.status = e.clone();
                Err(format!("{title}: {e}"))
            }
        };
    }
    // An export that leaves data out asks first, and its answer runs it.
    if person
        && let Some(asked) =
            crate::app::file_questions::ask(app, &craft::ui::runtime::commands::CommandRef::with_params(command.clone(), params.clone()))
    {
        if let Some((id, values)) = kept {
            app.dialogs.remember(id, values);
        }
        app.dialogs.open = None;
        app.view.file_questions.lend();
        return Ok(asked);
    }
    crate::places::frame::notes::before_command(app, &command, &params);
    let before = app.session.doc().ok().filter(|_| app.places.is_some()).map(|doc| std::sync::Arc::clone(&doc.font));
    let began = app.session.doc().ok().map(|doc| doc.revision);
    match app.session.execute(&command, &params) {
        Ok(result) => {
            if let Some((id, values)) = kept {
                app.dialogs.remember(id, values);
            }
            let asked_by = app.dialogs.open.take().and_then(|dialog| dialog.asked);
            let exported = if person { crate::app::export_results::after_run(app, &command, &result) } else { None };
            let name = app.session.font().ok().filter(|_| before.is_some()).and_then(|font| every_master::step_name(font, &asked));
            if let Some((began, name)) = began.zip(name) {
                app.session.name_newest_step(began, &name);
            }
            let told = before.zip(app.session.font().ok()).and_then(|(before, font)| {
                every_master::message_in(&app.tongue, (&before, font), doc_of(app), &Open::of(&app.session), &asked, &result)
            });
            // A command whose result asks a question waits for the answer: the question says how it ends.
            let asks = super::after::after(&command, &params, &result).is_some();
            match told {
                Some(told) => app.tell(told),
                None => match exported {
                    Some(exported) => app.status = exported,
                    None => match app.notice(&command, &result).or(left_out) {
                        Some(notice) => app.notify(notice),
                        None if asks => app.status.clear(),
                        None => app.status = format!("{title}: done"),
                    },
                },
            }
            super::after::after_run(app, &command, &params, &result);
            crate::app::kept_texts::after_run(app, &command);
            if let Some(question) = asked_by {
                app.reply_to(question, Ok(result.clone()));
            }
            Ok(json!({"confirmed": true, "command": command, "params": params, "result": result}))
        }
        Err(e) => {
            // What stops an export is listed in its own window, with the glyphs and the code to show.
            let listed = if person { crate::app::export_results::after_error(app, &command, &e) } else { None };
            let in_window = listed.is_some();
            let e = listed.unwrap_or_else(|| e.to_string());
            if in_window {
                if let Some((id, values)) = kept {
                    app.dialogs.remember(id, values);
                }
                app.dialogs.open = None;
            } else if let Some(d) = app.dialogs.open.as_mut() {
                d.error = Some(e.clone());
                d.revision += 1;
            }
            app.status = e.clone();
            Err(format!("{title}: {e}"))
        }
    }
}

/// The chooser for the folder or file field `key`; the answer arrives on a later pass ([`poll_chooser`]). `then_ok`:
/// OK follows the path chosen.
pub fn choose(app: &mut GlyphCraftApp, key: &str, then_ok: bool) -> Result<(), String> {
    mine(app)?;
    ask_path(app, key, then_ok)
}

fn ask_path(app: &mut GlyphCraftApp, key: &str, then_ok: bool) -> Result<(), String> {
    let d = app.dialogs.open.as_ref().ok_or("no dialog is open")?;
    let field = d.field(key)?;
    let title = fields::shown(&app.tongue, &field.label).into_owned();
    let request = match &field.kind {
        Kind::Folder => PickRequest::folder(title.clone()),
        Kind::File { save, extensions, .. } => {
            let mut request = if *save { PickRequest::save(title.clone()) } else { PickRequest::open(title.clone()) };
            for extension in extensions {
                request = request.filter(extension.to_ascii_uppercase(), &[extension.as_str()]);
            }
            match extensions.first() {
                Some(first) if *save => request.suggested_extension(first.as_str()),
                _ => request,
            }
        }
        _ => return Err(format!("`{key}` is not a folder or file field")),
    };
    let request = request.title(title);
    let serial = d.serial;
    let pick = app.host.files().pick(request);
    app.dialogs.choosing = Some((pick, serial, key.to_string(), then_ok));
    Ok(())
}

/// Takes the chooser's answer, which is the person's whoever opened it and whoever acted since: the field gets the path, and
/// OK follows when the person pressed it. A cancelled chooser changes nothing.
pub fn poll_chooser(app: &mut GlyphCraftApp) {
    let Some((pick, serial, key, then_ok)) = app.dialogs.choosing.take() else { return };
    let Some(answer) = app.host.files().take_answer(pick) else {
        app.dialogs.choosing = Some((pick, serial, key, then_ok));
        return;
    };
    if app.dialogs.open.as_ref().is_none_or(|d| d.serial != serial) {
        return;
    }
    crate::control::persons(app, |app| take_chosen(app, answer, &key, then_ok));
}

fn take_chosen(app: &mut GlyphCraftApp, answer: Picked, key: &str, then_ok: bool) {
    let result = match crate::app::files::chosen(answer) {
        Picked::Paths(paths) => match paths.first() {
            Some(path) => own_font(app)
                .and_then(|()| set(app, key, &json!(path.to_string_lossy())))
                .and_then(|_| if then_ok { confirm_by(app, true).map(drop) } else { Ok(()) }),
            None => Ok(()),
        },
        Picked::Cancelled => Ok(()),
        other => {
            log::warn!("`{key}`: no file window: {other:?}");
            Err("The file window could not be opened. Type the path in the field instead".to_string())
        }
    };
    if let Err(e) = result {
        app.status = e;
    }
}

/// An item of the actions menu: runs its query with the dialog's parameters and puts the `text` of the result out for
/// the system clipboard → `{action, command, text, result}`. The status line shows the result's first warning.
pub fn run_action(app: &mut GlyphCraftApp, id: &str) -> Result<Value, String> {
    mine(app)?;
    let d = app.dialogs.open.as_ref().ok_or("no dialog is open")?;
    let action = *d.actions.iter().find(|a| a.id == id).ok_or_else(|| format!("the dialog has no action `{id}`"))?;
    own_font(app)?;
    commit_edit(app)?;
    let d = app.dialogs.open.as_ref().ok_or("no dialog is open")?;
    let (scope, params) = (d.scope(), d.params());
    let ran = crate::control::for_reader(app, &scope, |app| app.session.query(action.command, &params).map_err(|e| e.to_string()));
    let result = ran.map_err(|e| app.dialogs.open.as_ref().map_or(e.clone(), |d| d.explained(e)))?;
    let text = result.get("text").and_then(Value::as_str).map(str::to_string);
    if let Some(t) = &text {
        app.dialogs.clipboard = Some(t.clone());
        app.status = match result.pointer("/warnings/0").and_then(Value::as_str) {
            Some(warning) => format!("{}: copied; {warning}", action.label),
            None => format!("{}: copied", action.label),
        };
    }
    Ok(json!({"action": action.id, "command": action.command, "text": text, "result": result}))
}

/// `ui.dialog.cancel` and Cancel: the font as it was when the dialog opened.
pub fn cancel(app: &mut GlyphCraftApp) -> Result<Value, String> {
    let d = app.dialogs.open.take().ok_or("no dialog is open")?;
    released(app);
    if d.mode == Mode::Preview && app.session.interaction().is_some() {
        app.session.cancel().map_err(|e| e.to_string())?;
    }
    app.status = format!("{}: cancelled", d.title);
    Ok(json!({"cancelled": true}))
}

/// Closes a dialog whose document went away under it, and says so: nothing is left to act on.
pub fn close_if_gone(app: &mut GlyphCraftApp) {
    let Some(d) = &app.dialogs.open else { return };
    let closed = d.about.as_ref().filter(|about| !about.is_open(&app.session)).map(About::closed);
    if closed.is_some() || (d.mode == Mode::Preview && app.session.interaction().is_none()) {
        app.dialogs.open = None;
        released(app);
    }
    if let Some(words) = closed {
        app.status = words;
        app.status_failed = true;
    }
}

/// `ui.dialog.inspect`: the open dialog, its fields and values, and the parameters OK runs. Of a dialog that is somebody
/// else's only which one it is: its values and its lists can come from files a confined request must not know of.
pub fn inspect(app: &GlyphCraftApp) -> Value {
    let Some(d) = &app.dialogs.open else { return json!({"open": false}) };
    if !d.reader.tells_here() {
        return json!({
            "open": true, "dialog": d.id, "title": d.title, "command": d.command, "mode": d.mode.word(), "message": NOT_YOURS,
            "tabs": null, "fields": [], "editing": null, "params": null, "error": null, "actions": null, "buttons": ["cancel"],
            "captions": {}, "canChooseFolder": false,
        });
    }
    let fields: Vec<Value> = d
        .fields
        .iter()
        .map(|f| {
            let mut m = f.describe();
            m.insert("value".into(), d.values.get(&f.key).cloned().unwrap_or(Value::Null));
            m.insert("focused".into(), json!(d.editing.as_ref().is_some_and(|e| e.field == f.key)));
            m.insert("enabled".into(), json!(!d.locked(&f.key)));
            Value::Object(m)
        })
        .collect();
    let tabs = d.tabs.as_ref().map(|t| {
        t.list
            .iter()
            .enumerate()
            .map(|(i, tab)| json!({"id": tab.dialog.id, "tab": tab.id, "label": tab.label, "active": i == t.active}))
            .collect::<Vec<_>>()
    });
    let actions: Vec<Value> = d.actions.iter().map(|a| json!({"id": a.id, "label": a.label, "command": a.command})).collect();
    let caption = |given: &'static str, common: &'static str| if given.is_empty() { common } else { given };
    let (ok, cancel) = (caption(d.ok_caption(), "OK"), caption(d.buttons[1], "Cancel"));
    let mut captions = Map::new();
    captions.insert("ok".into(), json!(ok));
    let mut buttons = vec![json!("ok")];
    if let Some(t) = d.third() {
        captions.insert(t.id.into(), json!(d.third_caption().unwrap_or(t.id)));
        buttons.push(json!(t.id));
    }
    captions.insert("cancel".into(), json!(cancel));
    buttons.push(json!("cancel"));
    json!({
        "open": true,
        "dialog": d.id,
        "title": d.title,
        "command": d.command,
        "mode": d.mode.word(),
        "message": if d.message.is_empty() { Value::Null } else { json!(d.message) },
        "tabs": tabs,
        "fields": fields,
        "editing": d.editing.as_ref().map(|e| json!({"field": e.field, "text": e.text})),
        "params": d.params(),
        "error": d.error,
        "actions": if actions.is_empty() { Value::Null } else { json!(actions) },
        "buttons": buttons,
        "captions": captions,
        "canChooseFolder": true,
    })
}

/// `ui.dialog.click {id}`: presses a control of the open dialog: `ok`, `cancel`, the third button, a tab or an action
/// by its id, or a field by its key (a checkbox or lock toggles; a text field takes the keyboard with its text
/// selected; a folder or file field opens the chooser).
pub fn click(app: &mut GlyphCraftApp, id: &str) -> Result<Value, String> {
    if id != "cancel" {
        mine(app)?;
    }
    let d = app.dialogs.open.as_ref().ok_or_else(|| format!("no control `{id}`: no dialog is open"))?;
    let third = d.third();
    match id {
        "ok" => return answer(app, third.map(|t| t.ok), false),
        "cancel" => return cancel(app),
        _ if third.is_some_and(|t| t.id == id) => return answer(app, third.map(|t| t.value), false),
        _ => {}
    }
    if let Some(index) = d.tabs.as_ref().and_then(|t| t.list.iter().position(|tab| tab.dialog.id == id)) {
        return switch_tab(app, index);
    }
    if d.actions.iter().any(|a| a.id == id) {
        return run_action(app, id);
    }
    let field = d.field(id)?.clone();
    match &field.kind {
        Kind::Bool | Kind::Lock => {
            let on = d.values.get(id).and_then(Value::as_bool).unwrap_or(false);
            commit_edit(app)?;
            set(app, id, &json!(!on))
        }
        Kind::Folder | Kind::File { .. } => {
            commit_edit(app)?;
            choose(app, id, false)?;
            Ok(inspect(app))
        }
        Kind::Number { .. } | Kind::Integer { .. } | Kind::Text { .. } => {
            commit_edit(app)?;
            focus(app, &field.key);
            Ok(inspect(app))
        }
        Kind::Choice { .. } => Err(format!("`{id}` is a pop-up menu: choose with ui.dialog.set")),
        Kind::Multi { .. } => Err(format!("`{id}` is a row of checkboxes: give the ticked words with ui.dialog.set")),
        Kind::Order { .. } => Err(format!("`{id}` is a list whose rows are dragged: give the order with ui.dialog.set")),
        Kind::List { select: true, .. } => Err(format!("`{id}` is a list: give the selected rows with ui.dialog.set")),
        Kind::List { select: false, .. } => Err(format!("`{id}` only shows its rows")),
        Kind::Custom { kind, .. } => Err(format!("`{id}` is a {}: give its value with ui.dialog.set", kind.name)),
    }
}

/// Gives the text field `key` the keyboard, its text selected.
fn focus(app: &mut GlyphCraftApp, key: &str) {
    if let Some(d) = app.dialogs.open.as_mut() {
        let text = d.values.get(key).map(format_value).unwrap_or_default();
        d.editing = Some(Editing { field: key.to_string(), text, replace: true, by: Reader::here() });
        d.revision += 1;
    }
}

/// A key for the open dialog from the control channel: in a text field `Return` takes the typed value, `Escape` drops
/// it, `Tab` and `Shift+Tab` take it and move to the next or previous text field, `Up` and `Down` step a number by 1,
/// by 10 with `Shift`; with no field taking the keyboard `Return` is OK and `Escape` is Cancel. `None` when no dialog is
/// open.
pub fn key(app: &mut GlyphCraftApp, key: DialogKey, shift: bool) -> Option<Result<Value, String>> {
    let cancels = key == DialogKey::Escape && app.dialogs.open.as_ref()?.editing.is_none();
    if !cancels && let Err(e) = mine(app) {
        return Some(Err(e));
    }
    let d = app.dialogs.open.as_mut()?;
    let editing = d.editing.clone();
    let result = match (key, editing) {
        (DialogKey::Return, Some(_)) => commit_edit(app).map(|()| inspect(app)),
        (DialogKey::Return, None) => confirm_by(app, false),
        (DialogKey::Escape, Some(_)) => {
            d.editing = None;
            d.revision += 1;
            Ok(inspect(app))
        }
        (DialogKey::Escape, None) => cancel(app),
        (DialogKey::Tab, editing) => {
            let text_fields: Vec<String> = d.fields.iter().filter(|f| f.is_text()).map(|f| f.key.clone()).collect();
            let at = editing.and_then(|e| text_fields.iter().position(|k| *k == e.field));
            let count = text_fields.len();
            let next = match (at, shift) {
                _ if count == 0 => None,
                (None, false) => Some(0),
                (None, true) => Some(count - 1),
                (Some(i), false) => Some((i + 1) % count),
                (Some(i), true) => Some((i + count - 1) % count),
            };
            commit_edit(app).map(|()| {
                if let Some(k) = next.and_then(|i| text_fields.get(i)) {
                    focus(app, k);
                }
                inspect(app)
            })
        }
        (DialogKey::Up | DialogKey::Down, Some(e)) => step(app, &e, key == DialogKey::Up, shift),
        (DialogKey::Up | DialogKey::Down, None) => Ok(inspect(app)),
    };
    Some(result)
}

/// `Up` or `Down` in a number field: the typed text (or the value) one step on, previewed.
fn step(app: &mut GlyphCraftApp, editing: &Editing, up: bool, shift: bool) -> Result<Value, String> {
    let d = app.dialogs.open.as_ref().ok_or("no dialog is open")?;
    let field = d.field(&editing.field)?.clone();
    let current = field.check(&json!(editing.text)).or_else(|_| d.values.get(&field.key).cloned().ok_or("no value"))?;
    let Some(next) = field.step(&current, up, shift) else { return Ok(inspect(app)) };
    set(app, &field.key, &next)?;
    focus(app, &field.key);
    Ok(inspect(app))
}

/// `ui.text` with a text field taking the keyboard: types into it. `false` when none does.
pub fn type_text(app: &mut GlyphCraftApp, text: &str) -> bool {
    if mine(app).is_err() {
        return false;
    }
    let Some(d) = app.dialogs.open.as_mut() else { return false };
    let max = d.editing.as_ref().and_then(|e| d.fields.iter().find(|f| f.key == e.field)).map_or(fields::MAX_FIELD_TEXT, Field::max_text);
    let Some(editing) = d.editing.as_mut() else { return false };
    editing.by = Reader::here();
    if editing.replace {
        editing.text.clear();
        editing.replace = false;
    }
    let room = max.saturating_sub(editing.text.chars().count());
    editing.text.extend(text.chars().take(room));
    d.revision += 1;
    true
}

/// The engine command the window answers with a dialog of its own ([`open_command`]): the engine's would preview on
/// the window's session without the window showing it.
pub const OPEN: &str = "dialog.open";
