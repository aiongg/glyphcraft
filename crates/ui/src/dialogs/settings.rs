//! The Settings window (`app.settings`), called Preferences on Windows and Linux: the list of sections at the left, the
//! shown section's groups under bold headings at the right, Cancel and OK below. Its state and commands are
//! `shell/settings.rs`; this module shows it while `ViewState::settings.open` and posts what the person does.
//!
//! A change applies at once, so the window behind shows it. OK keeps the changes; Cancel, Escape and the close box put
//! the settings back as they were when the window opened (`app.settings {cancel: true}`). The theme shows at once and is
//! kept with OK; the switch between the two window designs waits for OK.
//!
//! | Section | Body |
//! |---|---|
//! | General, Editing, Export | the preferences of the engine's table ([`settings_rows`]); General also opens Settings as Text |
//! | Appearance | the theme ([`super::settings_look`]), the same, then the light and dark colours ([`settings_appearance`]) |
//! | Sample Strings | the groups, plus and minus, the shown group's strings one per line, Default (`settings.*SampleString*`) |
//! | Word Lists | the lists of words by language and the shown one's words (`super::word_lists`) |
//! | Sharing | Enable External Preview (`settings.set`), the page's address, the devices waiting with Accept and Refuse (`sharing.answerDevice`), Reset while a device is trusted (`settings.resetTrustedDevices`) |
//! | Extensions | the Extension Manager's Indexes tab (`super::extension_indexes`) and Open Extension Manager… (`window.pluginManager`) |
//! | Keyboard Shortcuts | how many are the user's own, and the dialog that edits them ([`super::settings_shortcuts`]) |
//!
//! A device that asks to see External Preview while the window is closed gets a notice that asks Accept or Refuse
//! ([`run`]); Later leaves it waiting in the Sharing section.

use std::borrow::Cow;

use craft::behavior::{Selection, keyed};
use craft::ui::buttons::Button;
use craft::ui::choice::{Checkbox, Segmented};
use craft::ui::contract::{
    Bind, Entry, Gap, Pad, Props as _, RowHeight, Scroll, SelectMode, Show as _, ShowCollection as _, ShowContainer as _, Sizing,
};
use craft::ui::dialog::{DialogHost, DialogId, DialogResult, DialogStack, PromptChoice, StackDialog, StandardPrompt, dialog_id};
use craft::ui::display::{Divider, Shade, Text};
use craft::ui::form::Field;
use craft::ui::layout_components::{Row, Stack};
use craft::ui::list::{List, ListRow};
use craft::ui::patterns::form_dialogs::FormDialog;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, Label, WordSet as _};
use craft::ui::style::TypeRole;
use craft::ui::text::TextField;
use egui::{Ui, Vec2, vec2};
use glyphcraft_engine::cmd::sharing::{self, ENABLE_SETTING};
use glyphcraft_engine::settings::SCREEN;
use serde_json::{Value, json};

use super::extension_indexes;
use super::settings_appearance::{self, AppearanceModel};
use super::settings_look::LookGroup;
use super::settings_rows::{self, Values, group, note, set};
use super::word_lists::{self, WordListsModel};
use crate::app::{GlyphCraftApp, Msg};
use crate::shell::extension_manager::{self, IndexesModel};
use crate::shell::settings::{self as settings_state, Group};

craft::ui::words! {
    /// The words of the Settings window.
    pub struct SettingsWords {
        title: "glyphcraftSettings.title" = "Settings";
        /// The window's name on Windows and Linux.
        title_pc: "glyphcraftSettings.titlePc" = "Preferences";
        open_manager: "glyphcraftSettings.openManager" = "Open Extension Manager…";
        sections: "glyphcraftSettings.sections" = "Sections";
        all: "glyphcraftSettings.all" = "All Settings";
        crash_note: "glyphcraftSettings.crashNote" = "After a crash, GlyphCraft saves a report on this computer. It sends nothing.";
        groups: "glyphcraftSettings.groups" = "Group";
        add_group: "glyphcraftSettings.addGroup" = "Add Group";
        remove_group: "glyphcraftSettings.removeGroup" = "Remove Group";
        as_text: "glyphcraftSettings.asText" = "Edit as Text…";
        as_text_note: "glyphcraftSettings.asTextNote" = "Every setting as a line of text. Open a font first.";
        strings: "glyphcraftSettings.strings" = "Sample strings, one per line";
        defaults: "glyphcraftSettings.defaults" = "Default";
        no_groups: "glyphcraftSettings.noGroups" = "No groups. Add one with Add Group, or restore the built-in ones with Default.";
        address: "glyphcraftSettings.address" = "Address to open on the device";
        not_served: "glyphcraftSettings.notServed" = "The page is served while External Preview is on, in the desktop app.";
        waiting: "glyphcraftSettings.waiting" = "Devices waiting for an answer";
        accept: "glyphcraftSettings.accept" = "Accept";
        refuse: "glyphcraftSettings.refuse" = "Refuse";
        later: "glyphcraftSettings.later" = "Later";
        trusted: "glyphcraftSettings.trusted" = "Trusted devices";
        reset_devices: "glyphcraftSettings.resetDevices" = "Reset";
        device_asks: "glyphcraftSettings.deviceAsks" = "A device asks to see External Preview:";
        device_note: "glyphcraftSettings.deviceNote" = "Accept only a device you know. Later leaves it waiting in the Sharing section of the settings.";
    }
}

/// The size the window opens at, and the least it can be made.
const SIZE: Vec2 = vec2(760.0, 580.0);
const LEAST: Vec2 = vec2(560.0, 400.0);

/// The sections whose body takes the whole height and scrolls inside itself.
const OWN_SCROLL: &[&str] = &["wordLists"];

/// External Preview as the Sharing section shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SharingModel {
    pub enabled: bool,
    pub address: Option<String>,
    pub problem: Option<String>,
    pub pending: Vec<String>,
    pub trusted: Vec<String>,
}

/// What the window shows, copied from the app each pass.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingsModel {
    pub section: String,
    /// A font is open: the settings can be edited as text (a dialog acts on the open font).
    pub has_font: bool,
    /// Every preference's value, by id.
    pub values: Values,
    pub groups: Vec<Group>,
    /// The group the Sample Strings section shows.
    pub group: usize,
    pub word_lists: WordListsModel,
    pub sharing: SharingModel,
    /// The Extensions section: the Extension Manager's Indexes tab.
    pub indexes: IndexesModel,
    pub appearance: AppearanceModel,
    /// How many commands have a shortcut of the user's own.
    pub shortcuts: usize,
}

impl SettingsModel {
    pub fn of(app: &GlyphCraftApp) -> SettingsModel {
        let settings = app.session.settings();
        let state = app.session.sharing();
        SettingsModel {
            section: settings_state::current(&app.view.settings).to_string(),
            has_font: app.session.active().is_some(),
            values: settings_rows::values(settings),
            groups: settings_state::groups(&app.session),
            group: app.view.settings.group,
            word_lists: WordListsModel::of(app, settings_state::current(&app.view.settings)),
            sharing: SharingModel {
                enabled: sharing::enabled(settings),
                address: state.address.clone(),
                problem: state.problem.clone(),
                pending: state.pending.clone(),
                trusted: sharing::trusted_devices(settings),
            },
            indexes: extension_manager::indexes_model(app),
            appearance: AppearanceModel::of(app),
            shortcuts: app.catalog.custom().len(),
        }
    }
}

fn shell(id: &str, params: Value) -> Msg {
    Msg::Shell(CommandRef::with_params(id, params))
}

/// The window's body: the sections at the left, the shown one at the right.
pub fn body(ui: &mut Ui, model: &SettingsModel, look: &mut LookGroup, new_index: &mut String, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<SettingsWords>();
    let _ = Row::new().id_salt("glyphcraftSettings.columns").fill().show(ui, |ui, _| {
        if let Some(picked) = section_list(ui, &model.section, &words) {
            sent.push(shell("app.settings", json!({ "section": picked })));
        }
        Divider::vertical().show(ui);
        // Each section keeps a scroll position of its own.
        let mut shown = Stack::new().id_salt(("glyphcraftSettings.body", model.section.as_str())).fill().pad(Pad::Control).gap(Gap::Section);
        if !OWN_SCROLL.contains(&model.section.as_str()) {
            shown = shown.scroll(Scroll::vertical());
        }
        let _ = shown.show(ui, |ui, _| {
            if model.section == "appearance" {
                look.show(ui);
            }
            section(ui, model, new_index, sent);
        });
    });
}

/// The list of sections: one Tab stop, and the arrow keys pick as a click does. Gives the section picked in this pass.
fn section_list(ui: &mut Ui, current: &str, words: &SettingsWords) -> Option<&'static str> {
    let sections: Vec<_> = settings_state::listed().collect();
    let at = sections.iter().position(|s| s.id == current).unwrap_or(0);
    let positions: Vec<usize> = (0..sections.len()).collect();
    let label = |at: &usize| sections.get(*at).map_or("", |s| s.label);
    let source = keyed(&positions, |at| *at).with_text(|at| Cow::Borrowed(label(at)));
    let mut selected = Selection::single(at);
    let _ = List::<usize>::new(words.sections.clone())
        .id_salt("glyphcraftSettings.sections")
        .row_height(RowHeight::Tree)
        .select(SelectMode::Single)
        .arrows_select(true)
        .allow_empty(false)
        .header(false)
        .sizing(Sizing::Content)
        .selection(Bind::bound(&mut selected))
        .show_items(ui, &source, &mut |at, _| ListRow::new(label(at)));
    selected.items.first().filter(|picked| **picked != at).and_then(|picked| sections.get(*picked)).map(|s| s.id)
}

/// The shown section. `new_index` is the Extensions section's Add field.
pub fn section(ui: &mut Ui, model: &SettingsModel, new_index: &mut String, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<SettingsWords>();
    settings_rows::show(ui, &model.section, &model.values, sent);
    match model.section.as_str() {
        "appearance" => settings_appearance::section(ui, &model.appearance, sent),
        "sampleStrings" => sample_strings(ui, model, sent, &words),
        word_lists::SECTION => word_lists::section(ui, &model.word_lists, sent),
        "sharing" => sharing_section(ui, &model.sharing, sent, &words),
        "shortcuts" => super::settings_shortcuts::section(ui, model.shortcuts, sent),
        "addons" => {
            extension_indexes::show(ui, &model.indexes, new_index, sent);
            if Button::new(words.open_manager.clone()).show(ui).clicked() {
                sent.push(shell("window.pluginManager", json!({})));
            }
        }
        settings_state::USER_SETTINGS => everything(ui, model, sent, &words),
        _ => {}
    }
}

/// The end of General: every setting as text, and what happens to crash reports.
fn everything(ui: &mut Ui, model: &SettingsModel, sent: &mut Vec<Msg>, words: &SettingsWords) {
    group(ui, &words.all, |ui| {
        let as_text = Button::new(words.as_text.clone()).tooltip(words.as_text_note.clone()).enabled(model.has_font).show(ui);
        if as_text.clicked() && model.has_font {
            sent.push(shell("dialog.open", json!({ "dialog": super::settings_text::ID })));
        }
        note(ui, &words.as_text_note);
        note(ui, &words.crash_note);
    });
}

fn sample_strings(ui: &mut Ui, model: &SettingsModel, sent: &mut Vec<Msg>, words: &SettingsWords) {
    let _ = Row::new().fill_width().show(ui, |ui, _| {
        if Button::new(words.add_group.clone()).show(ui).clicked() {
            sent.push(shell("settings.addSampleStringGroup", json!({})));
        }
        let can_remove = model.group < model.groups.len();
        if Button::new(words.remove_group.clone()).enabled(can_remove).show(ui).clicked() && can_remove {
            sent.push(shell("settings.removeSampleStringGroup", json!({ "group": model.group })));
        }
        if Button::new(words.defaults.clone()).show(ui).clicked() {
            sent.push(shell("settings.resetSampleStrings", json!({})));
        }
    });
    if model.groups.is_empty() {
        note(ui, &words.no_groups);
        return;
    }
    let entries: Vec<Entry<usize>> = model.groups.iter().enumerate().map(|(i, g)| Entry::new(i, g.name.clone())).collect();
    let mut group = model.group.min(model.groups.len().saturating_sub(1));
    let shown = group;
    Segmented::new(words.groups.clone(), Bind::bound(&mut group), &entries).show(ui);
    if group != shown {
        sent.push(shell("app.settings", json!({ "group": group })));
    }
    let Some(g) = model.groups.get(shown) else { return };
    let text = g.strings.join("\n");
    let lines = g.strings.len().clamp(4, 16);
    if let Some(typed) = TextField::new(words.strings.clone(), Bind::given(text)).lines(lines).show(ui).events.committed() {
        let strings: Vec<&str> = typed.lines().filter(|l| !l.is_empty()).collect();
        sent.push(shell("settings.setSampleStrings", json!({ "group": shown, "strings": strings })));
    }
}

fn sharing_section(ui: &mut Ui, model: &SharingModel, sent: &mut Vec<Msg>, words: &SettingsWords) {
    if let Some(def) = SCREEN.iter().find(|def| def.id == ENABLE_SETTING) {
        if let Some(on) = Checkbox::new(Bind::given(model.enabled)).label(Label::Static(def.label)).show(ui).events.committed() {
            sent.push(set(ENABLE_SETTING, json!(on)));
        }
        note(ui, &Label::Static(def.help));
    }
    if model.enabled {
        Field::new(words.address.clone()).show(ui, |ui, _| match &model.address {
            Some(address) => {
                Text::new(address.clone()).show(ui);
            }
            None => note(ui, &words.not_served),
        });
    }
    if let Some(problem) = &model.problem {
        Text::new(problem.clone()).shade(Shade::Muted).show(ui);
    }
    if !model.pending.is_empty() {
        Text::new(words.waiting.clone()).role(TypeRole::BodyStrong).show(ui);
        for device in &model.pending {
            let _ = Row::new().show(ui, |ui, _| {
                Text::new(device.clone()).show(ui);
                if Button::new(words.accept.clone()).show(ui).clicked() {
                    sent.push(Msg::run("sharing.answerDevice", json!({ "device": device, "trust": true })));
                }
                if Button::new(words.refuse.clone()).show(ui).clicked() {
                    sent.push(Msg::run("sharing.answerDevice", json!({ "device": device, "trust": false })));
                }
            });
        }
    }
    if !model.trusted.is_empty() {
        let _ = Row::new().show(ui, |ui, _| {
            Text::new(format!("{}: {}", words.trusted.as_str(), model.trusted.join(", "))).show(ui);
            if Button::new(words.reset_devices.clone()).show(ui).clicked() {
                sent.push(Msg::run("settings.resetTrustedDevices", json!({})));
            }
        });
    }
}

/// The Settings window on the dialog host.
pub struct SettingsDialog {
    id: DialogId,
    pub model: SettingsModel,
    pub outbox: Vec<Msg>,
    /// The app closed the window: the next pass ends the dialog.
    pub close: bool,
    open: bool,
    /// The Extensions section's Add field.
    new_index: String,
    /// The Appearance section's theme group.
    look: LookGroup,
}

impl SettingsDialog {
    pub fn new(model: SettingsModel) -> SettingsDialog {
        SettingsDialog {
            id: dialog_id("glyphcraft.settings"),
            model,
            outbox: Vec::new(),
            close: false,
            open: true,
            new_index: String::new(),
            look: LookGroup::default(),
        }
    }
}

impl StackDialog for SettingsDialog {
    /// What OK still has to post: the click on it may have ended an edit in a field.
    type Result = Vec<Msg>;

    fn id(&self) -> DialogId {
        self.id
    }

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<Vec<Msg>>> {
        if self.close {
            return Some(DialogResult::Cancel);
        }
        let words = Env::of(ui).words::<SettingsWords>();
        let title = if cfg!(target_os = "macos") { &words.title } else { &words.title_pc };
        let SettingsDialog { model, outbox, open, new_index, look, .. } = self;
        let mut value = false;
        let shown = FormDialog::new(title.clone(), Bind::bound(&mut value))
            .opened(Bind::bound(open))
            // Return ends an edit in a field; it does not close the window.
            .enter_confirms(false)
            .alt_resets(false)
            .collection_body(true)
            .shaped(|dialog| dialog.resizable(true).overlay(|overlay| overlay.size(SIZE).min_size(LEAST)))
            .show(ui, |ui, _, _| {
                body(ui, model, look, new_index, outbox);
                true
            });
        shown.closed?;
        Some(if shown.accepted.is_some() { DialogResult::Ok(std::mem::take(&mut self.outbox)) } else { DialogResult::Cancel })
    }
}

/// The notice for a device that asks to see External Preview.
struct DeviceNotice(String);

/// The prompt of the notice, before its words. It is an instance of its own, so that neither its answer nor the one of
/// another [`StandardPrompt`] is taken for the other's.
fn device_prompt(message: String) -> StandardPrompt {
    StandardPrompt::custom(message).instance("external preview device")
}

/// Opens the window while the app asks for it, refreshes it, posts what the person did and closes it when the app
/// closed it; asks about each new External Preview device while the window is closed.
pub fn run(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    if let Some(answer) = host.take::<SettingsDialog>()
        && app.view.settings.open
    {
        let close = match answer {
            DialogResult::Ok(mut edits) => {
                app.sent.append(&mut edits);
                json!({ "open": false })
            }
            DialogResult::Cancel => json!({ "cancel": true }),
        };
        app.sent.push(shell("app.settings", close));
    } else if !app.view.settings.open {
        if let Some(dialog) = host.get_mut::<SettingsDialog>() {
            dialog.close = true;
        }
    } else {
        let model = SettingsModel::of(app);
        match host.get_mut::<SettingsDialog>() {
            Some(dialog) => {
                app.sent.append(&mut dialog.outbox);
                dialog.model = model;
                dialog.look.sync(app);
            }
            None if super::queued(app, "app.settings") => {}
            None => {
                let mut dialog = SettingsDialog::new(model);
                dialog.look.sync(app);
                host.open(dialog);
            }
        }
    }
    device_notice(host, app);
}

fn device_notice(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    let id = device_prompt(String::new()).id();
    if let Some(mut answer) = host.take_by_id::<StandardPrompt>(id).and_then(DialogResult::ok)
        && let Some(DeviceNotice(device)) = answer.take_tag::<DeviceNotice>()
    {
        match answer.choice {
            PromptChoice::Proceed => app.sent.push(Msg::run("sharing.answerDevice", json!({ "device": device, "trust": true }))),
            PromptChoice::Alternate => app.sent.push(Msg::run("sharing.answerDevice", json!({ "device": device, "trust": false }))),
            _ => {}
        }
    }
    let pending = &app.session.sharing().pending;
    let st = &mut app.view.settings;
    st.noticed.retain(|d| pending.contains(d));
    if st.open || host.is_open::<StandardPrompt>() {
        return;
    }
    let Some(device) = pending.iter().find(|d| !st.noticed.contains(d)).cloned() else { return };
    st.noticed.push(device.clone());
    let words = SettingsWords::english();
    let prompt = device_prompt(format!("{} {device}", words.device_asks.as_str()))
        .paragraph(words.device_note.clone())
        .button(PromptChoice::Proceed, words.accept.clone())
        .button(PromptChoice::Alternate, words.refuse.clone())
        .button(PromptChoice::Cancel, words.later.clone())
        .tag(DeviceNotice(device));
    host.open(prompt);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use craft::ui::testing::Fixture;
    use serde_json::json;

    use super::{SettingsModel, SharingModel, section, settings_rows, settings_state};
    use crate::app::Msg;

    /// Lines typed into the Sample Strings field replace the shown group's strings, and the Select Sample Text window
    /// then lists them; the buttons post their commands, and Remove Group is greyed with no group.
    #[test]
    fn a_sample_strings_edit_reaches_the_select_sample_text_list() {
        use std::sync::Arc;

        use craft::host::Host;
        use craft::ui::dialog::DialogHost;
        use craft::ui::runtime::commands::CommandRef;
        use egui::{Key, Modifiers};
        use glyphcraft_engine::Session;

        use crate::app::{APP, GlyphCraftApp};
        use crate::dialogs::sample_strings::{SampleStringsDialog, run_dialog};

        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        app.run_now(Msg::Shell(CommandRef::with_params("app.settings", json!({"section": "sampleStrings", "group": 1}))), false).unwrap();
        let model = SettingsModel::of(&app);
        assert_eq!(model.group, 1);
        let posted = Rc::new(RefCell::new(Vec::<Msg>::new()));
        let seen = Rc::clone(&posted);
        let mut fixture = Fixture::new(move |ui| {
            let mut sent = Vec::new();
            section(ui, &model, &mut String::new(), &mut sent);
            seen.borrow_mut().extend(sent);
        });
        fixture.settle();
        let field = fixture.by_label("Sample strings, one per line").expect("the strings field");
        fixture.click(&field).key(Key::A, Modifiers::COMMAND).type_text("H0H");
        fixture.key(Key::Enter, Modifiers::NONE).key(Key::Enter, Modifiers::NONE).type_text("/zero /one ");
        // Clicking Add Group takes the focus from the field, which commits the typed lines first.
        let add = fixture.by_label("Add Group").expect("Add Group");
        fixture.click(&add).settle();
        let reset = fixture.by_label("Default").expect("Default");
        fixture.click(&reset).settle();
        let shell = |id: &str, params: serde_json::Value| Msg::Shell(CommandRef::with_params(id, params));
        let edit = shell("settings.setSampleStrings", json!({"group": 1, "strings": ["H0H", "/zero /one "]}));
        assert_eq!(
            *posted.borrow(),
            vec![edit.clone(), shell("settings.addSampleStringGroup", json!({})), shell("settings.resetSampleStrings", json!({}))],
            "one string per line, the empty line left out"
        );

        app.run_now(edit, false).unwrap();
        app.run_now(shell("edit.selectSampleText", json!({})), false).unwrap();
        let mut host = DialogHost::new();
        run_dialog(&mut host, &mut app);
        let listed = host.get::<SampleStringsDialog>().expect("the Select Sample Text window").strings.clone();
        let figures: Vec<&str> = listed.iter().filter(|(g, _)| g == "Figures").map(|(_, s)| s.as_str()).collect();
        assert_eq!(figures, vec!["H0H", "/zero /one "]);

        let empty = SettingsModel { section: "sampleStrings".into(), ..Default::default() };
        let clicked = Rc::new(RefCell::new(Vec::<Msg>::new()));
        let seen = Rc::clone(&clicked);
        let mut fixture = Fixture::new(move |ui| {
            let mut sent = Vec::new();
            section(ui, &empty, &mut String::new(), &mut sent);
            seen.borrow_mut().extend(sent);
        });
        fixture.settle();
        let remove = fixture.by_label("Remove Group").expect("Remove Group");
        fixture.click(&remove).settle();
        assert!(clicked.borrow().is_empty(), "Remove Group does nothing with no group");
        assert!(fixture.texts().iter().any(|t| t.text.starts_with("No groups.")), "the empty note shows");
    }

    /// In the Sharing section, Accept answers the waiting device and the switch writes the setting.
    #[test]
    fn sharing_accepts_a_waiting_device_and_switches_the_preview() {
        let model = SettingsModel {
            section: "sharing".into(),
            sharing: SharingModel { enabled: true, pending: vec!["192.0.2.7".into()], ..Default::default() },
            ..Default::default()
        };
        let posted = Rc::new(RefCell::new(Vec::<Msg>::new()));
        let seen = Rc::clone(&posted);
        let mut fixture = Fixture::new(move |ui| {
            let mut sent = Vec::new();
            section(ui, &model, &mut String::new(), &mut sent);
            seen.borrow_mut().extend(sent);
        });
        fixture.settle();
        let accept = fixture.by_label("Accept").expect("the Accept button");
        fixture.click(&accept).settle();
        assert_eq!(*posted.borrow(), vec![Msg::run("sharing.answerDevice", json!({ "device": "192.0.2.7", "trust": true }))]);
        posted.borrow_mut().clear();
        let switch = fixture.by_label("Enable External Preview").expect("the switch");
        fixture.click(&switch).settle();
        assert_eq!(*posted.borrow(), vec![Msg::run("settings.set", json!({ "id": "sharing.enableExternalPreview", "value": false }))]);
    }

    /// Every preference that does something has a control in the section the engine's table names, and each listed
    /// section can be opened.
    #[test]
    fn every_setting_has_a_control_in_its_section() {
        use glyphcraft_engine::Session;
        use glyphcraft_engine::settings::{COLOR_PREFIX, SCREEN, UserSettings};

        use crate::testing::TestApp;

        let mut t = TestApp::with(Session::with_document());
        for listed in settings_state::listed() {
            t.ok("engine.execute", json!({"command": "app.settings", "params": {"section": listed.id}}));
            assert_eq!(settings_state::current(&t.app.view.settings), listed.id);
            let model = SettingsModel::of(&t.app);
            let mut fixture = Fixture::new(move |ui| section(ui, &model, &mut String::new(), &mut Vec::new()));
            fixture.room(egui::vec2(700.0, 3000.0)).settle();
            for def in SCREEN.iter().filter(|d| d.section == listed.id && d.inert.is_none()) {
                let label = match def.id {
                    id if id.starts_with(COLOR_PREFIX) => continue,
                    "addons.alternatePluginRepos" => "Extension indexes",
                    "addons.useSystemConsoleForScriptOutput" => "Also write the extension log to standard error",
                    _ => def.label,
                };
                assert!(fixture.texts().iter().any(|x| x.text == label), "{} ({label}) in {}", def.id, listed.label);
            }
        }
        assert!(SCREEN.iter().all(|d| settings_state::listed().any(|s| s.id == d.section)), "no preference is in an unlisted section");
        assert_eq!(settings_rows::values(&UserSettings::new()).len(), SCREEN.len());
    }

    /// The window takes a change at once; Escape puts back every setting, OK keeps them.
    #[test]
    fn cancel_puts_the_settings_back_and_ok_keeps_them() {
        use crate::testing::TestApp;

        let mut t = TestApp::new();
        let run = |t: &mut TestApp, id: &str, params: serde_json::Value| t.ok("engine.execute", json!({"command": id, "params": params}));
        run(&mut t, "settings.set", json!({"id": "editing.leverRatio", "value": 9}));
        for keep in [false, true] {
            run(&mut t, "app.settings", json!({"section": "editing"}));
            t.frames(4);
            let before = t.app.session.settings().stored().clone();
            run(&mut t, "settings.set", json!({"id": "editing.powerNudge", "value": true}));
            run(&mut t, "settings.set", json!({"id": "editing.leverRatio", "value": 3}));
            run(&mut t, "settings.addSampleStringGroup", json!({}));
            run(&mut t, "settings.setShortcut", json!({"command": "view.newTab", "shortcut": "Cmd+Alt+Shift+E"}));
            t.frames(2);
            assert_eq!(t.app.session.settings().get_bool("editing.powerNudge"), Some(true), "a change applies at once");
            if keep {
                let all = t.ok("ui.elements", json!({"limit": 2000}))["elements"].as_array().cloned().unwrap_or_default();
                let ok = all.iter().find(|e| e["role"] == "button" && e["label"] == "OK").expect("the OK button")["rect"].clone();
                let middle = |a: usize, b: usize| (ok[a].as_f64().unwrap() + ok[b].as_f64().unwrap()) / 2.0;
                t.ok("ui.click", json!({"x": middle(0, 2), "y": middle(1, 3)}));
            } else {
                // A field with the focus may take the first Escape.
                for _ in 0..3 {
                    if t.app.view.settings.open {
                        t.call("ui.key", json!({"key": "Escape"}));
                        t.frames(3);
                    }
                }
            }
            t.frames(3);
            assert!(!t.app.view.settings.open, "keep: {keep}");
            assert_eq!(*t.app.session.settings().stored() == before, !keep, "keep: {keep}");
        }
    }

    /// The switch between the window designs waits for OK.
    #[test]
    fn the_window_design_changes_at_the_end() {
        use crate::testing::TestApp;

        let mut t = TestApp::new();
        let run = |t: &mut TestApp, id: &str, params: serde_json::Value| t.ok("engine.execute", json!({"command": id, "params": params}));
        run(&mut t, "app.settings", json!({"section": "appearance"}));
        run(&mut t, "settings.set", json!({"id": "appearance.newWindow", "value": true}));
        t.frames(2);
        assert!(t.app.places.is_none(), "not before OK");
        run(&mut t, "app.settings", json!({"open": false}));
        t.frames(3);
        assert!(t.app.places.is_some());
        run(&mut t, "app.settings", json!({}));
        run(&mut t, "settings.set", json!({"id": "appearance.newWindow", "value": false}));
        run(&mut t, "app.settings", json!({"cancel": true}));
        t.frames(3);
        assert!(t.app.places.is_some(), "a cancelled switch changes nothing");
        assert_eq!(t.app.session.settings().get_bool("appearance.newWindow"), Some(true));
    }
}
