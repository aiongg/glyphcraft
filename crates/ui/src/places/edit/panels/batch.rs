//! The panel Batch Edit (card B1): the same steps for many glyphs.

use super::super::frame::panels::{Body, PanelDef, Stands};

pub const DEF: PanelDef = PanelDef::new("edit.batch", |w| &w.edit_batch, |w| &w.edit_batch_for, "batch", Stands::Dock, Body::Opens("change"));

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {}
