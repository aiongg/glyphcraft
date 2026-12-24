//! The panel Tables (card B5): the tables of a font file.

use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::shell::dock::PanelId;

pub const DEF: PanelDef = PanelDef::new(
    "edit.tables",
    |w| &w.edit_tables,
    |w| &w.edit_tables_for,
    "view-table",
    Stands::Window(Some("tableViewer.show")),
    Body::Old(&[PanelId::TableViewer]),
);

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {}
