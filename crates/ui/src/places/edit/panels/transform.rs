//! The panel Transform (card T1): Transform, Align, Pathfinder.

use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::shell::dock::PanelId;

pub const DEF: PanelDef = PanelDef::new(
    "edit.transform",
    |w| &w.edit_transform,
    |w| &w.edit_transform_for,
    "transform",
    Stands::Dock,
    Body::Old(&[PanelId::Transformations, PanelId::FitCurve]),
);

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {}
