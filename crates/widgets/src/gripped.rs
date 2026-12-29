//! The handles of the open letter that the panel Curves holds by their lines, for the letter to show them as if the pointer were
//! on them; and the other way round, the handle the pointer has in the letter, for the panel to show its line.

use egui::Id;
use glyphcraft_kit::Ui;

/// The number of a path in the drawing, and of a handle in the path.
pub type Handle = (usize, usize);

/// What the panel has under the pointer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gripped {
    /// Each handle, and where it was at the press.
    pub handles: Vec<(Handle, [f64; 2])>,
    /// The button is down.
    pub held: bool,
    /// They were dragged away from there.
    pub moved: bool,
}

/// What one side told the other, and in which frame: a panel that is closed tells nothing anymore.
#[derive(Clone)]
struct Told<T> {
    what: Option<T>,
    frame: u64,
}

fn tell<T: Clone + PartialEq + Send + Sync + 'static>(ui: &Ui, name: &str, what: Option<T>) {
    let (id, frame) = (Id::unique(name).with(ui.ctx().viewport_id()), ui.ctx().cumulative_frame_nr());
    let before = ui.data(|data| data.get_temp::<Told<T>>(id)).and_then(|told| told.what);
    if before != what {
        ui.ctx().request_repaint();
    }
    ui.data_mut(|data| data.insert_temp(id, Told { what, frame }));
}

fn told<T: Clone + Send + Sync + 'static>(ui: &Ui, name: &str) -> Option<T> {
    let (id, frame) = (Id::unique(name).with(ui.ctx().viewport_id()), ui.ctx().cumulative_frame_nr());
    ui.data(|data| data.get_temp::<Told<T>>(id)).filter(|told| frame.saturating_sub(told.frame) <= 1)?.what
}

const PANEL: &str = "handles held in the panel Curves";
const LETTER: &str = "handle under the pointer in the letter";

/// The panel tells what it has under the pointer, in every frame.
pub fn tell_letter(ui: &Ui, gripped: Option<Gripped>) {
    tell(ui, PANEL, gripped);
}

pub fn in_panel(ui: &Ui) -> Option<Gripped> {
    told(ui, PANEL)
}

/// The page tells which handle the pointer is on or drags, in every frame.
pub fn tell_panel(ui: &Ui, handle: Option<Handle>) {
    tell(ui, LETTER, handle);
}

pub fn in_letter(ui: &Ui) -> Option<Handle> {
    told(ui, LETTER)
}
