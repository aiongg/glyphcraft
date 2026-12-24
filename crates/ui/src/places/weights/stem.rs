//! How thick a letter is, by the engine's measure ([`stem_width`]), kept until the letter changes: of a calculated
//! weight as well as of a drawn one.

use std::cell::RefCell;
use std::collections::HashMap;

use glyphcraft_engine::stem_width;

use crate::places::shared::store::Drawn;

/// Most letters whose thickness is kept.
const MAX_KEPT: usize = 20_000;

/// The thickness of letters, kept by outline.
#[derive(Default)]
pub struct Stems {
    kept: RefCell<HashMap<u64, Option<f64>>>,
}

impl Stems {
    /// The thickness of `letter` in units, `None` for one without strokes to measure.
    pub fn of(&self, letter: &Drawn, em: f64) -> Option<f64> {
        let mut kept = self.kept.borrow_mut();
        if kept.len() > MAX_KEPT {
            kept.clear();
        }
        *kept.entry(letter.id).or_insert_with(|| stem_width::usual(&letter.outline, em).map(|(_, width)| width))
    }
}
