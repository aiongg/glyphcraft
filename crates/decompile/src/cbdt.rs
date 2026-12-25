//! `CBDT` and `CBLC` colour bitmaps read into iColor layers (`color.open.compiledColorTables`),
//! the inverse of `glyphcraft_compile`'s `CBDT` writer.
//!
//! - Glyph bitmap formats 17 (small metrics, PNG), 18 (big metrics, PNG) and 19 (metrics in the
//!   location table, PNG) are read; any other format (the monochrome ones belong to `EBDT`) is
//!   left out with a warning.
//! - A strike becomes the iColor layers of its size (`crate::bitmap`). The bearing y of a glyph
//!   is the height of the image's top above the baseline, so the image's bottom edge is that
//!   minus the image height.
//! - `sbix` wins when both tables hold a size: the `CBDT` strike of that size is left out, and
//!   the warning says so.
//! - Limits: those of `crate::bitmap` and of the index subtable walk of `crate::strikes`.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use skrifa::raw::tables::bitmap::{BitmapContent, BitmapDataFormat, BitmapLocation, BitmapMetrics, BitmapSize};
use skrifa::raw::tables::cbdt::Cbdt;
use skrifa::raw::tables::cblc::Cblc;
use skrifa::raw::types::Tag;
use skrifa::raw::{FontRef, TableProvider};

use crate::Decompiled;
use crate::bitmap::{Bitmap, BitmapStrike, MAX_BITMAP_BYTES, MAX_BITMAP_STRIKES, attach, size_ok};
use crate::strikes::{Budget, subtable_locations};

/// Reads `CBDT` and `CBLC`, leaving out the sizes in `taken` (those `sbix` already gave layers).
pub(crate) fn import(sfnt: &FontRef, d: &mut Decompiled, taken: &BTreeSet<u16>) {
    let (has_data, has_location) = (sfnt.table_data(Tag::new(b"CBDT")).is_some(), sfnt.table_data(Tag::new(b"CBLC")).is_some());
    if !has_data && !has_location {
        return;
    }
    let (Ok(cblc), Ok(cbdt)) = (sfnt.cblc(), sfnt.cbdt()) else {
        d.warnings.push("the `CBDT` and `CBLC` tables could not both be read: their bitmap color glyphs open with their outlines only".into());
        return;
    };
    let sizes = cblc.bitmap_sizes();
    if sizes.len() > MAX_BITMAP_STRIKES {
        d.warnings.push(format!("the `CBLC` table has {} strikes; only the first {MAX_BITMAP_STRIKES} were read", sizes.len()));
    }
    let glyphs = d.font.glyphs.len();
    let mut budget = Budget::default();
    let mut bytes_left = MAX_BITMAP_BYTES;
    let mut seen = BTreeSet::new();
    let mut strikes = Vec::new();
    for size in sizes.iter().take(MAX_BITMAP_STRIKES) {
        let ppem = u16::from(size.ppem_y());
        if !size_ok(ppem) {
            d.warnings.push(format!("a `CBLC` strike is {ppem} pixels per em, which a layer cannot have; it is left out"));
            continue;
        }
        if taken.contains(&ppem) {
            d.warnings.push(format!("the `CBDT` strike of {ppem} pixels per em is left out: the `sbix` table has the same size, and `sbix` wins"));
            continue;
        }
        if !seen.insert(ppem) {
            d.warnings.push(format!("the `CBLC` table has more than one strike of {ppem} pixels per em; only the first was read"));
            continue;
        }
        match read_strike(&cblc, &cbdt, size, glyphs, &mut budget, &mut bytes_left) {
            Ok((bitmaps, skipped)) => {
                if skipped.count > 0 {
                    d.warnings.push(format!(
                        "`CBDT` strike of {ppem} pixels per em: {} {images} left out (first: {})",
                        skipped.count,
                        skipped.first.as_deref().unwrap_or("unknown"),
                        images =
                            glyphcraft_model::noun(skipped.count, "glyph image could not be used and is", "glyph images could not be used and are")
                    ));
                }
                if !bitmaps.is_empty() {
                    strikes.push(BitmapStrike { ppem, bitmaps });
                }
            }
            Err(why) => d.warnings.push(format!("the `CBDT` strike of {ppem} pixels per em is left out: {why}")),
        }
    }
    attach(d, "cbdt", strikes);
}

#[derive(Default)]
struct Skipped {
    count: usize,
    first: Option<String>,
}

impl Skipped {
    fn note(&mut self, gid: u16, why: String) {
        self.count += 1;
        self.first.get_or_insert_with(|| format!("glyph {gid}: {why}"));
    }
}

fn read_strike(
    cblc: &Cblc<'_>,
    cbdt: &Cbdt<'_>,
    size: &BitmapSize,
    glyphs: usize,
    budget: &mut Budget,
    bytes_left: &mut usize,
) -> Result<(Vec<Bitmap>, Skipped), String> {
    let list = size.index_subtable_list(cblc.offset_data()).map_err(|e| format!("its index subtables cannot be read ({e})"))?;
    let mut locations: HashMap<u16, BitmapLocation> = HashMap::new();
    let mut order: Vec<u16> = Vec::new();
    for record in list.index_subtable_records() {
        budget.entry().map_err(|e| e.message())?;
        let sub = record.index_subtable(list.offset_data()).map_err(|e| format!("an index subtable cannot be read ({e})"))?;
        let (first, last) = (record.first_glyph_index().to_u16(), record.last_glyph_index().to_u16());
        for (gid, location) in subtable_locations(&sub, first, last, size.bit_depth(), budget).map_err(|e| e.message())? {
            if location.data_size > 0 && !locations.contains_key(&gid) {
                order.push(gid);
                locations.insert(gid, location);
            }
        }
    }
    let mut skipped = Skipped::default();
    let mut bitmaps = Vec::new();
    for gid in order {
        let Some(location) = locations.get(&gid) else { continue };
        if usize::from(gid) >= glyphs {
            skipped.note(gid, "the font has no such glyph".into());
            continue;
        }
        let image = match cbdt.data(location) {
            Ok(i) => i,
            Err(e) => {
                skipped.note(gid, format!("its record cannot be read ({e})"));
                continue;
            }
        };
        let BitmapContent::Data(BitmapDataFormat::Png, png) = image.content else {
            skipped.note(gid, format!("its image format {} is not a PNG format", location.format));
            continue;
        };
        let (bearing_x, bearing_y, height) = match &image.metrics {
            BitmapMetrics::Small(m) => (i32::from(m.bearing_x()), i32::from(m.bearing_y()), i32::from(m.height())),
            BitmapMetrics::Big(m) => (i32::from(m.hori_bearing_x()), i32::from(m.hori_bearing_y()), i32::from(m.height())),
        };
        if png.len() > *bytes_left {
            return Err(format!("the images take more than {MAX_BITMAP_BYTES} bytes"));
        }
        match Bitmap::new(gid, bearing_x, bearing_y - height, Arc::from(png)) {
            Ok(b) => {
                *bytes_left -= png.len();
                bitmaps.push(b);
            }
            Err(why) => skipped.note(gid, why),
        }
    }
    bitmaps.sort_by_key(|b| b.gid);
    Ok((bitmaps, skipped))
}

#[cfg(test)]
pub(crate) mod tests;
