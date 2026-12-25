//! `sbix` colour bitmaps read into iColor layers (`color.open.compiledColorTables`), the
//! inverse of `glyphcraft_compile`'s `sbix` writer.
//!
//! - Each strike becomes the iColor layers of its size (`crate::bitmap`). The strike's `ppi` is
//!   not kept: the export writes 72.
//! - `png `, `jpg ` and `tiff` images are kept as read, but a JPEG or TIFF image that states an
//!   orientation becomes a PNG of its stored pixels: renderers draw those, and a layer's image is
//!   turned as its orientation says. At most [`MAX_PIXELS`] pixels of a strike are read so.
//!   A `dupe` record takes the image of the
//!   glyph it names, with its own origin offsets. Any other graphic type (`pdf `, `mask`, an
//!   unknown one) is left out, and the warning names it, as the export takes only the first
//!   three.
//! - Limits: [`MAX_BITMAP_STRIKES`] strikes, sizes from 1 to 4,096 pixels per em, and
//!   [`MAX_BITMAP_BYTES`] of image data over the table. A strike or glyph record that cannot be
//!   read is left out with a warning; nothing else changes.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use glyphcraft_imagery::{MAX_PIXELS, decode_rgba_as_stored, is_turned, sniff, to_png};
use skrifa::raw::tables::sbix::{Sbix, Strike};
use skrifa::raw::types::{GlyphId, Tag};
use skrifa::raw::{FontRef, TableProvider};

use crate::Decompiled;
use crate::bitmap::{Bitmap, BitmapStrike, MAX_BITMAP_BYTES, MAX_BITMAP_STRIKES, attach, size_ok};

/// Reads the `sbix` table of `sfnt`, if there is one. Returns the sizes that got layers.
pub(crate) fn import(sfnt: &FontRef, d: &mut Decompiled) -> BTreeSet<u16> {
    if sfnt.table_data(Tag::new(b"sbix")).is_none() {
        return BTreeSet::new();
    }
    match sfnt.sbix() {
        Ok(sbix) => read_table(&sbix, d),
        Err(e) => {
            d.warnings.push(format!("the `sbix` table could not be read ({e}): its bitmap color glyphs open with their outlines only"));
            BTreeSet::new()
        }
    }
}

fn read_table(sbix: &Sbix<'_>, d: &mut Decompiled) -> BTreeSet<u16> {
    let count = usize::try_from(sbix.num_strikes()).unwrap_or(usize::MAX);
    if count > MAX_BITMAP_STRIKES {
        d.warnings.push(format!("the `sbix` table has {count} strikes; only the first {MAX_BITMAP_STRIKES} were read"));
    }
    let glyphs = d.font.glyphs.len().min(usize::from(u16::MAX) + 1);
    let mut budget = MAX_BITMAP_BYTES;
    let mut sizes = BTreeSet::new();
    let mut strikes = Vec::new();
    for i in 0..count.min(MAX_BITMAP_STRIKES) {
        let strike = match sbix.strikes().get(i) {
            Ok(s) => s,
            Err(e) => {
                d.warnings.push(format!("strike {i} of the `sbix` table could not be read ({e}); it is left out"));
                continue;
            }
        };
        let ppem = strike.ppem();
        if !size_ok(ppem) {
            d.warnings.push(format!("strike {i} of the `sbix` table is {ppem} pixels per em, which a layer cannot have; it is left out"));
            continue;
        }
        if !sizes.insert(ppem) {
            d.warnings.push(format!("the `sbix` table has more than one strike of {ppem} pixels per em; only the first was read"));
            continue;
        }
        let (bitmaps, problems) = read_strike(&strike, glyphs, &mut budget);
        for p in problems.messages(ppem) {
            d.warnings.push(p);
        }
        if !bitmaps.is_empty() {
            strikes.push(BitmapStrike { ppem, bitmaps });
        }
    }
    attach(d, "sbix", strikes)
}

/// What went wrong in one strike, counted so the warnings stay short.
#[derive(Default)]
struct Problems {
    /// Records that could not be read or hold no usable image, with the first reason.
    unusable: usize,
    first: Option<String>,
    /// Graphic types read as images of no kind this app keeps, with how many records.
    other_types: BTreeMap<String, usize>,
    /// The byte limit stopped the strike here.
    over_budget: bool,
}

impl Problems {
    fn note(&mut self, gid: usize, why: String) {
        self.unusable += 1;
        self.first.get_or_insert_with(|| format!("glyph {gid}: {why}"));
    }

    fn messages(&self, ppem: u16) -> Vec<String> {
        let mut out = Vec::new();
        if self.unusable > 0 {
            out.push(format!(
                "`sbix` strike of {ppem} pixels per em: {} {records} left out (first: {})",
                self.unusable,
                self.first.as_deref().unwrap_or("unknown"),
                records = glyphcraft_model::noun(self.unusable, "glyph record could not be used and is", "glyph records could not be used and are")
            ));
        }
        if !self.other_types.is_empty() {
            let list: Vec<String> = self.other_types.iter().map(|(t, n)| format!("`{}` ×{n}", t.trim_end())).collect();
            out.push(format!(
                "`sbix` strike of {ppem} pixels per em: images of graphic types this app does not keep are left out ({})",
                list.join(", ")
            ));
        }
        if self.over_budget {
            out.push(format!(
                "the `sbix` images take more than {MAX_BITMAP_BYTES} bytes: the strike of {ppem} pixels per em is cut off at that limit"
            ));
        }
        out
    }
}

/// The image `data` of a record, which a renderer draws as its pixels are stored: one that states
/// an orientation becomes a PNG of those pixels, taken from the `left` pixels.
fn as_drawn(data: &[u8], left: &mut u64) -> Result<Arc<[u8]>, String> {
    if !is_turned(data) {
        return Ok(Arc::from(data));
    }
    let unread = |e| format!("its image cannot be read: {e}");
    let info = sniff(data).map_err(unread)?;
    let pixels = u64::from(info.width) * u64::from(info.height);
    *left = left.checked_sub(pixels).ok_or("its turned image is past the pixel limit of the strike")?;
    let png = decode_rgba_as_stored(data, pixels).and_then(|image| to_png(&image)).map_err(unread)?;
    Ok(png.into())
}

fn read_strike(strike: &Strike<'_>, glyphs: usize, budget: &mut usize) -> (Vec<Bitmap>, Problems) {
    let mut problems = Problems::default();
    let mut bitmaps: Vec<Bitmap> = Vec::new();
    // `dupe` records: glyph, the glyph whose image it shares, origin offsets.
    let mut dupes: Vec<(u16, u16, i32, i32)> = Vec::new();
    let mut turned_pixels = MAX_PIXELS;
    for gid in 0..glyphs {
        let Ok(id) = u16::try_from(gid) else { break };
        let record = match strike.glyph_data(GlyphId::new(u32::from(id))) {
            Ok(Some(r)) => r,
            Ok(None) => continue,
            Err(e) => {
                problems.note(gid, format!("its record cannot be read ({e})"));
                continue;
            }
        };
        let (x, y) = (i32::from(record.origin_offset_x()), i32::from(record.origin_offset_y()));
        let kind = record.graphic_type();
        let data = record.data();
        if kind == Tag::new(b"dupe") {
            match data.get(..2).and_then(|b| <[u8; 2]>::try_from(b).ok()) {
                Some(b) => dupes.push((id, u16::from_be_bytes(b), x, y)),
                None => problems.note(gid, "its `dupe` record has no glyph id".into()),
            }
            continue;
        }
        if kind != Tag::new(b"png ") && kind != Tag::new(b"jpg ") && kind != Tag::new(b"tiff") {
            *problems.other_types.entry(String::from_utf8_lossy(&kind.to_be_bytes()).into_owned()).or_default() += 1;
            continue;
        }
        if data.len() > *budget {
            problems.over_budget = true;
            break;
        }
        match as_drawn(data, &mut turned_pixels).and_then(|image| Bitmap::new(id, x, y, image)) {
            Ok(b) => {
                *budget -= data.len();
                bitmaps.push(b);
            }
            Err(why) => problems.note(gid, why),
        }
    }
    let mut images: HashMap<u16, Arc<[u8]>> = bitmaps.iter().map(|b| (b.gid, Arc::clone(&b.data))).collect();
    for (gid, of, x, y) in dupes {
        let source = images.get(&of).cloned();
        match source.map(|data| Bitmap::new(gid, x, y, data)) {
            Some(Ok(b)) => {
                images.insert(gid, Arc::clone(&b.data));
                bitmaps.push(b);
            }
            Some(Err(why)) => problems.note(usize::from(gid), why),
            None => problems.note(usize::from(gid), format!("its `dupe` record names glyph {of}, which has no image in the strike")),
        }
    }
    bitmaps.sort_by_key(|b| b.gid);
    (bitmaps, problems)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod orientation_tests {
    use super::*;

    /// A grey baseline JPEG stored as 16 × 8 pixels whose Exif data states `orientation`.
    fn photo(orientation: u8) -> Vec<u8> {
        let mut b = vec![0xFF, 0xD8, 0xFF, 0xE1, 0, 34];
        b.extend(b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01");
        b.extend([0, orientation, 0, 0, 0, 0, 0, 0]);
        b.extend([0xFF, 0xDB, 0, 0x43, 0]);
        b.extend([1; 64]);
        b.extend([0xFF, 0xC0, 0, 11, 8, 0, 8, 0, 16, 1, 1, 0x11, 0]);
        b.extend([0xFF, 0xC4, 0, 21, 0x00, 1, 1]);
        b.extend([0; 14]);
        b.extend([0, 10]);
        b.extend([0xFF, 0xC4, 0, 20, 0x10, 1]);
        b.extend([0; 15]);
        b.push(0);
        b.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0]);
        b.extend([0x2C, 0x81, 0xFF, 0xD9]);
        b
    }

    #[test]
    fn a_turned_jpeg_opens_as_the_pixels_a_renderer_draws() {
        let mut left = 16 * 8;
        assert_eq!(*as_drawn(&photo(1), &mut left).unwrap(), *photo(1));
        assert_eq!(left, 16 * 8);
        let png = as_drawn(&photo(6), &mut left).unwrap();
        let info = sniff(&png).unwrap();
        assert_eq!((info.width, info.height, is_turned(&png), left), (16, 8, false, 0));
        assert!(as_drawn(&photo(6), &mut left).is_err(), "past the pixel limit");
    }
}
