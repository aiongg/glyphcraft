//! Part of `cmd::bitmap_edit`: what more than one area uses of it.

use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_model::Font;
use glyphcraft_model::strike::{self, StrikeGlyph};

use crate::Result;

/// `glyph`'s width on the first master, scaled to `ppem` pixels per em and rounded.
pub fn scaled_advance(font: &Font, glyph: &str, ppem: u16) -> Result<i32> {
    let master = font.default_master()?;
    let width = font.glyph(glyph).and_then(|g| g.layer(&master.id)).map_or(0.0, |l| l.width);
    let v = (width * f64::from(ppem) / f64::from(font.units_per_em.max(1))).round();
    let limit = f64::from(strike::MAX_STRIKE_COORDINATE);
    Ok(if v.is_finite() { v.clamp(-limit, limit) as i32 } else { 0 })
}

/// Puts each strike's new bitmaps in place of the glyphs' old ones; a glyph the strike has no
/// bitmap for gets it at the end, in the order given.
pub fn put_bitmaps(font: &mut Font, changes: Vec<(usize, Vec<StrikeGlyph>)>) {
    let strikes = Arc::make_mut(&mut font.bitmap_strikes);
    for (i, list) in changes {
        let Some(strike) = strikes.get_mut(i) else { continue };
        let order: Vec<String> = list.iter().map(|g| g.glyph.clone()).collect();
        let mut by_name: HashMap<String, StrikeGlyph> = list.into_iter().map(|g| (g.glyph.clone(), g)).collect();
        for g in strike.glyphs.iter_mut() {
            if let Some(new) = by_name.remove(&g.glyph) {
                *g = new;
            }
        }
        for name in order {
            if let Some(g) = by_name.remove(&name) {
                strike.glyphs.push(g);
            }
        }
    }
}
