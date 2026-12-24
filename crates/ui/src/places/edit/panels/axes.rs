//! The strip Axes under the canvas (cards A1 to A3). It is no panel of craft's dock, which has no bottom edge: the frame
//! draws it (`places::frame::weights_row`), and [`super::super::frame::Dock::weights`] says whether it shows.

use super::super::frame::panels::{Body, PanelDef, Stands};

pub const DEF: PanelDef = PanelDef::new("edit.weights", |w| &w.edit_weights, |w| &w.edit_weights_for, "axis", Stands::Under, Body::Old(&[]));

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {}
