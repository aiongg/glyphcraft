//! Part of `cmd::instance`: what more than one area uses of it.

pub mod source;

pub use source::without_axes;

use glyphcraft_tables::instance::{self};
use glyphcraft_tables::sfnt::SfntFont;

use super::{always, cmd};

/// Seconds from 1904-01-01 (the `head` epoch) to 1970-01-01.
const HEAD_EPOCH_OFFSET: i64 = 2_082_844_800;

pub fn set_modified(font: &mut SfntFont, unix: i64) {
    let stamp = unix.saturating_add(HEAD_EPOCH_OFFSET).max(0);
    if let Some(slot) = font.tables.get_mut(b"head").and_then(|h| h.get_mut(28..36)) {
        slot.copy_from_slice(&stamp.to_be_bytes());
    }
}
