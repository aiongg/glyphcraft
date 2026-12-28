//! Rows of a sign and a few words on paper: what a file doesn't have, or only in part. More words go on in the next line.

use egui::{Align2, FontId, Galley, Rect, Sense, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::{Look, Ui, gap, icons, size};
use std::sync::Arc;

use super::Paper;

/// What the sign before a row says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Has {
    /// A crossed circle.
    #[default]
    No,
    /// A half circle.
    Partly,
    All,
}

impl Has {
    fn icon(self) -> (&'static str, &'static str) {
        match self {
            Has::No => ("gone", "Missing"),
            Has::Partly => ("partly", "Partly"),
            Has::All => ("check", "Complete"),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SignedRow {
    pub has: Has,
    pub words: String,
    /// In gray at the end of the row, such as an example.
    pub note: String,
}

/// Shows them, as high as they are up to the room there is.
pub fn signed_rows(ui: &mut Ui, rows: &[SignedRow], height: f32) {
    signed_rows_told(ui, rows, &[], height);
}

/// The same, with what the pointer finds out over each row.
pub fn signed_rows_told(ui: &mut Ui, rows: &[SignedRow], told: &[String], height: f32) {
    let look = Look::of(ui);
    let font = FontId::proportional(size::WORDS);
    let before = gap::M + size::ICON + gap::M;
    let width = ui.available_width() - before - gap::M;
    let laid: Vec<(f32, f32, Arc<Galley>)> = rows
        .iter()
        .map(|row| {
            let note = ui.painter().layout_no_wrap(row.note.clone(), font.clone(), look.quiet).size().x.ceil().min(width * 0.5);
            let wide = if row.note.is_empty() { width } else { width - note - gap::M };
            let words = ui.painter().layout(row.words.clone(), font.clone(), look.text, wide.max(1.0));
            ((words.size().y + 2.0 * gap::S).max(size::GLYPH_ROW), note, words)
        })
        .collect();
    let total = laid.iter().map(|row| row.0).sum::<f32>() + 2.0 * gap::XS;
    let paper = Paper { name: "signed", height: total.min(height), total, step: Some(size::GLYPH_ROW), ..Paper::default() };
    paper.show(ui, |ui, all, seen| {
        let mut top = gap::XS;
        for (at, (row, (high, note, words))) in rows.iter().zip(&laid).enumerate() {
            let place = Rect::from_min_size(pos2(all.left(), all.top() + top), vec2(all.width(), *high));
            let shown = top + high >= seen.min && top <= seen.max;
            top += high;
            if !shown {
                continue;
            }
            let (icon, said) = row.has.icon();
            let first = place.top() + size::GLYPH_ROW / 2.0;
            icons::paint(ui.painter(), pos2(place.left() + gap::M + size::ICON / 2.0, first), icon, size::ICON, look.quiet);
            ui.painter().galley(pos2(place.left() + before, place.center().y - words.size().y / 2.0), Arc::clone(words), look.text);
            if !row.note.is_empty() {
                let end = Rect::from_min_max(pos2(place.right() - gap::M - note, place.top()), pos2(place.right() - gap::M, place.bottom()));
                words_in(ui, end, &row.note, font.clone(), look.quiet, Align2::RIGHT_CENTER);
            }
            let read = ui.interact(place, ui.scope_id().with(("signed row", at)), Sense::hover());
            read.widget_info(|| WidgetInfo::labeled(egui::Role::Label, true, format!("{said}: {} {}", row.words, row.note)));
            if let Some(told) = told.get(at).filter(|told| !told.is_empty()) {
                read.on_hover_text(told);
            }
        }
    });
}
