//! The panel Compare (card B2): two fonts or versions.

use super::super::frame::panels::{Body, PanelDef, Stands};

pub const DEF: PanelDef =
    PanelDef::new("edit.compare", |w| &w.edit_compare, |w| &w.edit_compare_for, "compare", Stands::Window(None), Body::Opens("compare"));

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {}
