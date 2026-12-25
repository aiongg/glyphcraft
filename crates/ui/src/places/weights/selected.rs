//! The drawing that is selected in the views of a glyph and of a word.
//!
//! Beside an Edit that this screen is linked to, the place on the axes is that of a line, and choosing a drawing here moves no
//! line. So what is selected is a drawing and not the place of this screen: what one measures, deletes, draws or opens is that
//! one. It counts in these two views, while one stands where one stood when it was chosen, and while the view has a column for
//! it. After that it is the drawing where one stands, as it is before anything is chosen.
//!
//! [`Weights::held_column`] alone says which column that is, by the list the view draws. Whatever acts on a drawing asks it.

use super::columns::{self, Column};
use super::{Mode, Show, Weights};
use crate::places::PlaceCx;
use crate::places::shared::stand::Stand;
use crate::places::shared::store::View;

/// What was chosen.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Selected {
    doc: u64,
    /// Where it is drawn or calculated. That says which one it is, so it stays selected when one draws or deletes it.
    place: Stand,
    /// Its layer then, for a glyph that has two drawings of its own at one place.
    layer: Option<String>,
    /// Where one stood once it was chosen.
    from: Stand,
}

/// Where a column stands. A master that lacks the letter is no drawing of it, and still the place is that master's.
fn place_of(column: &Column, cx: &PlaceCx<'_>) -> Stand {
    let row = column.row.and_then(|row| cx.view.doc.weights.get(row));
    Stand::of(row.unwrap_or(&column.weight)).settled(&cx.view.doc.font)
}

impl Weights {
    fn chosen(&self, cx: &PlaceCx<'_>) -> Option<&Selected> {
        let counts = |chosen: &&Selected| self.mode != Mode::Masters && chosen.doc == cx.view.doc.id && chosen.from == cx.stand();
        self.selected.as_ref().filter(counts)
    }

    /// `goes`: a screen with a place of its own goes there too.
    fn select(&mut self, layer: Option<String>, place: Stand, goes: bool, cx: &mut PlaceCx<'_>) {
        if goes && !cx.is_led() {
            cx.move_to(place.clone());
        }
        self.selected = Some(Selected { doc: cx.view.doc.id, place, layer, from: cx.stand() });
    }

    /// Selects a column. For one beside the row the screen stays, else the columns would be others between the two presses of a
    /// double click.
    pub(super) fn select_column(&mut self, column: &Column, cx: &mut PlaceCx<'_>) {
        self.select(column.layer().map(str::to_string), place_of(column, cx), column.row.is_some(), cx);
    }

    /// Selects a weight of the row.
    pub(super) fn select_weight(&mut self, row: usize, cx: &mut PlaceCx<'_>) {
        let Some(weight) = cx.view.doc.weights.get(row) else { return };
        let (layer, place) = (weight.drawn.clone(), Stand::of(weight).settled(&cx.view.doc.font));
        self.select(layer, place, true, cx);
    }

    /// Selects the drawing of the master `id`: its row in the lists, else its column.
    pub(super) fn select_master(&mut self, id: &str, cx: &mut PlaceCx<'_>) {
        let Some(place) = Stand::at_master(&cx.view.doc.font, id) else { return };
        self.select(Some(id.to_string()), place, true, cx);
        if self.mode == Mode::Masters {
            self.lists.mark(id, cx);
        }
    }

    /// The columns of the view, as it draws them. That of a word has one for each weight of the row.
    pub(super) fn columns(&self, cx: &PlaceCx<'_>) -> Vec<Column> {
        if self.mode == Mode::Letter {
            // The drawing with a fault, and the selected one.
            let fault = self.faults.of(&cx.glyph);
            let selected = self.chosen(cx).and_then(|chosen| chosen.layer.as_deref());
            let also: Vec<&str> = fault.as_deref().map(|fault| fault.layer.as_str()).into_iter().chain(selected).collect();
            return columns::of(cx, self.show == Show::Every, self.place_shown(), &also);
        }
        let mut row = columns::of(cx, true, None, &[]);
        row.retain(|column| column.row.is_some());
        row
    }

    /// The place in `list` ([`Weights::columns`]) of the selected column, else of the one where this screen stands.
    pub(super) fn column_at(&self, list: &[Column], cx: &PlaceCx<'_>) -> Option<usize> {
        self.selected_at(list, cx).or_else(|| list.iter().position(|column| column.row == Some(cx.view.weight)))
    }

    fn selected_at(&self, list: &[Column], cx: &PlaceCx<'_>) -> Option<usize> {
        let chosen = self.chosen(cx)?;
        // A master may stand there by now, or none any more.
        let place = chosen.place.clone().settled(&cx.view.doc.font);
        let there = |column: &Column| place_of(column, cx) == place;
        let same = list.iter().position(|column| there(column) && column.layer() == chosen.layer.as_deref());
        same.or_else(|| list.iter().position(there))
    }

    /// The column that is held: the selected one, else the one where this screen stands.
    pub(super) fn held_column(&self, cx: &PlaceCx<'_>) -> Option<Column> {
        let mut list = self.columns(cx);
        self.column_at(&list, cx).map(|at| list.swap_remove(at))
    }

    /// The font at a column.
    pub(super) fn view_at(column: &Column, cx: &PlaceCx<'_>) -> View {
        column.row.map_or_else(|| cx.view_at(&place_of(column, cx)), |row| cx.view.at(row))
    }

    /// The place in the row of the held column, else the one where this screen stands.
    pub(super) fn row_at(&self, cx: &PlaceCx<'_>) -> usize {
        if self.chosen(cx).is_none() {
            return cx.view.weight;
        }
        self.held_column(cx).and_then(|column| column.row).unwrap_or(cx.view.weight)
    }

    /// The layer that is selected and its place, for opening it. Nothing where only the place of this screen counts.
    pub(super) fn selected_drawing(&self, cx: &PlaceCx<'_>) -> (Option<String>, Option<Stand>) {
        let mut list = self.columns(cx);
        let column = self.selected_at(&list, cx).map(|at| list.swap_remove(at));
        column.map(|column| (column.layer().map(str::to_string), Some(place_of(&column, cx)))).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
