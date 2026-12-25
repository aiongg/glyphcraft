//! The drawing that is selected in the views of a glyph and of a word.
//!
//! Beside an Edit that this screen is linked to, the place on the axes is that of a line, and choosing a drawing here moves no
//! line. So what is selected is a drawing and not a place: what one deletes, draws or opens is that one. It counts while one
//! stands where one stood when it was chosen; after that it is the drawing at the place, as it is before anything is chosen.

use super::Weights;
use super::columns::Column;
use crate::places::PlaceCx;
use crate::places::shared::stand::Stand;

/// What was chosen.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Selected {
    doc: u64,
    /// The layer; `None` for a calculated letter, which has none.
    layer: Option<String>,
    /// Where it is drawn or calculated.
    place: Stand,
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
        self.selected.as_ref().filter(|chosen| chosen.doc == cx.view.doc.id && chosen.from == cx.stand())
    }

    /// `goes`: a screen with a place of its own goes there too.
    fn select(&mut self, layer: Option<String>, place: Stand, goes: bool, cx: &mut PlaceCx<'_>) {
        if goes && !cx.is_led() {
            cx.move_to(place.clone());
        }
        self.selected = Some(Selected { doc: cx.view.doc.id, layer, place, from: cx.stand() });
    }

    /// Selects a column of the letter. For one beside the row the screen stays, else the columns would be others between the two
    /// presses of a double click.
    pub(super) fn select_column(&mut self, column: &Column, cx: &mut PlaceCx<'_>) {
        self.select(column.layer().map(str::to_string), place_of(column, cx), column.row.is_some(), cx);
    }

    /// Selects a weight of the row.
    pub(super) fn select_weight(&mut self, row: usize, cx: &mut PlaceCx<'_>) {
        let Some(weight) = cx.view.doc.weights.get(row) else { return };
        let (layer, place) = (weight.drawn.clone(), Stand::of(weight).settled(&cx.view.doc.font));
        self.select(layer, place, true, cx);
    }

    /// Selects the drawing of the master `id`.
    pub(super) fn select_master(&mut self, id: &str, cx: &mut PlaceCx<'_>) {
        if let Some(place) = Stand::at_master(&cx.view.doc.font, id) {
            self.select(Some(id.to_string()), place, true, cx);
        }
    }

    /// The place in `list` of the selected column, else of the one where this screen stands.
    pub(super) fn column_at(&self, list: &[Column], cx: &PlaceCx<'_>) -> Option<usize> {
        let is = |column: &Column, chosen: &Selected| column.layer() == chosen.layer.as_deref() && place_of(column, cx) == chosen.place;
        let chosen = self.chosen(cx).and_then(|chosen| list.iter().position(|column| is(column, chosen)));
        chosen.or_else(|| list.iter().position(|column| column.row == Some(cx.view.weight)))
    }

    /// The place in the row of the selected weight, else of the one where this screen stands.
    pub(super) fn row_at(&self, cx: &PlaceCx<'_>) -> usize {
        let font = &cx.view.doc.font;
        let is = |chosen: &Selected| cx.view.doc.weights.iter().position(|weight| Stand::of(weight).settled(font) == chosen.place);
        self.chosen(cx).and_then(is).unwrap_or(cx.view.weight)
    }

    /// The layer that is selected and its place, for opening it.
    pub(super) fn selected_drawing(&self, cx: &PlaceCx<'_>) -> (Option<String>, Option<Stand>) {
        self.chosen(cx).map(|chosen| (chosen.layer.clone(), Some(chosen.place.clone()))).unwrap_or_default()
    }
}
