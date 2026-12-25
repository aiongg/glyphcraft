//! What is picked in the panels and windows beside the tabs, parked with the tab set of its font.
//!
//! These picks go by names, layer ids and numbers, which another font may have too: a copy of a font, or another version
//! of it, has all of them.

use std::collections::{BTreeMap, BTreeSet};
use std::mem::swap;
use std::sync::Arc;

use glyphcraft_engine::font_changes::FontChange;
use glyphcraft_engine::hinting::tt_instruction_ids;
use glyphcraft_engine::model::{Font, ShapeId};

use crate::app::ViewState;
use crate::app::carry::Names;
use crate::app::models::kerning_window::AllRows;
use crate::canvas::hinting::SelectedInstructions;
use crate::shell::kerning_window::{row_id, split_id};

/// The picks of one font. A new one goes here and into [`Picks::swap`], and one that names a glyph or a group or is the number of a
/// row into [`Picks::carry`].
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
    /// The column of the Space Center, which `upkeep` carries: it is one of the text that shows.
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

    /// Brings the picks in line with a change of their font. `right`: the group is one of the glyphs that come second in a pair.
    pub(super) fn carry(&mut self, change: &FontChange, names: &Names<'_>, right: bool) {
        self.carry_instructions(change, names);
        names.glyph(&mut self.unchecked_masters.0);
        names.one(&mut self.shape_order);
        names.one(&mut self.bitmap_glyph);
        if let Some(new) = self.group.as_deref().and_then(|group| names.new_group(right, group)) {
            self.group = Some(new.to_string());
        }
        if self.pairs.iter().any(|pair| names.new_pair(pair).is_some()) {
            Arc::make_mut(&mut self.pairs).iter_mut().for_each(|pair| names.pair(pair));
        }
        self.pair.iter_mut().for_each(|pair| names.pair(pair));
        if let Some((_, values)) = &mut self.opened_with
            && values.keys().any(|pair| names.new_pair(pair).is_some())
        {
            // All at once: two glyphs can have exchanged their names.
            *values = std::mem::take(values).into_iter().map(|(pair, value)| (names.new_pair(&pair).unwrap_or(pair), value)).collect();
        }
        if let Some((left, right)) = &mut self.previewed {
            let mut pair = row_id(left, right);
            names.pair(&mut pair);
            let (new_left, new_right) = split_id(&pair);
            (*left, *right) = (new_left.to_string(), new_right.to_string());
        }
    }

    /// The columns of a font that does not show are not worked out: its text can ask for what is selected in it.
    pub(super) fn let_go_of_column(&mut self) {
        self.spaced = None;
    }

    /// An instruction is picked by its place in the list of its layer, and found by its id.
    fn carry_instructions(&mut self, change: &FontChange, names: &Names<'_>) {
        let picked = &mut self.instructions;
        if picked.instructions.is_empty() {
            return;
        }
        let list = |font: &Font, glyph: &str| -> Vec<ShapeId> {
            let layer = font.glyph(glyph).and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == picked.layer));
            layer.map(tt_instruction_ids).unwrap_or_default()
        };
        let old = list(&change.before, &picked.glyph);
        let name = names.new_name(&picked.glyph).unwrap_or(&picked.glyph).to_string();
        let new = list(&change.after, &name);
        picked.glyph = name;
        if old != new {
            let ids: BTreeSet<ShapeId> = picked.instructions.iter().filter_map(|at| old.get(*at)).copied().filter(|id| !id.is_none()).collect();
            picked.instructions = new.iter().enumerate().filter(|(_, id)| ids.contains(id)).map(|(at, _)| at).collect();
        }
    }
}
