//! The glyphs that have stem hints or reach into an alignment zone, several on a page: each letter
//! filled, with its stems and the zones as bands of color behind it. The hints and zones are the
//! caller's, in font units.

use std::collections::HashMap;

use crate::font::Face;
use crate::page::{self, Anchor, Document, GlyphStyle, Ink, Item, ShownGlyph};
use crate::{ProofError, ProofOptions};

const COLUMNS: usize = 3;
const ROWS: usize = 4;
const STEM: Ink = Ink::Rgb([0xbf, 0xd4, 0xf4]);
const ZONE: Ink = Ink::Rgb([0xf6, 0xd2, 0x9b]);
/// The thinnest band drawn, in points.
const THIN: f64 = 0.8;
/// How near a glyph's top or bottom is to a zone to reach into it, in font units.
const NEAR: f64 = 0.5;

pub(crate) fn sheet(face: &Face<'_>, doc: &mut Document, options: &ProofOptions, gids: &[u32]) -> Result<(), ProofError> {
    let [x0, y0, w, h] = page::content(options.page_size);
    let (cell_w, cell_h) = (w / COLUMNS as f64, h / ROWS as f64);
    let [sx, sy] = face.scale;
    let zones: Vec<[f64; 2]> =
        options.zones.iter().filter(|z| z.iter().all(|v| v.is_finite())).map(|[a, b]| [a.min(*b) * sy, a.max(*b) * sy]).collect();
    let stems: HashMap<&str, _> = options.stems.iter().map(|g| (g.glyph.as_str(), &g.stems)).collect();
    let mut budget = crate::font::MAX_TOTAL_ELEMENTS;
    let mut items: Vec<Item> = Vec::new();
    let mut at = 0usize;
    for &gid in gids {
        let name = face.name(gid);
        if gid == 0 || name == ".notdef" {
            continue;
        }
        let outline = face.outline(gid, &mut budget)?;
        let Some([_, low, _, high]) = outline.bounds else { continue };
        let own = stems.get(name).map_or(&[][..], |s| s.as_slice());
        let reaches = zones.iter().any(|[a, b]| [low, high].iter().any(|y| *y >= a - NEAR && *y <= b + NEAR));
        if own.is_empty() && !reaches {
            continue;
        }
        if at == COLUMNS * ROWS {
            page::new_page(doc, options.page_size)?.items = std::mem::take(&mut items);
            at = 0;
        }
        let cell = [x0 + (at % COLUMNS) as f64 * cell_w, y0 + (at / COLUMNS) as f64 * cell_h];
        at += 1;
        let [inner_w, inner_h] = [cell_w - 12.0, cell_h - 26.0];
        let em = (face.ascender - face.descender).max(face.upem);
        let scale = (inner_h / em).min(if outline.advance > 0.0 { inner_w / outline.advance } else { f64::INFINITY });
        let left = cell[0] + (cell_w - outline.advance * scale) / 2.0;
        let baseline = cell[1] + 4.0 + face.ascender * scale;
        let clamp_x = |x: f64| x.clamp(cell[0] + 4.0, cell[0] + cell_w - 4.0);
        let clamp_y = |y: f64| y.clamp(cell[1] + 2.0, cell[1] + inner_h + 8.0);
        let across = |a: f64, b: f64, ink: Ink, items: &mut Vec<Item>| {
            let (top, bottom) = (clamp_y(baseline - a.max(b) * scale), clamp_y(baseline - a.min(b) * scale));
            items.push(Item::Band { x: cell[0] + 4.0, y: top, w: cell_w - 8.0, h: (bottom - top).max(THIN), ink });
        };
        for stem in own.iter().filter(|s| s.from.is_finite() && s.to.is_finite()) {
            if stem.horizontal {
                across(stem.from * sy, stem.to * sy, STEM, &mut items);
            } else {
                let (a, b) = (stem.from * sx, stem.to * sx);
                let (from, to) = (clamp_x(left + a.min(b) * scale), clamp_x(left + a.max(b) * scale));
                items.push(Item::Band { x: from, y: cell[1] + 2.0, w: (to - from).max(THIN), h: inner_h + 6.0, ink: STEM });
            }
        }
        for [a, b] in &zones {
            across(*a, *b, ZONE, &mut items);
        }
        let glyph = doc.glyphs.len();
        doc.glyphs.push(ShownGlyph { font: 0, gid, name: name.to_string(), unicode: face.unicode(gid), outline });
        items.push(Item::Glyph { glyph, x: left, y: baseline, scale, style: GlyphStyle::Filled, primary: true });
        let text = page::fit_text(name, 28);
        items.push(Item::Label { x: cell[0] + 4.0, y: cell[1] + cell_h - 8.0, size: 8.0, text, anchor: Anchor::Start, ink: Ink::Faint });
    }
    if items.is_empty() {
        return Err(ProofError::BadOptions("no glyph has stem hints or reaches into an alignment zone".into()));
    }
    page::new_page(doc, options.page_size)?.items = items;
    Ok(())
}
