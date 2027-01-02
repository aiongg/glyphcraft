//! Rows of a sign and a few words on paper: what a file doesn't have, or only in part. More words go on in the next line.

use egui::text::LayoutJob;
use egui::{Align, Align2, FontId, Galley, Rect, Sense, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::tongue::{own, t, told};
use glyphcraft_kit::{Look, Ui, Way, gap, icons, size, way};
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
    /// The sign, and what it says in the language of the window.
    fn icon(self) -> (&'static str, &'static str) {
        match self {
            Has::No => ("gone", t("Missing")),
            Has::Partly => ("partly", t("Partly")),
            Has::All => ("check", t("Complete")),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SignedRow {
    pub has: Has,
    /// A text of the app in English.
    pub words: String,
    /// In gray at the end of the row, such as an example or a number. It shows as it is.
    pub note: String,
}

/// Shows them, as high as they are up to the room there is.
pub fn signed_rows(ui: &mut Ui, rows: &[SignedRow], height: f32) {
    signed_rows_told(ui, rows, &[], height);
}

/// The same, with what the pointer finds out over each row, in English.
pub fn signed_rows_told(ui: &mut Ui, rows: &[SignedRow], tips: &[String], height: f32) {
    let look = Look::of(ui);
    let font = FontId::proportional(size::WORDS);
    let before = gap::m() + size::ICON + gap::m();
    let width = ui.available_width() - before - gap::m();
    let laid: Vec<(f32, f32, Arc<Galley>)> = rows
        .iter()
        .map(|row| {
            let note = ui.painter().layout_no_wrap(row.note.clone(), font.clone(), look.quiet).size().x.ceil().min(width * 0.5);
            let wide = if row.note.is_empty() { width } else { width - note - gap::m() };
            let mut job = LayoutJob::simple(told(&row.words), font.clone(), look.text, wide.max(1.0));
            job.halign = if way::from_right() { Align::Max } else { Align::Min };
            let words = ui.fonts_mut(|fonts| fonts.layout_job(job));
            ((words.size().y + 2.0 * gap::s()).max(size::glyph_row()), note, words)
        })
        .collect();
    let total = laid.iter().map(|row| row.0).sum::<f32>() + 2.0 * gap::xs();
    let paper = Paper { name: "signed", height: total.min(height), total, step: Some(size::glyph_row()), ..Paper::default() };
    paper.show(ui, |ui, all, seen| {
        let mut top = gap::xs();
        for (at, (row, (high, note, words))) in rows.iter().zip(&laid).enumerate() {
            let place = Rect::from_min_size(pos2(all.left(), all.top() + top), vec2(all.width(), *high));
            let shown = top + high >= seen.min && top <= seen.max;
            top += high;
            if !shown {
                continue;
            }
            let way = Way::of(place);
            let (icon, said) = row.has.icon();
            let first = if words.rows.len() == 1 { place.center().y } else { place.top() + size::glyph_row() / 2.0 };
            icons::paint(ui.painter(), way.pos(pos2(place.left() + gap::m() + size::ICON / 2.0, first)), icon, size::ICON, look.quiet);
            // The lines hang on the side they begin at.
            let start = way.pos(pos2(place.left() + before, place.center().y - words.size().y / 2.0));
            ui.painter().galley(start, Arc::clone(words), look.text);
            if !row.note.is_empty() {
                let end = Rect::from_min_max(pos2(place.right() - gap::m() - note, place.top()), pos2(place.right() - gap::m(), place.bottom()));
                words_in(ui, way.rect(end), own(&row.note), font.clone(), look.quiet, Align2::RIGHT_CENTER);
            }
            let read = ui.interact(place, ui.scope_id().with(("signed row", at)), Sense::hover());
            read.widget_info(|| WidgetInfo::labeled(egui::Role::Label, true, format!("{said}: {} {}", told(&row.words), row.note)));
            if let Some(tip) = tips.get(at).filter(|tip| !tip.is_empty()) {
                read.on_hover_text(told(tip));
            }
        }
    });
}
