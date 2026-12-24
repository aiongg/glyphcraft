//! Filter dialogs. Every filter with parameters gets a dialog from its `filter.list` schema without a line here; a
//! spec here names a filter dialog's row in `spec/inventory` (and its id for `dialog.open`).
//!
//! Glyph as Image (`dialog.glyphAsImage`, `filter.glyphAsImage`) is a command rather than a `filter.list` filter: its
//! fields are written here. It writes files, so nothing runs until Export; an empty folder asks the chooser first.

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use crate::Session;
use crate::cmd::stroke::shown_outline;
use crate::stem_width::{self, Strokes};

use super::fields::Field;
use super::spec::{DialogSpec, Fields};

pub const SPECS: &[DialogSpec] = &[
    // Filter › Round Corners: the radius and the visual corrections of `filter.roundCorners`.
    DialogSpec::new("dialog.filterRoundCorners", "Round Corners", "filter.roundCorners", Fields::Filter),
    DialogSpec::new("dialog.glyphAsImage", "Glyph as Image", "filter.glyphAsImage", Fields::Fixed(glyph_as_image_fields))
        .run_on_ok()
        .buttons("Export", ""),
];

/// The filter that needs to know how wide a stem is.
const ROUNDED_FONT: &str = "filter.roundedFont";
/// The letters whose strokes say how wide the stems of a font are, after those the dialog is opened for.
const STEMS: [&str; 6] = ["n", "h", "l", "H", "I", "o"];
/// Most letters that are measured.
const MOST: usize = 24;

/// Fills in the first values of the filter `command` that only the font knows. Rounded Font goes by the vertical stems of
/// the master, which its 0 stands for; where the master has none, its dialog opens with the width of the strokes that are
/// drawn. `given` is what the dialog was opened with, `targets` what it acts on.
pub fn first_values(session: &Session, command: &str, given: &Map<String, Value>, targets: &Map<String, Value>, values: &mut Map<String, Value>) {
    if command != ROUNDED_FONT || given.get("stem").is_some_and(|v| !v.is_null()) || values.get("stem").and_then(Value::as_f64) != Some(0.0) {
        return;
    }
    if let Some(stem) = drawn_stem(session, targets) {
        values.insert("stem".into(), json!(stem));
    }
}

/// The usual width of the strokes drawn in the master that `targets` name; `None` for a master with a vertical stem of its
/// own, and where nothing can be measured.
fn drawn_stem(session: &Session, targets: &Map<String, Value>) -> Option<f64> {
    let font = session.font().ok()?;
    let layer = targets.get("layer").or_else(|| targets.get("layers")?.get(0)).and_then(Value::as_str);
    let master = layer.and_then(|id| font.masters.iter().find(|m| m.id == id)).or_else(|| font.masters.first())?;
    let own = font.stems.iter().zip(&master.stem_values).any(|(def, width)| !def.horizontal && width.is_finite() && *width > 0.0);
    if own {
        return None;
    }
    let asked = targets.get("glyph").into_iter().chain(targets.get("glyphs").and_then(Value::as_array).into_iter().flatten());
    let mut seen = BTreeSet::new();
    let names = asked.filter_map(Value::as_str).take(MOST).chain(STEMS).filter(|name| seen.insert(*name));
    let em = f64::from(font.units_per_em.max(1));
    let width = |name: &str| {
        let outline = shown_outline(font, font.glyph(name)?, &master.id).ok()?;
        stem_width::width(&outline, em, Strokes::Upright).map(f64::round).filter(|w| *w > 0.0)
    };
    let mut widths: Vec<f64> = names.filter_map(width).collect();
    widths.sort_by(f64::total_cmp);
    widths.get(widths.len() / 2).copied()
}

fn glyph_as_image_fields(session: &Session) -> Vec<Field> {
    vec![
        Field::choice("format", "Format", &[("svg", "SVG"), ("pdf", "PDF"), ("png", "PNG")], "png", "The picture format, one file per glyph"),
        super::common::master_field(session, "layer", "Master", "The master whose layers are drawn, color layers included"),
        Field::number("pixelsPerEm", "Pixels per Em", 1.0, 16_384.0, 256.0, "The size of PNG pictures and of the image parts of PDF pictures"),
        Field::folder("directory", "Folder", "The folder the pictures are written to; files of the same name are replaced"),
    ]
}
