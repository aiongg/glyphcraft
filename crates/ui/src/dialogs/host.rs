//! The open spec dialog on the window's `DialogHost`.
//!
//! [`run`] keeps the host in step with the app: it opens a [`SpecDialog`] when the app has a dialog open, shows the
//! app's values after every change, and closes it when the app closed the dialog (OK, a control request, the document
//! gone). What the person does in it comes back as [`Event`]s that `run` applies through `form.rs`, the same calls the
//! control channel makes.

use std::borrow::Cow;
use std::collections::BTreeMap;

use craft::behavior::{DisplayOrder, ItemSource, SelectionChange};
use craft::theme::variant::Tone;
use craft::ui::contract::{Bind, CollectionEvent, Entry, Props as _, Show as _, ShowCollection as _, Trigger};
use craft::ui::dialog::{DialogHost, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::display::Text;
use craft::ui::menu::Menu;
use craft::ui::notices::Notice;
use craft::ui::patterns::form_dialogs::{DialogFields, FormDialog, Param, ParamRows};
use craft::ui::runtime::env::{Env, Label};
use craft::ui::runtime::focus::Initial;
use craft::ui::sections::{DialogRole, FooterButton};
use craft::ui::tabs::{Tab, TabKind, TabStrip};
use egui::Ui;
use serde_json::{Map, Value};

use super::fields::{Field, Kind, shown as in_language};
use super::form::{self, OpenDialog};
use super::windows;
use crate::app::GlyphCraftApp;
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::icons;
use crate::shell::every_master;
use crate::shell::every_weight::EveryWeightWords;

craft::ui::words! {
    /// The words of the spec dialogs beside the common OK and Cancel.
    pub struct DialogWords {
        /// The menu of a dialog's actions, at its bottom left.
        actions: "glyphcraftDialog.actions" = "Actions";
        /// Why OK is greyed out while a file field is empty.
        choose_file: "glyphcraftDialog.chooseFile" = "Choose a file first";
    }
}

/// What the person did in the dialog in one pass.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A field took a value.
    Set(String, Value),
    /// A tab, by its index.
    Tab(usize),
    /// An item of the actions menu, by its id.
    Action(String),
    /// The folder chooser for a folder field.
    Choose(String),
    Confirm,
    Third,
}

/// What the dialog shows: a copy of the app's [`OpenDialog`], taken when its revision moves. Its texts are English;
/// [`view`] translates them.
#[derive(Clone, Debug)]
pub struct FormView {
    /// The dialog's id, which its place on the screen is kept under.
    pub id: String,
    pub serial: u64,
    pub revision: u64,
    pub title: String,
    /// The master the dialog keeps to, which follows the title.
    pub only: Option<String>,
    /// The tab labels and the tab showing.
    pub tabs: Option<(Vec<String>, usize)>,
    pub message: String,
    /// OK changes one weight while the switch in Edit asks for every one.
    pub alone: bool,
    pub fields: Vec<Field>,
    pub values: Map<String, Value>,
    pub error: Option<String>,
    /// The OK and Cancel captions; empty for the common words.
    pub ok: String,
    pub cancel: String,
    /// The field the third button answers, and the button's id and caption.
    pub third: Option<(String, String)>,
    pub third_key: Option<String>,
    /// The actions menu: id and label.
    pub actions: Vec<(String, String)>,
    pub can_confirm: bool,
    /// OK waits for a file to be chosen.
    pub needs_file: bool,
}

impl FormView {
    pub fn of(d: &OpenDialog) -> Self {
        let third = d.third();
        FormView {
            id: d.id.clone(),
            serial: d.serial,
            revision: d.revision,
            title: d.only.as_ref().map_or(d.title.as_str(), |only| only.title.as_str()).to_string(),
            only: d.only.as_ref().map(|only| only.master.clone()),
            tabs: d.tabs.as_ref().map(|t| (t.list.iter().map(|tab| tab.label.to_string()).collect(), t.active)),
            message: d.message.to_string(),
            alone: d.alone,
            fields: d.fields.clone(),
            values: d.values.clone(),
            error: d.error.clone(),
            ok: d.ok_caption().to_string(),
            cancel: d.buttons[1].to_string(),
            third: third.map(|t| (t.id.to_string(), d.third_caption().unwrap_or(t.id).to_string())),
            third_key: third.map(|t| t.key.to_string()),
            actions: d.actions.iter().map(|a| (a.id.to_string(), a.label.to_string())).collect(),
            can_confirm: d.can_confirm(),
            needs_file: d.missing_file().is_some(),
        }
    }

    /// The title in the language of `t`.
    fn titled(&self, t: &Tongue) -> String {
        let title = in_language(t, &self.title);
        match &self.only {
            Some(master) => every_master::only_in_drawn(t, &title, master),
            None => title.into_owned(),
        }
    }

    /// What the buttons answer: the label of the field of the third button. It is a sentence of any length, so it stands
    /// under the message, where it wraps, and not in a row.
    fn question(&self) -> Option<&str> {
        let key = self.third_key.as_ref()?;
        self.fields.iter().find(|field| field.key == *key).map(|field| field.label.as_str()).filter(|label| !label.is_empty())
    }

    /// The rows: a heading before each run of fields under one, without the field the buttons answer ([`Self::question`]).
    fn params(&self, t: &Tongue) -> Vec<Param> {
        let mut params = Vec::with_capacity(self.fields.len() + 1);
        let mut group: Option<&str> = None;
        for field in &self.fields {
            if Some(&field.key) == self.third_key.as_ref() {
                continue;
            }
            if field.group.as_deref() != group {
                group = field.group.as_deref();
                if let Some(heading) = field.shown_group(t) {
                    params.push(Param::section(Label::from(heading.into_owned())));
                }
            }
            let param = field.param(t);
            // A name that is filled in is an offer or the name as it was: typing replaces it.
            let named = matches!(field.key.as_str(), "name" | "newName") && matches!(field.kind, Kind::Text { lines: 1, .. });
            params.push(if named { param.select_on_focus() } else { param });
        }
        params
    }

    /// The values as the rows hold them.
    fn rows(&self) -> DialogFields {
        let mut rows = DialogFields::new();
        for field in &self.fields {
            if let Some(value) = self.values.get(&field.key) {
                rows.set(field.key.clone(), field.to_field_value(value));
            }
        }
        rows
    }
}

/// The open spec dialog as the host shows it.
pub struct SpecDialog {
    id: DialogId,
    /// The serial of the app's dialog, as text: the host keeps it with a Cancel ([`DialogHost::take_keyed`]).
    key: String,
    view: FormView,
    rows: DialogFields,
    /// What the person did, until [`run`] takes it.
    events: Vec<Event>,
    /// The app closed the dialog: the next pass ends it.
    closing: bool,
    /// Text for the system clipboard, copied in the next pass.
    clipboard: Option<String>,
    /// A button of the pointer was down in the last pass.
    down: bool,
    /// The pointer is still down since a change was not taken: OK under it was pressed for that change.
    held: bool,
    /// The fields whose rows show a value the app did not take, and why.
    untaken: BTreeMap<String, String>,
}

impl SpecDialog {
    pub fn new(view: FormView) -> Self {
        SpecDialog {
            id: dialog_id("glyphcraft.specDialog"),
            key: view.serial.to_string(),
            rows: view.rows(),
            view,
            events: Vec::new(),
            closing: false,
            clipboard: None,
            down: false,
            held: false,
            untaken: BTreeMap::new(),
        }
    }

    /// Shows the app's values from the next pass on.
    fn refresh(&mut self, view: FormView) {
        self.rows = view.rows();
        self.view = view;
        self.untaken.clear();
    }

    /// Why OK, or an item of the actions menu, would not run what the person entered.
    fn blocks_ok(&self) -> Option<String> {
        if self.held { Some(NOT_TAKEN.into()) } else { self.untaken.values().next().cloned() }
    }

    /// What the person did since the last call.
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }
}

impl StackDialog for SpecDialog {
    type Result = ();

    fn id(&self) -> DialogId {
        self.id
    }

    fn key(&self) -> Option<&str> {
        Some(&self.key)
    }

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<()>> {
        if self.closing {
            return Some(DialogResult::Cancel);
        }
        if let Some(text) = self.clipboard.take() {
            ui.ctx().copy_text(text);
        }
        let shown = view(ui, &self.view, &mut self.rows);
        self.events.extend(shown.events);
        self.down = ui.input(|input| input.pointer.any_down());
        shown.cancelled.then_some(DialogResult::Cancel)
    }
}

/// What one pass of the dialog reports.
pub struct Shown {
    pub events: Vec<Event>,
    /// Cancel, Escape or the close action.
    pub cancelled: bool,
}

/// One pass of the dialog over `rows`, the values its rows hold.
pub fn view(ui: &mut Ui, v: &FormView, rows: &mut DialogFields) -> Shown {
    let words = Env::of(ui).words::<DialogWords>();
    let t = Tongue::of(ui);
    let text = |english: &str| Label::from(in_language(&t, english).into_owned());
    let params = v.params(&t);
    let before = rows.clone();
    let mut events = Vec::new();
    let mut action = None;
    let actions: Vec<Entry<String>> = v.actions.iter().map(|(id, label)| Entry::new(id.clone(), text(label))).collect();
    let title = Label::from(v.titled(&t));
    let mut dialog = FormDialog::new(title.clone(), Bind::bound(&mut *rows)).accept_stays_open(true).alt_resets(false).ok_enabled(v.can_confirm);
    // The host drops a closed dialog. Craft's own note of it as closed would outlive that for one in a window of its own,
    // and the next form would not show.
    dialog = dialog.opened(Bind::given(true));
    dialog = dialog.shaped(windows::form(ui, &format!("spec.{}", v.id)));
    if v.fields.iter().any(|f| f.blocks_ok) {
        // Nothing in the body and no OK takes the keyboard, and craft's Escape needs something in the dialog that has it.
        dialog = dialog.initial_focus(Initial::First);
    }
    if v.needs_file {
        dialog = dialog.ok_reason(words.choose_file.clone());
    }
    if !v.ok.is_empty() {
        dialog = dialog.ok_label(text(&v.ok));
    }
    if !v.cancel.is_empty() {
        dialog = dialog.cancel_label(text(&v.cancel));
    }
    if let Some((_, caption)) = &v.third {
        dialog = dialog.extra_buttons([FooterButton::new(text(caption), DialogRole::Other).enabled(v.can_confirm)]);
    }
    if !actions.is_empty() {
        let label = words.actions.clone();
        let action = &mut action;
        dialog = dialog.footer_extra(move |ui| {
            let more = icons::button("more").label(label.clone()).show(ui);
            let menu = Menu::new(label.clone()).opened_by(&more, Trigger::Click);
            if let Some(id) = windows::own_room(ui, |ui| menu.pick(ui, &actions).picked) {
                *action = Some(id);
            }
        });
    }
    let shown = dialog.show(ui, |ui, cx, fields| {
        if let Some((labels, active)) = &v.tabs {
            let labels: Vec<String> = labels.iter().map(|label| in_language(&t, label).into_owned()).collect();
            let strip = TabStrip::new(title.clone())
                .kind(TabKind::Text)
                .shown(*active)
                .show_items(ui, &Labels(&labels), &mut |key, _| Tab::new(Label::from(labels.get(*key).cloned().unwrap_or_default())));
            for event in strip.response.events {
                if let CollectionEvent::Selection { change: SelectionChange::Set(keys), .. } = event
                    && let Some(key) = keys.into_iter().last()
                    && key != *active
                {
                    events.push(Event::Tab(key));
                }
            }
        }
        if !v.message.is_empty() {
            let _ = Text::new(text(&v.message)).show(ui);
        }
        if let Some(question) = v.question() {
            let _ = Text::new(text(question)).show(ui);
        }
        if v.alone {
            let said = Env::of(ui).words::<EveryWeightWords>();
            let _ = Text::new(said.alone.clone()).show(ui);
        }
        let out = windows::own_room(ui, |ui| ParamRows::new(title.clone(), &params, Bind::bound(&mut *fields)).show(ui));
        if let Some(path) = out.path {
            events.push(Event::Choose(path.key));
        }
        if let Some(error) = &v.error {
            let _ = Notice::new(Tone::Bad, Label::from(plain_text::refusal(&t, error, None))).show(ui);
        }
        windows::fits(ui, cx);
        v.can_confirm
    });
    for field in &v.fields {
        let (was, now) = (before.get(&field.key), rows.get(&field.key));
        if was != now
            && let Some(value) = now.and_then(|now| field.from_field_value(now))
        {
            events.push(Event::Set(field.key.clone(), value));
        }
    }
    match shown.picked {
        Some(0) => events.push(Event::Confirm),
        Some(2) => events.push(Event::Third),
        _ => {}
    }
    if let Some(id) = action {
        events.push(Event::Action(id));
    }
    let cancelled = shown.closed.is_some() && shown.picked != Some(0);
    Shown { events, cancelled }
}

/// The tab labels as an item source, keyed by position.
struct Labels<'t>(&'t [String]);

impl DisplayOrder<usize> for Labels<'_> {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn key(&self, at: usize) -> usize {
        at
    }

    fn index_of(&self, key: &usize) -> Option<usize> {
        (*key < self.0.len()).then_some(*key)
    }

    fn text(&self, at: usize) -> Option<Cow<'_, str>> {
        self.0.get(at).map(|label| Cow::Borrowed(label.as_str()))
    }
}

impl ItemSource<usize> for Labels<'_> {}

/// Said when an agent's clicks and keys were at work in the window while the person's dialog was changed: whose the change
/// was is not known, so it is not taken.
const NOT_TAKEN: &str = "an agent was using the window at that moment, so the dialog keeps what it held: make the change again";

/// Keeps the host's dialog in step with the app's and applies what the person did.
pub fn run(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    form::poll_chooser(app);
    form::close_if_gone(app);
    if let Some((DialogResult::Cancel, Some(key))) = host.take_keyed::<SpecDialog>()
        && app.dialogs.open.as_ref().is_some_and(|d| d.serial.to_string() == key)
    {
        crate::control::pressed(app, |app| {
            if let Err(e) = form::cancel(app) {
                app.status = e;
            }
        });
    }
    // What the person did belongs to the dialog it was done in, not to one opened since.
    let open = app.dialogs.open.as_ref().map(|d| d.serial);
    let mut shown = host.get_mut::<SpecDialog>().filter(|d| !d.closing && Some(d.view.serial) == open);
    let events = shown.as_mut().map(|d| d.take_events()).unwrap_or_default();
    let mut refused = None;
    for event in events {
        if app.dialogs.open.as_ref().map(|d| d.serial) != open {
            break;
        }
        if matches!(event, Event::Confirm | Event::Third | Event::Action(_))
            && let Some(why) = shown.as_ref().and_then(|d| d.blocks_ok())
        {
            crate::control::pressed(app, |app| app.status.clone_from(&why));
            refused = Some(why);
            break;
        }
        let field = if let Event::Set(key, _) = &event { Some(key.clone()) } else { None };
        // The status line is set in there: it says it to whoever pressed.
        let run = |app: &mut GlyphCraftApp| {
            let done = apply(app, event).map_err(|e| if e == form::NOT_YOURS { NOT_TAKEN.to_string() } else { e });
            if let Err(e) = &done {
                app.status.clone_from(e);
            }
            done
        };
        let done = if field.is_some() { crate::control::pressed(app, run) } else { crate::control::pressed_beside(app, run) };
        match (done, field, shown.as_mut()) {
            (Err(e), _, _) if e == NOT_TAKEN => {
                refused = Some(e);
                break;
            }
            (Err(e), Some(key), Some(shown)) => _ = shown.untaken.insert(key, e),
            (Ok(()), Some(key), Some(shown)) => _ = shown.untaken.remove(&key),
            _ => {}
        }
    }
    let shown = host.get_mut::<SpecDialog>().filter(|d| !d.closing);
    match (app.dialogs.open.as_ref(), shown) {
        (Some(d), Some(shown)) if shown.view.serial == d.serial => {
            // The rows show what was not taken until they are read again, and OK would run something else than they say.
            if refused.is_some() || shown.view.revision != d.revision {
                shown.refresh(FormView::of(d));
            }
            shown.held = shown.down && (shown.held || refused.is_some());
            if refused.is_some() {
                shown.view.error = refused;
            }
            if let Some(text) = app.dialogs.clipboard.take() {
                shown.clipboard = Some(text);
            }
        }
        (Some(d), _) => {
            host.open(SpecDialog::new(FormView::of(d)));
        }
        (None, Some(shown)) => shown.closing = true,
        (None, None) => {}
    }
}

fn apply(app: &mut GlyphCraftApp, event: Event) -> Result<(), String> {
    match event {
        Event::Set(key, value) => form::set(app, &key, &value).map(drop),
        Event::Tab(index) => form::switch_tab(app, index).map(drop),
        Event::Action(id) => form::run_action(app, &id).map(drop),
        Event::Choose(key) => form::choose(app, &key, false),
        Event::Confirm => form::confirm_by_person(app).map(drop),
        Event::Third => form::third_by_person(app).map(drop),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use craft::ui::dialog::DialogHost;
    use glyphcraft_engine::Session;
    use serde_json::json;

    use super::{DialogFields, Event, SpecDialog, run};
    use crate::app::{APP, GlyphCraftApp};
    use crate::dialogs::form;

    /// OK pressed in one dialog does not answer the dialog that replaced it before the press was applied.
    #[test]
    fn an_answer_stays_with_its_dialog() {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        let mut host = DialogHost::new();
        let open = json!({"command": "font.setStatusDefinitions", "params": {}});
        form::open_command(&mut app, &open).unwrap();
        run(&mut host, &mut app);
        host.get_mut::<SpecDialog>().unwrap().events.push(Event::Confirm);
        form::cancel(&mut app).unwrap();
        form::open_command(&mut app, &open).unwrap();
        run(&mut host, &mut app);
        assert!(app.dialogs.open.is_some());
    }

    /// What the person changes in their dialog is taken also right after a request ran a command. While an agent's clicks are
    /// at work in the window it is not known whose the change was: the dialog keeps its value, and the row shows it again.
    #[test]
    fn a_change_is_taken_or_the_row_goes_back() {
        use glyphcraft_engine::file_access::AutomationRoots;
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        app.control.roots = AutomationRoots::new(Some(&std::env::temp_dir()), None).unwrap();
        let mut host = DialogHost::new();
        form::open_command(&mut app, &json!({"dialog": "dialog.exportUfo"})).unwrap();
        run(&mut host, &mut app);
        let asks = json!({"id": 1, "method": "engine.execute", "params": {"command": "glyph.newGlyph", "params": {"name": "new"}}});
        let mut enter = |app: &mut GlyphCraftApp, folder: &str| {
            assert_eq!(crate::control::handle(app, &asks)["id"], 1);
            if folder != "/nobody" {
                crate::control::person_acts(app);
            }
            let shown = host.get_mut::<SpecDialog>().unwrap();
            shown.rows = DialogFields::new();
            shown.events.push(Event::Set("destination".into(), json!(folder)));
            if folder == "/second" {
                crate::control::pressing(app, true);
                shown.down = true;
            }
            run(&mut host, app);
            let shown = host.get_mut::<SpecDialog>().unwrap();
            assert_eq!(format!("{:?}", shown.rows), format!("{:?}", shown.view.rows()), "the rows show what OK runs");
            app.dialogs.open.as_ref().unwrap().params()["destination"].clone()
        };
        assert_eq!(enter(&mut app, "/first"), "/first");
        assert_eq!(enter(&mut app, "/nobody"), "/first", "a command of the request's entered what stood in the row");
        assert_eq!(enter(&mut app, "/second"), "/first");
        assert_eq!(app.status, super::NOT_TAKEN);

        // The button comes up once the agent's clicks have settled: OK under it was pressed for the change.
        crate::control::pressing(&mut app, false);
        crate::control::person_acts(&mut app);
        app.status.clear();
        let shown = host.get_mut::<SpecDialog>().unwrap();
        assert_eq!(shown.view.error.as_deref(), Some(super::NOT_TAKEN));
        shown.down = false;
        shown.events.push(Event::Confirm);
        run(&mut host, &mut app);
        assert!(app.dialogs.open.is_some());
        assert_eq!(app.status, super::NOT_TAKEN);
        assert_eq!(host.get_mut::<SpecDialog>().unwrap().blocks_ok(), None, "the next press is for what the rows show");
    }

    /// OK does not run the value of before while the row shows one that was refused, and why it was refused is said to the
    /// person alone, also right after a request.
    #[test]
    fn a_value_that_cannot_be_is_not_passed_over() {
        use glyphcraft_engine::file_access::{AutomationRoots, Scope};
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        app.control.roots = AutomationRoots::new(Some(&std::env::temp_dir()), None).unwrap();
        let request = Scope::request(app.control.roots.clone());
        let mut host = DialogHost::new();
        form::open_command(&mut app, &json!({"dialog": "dialog.exportUfo"})).unwrap();
        run(&mut host, &mut app);
        let asks = json!({"id": 1, "method": "engine.execute", "params": {"command": "glyph.newGlyph", "params": {"name": "new"}}});
        assert_eq!(crate::control::handle(&mut app, &asks)["id"], 1);
        crate::control::person_acts(&mut app);
        host.get_mut::<SpecDialog>().unwrap().events.extend([Event::Set("destination".into(), json!("a\0b")), Event::Confirm]);
        crate::control::within(&mut app, &request, |app| run(&mut host, app));
        assert!(app.status.contains("must be a folder path"), "{}", app.status);
        assert!(crate::control::said_to(&app).is_free());
        assert!(app.dialogs.open.is_some());
        let shown = host.get_mut::<SpecDialog>().unwrap();
        assert_eq!((shown.view.error.as_ref(), shown.blocks_ok()), (Some(&app.status), None));
    }
}
