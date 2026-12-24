//! The part Overlay of the large view (card K8): every member of the group over each other, at the side it shares.

use egui::Ui;

use super::{Act, GroupWords, Page};
use crate::places::PlaceCx;
use crate::places::kit::panel::{Section, empty};
use crate::places::properties::p28_groups::Both;

/// Draws the part over the whole room of `ui`. `page` has the group, the side and the selected glyphs.
pub(super) fn show(page: &mut Page, ui: &mut Ui, all: &Both, cx: &mut PlaceCx<'_>, words: &GroupWords) -> Option<Act> {
    let _ = (page, all, cx);
    Section::bare(ui, "kern.groups.overlay", |ui| empty(ui, words.overlay.as_str()));
    None
}
