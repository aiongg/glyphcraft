//! The tab Groups of the panel Kerning (card K2): the groups of a side, with their members.

use egui::Ui;

use super::super::Canvas;
use super::Kern;
use super::panel::Tab;
use crate::places::PlaceCx;
use crate::places::kit::panel;

/// The rows of the menu of the panel that belong to the groups, and whether Copy Groups from Font works.
pub(super) const SHAPES: &str = "shapes";
pub(super) const COPY: &str = "copy";
pub(super) const COPIES: bool = false;

/// The tab, over the whole room of `ui`.
pub(super) fn show(kern: &mut Kern, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
    // The list closes itself with its cross and after a pair was picked in it.
    kern.page.open = true;
    panel::body(ui, "kern.groups", |ui| kern.all_groups(ui, canvas, cx));
    if !kern.page.open {
        kern.tab = Tab::Pairs;
    }
    kern.page.open = false;
}

/// A row of the menu of the panel was picked; the tab is in front.
pub(super) fn menu_row(kern: &mut Kern, row: &'static str, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
    // The list has the button that makes groups from the shapes.
    let _ = (kern, row, canvas, cx);
}
