//! A word in a font, as large as its place allows: what a style or a font of a file looks like.

use std::sync::Arc;

use egui::{Sense, Ui, pos2};
use glyphcraft_kit::letters::{BezPath, fill};
use glyphcraft_kit::{Look, Way, size};

/// Where the letters stand under the middle of the place, as a part of the em.
const FOOT: f32 = 0.24;

/// A word, set letter by letter in font units.
#[derive(Clone, Debug, Default)]
pub struct Sample {
    /// Each letter with how far from the start it stands.
    pub letters: Vec<(f64, Arc<BezPath>)>,
    /// The way to the end of the word.
    pub width: f64,
    pub em: f64,
}

/// Fills the place it is given; without a word the place stays empty.
pub fn sample(ui: &mut Ui, word: Option<&Sample>) {
    let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    let Some(word) = word.filter(|word| word.em > 0.0 && word.width.is_finite()) else { return };
    let large = f64::from(size::SAMPLE_LETTER) / word.em;
    let scale = large.min(f64::from(rect.width()) / word.width.max(1.0)) as f32;
    let foot = rect.center().y + size::SAMPLE_LETTER * FOOT;
    let ink = Look::of(ui).text;
    let left = Way::of(rect).rect(rect.with_max_x(rect.left() + word.width as f32 * scale)).left();
    for (x, path) in &word.letters {
        fill(ui.painter(), path, pos2(left + *x as f32 * scale, foot), scale, ink);
    }
}
