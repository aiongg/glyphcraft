//! The dialogs about spacing and kerning (23.3).

pub mod auto_kern;
pub mod auto_space;
pub mod clean_up;
pub mod groups;
pub mod merge;
pub mod other_form;
mod pairs;
mod preview;
pub mod sample_text;
pub mod scale;
pub mod suggest;
pub mod there;
pub mod transform;

use glyphcraft_kit::RowDef;

pub fn rows() -> impl Iterator<Item = RowDef> {
    transform::ROWS.into_iter().chain(sample_text::ROWS)
}
