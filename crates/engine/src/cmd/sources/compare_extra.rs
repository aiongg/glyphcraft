//! The bitmap strikes of `font.compareGlyphs` (H.cli.11), compared in the fonts as opened.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use glyphcraft_model::{BitmapStrike, Font, StrikeGlyph};
use serde_json::{Value, json};

use crate::Result;

/// Bitmap differences, strike by strike (matched by pixels per em and bits per pixel), then glyph
/// by glyph (matched by name): `strikeOnlyInA`/`strikeOnlyInB` for a strike one font lacks,
/// `onlyInA`/`onlyInB` for a glyph bitmap one strike lacks, `pixels` when the images or their
/// placement differ, `advance` when only the advance does.
pub(super) fn compare_bitmaps(a: &Font, b: &Font) -> Result<Vec<Value>> {
    let key = |s: &BitmapStrike| (s.ppem, s.depth);
    let sa: BTreeMap<(u16, u8), &BitmapStrike> = a.bitmap_strikes.iter().map(|s| (key(s), s)).collect();
    let sb: BTreeMap<(u16, u8), &BitmapStrike> = b.bitmap_strikes.iter().map(|s| (key(s), s)).collect();
    let keys: BTreeSet<(u16, u8)> = sa.keys().chain(sb.keys()).copied().collect();
    let mut out = Vec::new();
    for k @ (ppem, depth) in keys {
        let entry = |glyph: Option<&str>, difference: &str| json!({ "glyph": glyph, "ppem": ppem, "depth": depth, "difference": difference });
        let (x, y) = match (sa.get(&k), sb.get(&k)) {
            (Some(x), Some(y)) => (flat(x)?, flat(y)?),
            (Some(_), None) => {
                out.push(entry(None, "strikeOnlyInA"));
                continue;
            }
            _ => {
                out.push(entry(None, "strikeOnlyInB"));
                continue;
            }
        };
        let gx: BTreeMap<&str, &StrikeGlyph> = x.glyphs.iter().map(|g| (g.glyph.as_str(), g)).collect();
        let gy: HashMap<&str, &StrikeGlyph> = y.glyphs.iter().map(|g| (g.glyph.as_str(), g)).collect();
        for (name, p) in &gx {
            match gy.get(name) {
                None => out.push(entry(Some(name), "onlyInA")),
                Some(q) if (p.width, p.height, p.left, p.bottom, &p.data) != (q.width, q.height, q.left, q.bottom, &q.data) => {
                    out.push(entry(Some(name), "pixels"));
                }
                Some(q) if p.advance != q.advance => out.push(entry(Some(name), "advance")),
                Some(_) => {}
            }
        }
        let only_b: BTreeSet<&str> = gy.keys().filter(|n| !gx.contains_key(*n)).copied().collect();
        out.extend(only_b.into_iter().map(|name| entry(Some(name), "onlyInB")));
    }
    Ok(out)
}

/// The strike with its references drawn in, so a bitmap drawn from parts and the same pixels
/// drawn in place compare equal.
fn flat(s: &BitmapStrike) -> Result<std::borrow::Cow<'_, BitmapStrike>> {
    match s.flattened().map_err(|e| crate::EngineError::Interaction(format!("the {} pixel strike cannot be compared: {e}", s.ppem)))? {
        Some(f) => Ok(std::borrow::Cow::Owned(f)),
        None => Ok(std::borrow::Cow::Borrowed(s)),
    }
}
