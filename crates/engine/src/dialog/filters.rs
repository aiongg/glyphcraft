//! Filter dialogs. Every filter with parameters gets a dialog from its `filter.list` schema without a line here; a
//! spec here names a filter dialog's row in `spec/inventory` (and its id for `dialog.open`).
//!
//! Glyph as Image (`dialog.glyphAsImage`, `filter.glyphAsImage`) is a command rather than a `filter.list` filter: its
//! fields are written here. It writes files, so nothing runs until Export; an empty folder asks the chooser first.

use crate::Session;

use super::fields::Field;
use super::spec::{DialogSpec, Fields};

pub const SPECS: &[DialogSpec] = &[
    // Filter › Round Corners: the radius and the visual corrections of `filter.roundCorners`.
    DialogSpec::new("dialog.filterRoundCorners", "Round Corners", "filter.roundCorners", Fields::Filter),
    DialogSpec::new("dialog.glyphAsImage", "Glyph as Image", "filter.glyphAsImage", Fields::Fixed(glyph_as_image_fields))
        .run_on_ok()
        .buttons("Export", ""),
];

fn glyph_as_image_fields(session: &Session) -> Vec<Field> {
    vec![
        Field::choice("format", "Format", &[("svg", "SVG"), ("pdf", "PDF"), ("png", "PNG")], "png", "The picture format, one file per glyph"),
        super::common::master_field(session, "layer", "Master", "The master whose layers are drawn, colour layers included"),
        Field::number("pixelsPerEm", "Pixels per Em", 1.0, 16_384.0, 256.0, "The size of PNG pictures and of the image parts of PDF pictures"),
        Field::folder("directory", "Folder", "The folder the pictures are written to; files of the same name are replaced"),
    ]
}
