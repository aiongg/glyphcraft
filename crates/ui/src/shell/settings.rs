//! The Settings window's commands and state (`app.settings`), and the sample-string commands of its Sample Strings
//! section (`settings.*SampleString*`). The window itself is `dialogs/settings.rs`.
//!
//! The eight sections come in the reference's order. A section that is not built yet is listed greyed with the
//! reason, and `app.settings` refuses to open it. Every control writes its setting with `settings.set` (or its own
//! command), so the sections do not depend on where the settings are stored.
//!
//! The sample strings live in the user settings (`glyphcraft_engine::sample_strings`), and the engine's
//! `settings.*SampleString*` commands edit them; the window sends them and shows the group each answers with.

use craft::ui::runtime::commands::CommandRef;
use serde_json::{Map, Value, json};

use super::commands::{Module, UiCommand};
use super::params;
use crate::app::GlyphCraftApp;

pub use crate::dialogs::sample_strings::{Group, default_groups, groups};

pub const COMMANDS: &[UiCommand] = &[UiCommand {
    id: "app.settings",
    label: "Settings…",
    menu: &["Edit"],
    shortcut: Some("Cmd+Comma"),
    params: "{section?: \"updates\" | \"appearance\" | \"userSettings\" | \"sampleStrings\" | \"wordLists\" | \"sharing\" | \"addons\" | \"shortcuts\", open?: bool, group?: number, list?: id} open the Settings window (open: false closes it), on a section or else on the section last shown; a section that is not available yet is refused. group marks a group of the Sample Strings section, list a list of the Word Lists section. ui.inspect reports the window as settings: {open, section, sections: [{id, label, available, reason?}], group, list, shortcutsOpen}",
}];

/// The sample-string commands are the engine's; the window sends them as shell commands.
pub const ENGINE_SAMPLE_STRINGS: &[&str] =
    &["settings.addSampleStringGroup", "settings.removeSampleStringGroup", "settings.setSampleStrings", "settings.resetSampleStrings"];

/// The Sample Strings section shows the group the engine's answer names.
pub fn after_sample_strings(app: &mut GlyphCraftApp, reply: &Value) {
    if let Some(group) = reply.get("group").and_then(Value::as_u64).and_then(|g| usize::try_from(g).ok()) {
        app.view.settings.group = group;
    }
}

pub const MODULE: Module = Module { commands: COMMANDS, run };

/// One section of the Settings window.
#[derive(Clone, Copy, Debug)]
pub struct Section {
    /// What `app.settings {section}` takes.
    pub id: &'static str,
    pub label: &'static str,
    /// Whether its body is built.
    pub available: bool,
    /// Why the section is greyed while it is not available.
    pub unavailable: &'static str,
}

/// The section the window shows when none was chosen.
pub const USER_SETTINGS: &str = "userSettings";

/// The sections, in the reference's order.
pub const SECTIONS: &[Section] = &[
    Section { id: "updates", label: "Updates", available: false, unavailable: "GlyphCraft does not look for new versions by itself." },
    Section { id: "appearance", label: "Appearance", available: true, unavailable: "" },
    Section { id: USER_SETTINGS, label: "User Settings", available: true, unavailable: "" },
    Section { id: "sampleStrings", label: "Sample Strings", available: true, unavailable: "" },
    Section { id: crate::dialogs::word_lists::SECTION, label: "Word Lists", available: true, unavailable: "" },
    Section { id: "sharing", label: "Sharing", available: true, unavailable: "" },
    Section { id: "addons", label: "Extensions", available: true, unavailable: "" },
    Section { id: "shortcuts", label: "Shortcuts", available: true, unavailable: "" },
];

/// The window's state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SettingsState {
    pub open: bool,
    /// The section last shown; the window opens on it again.
    pub section: String,
    /// The group the Sample Strings section shows.
    pub group: usize,
    /// The id of the list the Word Lists section shows; the first one while there is none with it.
    pub word_list: String,
    /// The External Preview devices already asked about with the notice.
    pub noticed: Vec<String>,
    /// The Keyboard Shortcuts dialog.
    pub shortcuts: crate::dialogs::settings_shortcuts::ShortcutsState,
}

/// The section the window shows: the one last chosen while it is available, else User Settings.
pub fn current(st: &SettingsState) -> &'static str {
    SECTIONS.iter().find(|s| s.id == st.section && s.available).map_or(USER_SETTINGS, |s| s.id)
}

/// `ui.inspect`'s `settings`.
pub fn inspect(app: &GlyphCraftApp, out: &mut Map<String, Value>) {
    let st = &app.view.settings;
    let sections: Vec<Value> = SECTIONS
        .iter()
        .map(|s| {
            if s.available {
                json!({"id": s.id, "label": s.label, "available": true})
            } else {
                json!({"id": s.id, "label": s.label, "available": false, "reason": s.unavailable})
            }
        })
        .collect();
    out.insert(
        "settings".into(),
        json!({"open": st.open, "section": current(st), "sections": sections, "group": st.group, "list": st.word_list, "shortcutsOpen": st.shortcuts.open}),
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
        other => Err(format!("unknown command `{other}`")),
    }
}

fn settings(app: &mut GlyphCraftApp, p: &Value) -> Result<(), String> {
    let open = params::flag(p, "open")?.unwrap_or(true);
    let section = match params::string(p, "section")? {
        None => None,
        Some(name) => {
            let Some(s) = SECTIONS.iter().find(|s| s.id == name) else {
                let ids: Vec<&str> = SECTIONS.iter().map(|s| s.id).collect();
                return Err(format!("there is no section `{}`; the sections are {}", params::quoted(name), ids.join(", ")));
            };
            if !s.available {
                return Err(format!("the {} section is not available: {}", s.label, s.unavailable));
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
    let st = &mut app.view.settings;
    if let Some(list) = list {
        st.word_list = list;
    }
    if let Some(s) = section {
        st.section = s.to_string();
    }
    if let Some(g) = group {
        st.group = g;
    }
    st.open = open;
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
