//! Several paths (card P10, [`Thing::Paths`](super::Thing::Paths)).

use craft::ui::runtime::env::Env;
use egui::Ui;

use super::hand::Hand;
use super::p08_path::{PathWords, align, distribute, pathfinder, place};
use super::{Of, arrange, stroke};
use crate::places::PlaceCx;
use crate::places::kit::Icon;
use crate::places::kit::panel::{Kind, what};

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let Some(hand) = Hand::of(of.canvas.as_deref(), cx) else { return };
        let Some(paths) = arrange::paths(&hand) else { return };
        let words = Env::of(ui).words::<PathWords>();
        what(ui, Kind::Icon(Icon::Shapes), &words.paths.text(paths.len() as u64, &cx.app.tongue.count(paths.len())), "", Vec::new());
        place(ui, &hand, cx);
        align(ui, &hand, cx);
        distribute(ui, &hand, cx);
        pathfinder(ui, &hand, cx);
        // Letters drawn as lines: the stroke of all of them.
        let lines = {
            let stroke = &cx.old_window().models.palette.stroke;
            stroke.stroked || stroke.any_open
        };
        if lines {
            stroke::show(ui, &hand, cx, &paths);
        }
    }
}
