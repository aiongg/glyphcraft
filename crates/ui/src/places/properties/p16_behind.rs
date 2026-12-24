//! A glyph or a style in the background (card P16, [`Thing::Behind`](super::Thing::Behind)).

use egui::Ui;

use super::{Of, Thing};
use crate::places::PlaceCx;

/// The form shows.
pub const READY: bool = true;

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        if let (Thing::Behind(key), Some(canvas)) = (of.thing, of.canvas.as_deref_mut()) {
            canvas.layers.behind_form(ui, key, cx);
        }
    }
}
