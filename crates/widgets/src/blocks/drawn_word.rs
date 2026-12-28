//! A word set with outlines that are given, for a font that is drawn as one of its masters or styles.

use egui::{Color32, Painter, Rect, pos2};
use glyphcraft_kit::letters::{BezPath, fill};

/// Draws the letters, each with its advance in font units, from the left of `place`, on a baseline at three quarters of
/// its height. `em` is the units per em. A word that is too wide is made smaller.
pub fn drawn_word(painter: &Painter, place: Rect, em: u16, letters: &[(&BezPath, f64)], ink: Color32) {
    let wide: f64 = letters.iter().map(|(_, advance)| advance).sum();
    let mut scale = place.height() / (f32::from(em.max(1)) * 1.25);
    if wide > 0.0 && wide as f32 * scale > place.width() {
        scale = place.width() / wide as f32;
    }
    let clipped = painter.with_clip_rect(painter.clip_rect().intersect(place.expand(2.0)));
    let mut x = place.left();
    for (path, advance) in letters {
        fill(&clipped, path, pos2(x, place.top() + place.height() * 0.75), scale, ink);
        x += *advance as f32 * scale;
    }
}

/// How wide [`drawn_word`] draws these letters `height` high.
pub fn drawn_word_width(height: f32, em: u16, letters: &[(&BezPath, f64)]) -> f32 {
    let wide: f64 = letters.iter().map(|(_, advance)| advance).sum();
    wide as f32 * height / (f32::from(em.max(1)) * 1.25)
}
