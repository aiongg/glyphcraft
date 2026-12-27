//! What a part shows until it is built: its sections with their headings, and in each the names of its rows.

use egui::{Sense, Ui, vec2};

use crate::controls::{section, words};
use crate::list::{Entry, Row};
use crate::look::{Look, size};

/// Shows the headings and rows of `entry`.
pub fn show(ui: &mut Ui, entry: &'static Entry) {
    if entry.rows.is_empty() {
        quiet(ui, "Not built yet", 0);
    }
    let mut rows = entry.rows.as_slice();
    while let Some(first) = rows.first() {
        let end = rows.iter().skip(1).position(|row| row.heading.is_some()).map_or(rows.len(), |at| at.saturating_add(1));
        let (part, rest) = rows.split_at_checked(end).unwrap_or((rows, &[]));
        rows = rest;
        let Some(heading) = &first.heading else {
            part.iter().for_each(|row| line(ui, row));
            continue;
        };
        ui.push_id(rest.len(), |ui| section(ui, heading, |ui| part.iter().skip(1).for_each(|row| line(ui, row))));
    }
}

/// Shows the name of one row.
pub fn line(ui: &mut Ui, row: &'static Row) {
    match &row.label {
        Some(label) => quiet(ui, label, row.level),
        None if row.line => {
            ui.separator();
        }
        None => {}
    }
}

fn quiet(ui: &mut Ui, text: &str, level: usize) {
    // A row has its height from the start: craft measures a section before it shows it.
    let (mut rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
    rect.min.x += level.min(4) as f32 * 14.0;
    words(ui, rect, text, Look::of(ui).quiet);
}
