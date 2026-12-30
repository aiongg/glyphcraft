//! Files dragged onto the view: drawings and pictures go to the glyphs they are named after. In an icon set each drawing
//! becomes an icon of its own. Pictures that are named after no glyph are scanned pages: Trace Pages opens with them.

use std::path::{Path, PathBuf};

use egui::{Rect, Stroke, StrokeKind, Ui};
use glyphcraft_kit::{Cx, Look};
use glyphcraft_widgets::files_in;

const DRAWINGS: [&str; 2] = ["svg", "eps"];

fn is(file: &Path, kinds: &[&str]) -> bool {
    file.extension().and_then(|kind| kind.to_str()).is_some_and(|kind| kinds.iter().any(|own| own.eq_ignore_ascii_case(kind)))
}

pub(crate) fn files(ui: &Ui, cx: &Cx<'_>, room: Rect) {
    if cx.doc().is_none() || !ui.input(|input| input.pointer.latest_pos().is_none_or(|at| room.contains(at))) {
        return;
    }
    if ui.input(|input| !input.raw.hovered_files.is_empty()) {
        let look = Look::of(ui);
        ui.painter().rect(room, 2.0, look.hold.gamma_multiply(0.08), Stroke::new(2.0, look.hold), StrokeKind::Inside);
    }
    let files: Vec<PathBuf> = ui.input(|input| input.raw.dropped_files.iter().map(|file| file.path().to_path_buf()).collect());
    let (drawings, others): (Vec<PathBuf>, Vec<PathBuf>) = files.into_iter().partition(|file| is(file, &DRAWINGS));
    let pictures: Vec<PathBuf> = others.into_iter().filter(|file| is(file, &files_in::PICTURES)).collect();
    if !drawings.is_empty() {
        files_in::outlines(cx, drawings, None);
    }
    if cx.font().is_some_and(|font| files_in::are_pages(font, &pictures)) {
        files_in::trace(cx, pictures);
    } else if !pictures.is_empty() {
        files_in::backgrounds(cx, pictures, None, None, ui.input(|input| input.modifiers.alt));
    }
}
