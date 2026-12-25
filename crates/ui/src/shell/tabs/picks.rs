//! What is picked in the panels and windows beside the tabs, parked with the tab set of its font.
//!
//! These picks go by names, layer ids and numbers, which another font may have too: a copy of a font, or another version
//! of it, has all of them.

use std::collections::{BTreeMap, BTreeSet};
use std::mem::swap;
use std::sync::Arc;

use crate::app::ViewState;
use crate::app::models::kerning_window::AllRows;
use crate::canvas::hinting::SelectedInstructions;

/// The picks of one font. A new one goes here and into [`Picks::swap`].
#[derive(Default)]
pub(super) struct Picks {
    unchecked_masters: (String, BTreeSet<String>),
    instructions: SelectedInstructions,
    fit_curve_range: Option<[f64; 2]>,
    /// The Kerning window: the rows, all of a list, and the row the steps go from.
    pairs: Arc<Vec<String>>,
    all_pairs: Option<AllRows>,
    pair: Option<String>,
    /// The preview of the pairs: the row, and the values it opened with.
    previewed: Option<(String, String)>,
    opened_with: Option<(String, BTreeMap<String, f64>)>,
    group: Option<String>,
    /// The masters of picked layers.
    homes: BTreeMap<String, String>,
    shape_order: Option<String>,
    bitmap_glyph: Option<String>,
    bitmap_strike: Option<(u16, u8)>,
    /// The column of the Space Center.
    spaced: Option<usize>,
}

impl Picks {
    /// Gives these picks to the window and keeps those it had.
    pub(super) fn swap(&mut self, view: &mut ViewState) {
        swap(&mut self.unchecked_masters, &mut view.unchecked_masters);
        swap(&mut self.instructions, &mut view.hinting.instructor.selected);
        swap(&mut self.fit_curve_range, &mut view.palette.fit_curve_range);
        swap(&mut self.pairs, &mut view.kerning.selected);
        swap(&mut self.all_pairs, &mut view.kerning.all);
        swap(&mut self.pair, &mut view.kerning.current);
        swap(&mut self.previewed, &mut view.kerning_tools.preview.selected);
        swap(&mut self.opened_with, &mut view.kerning_tools.preview.opened_with);
        swap(&mut self.group, &mut view.kerning_tools.groups.group);
        swap(&mut self.homes, &mut view.layers.homes);
        swap(&mut self.shape_order, &mut view.shape_order.glyph);
        swap(&mut self.bitmap_glyph, &mut view.bitmap_editor.glyph);
        swap(&mut self.bitmap_strike, &mut view.bitmap_editor.strike);
        swap(&mut self.spaced, &mut view.space_center.selected);
    }
}
