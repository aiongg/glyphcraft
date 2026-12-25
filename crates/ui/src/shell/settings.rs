//! The Settings window's commands and state (`app.settings`), and the sample-string commands of its Sample Strings
//! section (`settings.*SampleString*`). The window itself is `dialogs/settings.rs`.
//!
//! The sections and the preferences in them are the engine's (`glyphcraft_engine::settings::SECTIONS`, `SCREEN`). One that
//! is not built is left out of the window, and `app.settings` refuses to open it with the reason. Every control writes
//! its setting at once, with `settings.set` or its own command; what the settings were when the window opened is kept,
//! and `app.settings {cancel: true}` puts them back.
//!
//! The sample strings live in the user settings (`glyphcraft_engine::sample_strings`), and the engine's
//! `settings.*SampleString*` commands edit them; the window sends them and shows the group each answers with.

use craft::theme_store::{AppearanceDraft, SelectionChange, Target};
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::settings::{Reserved, SECTIONS, SETTINGS, SectionDef, UserSettings};
use serde_json::{Map, Value, json};

use super::commands::{Module, UiCommand};
use super::params;
use crate::app::GlyphCraftApp;

pub use crate::dialogs::sample_strings::{Group, default_groups, groups};

pub const COMMANDS: &[UiCommand] = &[
    UiCommand {
        id: "app.settings",
        label: "Settings…",
        menu: &["Edit"],
        shortcut: Some("Cmd+Comma"),
        params: "{section?: \"userSettings\" | \"theme\" | \"appearance\" | \"canvas\" | \"editing\" | \"export\" | \"sampleStrings\" | \"languages\" | \"wordLists\" | \"sharing\" | \"agents\" | \"addons\" | \"shortcuts\", open?: bool, cancel?: bool, group?: number, list?: id, language?: id, newWindow?: bool} open the Settings window (open: false closes it and keeps the changes; cancel: true closes it and puts the settings back as they were when it opened), on a section or else on the section last shown; a section that is not available is refused, and theme, canvas and agents exist only in the window with places, agents not on the web. group marks a group of the Sample Strings section, list a list of the Word Lists section, language a language of the Languages section. newWindow chooses the window with places (true) or the one with panels (false) while the window is open: closing it with its changes stores the choice and changes the window. ui.inspect reports the window as settings: {open, section, sections: [{id, label, available, reason?}], group, list, language, shortcutsOpen}",
    },
    UiCommand {
        id: "app.appearance",
        label: "Choose Theme",
        menu: &[],
        shortcut: None,
        params: "{theme?: name or id, themeLight?: name or id, themeDark?: name or id, mode?: \"system\" | \"light\" | \"dark\", contrast?: \"system\" | \"standard\" | \"high\", size?: \"compact\" | \"comfortable\", textSize?: \"tiny\" | \"small\" | \"medium\" | \"large\", motion?: \"system\" | \"full\" | \"reduced\", allApps?: bool, sameAsAllApps?: bool} choose the theme and how it is drawn, for GlyphCraft, or with allApps for every app of the family (GlyphCraft's own theme stays with GlyphCraft); sameAsAllApps first drops GlyphCraft's own choice. While the Settings window is open the choice is tried out there until OK or Cancel. ui.inspect reports what shows as appearance: {light, dark, mode, contrast, size, textSize, motion}",
    },
];

/// The sample-string commands are the engine's; the window sends them as shell commands.
pub const ENGINE_SAMPLE_STRINGS: &[&str] = &[
    "settings.addSampleStringGroup",
    "settings.removeSampleStringGroup",
    "settings.renameSampleStringGroup",
    "settings.setSampleStrings",
    "settings.resetSampleStrings",
];

/// The Sample Strings section shows the group the engine's answer names.
pub fn after_sample_strings(app: &mut GlyphCraftApp, reply: &Value) {
    if let Some(group) = reply.get("group").and_then(Value::as_u64).and_then(|g| usize::try_from(g).ok()) {
        app.view.settings.group = group;
    }
}

pub const MODULE: Module = Module { commands: COMMANDS, run };

/// The section the window shows when none was chosen.
pub const USER_SETTINGS: &str = "userSettings";

/// What Cancel puts back beside the preferences: the data the sections edit through commands of their own. Not the
/// devices trusted to see External Preview: a trust that was taken back stays so.
const PUT_BACK: &[Reserved] = &[Reserved::SampleStrings, Reserved::Languages, Reserved::WordLists, Reserved::Shortcuts];

/// The sections the window lists.
pub fn listed() -> impl Iterator<Item = &'static SectionDef> {
    SECTIONS.iter().filter(|s| s.unbuilt.is_none())
}

/// The window's state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingsState {
    pub open: bool,
    /// The section last shown; the window opens on it again.
    pub section: String,
    /// The settings as the window opened on them, while it is open.
    pub opened: Option<UserSettings>,
    /// The theme being tried out in the window; OK keeps it.
    pub draft: AppearanceDraft,
    /// The window design chosen while the window with places shows its Settings: OK stores it and changes the window.
    pub design: Option<bool>,
    /// The group the Sample Strings section shows.
    pub group: usize,
    /// The id of the list the Word Lists section shows; the first one while there is none with it.
    pub word_list: String,
    /// The id of the language the Languages section shows; the first one while there is none with it.
    pub language: String,
    /// The External Preview devices already asked about with the notice.
    pub noticed: Vec<String>,
    /// The Keyboard Shortcuts dialog.
    pub shortcuts: crate::dialogs::settings_shortcuts::ShortcutsState,
    /// The commands whose shortcut the last reset gave back to another one.
    pub lost_shortcut: Vec<String>,
}

/// The sections only the window with places has; its other sections are those of [`SECTIONS`].
#[cfg(not(target_arch = "wasm32"))]
const OWN_SECTIONS: &[&str] = &["theme", "canvas", AGENTS];
#[cfg(target_arch = "wasm32")]
const OWN_SECTIONS: &[&str] = &["theme", "canvas"];
/// What agents may do.
const AGENTS: &str = "agents";

/// The section the window shows: the one last chosen while it is listed, else General. Theme and Canvas are parts of
/// Appearance to the window without places, and it has no AI Agents.
pub fn current(st: &SettingsState) -> &'static str {
    if st.section != AGENTS && OWN_SECTIONS.contains(&st.section.as_str()) {
        return "appearance";
    }
    listed().find(|s| s.id == st.section).map_or(USER_SETTINGS, |s| s.id)
}

/// `ui.inspect`'s `settings`.
pub fn inspect(app: &GlyphCraftApp, out: &mut Map<String, Value>) {
    let st = &app.view.settings;
    if let Some(suite) = &app.suite {
        out.insert("appearance".into(), suite.inspect());
    }
    let sections: Vec<Value> = SECTIONS
        .iter()
        .map(|s| match s.unbuilt {
            None => json!({"id": s.id, "label": s.label, "available": true}),
            Some(reason) => json!({"id": s.id, "label": s.label, "available": false, "reason": reason}),
        })
        .collect();
    let shown = match OWN_SECTIONS.iter().find(|id| **id == st.section) {
        Some(own) if app.places.is_some() => own,
        _ => current(st),
    };
    out.insert(
        "settings".into(),
        json!({"open": st.open, "section": shown, "sections": sections, "group": st.group, "list": st.word_list, "language": st.language, "shortcutsOpen": st.shortcuts.open}),
    );
}

/// The group `group` names, by name or index.
fn group_index(groups: &[Group], p: &Value) -> Result<usize, String> {
    match p.get("group") {
        Some(Value::String(name)) => {
            groups.iter().position(|g| g.name == *name).ok_or_else(|| format!("there is no sample-string group `{}`", params::quoted(name)))
        }
        Some(Value::Number(n)) => n
            .as_u64()
            .and_then(|i| usize::try_from(i).ok())
            .filter(|i| *i < groups.len())
            .ok_or_else(|| format!("`group` must be below {}, the number of groups", groups.len())),
        _ => Err("give `group`, a group's name or index".into()),
    }
}

fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    let p = &command.params;
    match command.id.as_str() {
        "app.settings" => settings(app, p),
        "app.appearance" => appearance(app, p),
        other => Err(format!("unknown command `{other}`")),
    }
}

fn settings(app: &mut GlyphCraftApp, p: &Value) -> Result<(), String> {
    let scope = crate::control::settings_scope(app).map_err(|e| format!("app.settings: {e}"))?;
    crate::control::within(app, &scope, |app| show(app, p))
}

fn show(app: &mut GlyphCraftApp, p: &Value) -> Result<(), String> {
    let cancel = params::flag(p, "cancel")?.unwrap_or(false);
    let open = !cancel && params::flag(p, "open")?.unwrap_or(true);
    let section = match params::string(p, "section")? {
        None => None,
        Some(name) if app.places.is_some() && OWN_SECTIONS.contains(&name) => OWN_SECTIONS.iter().copied().find(|id| *id == name),
        Some(name) => {
            let Some(s) = SECTIONS.iter().find(|s| s.id == name) else {
                let ids: Vec<&str> = SECTIONS.iter().map(|s| s.id).collect();
                return Err(format!("there is no section `{}`; the sections are {}", params::quoted(name), ids.join(", ")));
            };
            if let Some(reason) = s.unbuilt {
                return Err(format!("the {} section is not available: {reason}", s.label));
            }
            Some(s.id)
        }
    };
    let group = match p.get("group") {
        None | Some(Value::Null) => None,
        Some(_) => Some(group_index(&groups(&app.session), p)?),
    };
    let list = match params::string(p, "list")? {
        Some(id) if !glyphcraft_engine::word_lists::all(app.session.settings()).iter().any(|l| l.id == id) => {
            return Err(format!("there is no word list `{}`", params::quoted(id)));
        }
        list => list.map(str::to_string),
    };
    let language = match params::string(p, "language")? {
        Some(id) if !app.session.languages().is_ok_and(|all| all.iter().any(|l| l.id == id)) => {
            return Err(format!("there is no language `{}`", params::quoted(id)));
        }
        language => language.map(str::to_string),
    };
    let design = params::flag(p, "newWindow")?;
    if cancel && app.view.settings.open {
        // Refused, Settings stay open: closed, nothing could be put back any more.
        crate::control::agents::may_cancel(app)?;
    }
    let st = &mut app.view.settings;
    if let Some(list) = list {
        st.word_list = list;
    }
    if let Some(language) = language {
        st.language = language;
    }
    if let Some(s) = section {
        st.section = s.to_string();
    }
    if let Some(g) = group {
        st.group = g;
    }
    let was_open = std::mem::replace(&mut st.open, open);
    if open {
        if !was_open {
            st.opened = Some(app.session.settings().clone());
            st.draft = AppearanceDraft::default();
            st.design = None;
        }
        st.design = design.or(st.design);
        if !was_open {
            crate::control::agents::opened(app);
            crate::control::settings_opened(app);
        }
        return Ok(());
    }
    let Some(opened) = st.opened.take() else { return Ok(()) };
    let draft = std::mem::take(&mut st.draft);
    // One that was chosen and taken back leaves the setting as it is.
    let design = design.or(st.design.take()).filter(|on| *on != app.places.is_some());
    let kept = if cancel || draft == AppearanceDraft::default() {
        if let Some(suite) = &mut app.suite {
            suite.preview(None);
        }
        Ok(())
    } else {
        keep_theme(app, draft)
    };
    let agents = crate::control::agents::closed(app, cancel);
    if cancel {
        return put_back(app.session.settings_mut(), &opened).and(agents);
    }
    let id = crate::places::commands::SETTING;
    if let Some(on) = design {
        app.session.settings_mut().set(id, json!(on)).map_err(|e| e.to_string())?;
        crate::places::commands::switch(app, on);
        return kept;
    }
    let new_window = app.session.settings().get_bool(id);
    if new_window != opened.get_bool(id) {
        crate::places::commands::switch(app, new_window.unwrap_or(false));
    }
    kept
}

/// Keeps the theme `draft` picks: in the choice of the family, and in our settings where it is GlyphCraft's own.
fn keep_theme(app: &mut GlyphCraftApp, draft: AppearanceDraft) -> Result<(), String> {
    let Some(suite) = &mut app.suite else { return Ok(()) };
    suite.commit(draft);
    suite.ours().store(app.session.settings_mut()).map_err(|e| e.to_string())
}

/// The value at `key`, one of the names the family's choice has for it.
fn choice<T: serde::de::DeserializeOwned>(p: &Value, key: &str) -> Result<Option<T>, String> {
    let Some(name) = params::string(p, key)? else { return Ok(None) };
    serde_json::from_value(json!(name)).map(Some).map_err(|_| format!("`{key}` can't be `{}`", params::quoted(name)))
}

/// Chooses the theme: in the draft of the open window, else at once.
fn appearance(app: &mut GlyphCraftApp, p: &Value) -> Result<(), String> {
    let suite = app.suite.as_mut().ok_or("themes are not available")?;
    let found = |name: &str| suite.find(name).ok_or_else(|| format!("there is no theme `{}`", params::quoted(name)));
    let theme = match params::string(p, "theme")? {
        None => SelectionChange::default(),
        Some(name) => SelectionChange::pick_theme(&*found(name)?).showing(suite.selection().mode),
    };
    let slot = |key: &str| -> Result<_, String> { params::string(p, key)?.map(|name| found(name).map(|def| def.id.clone())).transpose() };
    let slots = SelectionChange { theme_light: slot("themeLight")?, theme_dark: slot("themeDark")?, ..SelectionChange::default() };
    let change = theme.then(slots).then(SelectionChange {
        mode: choice(p, "mode")?,
        contrast: choice(p, "contrast")?,
        size: choice(p, "size")?,
        text_size: choice(p, "textSize")?,
        motion: choice(p, "motion")?,
        ..SelectionChange::default()
    });
    let target = if params::flag(p, "allApps")?.unwrap_or(false) { Target::AllApps } else { Target::ThisApp };
    let same_as_all_apps = params::flag(p, "sameAsAllApps")?.unwrap_or(false);
    let st = &mut app.view.settings;
    if st.open {
        let change = std::mem::take(&mut st.draft.change).then(change);
        st.draft = AppearanceDraft { target, same_as_all_apps, change };
        return Ok(());
    }
    keep_theme(app, AppearanceDraft { target, same_as_all_apps, change })
}

/// Gives the preferences and the data in [`PUT_BACK`] the values they have in `opened`.
fn put_back(settings: &mut UserSettings, opened: &UserSettings) -> Result<(), String> {
    for def in SETTINGS {
        let before = opened.stored().get(def.id);
        if settings.stored().get(def.id) != before {
            settings.set(def.id, before.cloned().unwrap_or(Value::Null)).map_err(|e| e.to_string())?;
        }
    }
    for kept in PUT_BACK {
        match opened.stored().get(kept.id()) {
            Some(before) => settings.set_reserved(*kept, before).map_err(|e| e.to_string())?,
            None => settings.clear_reserved(*kept),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use craft::ui::runtime::commands::CommandRef;
    use glyphcraft_engine::Session;
    use serde_json::json;

    use crate::app::{APP, GlyphCraftApp, Msg};

    fn shell(app: &mut GlyphCraftApp, id: &str, params: serde_json::Value) -> Result<serde_json::Value, String> {
        app.run_now(Msg::Shell(CommandRef::with_params(id, params)), false)
    }

    /// `app.settings` opens on an available section and refuses one that is not built.
    #[test]
    fn settings_opens_on_available_sections_only() {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        shell(&mut app, "app.settings", json!({"section": "sharing"})).unwrap();
        assert!(app.view.settings.open);
        assert_eq!(super::current(&app.view.settings), "sharing");
        let err = shell(&mut app, "app.settings", json!({"section": "updates"})).unwrap_err();
        assert!(err.contains("not available"), "{err}");
        assert_eq!(super::current(&app.view.settings), "sharing");
        shell(&mut app, "app.settings", json!({"open": false})).unwrap();
        assert!(!app.view.settings.open);
    }
}
