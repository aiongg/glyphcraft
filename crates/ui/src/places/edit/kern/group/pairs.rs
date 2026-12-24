//! The part Pairs of the large view (card K9): what the group is kerned with, and the exceptions of its members.

use egui::Ui;

use super::{Act, GroupWords, Page};
use crate::places::PlaceCx;
use crate::places::kit::panel::{Section, empty};
use crate::places::properties::p28_groups::Both;

/// Draws the part over the whole room of `ui`. `page` has the group and the side; [`Act::Line`] adds a line beside a glyph.
pub(super) fn show(page: &mut Page, ui: &mut Ui, all: &Both, cx: &mut PlaceCx<'_>, words: &GroupWords) -> Option<Act> {
    let _ = (page, all, cx);
    Section::bare(ui, "kern.groups.pairs", |ui| empty(ui, words.pairs.as_str()));
    None
}
