//! The user's settings, headless: `settings.get` and `settings.set` (`crate::settings`), and every preference as TOML
//! text, the headless half of the Preferences Editor (`settings.exportText`, `settings.importText`; `crate::settings_text`).

use serde_json::{Value, json};

use super::*;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "settings.get",
            "Get Setting",
            [],
            None,
            "{id?: string} one setting's value by id (its default while it is not set), or every setting without an id. Besides the preferences, the ids fontView.filters, fontView.visibleScripts, file.recentDocuments, start.chooserPicks, sampleStrings.groups, words.lists, languages.list, audit.userProfiles, com.glyphcraft.exportProfiles, sharing.trustedDevices, view.shownReporters, export.keptSettings, shortcuts.custom and appearance.ownTheme hold data their own commands write (null while empty) → {id, value} | {settings: {id: value}}",
            always,
            get
        ),
        cmd!(
            query "settings.schema",
            "Get Settings Schema",
            [],
            None,
            "{} every preference with what a settings screen needs, and the ids other commands write → {sections: [{id, label, built, reason? (why there is no such section)}] (in the order a screen shows them), settings: [{id, label, help, section (a sections id), group (a heading within the section), order (ascending within the screen), restart?: true (a change shows after a restart), inert?: string (why the stored value changes nothing), kind: \"bool\"|\"choice\"|\"number\"|\"text\"|\"color\", choices?: [string] (a choice), min?, max? (a number), default, defaultFrom?: id (the default is the value of that other preference), value (the default while none is set), isSet}], reserved: [{id, writtenBy: [command id]}]}; settings.set refuses the reserved ids",
            always,
            schema
        ),
        cmd!(
            "settings.set",
            "Set Setting",
            [],
            None,
            "{id: string, value: any} set one preference, checked against its kind (true or false, a choice, a number in range, text); null returns it to its default. Unknown ids, and the ids other commands write, are refused; export.ttfAutohintBinary, and turning sharing.enableExternalPreview or export.testInstallFromAutomation on, are refused while automation roots are in force → {id, value}",
            always,
            set
        ),
        cmd!(
            "settings.resetColors",
            "Standard",
            [],
            None,
            "{} returns every color of Settings › Appearance, in both the light and the dark set, to its default (the section's Standard button) → {reset: [id]}",
            always,
            reset_colors
        ),
        cmd!(
            query "settings.exportText",
            "Export Settings as Text",
            [],
            None,
            "{} every preference as TOML text: a [settings] table with one quoted id per line, and a comment above each saying what it takes and its default. The ids other commands write are left out → {text}",
            always,
            export_text
        )
        .own_text(const { &["text"] }),
        cmd!(
            "settings.importText",
            "Import Settings from Text",
            [],
            None,
            "{text: string} sets the preferences of a text as settings.exportText writes it. Every id must be a preference and every value one it takes, with the limits and the automation-root refusals of settings.set; one wrong line refuses the whole text and changes nothing. A preference left out keeps its value → {changed: [id]}",
            always,
            import_text
        ),
    ]
}

fn get(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.get", v)?;
    match p.opt_str("id")? {
        Some(id) => Ok(json!({ "id": id, "value": told(id, s.settings().get(id).map_err(|e| p.bad(e.to_string()))?) })),
        None => {
            let mut all = s.settings().all();
            for (id, value) in &mut all {
                *value = told(id, value.take());
            }
            Ok(json!({ "settings": all }))
        }
    }
}

/// The `value` of setting `id` without its entries that name a file or folder outside the automation roots: the recent
/// documents, the documents export settings are kept for, and the lines of the extension sources.
fn told(id: &str, value: Value) -> Value {
    use crate::file_access::{current, may_tell, told_error};
    use crate::settings::Reserved;
    if current().is_none() {
        return value;
    }
    let inside = |path: Option<&Value>| path.and_then(Value::as_str).is_some_and(|path| may_tell(std::path::Path::new(path)));
    match value {
        Value::Array(items) if id == Reserved::RecentDocuments.id() => Value::Array(items.into_iter().filter(|path| inside(Some(path))).collect()),
        Value::Array(items) if id == Reserved::ExportSettings.id() => {
            Value::Array(items.into_iter().filter(|item| inside(item.get("path"))).collect())
        }
        Value::String(text) if id == crate::extension_index::SOURCES_SETTING => {
            json!(text.lines().filter(|line| told_error(line.to_string()) == *line).collect::<Vec<_>>().join("\n"))
        }
        other => other,
    }
}

fn schema(s: &mut Session, v: &Value) -> Result<Value> {
    use crate::settings::{DefaultValue, Reserved, SCREEN, SECTIONS, SETTINGS, UserSettings};
    Params::new("settings.schema", v)?;
    let store = s.settings();
    // An empty store reads every preference as its default, `DefaultValue::Setting` ones as the other's default.
    let fresh = UserSettings::new();
    let settings: Vec<Value> = SETTINGS
        .iter()
        .map(|def| {
            let mut entry = def.kind.describe();
            if let Value::Object(m) = &mut entry {
                m.insert("id".into(), json!(def.id));
                // Every live setting has a screen entry (`settings` tests it).
                if let Some((order, at)) = SCREEN.iter().enumerate().find(|(_, x)| x.id == def.id) {
                    m.insert("label".into(), json!(at.label));
                    m.insert("help".into(), json!(at.help));
                    m.insert("section".into(), json!(at.section));
                    m.insert("group".into(), json!(at.group));
                    m.insert("order".into(), json!(order));
                    if at.restart {
                        m.insert("restart".into(), json!(true));
                    }
                    if let Some(reason) = at.inert {
                        m.insert("inert".into(), json!(reason));
                    }
                }
                m.insert("default".into(), fresh.get(def.id).unwrap_or(Value::Null));
                if let DefaultValue::Setting(other) = def.default {
                    m.insert("defaultFrom".into(), json!(other));
                }
                m.insert("value".into(), store.get(def.id).unwrap_or(Value::Null));
                m.insert("isSet".into(), json!(store.stored().contains_key(def.id)));
            }
            entry
        })
        .collect();
    let reserved: Vec<Value> = Reserved::ALL.iter().map(|r| json!({"id": r.id(), "writtenBy": writers(*r)})).collect();
    let sections: Vec<Value> = SECTIONS
        .iter()
        .map(|x| match x.unbuilt {
            Some(reason) => json!({"id": x.id, "label": x.label, "built": false, "reason": reason}),
            None => json!({"id": x.id, "label": x.label, "built": true}),
        })
        .collect();
    Ok(json!({ "sections": sections, "settings": settings, "reserved": reserved }))
}

/// The commands that write a reserved id (`Reserved::owner` in words).
fn writers(r: crate::settings::Reserved) -> &'static [&'static str] {
    use crate::settings::Reserved;
    match r {
        Reserved::Filters => &[
            "fontView.addSmartFilter",
            "fontView.addListFilter",
            "fontView.addFilterFolder",
            "fontView.editFilter",
            "fontView.renameFilter",
            "fontView.removeFilter",
            "fontView.moveFilter",
            "fontView.addEncodingFilter",
        ],
        Reserved::VisibleScripts => &["fontView.setVisibleScripts"],
        Reserved::RecentDocuments => &["file.open", "file.save", "file.saveAs", "file.openRecent"],
        Reserved::ChooserPicks => &["file.newFromGlyphSets"],
        Reserved::SampleStrings => &[
            "settings.addSampleStringGroup",
            "settings.removeSampleStringGroup",
            "settings.renameSampleStringGroup",
            "settings.setSampleStrings",
            "settings.resetSampleStrings",
        ],
        Reserved::WordLists => &["settings.addWordList", "settings.setWordList", "settings.removeWordList", "settings.resetWordLists"],
        Reserved::Languages => &["settings.addLanguage", "settings.setLanguage", "settings.removeLanguage", "settings.resetLanguages"],
        Reserved::AuditProfiles => &["audit.profile.save", "audit.profile.delete", "audit.profile.setDefault"],
        Reserved::ExportProfiles => &["file.saveExportProfile", "file.removeExportProfile"],
        Reserved::TrustedDevices => &["sharing.answerDevice", "settings.resetTrustedDevices"],
        Reserved::ShownReporters => &["view.showReporter"],
        Reserved::ExportSettings => &["file.exportStatic", "file.exportVariable"],
        Reserved::Shortcuts => &["settings.setShortcut", "settings.removeShortcut", "settings.resetShortcut", "settings.importShortcuts"],
        Reserved::ScriptCommands => &["script.allowCommands"],
        Reserved::OwnTheme => &["app.appearance", "app.settings"],
    }
}

fn set(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.set", v)?;
    let id = p.str("id")?.to_string();
    // `Params::get` reads null as absent; here null means "back to the default".
    let value = v.get("value").cloned().ok_or_else(|| p.bad("`value` is required (null returns the setting to its default)"))?;
    confined(&id, &value).map_err(|e| p.bad(e))?;
    s.settings_mut().set(&id, value).map_err(|e| p.bad(e.to_string()))?;
    let value = s.settings().get(&id).map_err(|e| p.bad(e.to_string()))?;
    Ok(json!({ "id": id, "value": value }))
}

/// Why automation may not set `id` to `value`, while automation roots are in force.
fn confined(id: &str, value: &Value) -> std::result::Result<(), String> {
    if crate::file_access::current().is_none() {
        return Ok(());
    }
    // The trusted autohinter is a program the exports run; automation may not choose it.
    if id == crate::external_autohint::SETTING {
        return Err(format!("{id} names a program to run and cannot be set while automation roots are in force"));
    }
    // The app reads the indexes of this list by itself, installs the updates they offer, and reads the files they name.
    if id == crate::extension_index::SOURCES_SETTING {
        return Err(format!("{id} names files and addresses the app installs from and cannot be set while automation roots are in force"));
    }
    // Test Install writes to the user's font folder, outside the automation roots.
    if id == super::test_install::AUTOMATION_SETTING && *value == Value::Bool(true) {
        return Err(format!("{id} lets exports write to the user's font folder and cannot be turned on while automation roots are in force"));
    }
    // External Preview sends the open font to the network; a confined agent may not turn it on.
    if id == super::sharing::ENABLE_SETTING && *value == Value::Bool(true) {
        return Err(format!("{id} serves the open font to the network and cannot be turned on while automation roots are in force"));
    }
    Ok(())
}

fn export_text(s: &mut Session, v: &Value) -> Result<Value> {
    Params::new("settings.exportText", v)?;
    Ok(json!({ "text": crate::settings_text::export_text(s.settings()) }))
}

fn import_text(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.importText", v)?;
    let text = p.str("text")?;
    let next = crate::settings_text::import_text(text, s.settings()).map_err(|e| p.bad(e))?;
    let (before, after) = (s.settings().stored(), next.stored());
    let mut changed: Vec<String> = before.keys().chain(after.keys()).filter(|id| before.get(*id) != after.get(*id)).cloned().collect();
    changed.sort();
    changed.dedup();
    for id in &changed {
        let value = next.get(id).map_err(|e| p.bad(e.to_string()))?;
        confined(id, &value).map_err(|e| p.bad(e))?;
    }
    if !changed.is_empty() {
        *s.settings_mut() = next;
    }
    Ok(json!({ "changed": changed }))
}

fn reset_colors(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.resetColors", v)?;
    let ids: Vec<&str> = crate::settings::color_ids().collect();
    // Every id is a live colour setting, for which null (the default) is always accepted, so the reset cannot stop
    // halfway.
    for id in &ids {
        s.settings_mut().set(id, Value::Null).map_err(|e| p.bad(e.to_string()))?;
    }
    Ok(json!({ "reset": ids }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use serde_json::json;

    use crate::Session;

    /// Standard returns both colour sets to their defaults and leaves the other settings alone.
    #[test]
    fn standard_restores_both_colour_sets() {
        let mut s = Session::new();
        let standard = s.settings().get("appearance.color.cornerNodes.dark").unwrap();
        s.execute("settings.set", &json!({"id": "appearance.color.cornerNodes.light", "value": "#ff0000"})).unwrap();
        s.execute("settings.set", &json!({"id": "appearance.color.cornerNodes.dark", "value": "#00ff0080"})).unwrap();
        s.execute("settings.set", &json!({"id": "appearance.color.canvas.dark", "value": "#000000"})).unwrap();
        s.execute("settings.set", &json!({"id": "appearance.handleSize", "value": "large"})).unwrap();
        let out = s.execute("settings.resetColors", &json!({})).unwrap();
        assert_eq!(out["reset"].as_array().unwrap().len(), 24, "twelve items, light and dark");
        assert_eq!(s.settings().get("appearance.color.cornerNodes.dark").unwrap(), standard);
        assert_eq!(s.settings().get("appearance.color.cornerNodes.light").unwrap(), json!("#2d6cdf"));
        assert_eq!(s.settings().get("appearance.color.canvas.dark").unwrap(), json!("#1e1e1e"));
        assert_eq!(s.settings().get("appearance.handleSize").unwrap(), json!("large"), "the handle size is no color");
    }

    /// The exported text imports back with no change; an edited line changes that setting alone.
    #[test]
    fn exported_text_round_trips_and_an_edit_applies() {
        let mut s = Session::new();
        s.execute("settings.set", &json!({"id": "editing.leverRatio", "value": 7})).unwrap();
        let text = s.execute("settings.exportText", &json!({})).unwrap()["text"].as_str().unwrap().to_string();
        assert!(text.contains("# a number from 1 to 100; default 6\n\"editing.leverRatio\" = 7\n"), "{text}");
        assert!(text.contains("one of \"small\", \"regular\", \"large\"; default \"regular\""), "{text}");
        let revision = s.settings().revision();
        assert_eq!(s.execute("settings.importText", &json!({"text": text})).unwrap(), json!({"changed": []}));
        assert_eq!(s.settings().revision(), revision);
        let edited = text.replace("\"appearance.handleSize\" = \"regular\"", "\"appearance.handleSize\" = \"large\"");
        assert_eq!(s.execute("settings.importText", &json!({"text": edited})).unwrap(), json!({"changed": ["appearance.handleSize"]}));
        assert_eq!(s.settings().get("appearance.handleSize").unwrap(), json!("large"));
        assert_eq!(s.settings().get("editing.leverRatio").unwrap(), json!(7));
        // A line left out keeps its value.
        s.execute("settings.importText", &json!({"text": "[settings]\n\"editing.powerNudge\" = true\n"})).unwrap();
        assert_eq!(s.settings().get("appearance.handleSize").unwrap(), json!("large"));
        assert_eq!(s.settings().get_bool("editing.powerNudge"), Some(true));
    }

    /// One wrong line refuses the whole text, and nothing changes.
    #[test]
    fn a_hostile_settings_text_is_refused_whole() {
        let mut s = Session::new();
        let deep = format!("[settings]\n\"editing.powerNudge\" = {}{}\n", "[".repeat(200), "]".repeat(200));
        let large = format!("[settings]\n\"user.crashReportName\" = \"{}\"\n", "x".repeat(crate::settings::MAX_FILE_BYTES));
        for text in [
            "[settings]\n\"editing.powerNudge\" = true\n\"editing.leverRatio\" = 1000\n".to_string(),
            "[settings]\n\"editing.powerNudge\" = true\n\"fontView.filters\" = []\n".to_string(),
            "[settings]\n\"no.such.setting\" = 1\n".to_string(),
            "[settings]\n\"appearance.handleSize\" = \"huge\"\n".to_string(),
            "[other]\nx = 1\n".to_string(),
            "settings = 3\n".to_string(),
            "[settings\n".to_string(),
            deep,
            large,
        ] {
            let before = s.settings().clone();
            assert!(s.execute("settings.importText", &json!({"text": text})).is_err(), "{}", text.chars().take(80).collect::<String>());
            assert_eq!(s.settings(), &before);
        }
    }
}
