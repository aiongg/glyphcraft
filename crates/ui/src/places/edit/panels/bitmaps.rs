//! The panel Bitmaps (card B4): the pixel sizes of a glyph.

use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::shell::dock::PanelId;

pub const DEF: PanelDef = PanelDef::new(
    "edit.bitmaps",
    |w| &w.edit_bitmaps,
    |w| &w.edit_bitmaps_for,
    "tool-pixel",
    Stands::Window(Some("window.bitmapEditor")),
    Body::Old(&[PanelId::BitmapEditor]),
);

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {}
