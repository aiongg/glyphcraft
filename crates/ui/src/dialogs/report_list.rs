//! The list of the report windows: what a save leaves out, what an open could not read, what an export reported.

use std::borrow::Cow;

use craft::behavior::{ColumnKey, ColumnWidth, Selection, keyed};
use craft::ui::contract::{Bind, CollectionEvent, ColumnSpec, SelectMode, ShowCollection as _};
use craft::ui::list::ListRow;
use craft::ui::runtime::env::Label;
use craft::ui::table::Table;
use egui::Ui;

/// Rows a list that scrolls by itself shows.
pub const LIST_ROWS: u16 = 12;
/// Most rows a list stands with at its full height: every one of them is built in each pass.
const MAX_WHOLE: usize = 1_000;

/// What scrolls a list that is longer than its window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scroll {
    /// The list, past [`LIST_ROWS`] rows.
    List,
    /// The body of the dialog around it, which scrolls: the list stands there with all its rows, up to [`MAX_WHOLE`]. A
    /// list with a scroll of its own inside that body would seem to end where its window ends.
    Body,
}

/// One row: the text of the first column, which names the row, and of the others.
pub struct Line {
    pub text: String,
    pub cells: Vec<(ColumnKey, String)>,
}

impl Line {
    pub fn new(text: impl Into<String>) -> Line {
        Line { text: text.into(), cells: Vec::new() }
    }

    pub fn cell(mut self, column: ColumnKey, text: impl Into<String>) -> Line {
        self.cells.push((column, text.into()));
        self
    }
}

/// Shows `lines` under `columns`. The text of a column that fills the width, or takes at most a share of it, wraps there,
/// however long it is; the first column, which names the row, stays on one line. `selection` holds the chosen row when rows can be chosen. Returns the row that was
/// double-pressed or answered with Enter.
pub fn show(
    ui: &mut Ui,
    name: impl Into<Label>,
    columns: Vec<ColumnSpec>,
    lines: &[Line],
    selection: Option<&mut Selection<usize>>,
    scroll: Scroll,
) -> Option<usize> {
    let positions: Vec<usize> = (0..lines.len()).collect();
    let source = keyed(&positions, |at| *at).with_text(|at| Cow::Owned(lines.get(*at).map_or_else(String::new, |l| l.text.clone())));
    let bounded = |c: &&ColumnSpec| matches!(c.width, ColumnWidth::Fill { .. }) || c.max_share.is_some();
    let wraps: Vec<ColumnKey> = columns.iter().filter(bounded).map(|c| c.key.clone()).collect();
    let mut table = Table::<usize>::new(name, columns);
    if scroll == Scroll::List || lines.len() > MAX_WHOLE {
        table = table.max_rows(LIST_ROWS);
    }
    if let Some(selection) = selection {
        table = table.select(SelectMode::Single).selection(Bind::bound(selection));
    }
    let out = table.show_items(ui, &source, &mut |at, icx| {
        let Some(line) = lines.get(*at) else { return ListRow::new("") };
        line.cells.iter().fold(ListRow::new(line.text.clone()).cells(icx.cells()), |row, (column, text)| {
            if wraps.contains(column) { row.cell_lines(column.clone(), text.clone()) } else { row.cell(column.clone(), text.clone()) }
        })
    });
    for event in &out.events {
        if let CollectionEvent::Activate(at) = event {
            return Some(*at);
        }
    }
    None
}
