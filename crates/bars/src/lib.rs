//! The control bar (19.2): at the left the letter, always; at the right what is selected, or the tool. Each half has a table
//! of its columns, which [`grid`] lays out in two rows.
#![forbid(unsafe_code)]

mod grid;
mod hint;
mod letter;
mod pair;
mod selection;

use glyphcraft_kit::{BarDef, Part, RowDef, Tool};

pub fn letter() -> Box<dyn Part> {
    Box::new(letter::Letter::default())
}

/// The right halves; the first that applies is shown.
pub const BARS: [BarDef; 2] = [
    BarDef { id: "19.2.3.text", applies: |cx| cx.tab().is_some() && cx.tool() == Tool::Text, make: || Box::new(pair::Pair::default()) },
    BarDef { id: "19.2.2", applies: |_| true, make: || Box::new(selection::Selection::default()) },
];

/// What the buttons of the control bar do, in the menu Path.
pub const ROWS: [RowDef; 3] = selection::ROWS;
