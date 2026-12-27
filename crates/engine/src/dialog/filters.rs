//! Part of `dialog::filters`: what no area uses of it.

pub use glyphcraft_engine_base::dialog::filters::*;

use super::fields::Field;
use super::spec::{DialogSpec, Fields};
use glyphcraft_engine_base::Session;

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
        super::common::master_field(session, "layer", "Master", "The master whose layers are drawn, color layers included"),
        Field::number("pixelsPerEm", "Pixels per Em", 1.0, 16_384.0, 256.0, "The size of PNG pictures and of the image parts of PDF pictures"),
        Field::folder("directory", "Folder", "The folder the pictures are written to; files of the same name are replaced"),
    ]
}
