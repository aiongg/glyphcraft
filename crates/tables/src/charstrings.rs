//! The budget the charstrings of a CFF or CFF2 font share ([`glyphcraft_decompile::charstrings`]).

pub(crate) use glyphcraft_decompile::charstrings::{MAX_CHARSTRING_WORK, Stopped, evaluate};
use read_fonts::ps::error::Error;

use crate::TablesError;

/// The error to report for a charstring that stopped, `unreadable` saying which one cannot be read.
pub(crate) fn error(stopped: Stopped, unreadable: impl FnOnce(Error) -> TablesError) -> TablesError {
    match stopped {
        Stopped::Budget => TablesError::TooLarge { what: "the work of the font's charstrings", limit: MAX_CHARSTRING_WORK },
        Stopped::Unreadable(e) => unreadable(e),
    }
}
