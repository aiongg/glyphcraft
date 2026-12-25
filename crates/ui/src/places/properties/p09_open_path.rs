//! An open path, with its stroke (card P9, [`Thing::OpenPath`](super::Thing::OpenPath)).

use craft::ui::runtime::env::Env;
use egui::Ui;

use super::hand::Hand;
use super::p05_smooth::curvature;
use super::p08_path::{PathWords, closed, place, the_path};
use super::{Of, stroke};
use crate::places::PlaceCx;
use crate::places::kit::Icon;
use crate::places::kit::panel::{Kind, Section, what};

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let Some(hand) = Hand::of(of.canvas.as_deref(), cx) else { return };
        let Some((shape, path)) = the_path(&hand) else { return };
        let words = Env::of(ui).words::<PathWords>();
        what(ui, Kind::Icon(Icon::OpenPath), words.open_path.as_str(), &words.count(path, &cx.app.tongue), Vec::new());
        place(ui, &hand, cx);
        stroke::show(ui, &hand, cx, &[shape]);
        Section::new("path.path", words.path.as_str()).show(ui, cx, |ui, cx| closed(ui, &hand, cx, (shape, path)));
        curvature(ui, &hand, cx);
    }
}
