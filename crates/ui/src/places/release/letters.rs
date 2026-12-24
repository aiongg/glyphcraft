//! The glyphs of the files that have no drawing, and how many have one. The checks ask for both.

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::glyphdata::{GeneralCategory, is_blank};

use crate::places::shared::scripts::is_drawn;

/// The letters that become part of the files without a drawing in any weight, in the order of the font, although people
/// who type them expect to see something: no spaces, no joiners, no signs of private use.
pub fn empty(session: &Session) -> Vec<Arc<str>> {
    let (Ok(font), Ok(data)) = (session.font(), session.glyph_data()) else { return Vec::new() };
    // Nobody knows what a code of private use or one without a character is to show.
    let unknown = |code: u32| matches!(data.general_category(code), GeneralCategory::Co | GeneralCategory::Cn | GeneralCategory::Cs);
    let shows = |code: &u32| !is_blank(*code) && !unknown(*code);
    let blank = font.glyphs.iter().filter(|g| g.export && !is_drawn(g) && g.unicodes.iter().any(shows));
    blank.map(|g| Arc::from(g.name.as_str())).collect()
}

/// How many letters and signs of the files have a drawing.
pub fn drawn(session: &Session) -> usize {
    session.font().map_or(0, |font| font.glyphs.iter().filter(|g| g.export && !g.unicodes.is_empty() && is_drawn(g)).count())
}
