//! What Edit is asked for from outside its canvas, and what it answers of itself.
//!
//! The place on the axes and the letter of a side that shows Edit are those of its line in use. The window asks for them with
//! [`crate::places::Place::line`] and changes them with a [`Wish`], which names the line it is meant for. It keeps none of it to
//! lead Edit by.

use std::sync::Arc;

use super::part::PartAt;
use super::texts::{RowId, TextId};
use crate::places::shared::stand::Stand;

/// A line of the canvas, and the row of it that is meant.
pub type LineRow = (TextId, RowId);

/// The line in use, else the one used last.
#[derive(Clone, Debug, PartialEq)]
pub struct InUse {
    pub line: LineRow,
    pub at: Stand,
    /// What is edited: the glyph that is open inside the held letter, else that letter, else the one held last. `None` where the
    /// line has none that the font has.
    pub glyph: Option<Arc<str>>,
    /// The letter that stands in the line, also while another glyph is open inside it.
    pub letter: Option<Arc<str>>,
}

/// What a panel, the strip, a command or the linked side asks of Edit. It is done as soon as the call that asked is over, before
/// anything else is drawn.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    /// Take a line to another place. `None`: the line in use. One that is gone by then moves nothing.
    Move {
        line: Option<LineRow>,
        to: Stand,
        /// The value is still being dragged ([`super::texts::Stack::drag_to`]).
        drag: bool,
        /// The number the going there was given ([`crate::places::frame::sides::Side::visit`]).
        visit: u64,
    },
    /// Show this letter at a place, which is where one stands unless it is named: in a line there that has it, else in an offered
    /// one. No line moves.
    Bring { name: Arc<str>, at: Option<Stand> },
    /// The linked side shows this letter: hold it where a line has it. Nothing is offered.
    Follow(Arc<str>),
    /// Open the original of a copy where the copy stands. The letter that has it is brought first, as for `Bring`.
    Part(PartAt),
    /// Close what is open inside the held letter: the letter itself is edited.
    Leave,
}
