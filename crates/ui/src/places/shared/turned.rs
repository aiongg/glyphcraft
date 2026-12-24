//! What a number field asks for where its value is no undo step of the font: a place on an axis, the size of a line.

use egui::{Id, Ui};

use crate::places::kit::panel::Turn;

/// The value `turn` leads to, for a field that held `now`; a drag that is given up leads back to where it began.
pub fn value(ui: &Ui, id: Id, now: f64, turn: Turn<f64>) -> Option<f64> {
    match turn {
        Turn::Begin => {
            ui.data_mut(|d| d.insert_temp(id, now));
            None
        }
        Turn::To(v) | Turn::Done(v) | Turn::Put(v) => Some(v),
        Turn::Back => ui.data(|d| d.get_temp(id)),
    }
}
