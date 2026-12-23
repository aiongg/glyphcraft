//! The menu buttons of Font Info with the commands that act on the whole font: Clean Up beside the General heading of
//! the Font tab and under the Masters list, More under the Exports list. An item opens a dialog that says what it
//! changes ([`crate::dialogs::font_info_tools`]).
//!
//! Add Release Fields adds the empty General fields a font should fill in before release ([`RELEASE_FIELDS`]) that the
//! font does not have, as one undo step.

use craft::behavior::IconId;
use craft::ui::buttons::IconButton;
use craft::ui::contract::{Entry, Props as _, Show as _, Trigger};
use craft::ui::menu::Menu;
use craft::ui::runtime::env::{Env, Label};
use egui::Ui;
use glyphcraft_engine::fontinfo::{Scope, fields};
use serde_json::{Value, json};

use super::masters_tab::open_dialog;
use crate::app::Msg;
use crate::app::models::font_info::RowModel;
use crate::dialogs::font_info_tools as tools;

craft::ui::words! {
    /// The words of the menus.
    pub struct ToolsWords {
        clean_up: "glyphcraftFontInfoMenu.cleanUp" = "Clean up and complete the font info";
        clean_masters: "glyphcraftFontInfoMenu.cleanMasters" = "Clean up the metrics of all masters";
        more: "glyphcraftFontInfoMenu.more" = "Clean up exports, export profiles";
        release_fields: "glyphcraftFontInfoMenu.releaseFields" = "Add Release Fields";
        has_all: "glyphcraftFontInfoMenu.hasAll" = "The font has all of them: copyright, designer, manufacturer, license, vendor ID and their addresses";
        sync_version: "glyphcraftFontInfoMenu.syncVersion" = "Sync Version String…";
        clean_names: "glyphcraftFontInfoMenu.cleanNames" = "Clean Up Names…";
        clean_names_keep: "glyphcraftFontInfoMenu.cleanNamesKeep" = "Clean Up Names, Keep Line Breaks…";
        clear_generated: "glyphcraftFontInfoMenu.clearGenerated" = "Clear Generated Font Info…";
        sync_vertical: "glyphcraftFontInfoMenu.syncVertical" = "Sync Vertical Metrics…";
        sync_family: "glyphcraftFontInfoMenu.syncFamily" = "Sync Family Values…";
        sort_zones: "glyphcraftFontInfoMenu.sortZones" = "Sort Alignment Zones…";
        sync_linking: "glyphcraftFontInfoMenu.syncLinking" = "Sync Style Linking…";
        clean_exports: "glyphcraftFontInfoMenu.cleanExports" = "Clean Up Exports…";
        profiles: "glyphcraftFontInfoMenu.profiles" = "Export Profiles…";
        remove_profile: "glyphcraftFontInfoMenu.removeProfile" = "Remove Export Profile…";
        no_profile: "glyphcraftFontInfoMenu.noProfile" = "You have made no export profile";
        remove_installs: "glyphcraftFontInfoMenu.removeInstalls" = "Remove Test Installs…";
    }
}

/// The General fields a font should fill in before release, in the order they are added.
pub const RELEASE_FIELDS: [&str; 8] =
    ["copyrights", "designers", "designerURL", "manufacturers", "manufacturerURL", "licenses", "licenseURL", "vendorID"];

/// The menu item that is no dialog.
const ADD_RELEASE_FIELDS: &str = "releaseFields";
const EXPORT_PROFILES: &str = "dialog.exportProfiles";

/// A menu item, disabled while there is a reason `why_not`.
fn item(id: &'static str, label: &Label, why_not: Option<&Label>) -> Entry<&'static str> {
    let entry = Entry::new(id, label.clone());
    match why_not {
        Some(reason) => entry.disabled_reason(reason.clone()),
        None => entry,
    }
}

/// The menu button named `label`; the item picked.
fn menu(ui: &mut Ui, salt: &'static str, label: &Label, items: &[Entry<&'static str>]) -> Option<&'static str> {
    let button = IconButton::new(IconId::new("more")).label(label.clone()).tooltip(label.clone()).id_salt((salt, "button")).show(ui);
    Menu::new(label.clone()).id_salt((salt, "menu")).opened_by(&button.response, Trigger::Click).pick(ui, items).picked
}

/// The Clean Up menu of the Font tab, whose added fields are `present`.
pub fn font(ui: &mut Ui, present: &[RowModel], sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<ToolsWords>();
    let missing = missing_fields(present);
    let items = [
        item(ADD_RELEASE_FIELDS, &words.release_fields, missing.is_empty().then_some(&words.has_all)),
        Entry::separator(),
        item(tools::SYNC_VERSION, &words.sync_version, None),
        item(tools::CLEAN_NAMES, &words.clean_names, None),
        item(tools::CLEAN_NAMES_KEEP_LINES, &words.clean_names_keep, None),
        item(tools::CLEAR_GENERATED, &words.clear_generated, None),
    ];
    match menu(ui, "fontInfoFontTools", &words.clean_up, &items) {
        Some(ADD_RELEASE_FIELDS) => {
            let step = |key: &&str| json!({ "command": "font.info.addField", "params": { "scope": "font", "key": key } });
            let steps: Vec<Value> = missing.iter().map(step).collect();
            sent.push(Msg::run("command.batch", json!({ "label": words.release_fields.as_str(), "steps": steps })));
        }
        Some(dialog) => sent.push(open_dialog(dialog, json!({}))),
        None => {}
    }
}

/// The Clean Up menu of the Masters tab.
pub fn masters(ui: &mut Ui, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<ToolsWords>();
    let items = [
        item(tools::SYNC_VERTICAL_METRICS, &words.sync_vertical, None),
        item(tools::SYNC_FAMILY_VALUES, &words.sync_family, None),
        item(tools::SORT_ZONES, &words.sort_zones, None),
    ];
    if let Some(dialog) = menu(ui, "fontInfoMastersTools", &words.clean_masters, &items) {
        sent.push(open_dialog(dialog, json!({})));
    }
}

/// The More menu of the Exports tab; `own_profiles`: the person has made an export profile.
pub fn exports(ui: &mut Ui, own_profiles: bool, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<ToolsWords>();
    let items = [
        item(tools::SYNC_STYLE_LINKING, &words.sync_linking, None),
        item(tools::CLEAN_EXPORTS, &words.clean_exports, None),
        Entry::separator(),
        item(EXPORT_PROFILES, &words.profiles, None),
        item(tools::REMOVE_PROFILE, &words.remove_profile, (!own_profiles).then_some(&words.no_profile)),
        Entry::separator(),
        item(tools::REMOVE_TEST_INSTALLS, &words.remove_installs, None),
    ];
    if let Some(dialog) = menu(ui, "fontInfoExportsTools", &words.more, &items) {
        sent.push(open_dialog(dialog, json!({})));
    }
}

/// The release fields `present` lacks. A field stored under its older singular key counts as present.
fn missing_fields(present: &[RowModel]) -> Vec<&'static str> {
    let held: Vec<&str> = present.iter().filter_map(|r| fields::field(Scope::Font, &r.key)).map(|f| f.key).collect();
    RELEASE_FIELDS.into_iter().filter(|key| !held.contains(key)).collect()
}
