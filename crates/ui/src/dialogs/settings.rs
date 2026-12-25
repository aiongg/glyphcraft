//! The Settings window (`app.settings`), called Preferences on Windows and Linux: the list of sections at the left, the
//! shown section's groups under bold headings at the right, a search field above, Cancel and OK below. The window is the
//! family's (craft's `PreferencesWindow`); its state and commands are `shell/settings.rs`; this module shows it while
//! `ViewState::settings.open` and posts what the person does.
//!
//! A change applies at once, so the window behind shows it. OK keeps the changes; Cancel, Escape and the close box put
//! the settings back as they were when the window opened (`app.settings {cancel: true}`). The theme shows at once and is
//! kept with OK; the switch between the two window designs waits for OK.
//!
//! The search lists the sections with a setting of that name ([`PAGES`]). Reset Section, at the end of the sections with
//! preferences of the engine's table, gives those their defaults ([`reset`]).
//!
//! | Section | Body |
//! |---|---|
//! | General, Editing, Export | the preferences of the engine's table ([`settings_rows`]); General also opens Settings as Text |
//! | Appearance | the theme ([`super::settings_look`]), the same, then the light and dark colours ([`settings_appearance`]) |
//! | Sample Strings | the groups, plus and minus, the shown group's strings one per line, Default (`settings.*SampleString*`) |
//! | Languages | the languages and the letters each needs (`super::languages`) |
//! | Word Lists | the lists of words by language and the shown one's words (`super::word_lists`) |
//! | Sharing | Enable External Preview (`settings.set`), the page's address, the devices waiting with Accept and Refuse (`sharing.answerDevice`), Reset while a device is trusted (`settings.resetTrustedDevices`) |
//! | Extensions | the Extension Manager's Indexes tab (`super::extension_indexes`) and Open Extension Manager… (`window.pluginManager`) |
//! | Keyboard Shortcuts | how many are the user's own, and the dialog that edits them ([`super::settings_shortcuts`]) |
//!
//! A device that asks to see External Preview while the window is closed gets a notice that asks Accept or Refuse
//! ([`run`]); Later leaves it waiting in the Sharing section.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use craft::ui::buttons::Button;
use craft::ui::choice::{Checkbox, Segmented};
use craft::ui::contract::{Bind, Entry, Gap, Props as _, Show as _, ShowContainer as _};
use craft::ui::dialog::{DialogHost, DialogId, DialogResult, DialogStack, PromptChoice, StackDialog, StandardPrompt, dialog_id};
use craft::ui::display::{Shade, Text};
use craft::ui::form::Field;
use craft::ui::layout_components::{Row, Stack};
use craft::ui::patterns::preferences::{
    Closed, PageSpec, PrefValue, PreferencesDraft, PreferencesMode, PreferencesModel, PreferencesState, PreferencesWindow,
};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::runtime::overlay::Backdrop;
use craft::ui::style::TypeRole;
use egui::{Ui, Vec2, vec2};
use glyphcraft_engine::cmd::sharing::{self, ENABLE_SETTING};
use glyphcraft_engine::settings::{SCREEN, SectionDef};
use serde_json::{Value, json};

use super::extension_indexes;
use super::languages::{self, LanguagesModel};
use super::sample_strings;
use super::settings_appearance::{self, AppearanceModel};
use super::settings_look::LookGroup;
use super::settings_rows::{self, Values, group, named, note, set};
use super::settings_shortcuts::ShortcutsEditor;
use super::windows;
use super::word_lists::{self, WordListsModel};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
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
        all: "glyphcraftSettings.all" = "All Settings";
        crash_note: "glyphcraftSettings.crashNote" = "After a crash, GlyphCraft saves a report on this computer. It sends nothing.";
        groups: "glyphcraftSettings.groups" = "Group";
        add_group: "glyphcraftSettings.addGroup" = "Add Group";
        remove_group: "glyphcraftSettings.removeGroup" = "Remove Group";
        as_text: "glyphcraftSettings.asText" = "Edit as Text…";
        as_text_note: "glyphcraftSettings.asTextNote" = "Every setting as a line of text.";
        as_text_no_font: "glyphcraftSettings.asTextNoFont" = "Every setting as a line of text. Open a font first.";
        strings: "glyphcraftSettings.strings" = "Sample strings, one per line";
        defaults: "glyphcraftSettings.defaults" = "Default";
        no_groups: "glyphcraftSettings.noGroups" = "No groups";
        address: "glyphcraftSettings.address" = "Address to open on the device";
        not_served: "glyphcraftSettings.notServed" = "The page is served while External Preview is on, in the desktop app.";
        waiting: "glyphcraftSettings.waiting" = "Devices waiting for an answer";
        accept: "glyphcraftSettings.accept" = "Accept";
        refuse: "glyphcraftSettings.refuse" = "Refuse";
        later: "glyphcraftSettings.later" = "Later";
        /// `{names}`: the devices, with commas between them.
        trusted: template "glyphcraftSettings.trusted" = "Trusted devices: {names}";
        reset_devices: "glyphcraftSettings.resetDevices" = "Reset";
        device_asks: template "glyphcraftSettings.deviceAsks" = "A device asks to see External Preview: {device}";
        device_note: "glyphcraftSettings.deviceNote" = "Accept only a device you know. Press Later to decide in the Sharing section of the settings.";
    }
}

/// The size the window opens at.
const SIZE: Vec2 = vec2(760.0, 620.0);

/// The switch between the window designs. Reset Section leaves it: a reset is not a wish for the other window.
const WINDOW_DESIGN: &str = crate::places::commands::SETTING;

/// What the search finds a section by, beside its name and the names of its preferences in the engine's table.
const FOUND_BY: &[(&str, &str)] = &[
    ("userSettings", "text crash report"),
    ("appearance", "theme dark light system mode contrast size text motion color colour"),
    ("sampleStrings", "sample text strings groups"),
    ("languages", "letters alphabet marks script"),
    ("wordLists", "words languages"),
    ("sharing", "external preview device phone address"),
    ("addons", "extension plugin index"),
    ("shortcuts", "keys keyboard shortcut"),
];

/// The listed sections, each with the words the search finds it by.
static PAGES: LazyLock<Vec<(&'static SectionDef, String)>> = LazyLock::new(|| {
    settings_state::listed()
        .map(|section| {
            let mut found: Vec<&str> = FOUND_BY.iter().filter(|(id, _)| *id == section.id).map(|(_, words)| *words).collect();
            for def in SCREEN.iter().filter(|def| def.section == section.id && def.inert.is_none()) {
                found.extend([def.group, def.label]);
            }
            (section, found.join(" "))
        })
        .collect()
});

/// A listed section as the list shows it: its name, and the words the search finds it by, in English and as they show.
#[derive(Clone, Debug, PartialEq)]
struct Page {
    title: String,
    found: String,
}

/// The listed sections in the language of `t`, by id.
fn pages_in(t: &Tongue) -> BTreeMap<&'static str, Page> {
    let page = |(section, found): &(&'static SectionDef, String)| {
        let mut found = found.clone();
        if !t.is_english() {
            let rows = SCREEN.iter().filter(|def| def.section == section.id && def.inert.is_none());
            for name in std::iter::once(section.label).chain(rows.flat_map(|def| [def.group, def.label])) {
                found.push(' ');
                found.push_str(&t.name(name));
            }
            found.push(' ');
            found.push_str(section.label);
        }
        (section.id, Page { title: t.name(section.label).into_owned(), found })
    };
    PAGES.iter().map(page).collect()
}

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
    pub languages: LanguagesModel,
    pub word_lists: WordListsModel,
    pub sharing: SharingModel,
    /// The Extensions section: the Extension Manager's Indexes tab.
    pub indexes: IndexesModel,
    pub appearance: AppearanceModel,
    /// How many commands have a shortcut of the user's own.
    pub shortcuts: usize,
}

impl SharingModel {
    pub fn of(app: &GlyphCraftApp) -> SharingModel {
        let settings = app.session.settings();
        let state = app.session.sharing();
        SharingModel {
            enabled: sharing::enabled(settings),
            address: state.address.clone(),
            problem: state.problem.clone(),
            pending: state.pending.clone(),
            trusted: sharing::trusted_devices(settings),
        }
    }
}

impl SettingsModel {
    pub fn of(app: &GlyphCraftApp) -> SettingsModel {
        let settings = app.session.settings();
        SettingsModel {
            section: settings_state::current(&app.view.settings).to_string(),
            has_font: app.session.active().is_some(),
            values: settings_rows::values(settings),
            groups: settings_state::groups(&app.session),
            group: app.view.settings.group,
            languages: LanguagesModel::of(app, settings_state::current(&app.view.settings)),
            word_lists: WordListsModel::of(app, settings_state::current(&app.view.settings)),
            sharing: SharingModel::of(app),
            indexes: extension_manager::indexes_model(app),
            appearance: AppearanceModel::of(app),
            shortcuts: app.catalog.custom().len(),
        }
    }
}

fn shell(id: &str, params: Value) -> Msg {
    Msg::Shell(CommandRef::with_params(id, params))
}

/// Whether Reset Section sets the preference `id` back.
fn resets(id: &str) -> bool {
    id != WINDOW_DESIGN && !settings_rows::has_own_body(id)
}

/// Gives the preferences of `section` their defaults, the colours too. The theme and what the sections keep beside the
/// table (sample strings, shortcuts, trusted devices) stay: those have buttons of their own.
fn reset(section: &str, sent: &mut Vec<Msg>) {
    let rows = SCREEN.iter().filter(|def| def.section == section && def.inert.is_none() && resets(def.id));
    sent.extend(rows.map(|def| set(def.id, Value::Null)));
    if section == "appearance" {
        sent.push(Msg::run("settings.resetColors", json!({})));
    }
}

/// The sections as craft's window asks for them.
struct Pages<'a> {
    /// The sections as they show ([`pages_in`]).
    listed: &'a BTreeMap<&'static str, Page>,
    model: &'a mut SettingsModel,
    look: &'a mut LookGroup,
    new_index: &'a mut extension_indexes::NewIndex,
    sent: &'a mut Vec<Msg>,
    shortcuts: &'a mut Option<ShortcutsEditor>,
}

impl PreferencesModel for Pages<'_> {
    fn pages(&self) -> Vec<PageSpec<'_>> {
        let resettable = |id: &str| SCREEN.iter().any(|def| def.section == id && def.inert.is_none() && resets(def.id));
        let listed = PAGES.iter().filter_map(|(section, _)| Some((section.id, self.listed.get(section.id)?)));
        listed.map(|(id, page)| PageSpec::custom(id, &page.title).keywords(&page.found).resettable(resettable(id))).collect()
    }

    /// Every section draws its own controls, so the window has no rows to report.
    fn set(&mut self, _: &str, _: PrefValue) {}

    fn custom_row(&mut self, _: &mut Ui, _: &str) -> bool {
        false
    }

    fn custom_page(&mut self, ui: &mut Ui, page: &str) -> bool {
        // The search can show another section than the one last picked.
        if self.model.section != page {
            self.model.section = page.to_string();
        }
        let before = self.sent.len();
        let _ = Stack::new().id_salt(("glyphcraftSettings.section", page)).fill_width().gap(Gap::Section).show(ui, |ui, _| {
            if page == "appearance" {
                self.look.show(ui);
            }
            section(ui, self.model, self.new_index, self.sent);
        });
        self.sent.len() != before
    }

    fn reset_page(&mut self, page: &str) {
        reset(page, self.sent);
    }

    /// Keyboard Shortcuts, over the sections in the same window.
    fn nested(&mut self, ui: &mut Ui) {
        if let Some(shortcuts) = self.shortcuts.as_mut() {
            shortcuts.pass(ui);
        }
    }

    fn nested_open(&self) -> bool {
        self.shortcuts.is_some()
    }
}

/// Every change is a command that applies at once, so there is no draft here: Cancel puts the settings back
/// (`shell::settings`).
impl PreferencesDraft for Pages<'_> {
    fn differs(&self) -> bool {
        false
    }

    fn apply(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn cancel(&mut self) {}
}

/// The shown section. `new_index` is the Extensions section's Add field.
pub fn section(ui: &mut Ui, model: &SettingsModel, new_index: &mut extension_indexes::NewIndex, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<SettingsWords>();
    settings_rows::show(ui, &model.section, &model.values, sent);
    match model.section.as_str() {
        "appearance" => settings_appearance::section(ui, &model.appearance, sent),
        "sampleStrings" => sample_strings(ui, model, sent, &words),
        languages::SECTION => languages::section(ui, &model.languages, sent),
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
    group(ui, "all", &words.all, |ui| {
        let about = if model.has_font { &words.as_text_note } else { &words.as_text_no_font };
        let as_text = Button::new(words.as_text.clone()).tooltip(about.clone()).enabled(model.has_font).show(ui);
        if as_text.clicked() && model.has_font {
            sent.push(shell("dialog.open", json!({ "dialog": super::settings_text::ID })));
        }
        note(ui, about);
        note(ui, &words.crash_note);
    });
}

/// What a click in [`sample_strings()`] does.
#[derive(Clone, Copy)]
enum GroupClick {
    Add,
    Remove,
    Defaults,
    Show(usize),
}

fn sample_strings(ui: &mut Ui, model: &SettingsModel, sent: &mut Vec<Msg>, words: &SettingsWords) {
    let mut clicked = None;
    let _ = Row::new().fill_width().show(ui, |ui, _| {
        if Button::new(words.add_group.clone()).show(ui).clicked() {
            clicked = Some(GroupClick::Add);
        }
        let can_remove = model.group < model.groups.len();
        if Button::new(words.remove_group.clone()).enabled(can_remove).show(ui).clicked() && can_remove {
            clicked = Some(GroupClick::Remove);
        }
        if Button::new(words.defaults.clone()).show(ui).clicked() {
            clicked = Some(GroupClick::Defaults);
        }
    });
    if model.groups.is_empty() {
        note(ui, &words.no_groups);
    } else {
        let entries: Vec<Entry<usize>> = model.groups.iter().enumerate().map(|(i, g)| Entry::new(i, g.name.clone())).collect();
        let mut group = model.group.min(model.groups.len().saturating_sub(1));
        let shown = group;
        Segmented::new(words.groups.clone(), Bind::bound(&mut group), &entries).show(ui);
        if group != shown {
            clicked = Some(GroupClick::Show(group));
        }
        sample_strings::strings_field(ui, &model.groups, shown, words.strings.clone(), 4, None, sent);
    }
    // While one types the section stays with that group, so the field lets go before the section goes elsewhere.
    match sample_strings::when_free(ui, "settings.strings", sample_strings::typing(ui.ctx()), clicked) {
        Some(GroupClick::Add) => sent.push(shell("settings.addSampleStringGroup", json!({}))),
        Some(GroupClick::Remove) => {
            sample_strings::forget_held(ui.ctx());
            sent.push(shell("settings.removeSampleStringGroup", json!({ "group": model.group })));
        }
        Some(GroupClick::Defaults) => {
            sample_strings::forget_held(ui.ctx());
            sent.push(shell("settings.resetSampleStrings", json!({})));
        }
        Some(GroupClick::Show(group)) => sent.push(shell("app.settings", json!({ "group": group }))),
        None => {}
    }
}

pub(super) fn sharing_section(ui: &mut Ui, model: &SharingModel, sent: &mut Vec<Msg>, words: &SettingsWords) {
    let t = Tongue::of(ui);
    if let Some(def) = SCREEN.iter().find(|def| def.id == ENABLE_SETTING) {
        if let Some(on) = Checkbox::new(Bind::given(model.enabled)).label(named(&t, def.label)).show(ui).events.committed() {
            sent.push(set(ENABLE_SETTING, json!(on)));
        }
        note(ui, &named(&t, def.help));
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
        Text::new(plain_text::refusal(&t, problem, None)).shade(Shade::Muted).show(ui);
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
            Text::new(words.trusted.fill(&[("names", &model.trusted.join(", "))])).show(ui);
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
    /// The picked section and the text in the search field, as craft's window keeps them.
    state: PreferencesState,
    /// The Extensions section's Add field.
    new_index: extension_indexes::NewIndex,
    /// The Appearance section's theme group.
    look: LookGroup,
    /// Keyboard Shortcuts, while it is open: a dialog of the main window would lie under this one's.
    pub shortcuts: Option<ShortcutsEditor>,
}

impl SettingsDialog {
    pub fn new(model: SettingsModel) -> SettingsDialog {
        SettingsDialog {
            id: dialog_id("glyphcraft.settings"),
            model,
            outbox: Vec::new(),
            close: false,
            state: PreferencesState::default(),
            new_index: extension_indexes::NewIndex::default(),
            look: LookGroup::default(),
            shortcuts: None,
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
        let listed = pages_in(&Tongue::of(ui));
        let SettingsDialog { model, outbox, state, new_index, look, shortcuts, .. } = self;
        let section = model.section.clone();
        state.selected.clone_from(&section);
        let mut pages = Pages { listed: &listed, model, look, new_index, sent: outbox, shortcuts };
        let mut window = PreferencesWindow::new(Bind::bound(state))
            .title(title.clone())
            .mode(PreferencesMode::LiveCancel)
            .size(SIZE)
            // The window behind shows the theme and the colours as they are picked, so nothing dims it.
            .backdrop(Backdrop::None);
        if let Some(key) = windows::place_key(ui, "settings") {
            window = window.remember(key);
        }
        let shown = window.show(ui, &mut pages);
        // A click in the list picks a section; a search that hides the picked one shows the first it lists.
        let picked = if self.state.selected == section { shown.page } else { Some(self.state.selected.clone()) };
        if let Some(picked) = picked.filter(|picked| *picked != section) {
            self.outbox.push(shell("app.settings", json!({ "section": picked })));
        }
        Some(match shown.closed? {
            Closed::Ok => DialogResult::Ok(std::mem::take(&mut self.outbox)),
            _ => DialogResult::Cancel,
        })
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
    // Each window design has its own dialog. One left over from a switch of the design while it was open goes.
    if app.places.is_some() {
        if let Some(dialog) = host.get_mut::<SettingsDialog>() {
            dialog.close = true;
        }
        let _ = host.take::<SettingsDialog>();
        super::prefs::run(host, app);
        device_notice(host, app);
        return;
    }
    if let Some(dialog) = host.get_mut::<super::prefs::PrefsDialog>() {
        dialog.close = true;
    }
    let _ = host.take::<super::prefs::PrefsDialog>();
    if let Some(answer) = host.take::<SettingsDialog>()
        && app.view.settings.open
    {
        let close = match answer {
            DialogResult::Ok(mut edits) => {
                app.sent.append(&mut edits);
                json!({ "open": false })
            }
            _ => json!({ "cancel": true }),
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

/// [`run`], whose messages are what was pressed in Settings.
pub fn run_pressed(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    let waited = app.sent.len();
    run(host, app);
    let pressed = app.sent.split_off(waited.min(app.sent.len()));
    crate::control::post_pressed(app, pressed);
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
    // One question at a time: a save that asks about its file comes first.
    if st.open || app.view.changed_on_disk.is_some() || host.is_open::<StandardPrompt>() {
        return;
    }
    let Some(device) = pending.iter().find(|d| !st.noticed.contains(d)).cloned() else { return };
    st.noticed.push(device.clone());
    let words = app.tongue.words::<SettingsWords>();
    let prompt = device_prompt(words.device_asks.fill(&[("device", &device)]))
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

    use super::{SettingsModel, SharingModel, extension_indexes, section, settings_rows, settings_state};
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
            section(ui, &model, &mut extension_indexes::NewIndex::default(), &mut sent);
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
            section(ui, &empty, &mut extension_indexes::NewIndex::default(), &mut sent);
            seen.borrow_mut().extend(sent);
        });
        fixture.settle();
        let remove = fixture.by_label("Remove Group").expect("Remove Group");
        fixture.click(&remove).settle();
        assert!(clicked.borrow().is_empty(), "Remove Group does nothing with no group");
        assert!(fixture.texts().iter().any(|t| t.text == "No groups"), "the empty note shows");
    }

    /// In the window itself the field keeps the keyboard through a click: adding a group or choosing another one still
    /// goes there, and what was typed stays with its group.
    #[test]
    fn a_click_away_from_typed_strings_leaves_their_group() {
        use crate::places::testing::{key, press};
        use crate::testing::TestApp;

        for add in [true, false] {
            let mut t = TestApp::new();
            t.ok("engine.execute", json!({"command": "app.settings", "params": {"section": "sampleStrings", "group": 1}}));
            t.frames(4);
            let before = SettingsModel::of(&t.app).groups;
            press(&mut t, "Sample strings, one per line");
            key(&mut t, "a", json!({"cmd": true}));
            t.ok("ui.text", json!({"text": "Mine"}));
            t.frames(4);
            press(&mut t, if add { "Add Group" } else { before[3].name.as_str() });
            let now = SettingsModel::of(&t.app);
            assert_eq!(now.group, if add { before.len() } else { 3 }, "add: {add}");
            assert_eq!(now.groups[1].strings, ["Mine"], "add: {add}");
            assert_eq!(now.groups[3], before[3], "add: {add}");
        }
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
            section(ui, &model, &mut extension_indexes::NewIndex::default(), &mut sent);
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
            let mut fixture = Fixture::new(move |ui| section(ui, &model, &mut extension_indexes::NewIndex::default(), &mut Vec::new()));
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

    /// Return in a field is OK, and the number typed there is kept.
    #[test]
    fn return_keeps_the_number_being_typed() {
        use crate::testing::TestApp;

        let mut t = TestApp::new();
        t.ok("engine.execute", json!({"command": "app.settings", "params": {"section": "editing"}}));
        t.frames(4);
        let all = t.ok("ui.elements", json!({"limit": 2000}))["elements"].as_array().cloned().unwrap_or_default();
        let field = all.iter().find(|e| e["label"] == "Lever Ratio" && e["role"] != "label").expect("the number field")["id"].clone();
        t.ok("ui.click", json!({"element": field}));
        t.frames(2);
        t.ok("ui.key", json!({"key": "a", "cmd": true}));
        t.ok("ui.text", json!({"text": "12"}));
        t.frames(2);
        t.ok("ui.key", json!({"key": "Return"}));
        t.frames(4);
        assert_eq!(t.app.session.settings().get("editing.leverRatio").ok().and_then(|v| v.as_f64()), Some(12.0));
        assert!(!t.app.view.settings.open);
    }

    /// The search finds each section by its name and by the name of every preference in it.
    #[test]
    fn the_search_words_name_every_preference() {
        for (section, found) in super::PAGES.iter() {
            for def in glyphcraft_engine::settings::SCREEN.iter().filter(|d| d.section == section.id && d.inert.is_none()) {
                assert!(found.contains(def.label), "{} in {}", def.label, section.label);
            }
        }
        assert_eq!(super::PAGES.len(), settings_state::listed().count());
    }

    /// Reset Section gives the section's preferences their defaults, leaves the other sections and the window design, and
    /// Cancel undoes it.
    #[test]
    fn reset_section_gives_its_preferences_their_defaults() {
        use crate::testing::TestApp;

        let mut t = TestApp::new();
        let run = |t: &mut TestApp, id: &str, params: serde_json::Value| t.ok("engine.execute", json!({"command": id, "params": params}));
        run(&mut t, "settings.set", json!({"id": "editing.leverRatio", "value": 9}));
        run(&mut t, "settings.set", json!({"id": "appearance.handleSize", "value": "large"}));
        run(&mut t, "app.settings", json!({"section": "editing"}));
        t.frames(3);
        let before = t.app.session.settings().stored().clone();
        let mut sent = Vec::new();
        super::reset("editing", &mut sent);
        t.app.sent.append(&mut sent);
        t.frames(3);
        assert!(t.app.session.settings().stored().get("editing.leverRatio").is_none());
        assert_eq!(t.app.session.settings().stored().get("appearance.handleSize"), before.get("appearance.handleSize"));
        run(&mut t, "app.settings", json!({"cancel": true}));
        t.frames(3);
        assert_eq!(*t.app.session.settings().stored(), before);

        super::reset("appearance", &mut sent);
        assert!(!sent.contains(&settings_rows::set(super::WINDOW_DESIGN, serde_json::Value::Null)));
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
