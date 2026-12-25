//! A picture in the background (card P15, [`Thing::Picture`](super::Thing::Picture)).

use egui::Ui;

use super::Of;
use crate::places::PlaceCx;

/// The form shows.
pub const READY: bool = true;

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let _ = of.thing;
        if let Some(canvas) = of.canvas.as_deref_mut()
            && let Some(crop) = canvas.layers.picture_form(ui, cx)
        {
            canvas.start_crop(crop, cx);
        }
    }
}
