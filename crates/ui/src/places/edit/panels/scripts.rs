//! The panel Scripts (card B3): scripts and their log.

use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::shell::dock::PanelId;

pub const DEF: PanelDef = PanelDef::new(
    "edit.scripts",
    |w| &w.edit_scripts,
    |w| &w.edit_scripts_for,
    "script",
    Stands::Window(Some("window.macroPanel")),
    Body::Old(&[PanelId::CommandConsole]),
);

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {}
