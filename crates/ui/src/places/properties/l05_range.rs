//! A range or intermediate drawing (card L5 of Layers, [`Thing::Range`](super::Thing::Range)).

use egui::Ui;

use super::Of;
use crate::places::PlaceCx;

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = false;

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {}

impl Form {
    pub fn show(&mut self, _: &mut Ui, _: &mut Of<'_>, _: &mut PlaceCx<'_>) {}
}
