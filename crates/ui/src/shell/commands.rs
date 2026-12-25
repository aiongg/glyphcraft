//! Shell commands: view and window state only, never the engine.
//!
//! Each module lists its own commands and the handler that runs them, and adds one line to [`MODULES`]. The catalog
//! puts them in menus and the keymap beside the engine commands; a fired shell command reaches its handler through
//! `Msg::Shell` in `drain`.

use std::collections::HashSet;
use std::sync::LazyLock;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::cmd::FileParam;
use glyphcraft_engine::file_access;
use serde_json::Value;

use crate::app::GlyphCraftApp;
use crate::app::catalog::{self, Kind};
use crate::places::edit::layers::Peek;

/// One shell command, described as an engine command is.
pub struct UiCommand {
    pub id: &'static str,
    pub label: &'static str,
    /// Menu placement; empty: not in a menu.
    pub menu: &'static [&'static str],
    /// Default shortcut in the engine's notation (`Cmd+Alt+P`).
    pub shortcut: Option<&'static str>,
    /// Parameters, readable by people and agents.
    pub params: &'static str,
}

/// Runs one of a module's commands. An error goes to the status line.
pub type Handler = fn(&mut GlyphCraftApp, &CommandRef) -> Result<(), String>;

/// A module's commands and their handler.
pub struct Module {
    pub commands: &'static [UiCommand],
    pub run: Handler,
}

/// Every shell module.
pub const MODULES: &[Module] = &[
    super::window::MODULE,
    crate::places::commands::MODULE,
    crate::places::doors::MODULE,
    crate::places::make::MODULE,
    crate::places::edit::ligature::MODULE,
    super::view::MODULE,
    super::font_view::MODULE,
    super::font_info::MODULE,
    super::font_info_tabs::MODULE,
    super::reference_font::MODULE,
    super::kerning_review::MODULE,
    super::glyph_info::MODULE,
    crate::dialogs::tt::SHELL,
    super::selection::MODULE,
    super::masters::MODULE,
    super::every_master::MODULE,
    super::command_surfaces::MODULE,
    super::macro_editor::MODULE,
    crate::dialogs::export::MODULE,
    super::kerning_window::MODULE,
    super::kerning_tools::MODULE,
    super::sidebar::MODULE,
    super::palette::MODULE,
    super::palette_modules::MODULE,
    crate::canvas::text::commands::MODULE,
    super::space_center::MODULE,
    super::context_menu::MODULE,
    crate::app::close::MODULE,
    crate::app::open::MODULE,
    crate::app::file_questions::MODULE,
    crate::app::open_report::MODULE,
    crate::app::export_results::MODULE,
    super::start::MODULE,
    super::images::MODULE,
    super::settings::MODULE,
    crate::dialogs::settings_shortcuts::MODULE,
    super::table_viewer::MODULE,
    super::compare_fonts::MODULE,
    super::compare_family::MODULE,
    super::compare_in_list::MODULE,
    super::overlays::MODULE,
    super::text_preview::MODULE,
    crate::canvas::tools::options::MODULE,
    crate::canvas::hinting::commands::MODULE,
    crate::canvas::hoi::MODULE,
    crate::canvas::anchor_editor::MODULE,
    crate::dialogs::actions::SHELL,
    crate::dialogs::color_palettes::MODULE,
    super::font_audit::MODULE,
    super::components::MODULE,
    crate::dialogs::glyph_picker::SHELL,
    super::font_info_masters::MODULE,
    super::show_all_masters::MODULE,
    crate::canvas::text::features::MODULE,
    crate::dialogs::sample_strings::MODULE,
    crate::dialogs::find_glyphs::MODULE,
    super::extensions::MODULE,
    super::extension_manager::MODULE,
    super::project::MODULE,
    super::preview::MODULE,
    super::axis_sweep::MODULE,
    crate::dialogs::overlay_fonts::MODULE,
    super::shape_order::MODULE,
    super::bitmap_editor::MODULE,
    crate::dialogs::axis_mappings::MODULE,
    crate::dialogs::cross_axis::MODULE,
    crate::dialogs::print::MODULE,
    crate::dialogs::import_outlines::MODULE,
    super::encoding::MODULE,
    super::getters::MODULE,
];

/// The paths that the window's own commands keep for later or read themselves. A request that gives one is refused at once
/// when it lies outside the automation roots. A command that only hands its path on needs no line: the engine command that
/// takes it is checked.
const FILES: &[(&str, &[FileParam])] = &[
    ("audit.panel.setView", &[FileParam::write("exportPath")]),
    ("dialog.importOutlines", &[FileParam::read("files")]),
    ("file.showInFinder", &[FileParam::read("path")]),
    (
        "places.go",
        &[
            FileParam::write("folder"),
            FileParam::read("path"),
            FileParam::read("importTexts"),
            FileParam::write("savePicture"),
            FileParam::read("backgroundFont"),
        ],
    ),
    ("tableViewer.openFont", &[FileParam::read("path")]),
    ("tableViewer.compareWithFile", &[FileParam::read("path")]),
    ("tableViewer.show", &[FileParam::read("font"), FileParam::read("compareWith")]),
    ("textPreview.showExportedFonts", &[FileParam::read("folder")]),
    ("view.setReferenceFont", &[FileParam::read("path")]),
];

/// `command` with its paths checked against the automation roots and made absolute; `None` when there is nothing to check.
fn checked(app: &GlyphCraftApp, command: &CommandRef) -> Result<Option<CommandRef>, String> {
    let Some(roots) = file_access::current() else { return Ok(None) };
    let Some((id, files)) = FILES.iter().find(|(id, _)| *id == command.id) else { return Ok(None) };
    let params = file_access::command::check_files(&app.session, id, files, &command.params, &roots)?;
    Ok(Some(CommandRef::with_params(*id, params)))
}

/// The module and description of the shell command `id`.
pub fn find(id: &str) -> Option<(&'static Module, &'static UiCommand)> {
    MODULES.iter().find_map(|module| module.commands.iter().find(|c| c.id == id).map(|c| (module, c)))
}

/// Whether the window runs the command `id` with `params` itself, or takes part in it: its own commands, the engine's that it
/// runs on state of its own ([`own`]) or answers with it ([`super::getters::completed`]), those on the tab that shows (their
/// parameters name none), and whatever names a tab of the window. The engine refuses a batch, macro or script with such a
/// step (`Session::set_host_steps`): it would run the step on what it keeps for hosts without this window, and the window
/// would not follow.
pub fn runs_itself(id: &str, params: &Value) -> bool {
    static SHELL: LazyLock<HashSet<&'static str>> =
        LazyLock::new(|| MODULES.iter().flat_map(|module| module.commands).map(|command| command.id).collect());
    if glyphcraft_engine::text_session::names_window_tab(params) {
        return true;
    }
    if glyphcraft_engine::find_command(id).is_some_and(|command| command.showing_tab.is_some()) {
        return crate::canvas::text::commands::on_showing_tab(id, params);
    }
    // The engine runs these though they stand among the window's; the window reads what they changed.
    let engines = || glyphcraft_engine::view_state::switch_key(id).is_some() || super::settings::ENGINE_SAMPLE_STRINGS.contains(&id);
    id == crate::dialogs::form::OPEN
        || super::getters::completed(id).is_some()
        || own(id).is_some()
        || id.starts_with(catalog::TOOL_PREFIX) && catalog::kind(id) != Kind::Engine
        || SHELL.contains(id) && !engines()
}

/// The handler of an engine command the window runs on state of its own: its Edit View tabs, with the master, the layers
/// and the side each shows, its previews' settings, the TrueType Instructor's view state, the interpolation axis and the palette sections' settings. The engine keeps those for hosts without this window
/// (`glyphcraft_engine::edit_tabs`), whose strip stays empty here.
pub fn own(id: &str) -> Option<Handler> {
    Some(match id {
        "view.newTab"
        | "view.showTab"
        | "view.showNextTab"
        | "view.showPreviousTab"
        | "view.closeTab"
        | "view.closeOtherTabs"
        | "view.reopenLastClosedTab" => super::tabs::run,
        "fontView.show" | "view.editSelectedGlyphs" => super::font_view::run,
        "view.selectMaster" | "layers.select" => super::masters::run,
        "path.editBackground" => super::view::run,
        "url.show" => super::url::run,
        "preview.setInstance"
        | "preview.showAllInstances"
        | "preview.invert"
        | "preview.flip"
        | "preview.setBlur"
        | "preview.alwaysCenterActiveGlyph"
        | "preview.setOffset" => super::preview::run,
        "hint.tt.toggleDirection"
        | "hint.tt.increasePixelSize"
        | "hint.tt.decreasePixelSize"
        | "hint.tt.showPointIndexes"
        | "hint.tt.selectInstructions"
        | "hint.tt.showPixelPreview"
        | "hint.tt.setPixelSize"
        | "hint.tt.setRenderingIntent" => crate::canvas::hinting::commands::run,
        "hoi.selectAxis" => crate::canvas::hoi::run,
        "infoBox.setReferencePoint"
        | "infoBox.setSizeLock"
        | "transform.setOrigin"
        | "transform.setScaleLock"
        | "transform.setSettings"
        | "fitCurve.setRange" => super::palette::run,
        "transform.getSettings" => super::getters::run,
        _ => return None,
    })
}

/// Runs the shell command `command`.
pub fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    // The engine's, on the live tab.
    if crate::canvas::text::commands::on_live_tab(&command.id).is_some() {
        return app.apply_msg(crate::app::Msg::Run(command.clone()));
    }
    let checked = checked(app, command)?;
    let command = checked.as_ref().unwrap_or(command);
    if command.id == crate::dialogs::form::OPEN {
        return crate::dialogs::form::open_command(app, &command.params).map(drop);
    }
    if super::switches::is_engines(&command.id) {
        return app.apply_msg(crate::app::Msg::Run(command.clone()));
    }
    if let Some(run) = own(&command.id) {
        return run(app, command);
    }
    let (module, _) = find(&command.id).ok_or_else(|| format!("no shell command `{}`", command.id))?;
    crate::dialogs::fonts::around(app, &command.id, |app| (module.run)(app, command))
}

/// Whether `id` has a key in [`SCOPED_KEYS`]: the window binds it nowhere else.
pub fn is_scoped(id: &str) -> bool {
    SCOPED_KEYS.iter().any(|(scoped, _)| *scoped == id)
}

/// Keys the window takes for a command in one place only. A shell command's own `shortcut` is bound everywhere, so these stay out of it; the inventory
/// check reads them through [`shown_shortcut`].
///
/// - Escape: text mode and edit mode in the edit view (`canvas::text::input`).
/// - Comma, period and X: the TrueType Instructor's keys, run through the tool (`glyphcraft_tools::tt_instructor`).
/// - Up and Down: the Kerning window's list moves its lead row, and the panel selects that row and shows its pair,
///   as the commands do.
/// - B, W and U: what stands behind the glyph, while a drawing tool of Edit is in the hand (`places::edit::layers`).
pub const SCOPED_KEYS: &[(&str, &str)] = &[
    ("editView.toggleTextMode", "Escape"),
    ("hint.tt.decreasePixelSize", ","),
    ("hint.tt.increasePixelSize", "."),
    ("hint.tt.toggleDirection", "X"),
    ("kerning.selectNextPair", "Down"),
    ("kerning.selectPreviousPair", "Up"),
    (Peek::Similar.command(), Peek::Similar.letter()),
    (Peek::Styles.command(), Peek::Styles.letter()),
    (Peek::Saved.command(), Peek::Saved.letter()),
];

/// The shortcut people know `command` by: its own, else its key from [`SCOPED_KEYS`].
pub fn shown_shortcut(command: &UiCommand) -> Option<&'static str> {
    command.shortcut.or_else(|| SCOPED_KEYS.iter().find(|(id, _)| *id == command.id).map(|(_, key)| *key))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{SCOPED_KEYS, find, own, runs_itself};

    #[test]
    fn scoped_keys_name_commands_the_window_does_not_bind_everywhere() {
        for (id, key) in SCOPED_KEYS {
            match find(id) {
                Some((_, command)) => assert_eq!(command.shortcut, None, "{id}: a shell command with no shortcut of its own"),
                // The engine's own command has the same key; `catalog` and `control::pointer` leave it unbound.
                None => assert_eq!(glyphcraft_engine::find_command(id).and_then(|c| c.shortcut), Some(*key), "{id}"),
            }
        }
    }

    #[test]
    fn the_window_runs_its_tab_commands_itself_and_they_are_the_engines() {
        for id in ["view.newTab", "view.selectMaster", "path.editBackground", "url.show", "preview.invert"] {
            assert!(own(id).is_some() && find(id).is_none(), "{id}");
            assert!(glyphcraft_engine::find_command(id).is_some(), "{id}");
        }
    }

    #[test]
    fn a_step_is_the_windows_when_the_window_runs_it_by_itself() {
        for id in [
            "view.selectMaster",
            "layers.select",
            "view.newTab",
            "path.editBackground",
            "preview.invert",
            "view.setZoom",
            "tool.draw",
            "dialog.open",
            "tabs.list",
            "view.getDisplayOptions",
            "editView.pasteText",
            "preview.render",
        ] {
            assert!(runs_itself(id, &json!({})), "{id}");
        }
        for id in ["glyph.newGlyph", "command.batch", "script.run", "view.showNodes", "settings.setSampleStrings", "no.such"] {
            assert!(!runs_itself(id, &json!({})), "{id}");
        }
        for (params, windows) in [
            (json!(null), true),
            (json!({"tab": null}), true),
            (json!({"tab": "1"}), false),
            (json!({"tab": 1}), false),
            (json!({"tab": "window:1"}), true),
        ] {
            assert_eq!(runs_itself("editView.setText", &params), windows, "{params}");
        }
        for (params, windows) in [
            (json!({"text": "A"}), true),
            (json!({"master": 0}), true),
            (json!({"text": "A", "master": 0}), false),
            (json!({"glyphs": ["A"], "instance": 0}), false),
        ] {
            assert_eq!(runs_itself("preview.render", &params), windows, "{params}");
        }
    }
}
