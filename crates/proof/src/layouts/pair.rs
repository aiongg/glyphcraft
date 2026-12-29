//! The same words in two fonts, in two columns from large to small, with the names of the fonts at
//! the foot.

use super::spot::Glyphs;
use crate::font::Face;
use crate::page::{self, Anchor, Document, GlyphStyle, Ink, Item};
use crate::shape::{Placed, Shaper};
use crate::{ProofError, ProofOptions};

/// The sizes when none are given, in points.
const SIZES: [f64; 7] = [36.0, 28.0, 22.0, 18.0, 14.0, 11.0, 9.0];
/// Between the columns, and the room of the names at the foot, in points.
const BETWEEN: f64 = 18.0;
const FOOT: f64 = 20.0;
/// Most characters of the words that are set.
const MOST: usize = 400;

pub(crate) fn sheet(faces: &[Face<'_>], doc: &mut Document, options: &ProofOptions, sizes: &[f64], text: &str) -> Result<(), ProofError> {
    let [Some(left), Some(right)] = [faces.first(), faces.get(1)] else {
        return Err(ProofError::BadOptions("this sheet takes two fonts".into()));
    };
    let words: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(MOST).collect();
    if words.trim().is_empty() {
        return Err(ProofError::BadOptions("there is no text to set".into()));
    }
    let [x0, y0, w, h] = page::content(options.page_size);
    let column = ((w - BETWEEN) / 2.0).max(1.0);
    let fonts = [left, right];
    let shapers = fonts.map(|face| Shaper::new(face, options, false));
    let mut glyphs = Glyphs::new(doc);
    let mut items: Vec<Item> = Vec::new();
    let bottom = y0 + h - FOOT;
    // With a line at the foot the page moves up by the room of the title line: the names stay at the foot.
    let names_at = y0 + h + options.foot.as_ref().map_or(0.0, |_| page::HEADER);
    let names = |items: &mut Vec<Item>| {
        for (n, face) in fonts.iter().enumerate() {
            let x = x0 + n as f64 * (column + BETWEEN);
            let text = format!("{} {}", face.family, face.style);
            items.push(Item::Label { x, y: names_at, size: 8.0, text, anchor: Anchor::Start, ink: Ink::Faint });
        }
    };
    let mut top = y0;
    let sizes = if sizes.len() > 1 { sizes } else { &SIZES[..] };
    for &size in sizes {
        let height = size * 1.45 + 6.0;
        if top + height > bottom && top > y0 {
            names(&mut items);
            page::new_page(doc, options.page_size)?.items = std::mem::take(&mut items);
            top = y0;
        }
        for (n, (face, shaper)) in fonts.iter().zip(&shapers).enumerate() {
            let scale = size / face.upem;
            let line = shaper.line(&words).unwrap_or_else(|| {
                words
                    .chars()
                    .map(|c| {
                        let gid = face.glyph_for(c).unwrap_or(0);
                        Placed { gid, advance: face.char_advance(c) * face.scale[0], dx: 0.0, dy: 0.0 }
                    })
                    .collect()
            });
            let start = x0 + n as f64 * (column + BETWEEN);
            let mut pen = 0.0;
            for g in line {
                if pen + g.advance * scale > column {
                    break;
                }
                let glyph = glyphs.get_in(n, face, doc, g.gid)?;
                let (x, y) = (start + pen + g.dx * scale, top + size * 1.1 - g.dy * scale);
                items.push(Item::Glyph { glyph, x, y, scale, style: GlyphStyle::Filled, primary: true });
                pen += g.advance * scale;
            }
        }
        top += height;
        items.push(Item::Line { from: [x0, top - 3.0], to: [x0 + w, top - 3.0], ink: Ink::Guide });
    }
    names(&mut items);
    page::new_page(doc, options.page_size)?.items = items;
    Ok(())
}
