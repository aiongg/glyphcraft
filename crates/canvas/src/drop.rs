//! Files dragged onto the page: a picture or a font goes behind the letter it is dropped on, the shapes of a drawing are
//! added to it, and several pictures or drawings go to the letters they are named after. A font dropped anywhere else is
//! opened. While a mask is open nothing goes to a letter: it would change what lies behind the mask.

use std::path::{Path, PathBuf};

use egui::{Pos2, Stroke, StrokeKind, Ui};
use glyphcraft_kit::NOT_IN_MASK;
use glyphcraft_widgets::{cursor, files_in};

use crate::Page;
use crate::plan::{Letter, Row};

const DRAWINGS: [&str; 2] = ["svg", "eps"];

fn is(file: &Path, kinds: &[&str]) -> bool {
    file.extension().and_then(|kind| kind.to_str()).is_some_and(|kind| kinds.iter().any(|own| own.eq_ignore_ascii_case(kind)))
}

/// The letter under a place, and with none there the open one.
fn letter_at<'a>(page: &'a Page<'_>, at: Option<Pos2>) -> Option<(&'a Row, &'a Letter)> {
    let under = at.map(|at| page.canvas(at)).and_then(|(x, y)| page.plan.letter_at(x, y));
    page.plan.letter(under.or_else(|| page.cx.tab()?.open_place())?)
}

/// Whether files are over the page, and where. The system is asked only while there are files.
fn over(ui: &Ui, page: &Page<'_>) -> (bool, Option<Pos2>) {
    let files = ui.input(|input| !input.raw.hovered_files.is_empty() || !input.raw.dropped_files.is_empty());
    let at = files.then(|| cursor::pointer(ui.ctx())).flatten().or_else(|| ui.input(|input| input.pointer.latest_pos()));
    (at.is_none_or(|at| page.room.contains(at)), at)
}

/// The letter a font goes to: the one right under the pointer, so that a font dropped beside the letters is opened. Where
/// the system tells no place while files are dragged (Wayland), it is the open letter, as the frame shows.
fn under<'a>(page: &'a Page<'_>, at: Option<Pos2>) -> Option<(&'a Row, &'a Letter)> {
    let Some(at) = at else { return letter_at(page, None) };
    let (x, y) = page.canvas(at);
    page.plan.letter(page.plan.letter_at(x, y)?)
}

/// The glyph of a letter and the drawing a file goes to: on the open one, the drawing one works on.
fn drawing_of(page: &Page<'_>, letter: &Letter) -> (String, String, String) {
    let open = page.cx.tab().and_then(|tab| tab.open_place()) == Some(letter.at);
    let worked = page.worked().filter(|_| open);
    let (glyph, layer) = worked.map_or_else(|| (letter.glyph.clone(), letter.master.clone()), |worked| (worked.glyph, page.drawing(letter).0));
    (glyph, layer, letter.master.clone())
}

/// The frame around the letter that would get the file.
pub(crate) fn paint(ui: &Ui, page: &Page<'_>) {
    let hovered: Vec<PathBuf> = ui.input(|input| input.raw.hovered_files.iter().filter_map(|file| file.path.clone()).collect());
    let count = ui.input(|input| input.raw.hovered_files.len());
    let (here, at) = over(ui, page);
    let fonts = !hovered.is_empty() && hovered.iter().any(|file| files_in::is_font(file));
    if count > 0 {
        // A drag sends no events, so the frame follows the pointer only while frames are asked for.
        ui.ctx().request_repaint();
        files_in::claim(ui.ctx(), fonts && here && under(page, at).is_some());
    }
    let found = if fonts { under(page, at) } else { letter_at(page, at).filter(|_| count == 1) };
    let Some((row, letter)) = found.filter(|_| here && !page.cx.in_mask()) else { return };
    let rect = page.area((letter.left(), row.top), (letter.left() + letter.advance, row.bottom));
    ui.painter().rect(rect, 2.0, page.look.hold.gamma_multiply(0.08), Stroke::new(2.0, page.look.hold), StrokeKind::Inside);
}

pub(crate) fn take(ui: &Ui, page: &Page<'_>) {
    let files: Vec<PathBuf> =
        ui.input(|input| input.raw.dropped_files.iter().map(|file| file.path().to_path_buf()).filter(|file| !file.as_os_str().is_empty()).collect());
    let (here, at) = over(ui, page);
    if files.is_empty() {
        return;
    }
    let (fonts, others): (Vec<PathBuf>, Vec<PathBuf>) = files.into_iter().partition(|file| files_in::is_font(file));
    let target = under(page, at).filter(|_| here && !fonts.is_empty());
    files_in::claim(ui.ctx(), target.is_some());
    if !here {
        return;
    }
    let others: Vec<PathBuf> = others.into_iter().filter(|file| is(file, &DRAWINGS) || is(file, &files_in::PICTURES)).collect();
    if page.cx.in_mask() && (target.is_some() || !others.is_empty()) {
        page.cx.say(NOT_IN_MASK.to_owned());
        return;
    }
    if let Some((_, letter)) = target {
        let (glyph, _, master) = drawing_of(page, letter);
        files_in::backgrounds(page.cx, fonts, Some(vec![glyph]), Some(master), ui.input(|input| input.modifiers.alt));
    }
    let (drawings, pictures): (Vec<PathBuf>, Vec<PathBuf>) = others.into_iter().partition(|file| is(file, &DRAWINGS));
    let letter = letter_at(page, at).map(|(_, letter)| drawing_of(page, letter));
    if letter.is_none() && (drawings.len() == 1 || pictures.len() == 1) {
        page.cx.say("Drop the file on a letter".to_owned());
        return;
    }
    if !drawings.is_empty() {
        files_in::outlines(page.cx, drawings, letter.clone().map(|(glyph, layer, _)| (glyph, layer)));
    }
    if !pictures.is_empty() {
        let one = letter.filter(|_| pictures.len() == 1);
        let (glyphs, master) = one.map_or((None, None), |(glyph, _, master)| (Some(vec![glyph]), Some(master)));
        files_in::backgrounds(page.cx, pictures, glyphs, master, ui.input(|input| input.modifiers.alt));
    }
}
