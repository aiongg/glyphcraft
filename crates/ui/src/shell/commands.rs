//! Shell commands: view and window state only, never the engine.
//!
//! Each module lists its own commands and the handler that runs them, and adds one line to [`MODULES`]. The catalog
//! puts them in menus and the keymap beside the engine commands; a fired shell command reaches its handler through
//! `Msg::Shell` in `drain`.

use std::collections::HashSet;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::cmd::FileParam;
use glyphcraft_engine::file_access;
use serde_json::Value;

use crate::app::GlyphCraftApp;
use crate::app::catalog::{self, Kind};
use crate::app::targets::BATCH;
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
    ("dialog.importOutlines", &[FileParam::read("files")]),
    ("file.showInFinder", &[FileParam::read("path")]),
    ("places.go", &[FileParam::write("folder"), FileParam::read("path")]),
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

/// Refuses to run `steps` as one batch while one of them is a command of the window: its own, or one of the engine's that it runs
/// itself ([`own`]). The engine would run that on what it keeps for hosts without this window, and the window would not follow.
/// Batches among the steps count too, at any depth. The engine tells what else is wrong with a step.
pub(crate) fn only_engine_steps<'a>(steps: impl IntoIterator<Item = (&'a str, &'a Value)>) -> Result<(), String> {
    let mut known = HashSet::new();
    for (at, step) in steps.into_iter().enumerate() {
        let mut open = vec![step];
        while let Some((id, params)) = open.pop() {
            if id == BATCH {
                open.extend(steps_of(params));
            } else if known.insert(id) && catalog::kind(id) != Kind::Engine {
                return Err(format!("step {at} runs `{id}`, a window command: send it by itself, since a batch runs engine commands only"));
            }
        }
    }
    Ok(())
}

/// [`only_engine_steps`] for the command `id`, when it is a batch.
pub(crate) fn no_window_steps(id: &str, params: &Value) -> Result<(), String> {
    if id == BATCH { only_engine_steps(steps_of(params)).map_err(|why| format!("{BATCH}: {why}")) } else { Ok(()) }
}

/// The steps of a batch with the parameters `params`. One without a command has the id "".
fn steps_of(params: &Value) -> impl Iterator<Item = (&str, &Value)> {
    let steps = params.get("steps").and_then(Value::as_array).into_iter().flatten();
    steps.map(|step| (step.get("command").and_then(Value::as_str).unwrap_or_default(), step.get("params").unwrap_or(&Value::Null)))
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
    // The text commands the edit view ran as shell commands are the engine's now; they run on the live tab's text.
    if crate::canvas::text::commands::ENGINE_TEXT.contains(&command.id.as_str()) {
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
    (module.run)(app, command)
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

    use super::{SCOPED_KEYS, find, no_window_steps, own};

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
    fn a_batch_with_a_step_of_the_window_is_refused_wherever_it_stands() {
        let refusal = |steps: serde_json::Value| no_window_steps("command.batch", &json!({ "steps": steps })).err();
        let engine = json!({"command": "glyph.newGlyph", "params": {"name": "a.alt"}});
        for id in ["view.selectMaster", "layers.select", "view.newTab", "path.editBackground", "preview.invert", "view.setZoom", "tool.draw"] {
            let step = json!({ "command": id });
            let inner = json!({"command": "command.batch", "params": {"steps": [engine, {"command": "command.batch", "params": {"steps": [step]}}]}});
            for (steps, at) in [(json!([step]), 0), (json!([engine, step, engine]), 1), (json!([{}, 7, null, step]), 3), (json!([engine, inner]), 1)]
            {
                let why = refusal(steps).unwrap_or_default();
                assert!(why.contains(&format!("step {at} runs `{id}`")) && why.contains("by itself"), "{id}: {why}");
            }
            assert_eq!(no_window_steps(id, &json!({ "steps": [step] })), Ok(()), "{id} by itself");
        }
        // The engine says what is wrong with these.
        let inner = json!({"command": "command.batch"});
        for steps in
            [json!([]), json!([engine, engine]), json!(null), json!("view.newTab"), json!([{"command": 7}, {"params": {}}, "view.newTab", inner])]
        {
            assert_eq!(refusal(steps.clone()), None, "{steps}");
        }
        assert_eq!(no_window_steps("command.batch", &json!(null)), Ok(()));
    }
}
