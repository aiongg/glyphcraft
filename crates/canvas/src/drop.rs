//! Files dragged onto the page: a picture goes behind the letter it is dropped on, the shapes of a drawing are added to it,
//! and several files go to the letters they are named after.

use std::path::{Path, PathBuf};

use egui::{Pos2, Rect, Stroke, StrokeKind, Ui, pos2};
use glyphcraft_widgets::files_in;

use crate::Page;
use crate::plan::{Letter, Row};

const DRAWINGS: [&str; 2] = ["svg", "eps"];
const PICTURES: [&str; 7] = ["png", "jpg", "jpeg", "tif", "tiff", "psd", "pdf"];

fn is(file: &Path, kinds: &[&str]) -> bool {
    file.extension().and_then(|kind| kind.to_str()).is_some_and(|kind| kinds.iter().any(|own| own.eq_ignore_ascii_case(kind)))
}

/// The letter under a place, and with none there the open one.
fn letter_at<'a>(page: &'a Page<'_>, at: Option<Pos2>) -> Option<(&'a Row, &'a Letter)> {
    let under = at.map(|at| page.canvas(at)).and_then(|(x, y)| page.plan.letter_at(x, y));
    page.plan.letter(under.or_else(|| page.cx.tab()?.open_place())?)
}

/// Whether files are over the page, and where.
fn over(ui: &Ui, page: &Page<'_>) -> (bool, Option<Pos2>) {
    let at = ui.input(|input| input.pointer.latest_pos());
    (at.is_none_or(|at| page.room.contains(at)), at)
}

/// The frame around the letter that would get the file.
pub(crate) fn paint(ui: &Ui, page: &Page<'_>) {
    let single = ui.input(|input| input.raw.hovered_files.len() == 1);
    let (here, at) = over(ui, page);
    let Some((row, letter)) = letter_at(page, at).filter(|_| single && here) else { return };
    let (from, to) = (page.screen(letter.left(), row.top), page.screen(letter.left() + letter.advance, row.bottom));
    let rect = Rect::from_two_pos(pos2(from.x, from.y), pos2(to.x, to.y));
    ui.painter().rect(rect, 2.0, page.look.hold.gamma_multiply(0.08), Stroke::new(2.0, page.look.hold), StrokeKind::Inside);
}

pub(crate) fn take(ui: &Ui, page: &Page<'_>) {
    let files: Vec<PathBuf> =
        ui.input(|input| input.raw.dropped_files.iter().map(|file| file.path().to_path_buf()).filter(|file| !file.as_os_str().is_empty()).collect());
    let (here, at) = over(ui, page);
    if files.is_empty() || !here {
        return;
    }
    let single = files.len() == 1;
    let letter = letter_at(page, at).map(|(_, letter)| {
        // On the open letter it goes to the drawing one works on.
        let open = page.cx.tab().and_then(|tab| tab.open_place()) == Some(letter.at);
        let worked = page.worked().filter(|_| open);
        worked.map_or_else(|| (letter.glyph.clone(), letter.master.clone()), |worked| (worked.glyph, page.drawing(letter).0))
    });
    let (drawings, others): (Vec<PathBuf>, Vec<PathBuf>) = files.into_iter().partition(|file| is(file, &DRAWINGS));
    let pictures: Vec<PathBuf> = others.into_iter().filter(|file| is(file, &PICTURES)).collect();
    if single && letter.is_none() && !(drawings.is_empty() && pictures.is_empty()) {
        page.cx.say("Drop the file on a letter".to_owned());
        return;
    }
    if !drawings.is_empty() {
        files_in::outlines(page.cx, drawings, letter.clone());
    }
    if !pictures.is_empty() {
        files_in::pictures(page.cx, pictures, letter);
    }
}
