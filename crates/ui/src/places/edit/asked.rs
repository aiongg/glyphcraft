//! What Edit is asked for from outside its canvas.
//!
//! The place on the axes and the letter of a side that shows Edit are those of its line in use, which the state of the window has
//! ([`glyphcraft_window::Desk`]). They change by a [`Wish`], which names the line it is meant for, since the canvas has to show what came of
//! it.

use std::sync::Arc;

use super::part::PartAt;
use super::texts::{RowId, TextId};
use crate::places::shared::stand::Stand;

/// A line of the canvas, and the row of it that is meant.
pub type LineRow = (TextId, RowId);

/// What a panel, the strip or a command asks of Edit. It is done as soon as the call that asked is over, before
/// anything else is drawn.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    /// Take a line to another place. `None`: the line in use. One that is gone by then moves nothing.
    Move {
        line: Option<LineRow>,
        to: Stand,
        /// The value is still being dragged ([`glyphcraft_window::edit::EditAct::Drag`]).
        drag: bool,
        /// The number the going there was given ([`glyphcraft_window::Desk::visit`]).
        visit: u64,
    },
    /// Show this letter at a place, which is where one stands unless it is named: in a line there that has it, else in an offered
    /// one. No line moves.
    Bring { name: Arc<str>, at: Option<Stand> },
    /// Open the original of a copy where the copy stands. The letter that has it is brought first, as for `Bring`.
    Part(PartAt),
    /// Close what is open inside the held letter: the letter itself is edited.
    Leave,
}
