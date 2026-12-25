//! The extension commands of the window: the External Changes dialog
//! (`dialog.externalChanges`, [`super::external_changes`]). The window's copy of the reporter switches, which the
//! engine's `view.showReporter` keeps, and the Extension Manager's state are kept here; its commands are
//! [`super::extension_manager`] and its window `dialogs::extension_manager`. Module and macro menu rows are built in
//! `app::menus_dynamic`; dropped module files are installed by `app::dropped`.

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::Session;
use glyphcraft_engine::extensions::shown_reporters;
use glyphcraft_engine::plugins::reporter::Drawing;

use super::commands::{Module, UiCommand};
use super::external_changes::{self, ExternalChanges};
use crate::app::GlyphCraftApp;

pub const MODULE: Module = Module { commands: COMMANDS, run };

const COMMANDS: &[UiCommand] = &[external_changes::COMMAND];

/// The extension windows' view state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExtensionsView {
    /// The reporter modules Edit View draws, by module id, in the order they were switched on.
    pub reporters: Vec<String>,
    /// The External Changes dialog.
    pub external: ExternalChanges,
    /// The Extension Manager.
    pub manager: super::extension_manager::ManagerView,
    /// The Extension Manager's downloads and the fetch that runs them.
    pub downloads: super::extension_downloads::Downloads,
    /// Why reporter runs failed, each with the cached drawing that stands for the run (`canvas::reporters`).
    pub reporter_errors: Vec<(Arc<Drawing>, String)>,
}

fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    match command.id.as_str() {
        "dialog.externalChanges" => external_changes::run(app, &command.params),
        other => Err(format!("no extension command `{other}`")),
    }
}

/// Takes the reporter switches the settings keep, which `view.showReporter` writes.
pub fn refresh(app: &mut GlyphCraftApp) {
    let stored = stored_reporters(&app.session);
    if app.view.extensions.reporters != stored {
        app.view.extensions.reporters = stored;
    }
}

/// The reporter switches the user's settings keep ([`shown_reporters`]).
pub fn stored_reporters(session: &Session) -> Vec<String> {
    shown_reporters(session.settings())
}
