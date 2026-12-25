//! Bitmap strikes beside UFO sources (H9.strike.1).
//!
//! A UFO 3 holds each strike in [`DIR`] as `<label>.bdf` (`12.bdf`, `12@4.bdf` for a grey one),
//! for other programs, and `<label>.json`, the strike exactly as the model holds it (composite
//! bitmaps and the values BDF cannot leave out included) with a checksum of the BDF. While the
//! checksum matches, the JSON is what opens; a BDF another program wrote or changed is read in
//! its place. A designspace keeps them in the default master's UFO.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_io_bitmap::{BitmapFont, MAX_FILE_BYTES};
use glyphcraft_model::Font;
use glyphcraft_model::strike::{BitmapStrike, MAX_STRIKES};
use serde::{Deserialize, Serialize};

use super::bitmap_font::{strike_glyph, strike_of};
use crate::cmd::bitmap_strikes::to_bitmap_font;

/// The strikes' folder, relative to a UFO.
pub(super) const DIR: &str = "data/com.glyphcraft.bitmapStrikes/";

/// Largest `.json` record read.
const MAX_RECORD_BYTES: usize = 64 << 20;

#[derive(Serialize, Deserialize)]
struct Record {
    /// [`checksum`] of the BDF written with the record; `None` when none could be written.
    bdf: Option<u64>,
    strike: BitmapStrike,
}

/// FNV-1a, 64 bits: tells whether a BDF is still the one GlyphCraft wrote.
fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// The files that hold `font`'s strikes, by their path in a UFO, and the strikes something of
/// which could not be written, each with why. A UFO 2 has no `data` folder: nothing.
pub(crate) fn files(font: &Font) -> (BTreeMap<String, Vec<u8>>, Vec<String>) {
    let (mut out, mut lost) = (BTreeMap::new(), Vec::new());
    if font.source.ufo_version == Some(2) {
        return (out, lost);
    }
    for strike in font.bitmap_strikes.iter() {
        let label = strike.label();
        let bdf = strike.flattened().and_then(|flat| {
            let text = glyphcraft_io_bitmap::write_bdf(&to_bitmap_font(font, flat.as_ref().unwrap_or(strike))).map_err(|e| e.to_string())?;
            if text.len() > MAX_FILE_BYTES { Err(format!("larger than {MAX_FILE_BYTES} bytes")) } else { Ok(text.into_bytes()) }
        });
        let sum = match bdf {
            Ok(bytes) => {
                let sum = checksum(&bytes);
                out.insert(format!("{DIR}{label}.bdf"), bytes);
                Some(sum)
            }
            Err(e) => {
                lost.push(format!("strike {label}: no BDF file for other programs ({e})"));
                None
            }
        };
        match serde_json::to_vec(&Record { bdf: sum, strike: strike.clone() }) {
            Ok(bytes) if bytes.len() <= MAX_RECORD_BYTES => {
                out.insert(format!("{DIR}{label}.json"), bytes);
            }
            _ => lost.push(format!("strike {label}: too large to be kept exactly")),
        }
    }
    (out, lost)
}

/// Moves the strikes among the files of the UFO or designspace just read into `font`. A file that
/// cannot be read stays among [`Font::files`], with a warning, and is saved back as it is.
pub(super) fn take(font: &mut Font, warnings: &mut Vec<String>) {
    // (which UFO, file stem) → the paths of its `.bdf` and `.json`.
    let mut found: BTreeMap<(String, String), [Option<String>; 2]> = BTreeMap::new();
    for path in font.files.0.keys() {
        let (ufo, rest) = if path.starts_with(DIR) {
            ("", path.as_str())
        } else {
            match path.find(&format!("/{DIR}")) {
                Some(at) => path.split_at(at + 1),
                None => continue,
            }
        };
        let Some(name) = rest.strip_prefix(DIR) else { continue };
        let (stem, kind) = match (name.strip_suffix(".bdf"), name.strip_suffix(".json")) {
            (Some(stem), _) => (stem, 0),
            (_, Some(stem)) => (stem, 1),
            _ => continue,
        };
        if let Some(slot) = found.entry((ufo.to_string(), stem.to_string())).or_default().get_mut(kind) {
            *slot = Some(path.clone());
        }
    }
    if found.is_empty() {
        return;
    }
    // The default master's UFO speaks first.
    let first = font
        .default_master()
        .ok()
        .and_then(|m| m.extra.get(glyphcraft_model::Family::Designspace, "filename"))
        .and_then(glyphcraft_model::plist::Value::as_str)
        .map(|f| format!("{f}/"));
    let mut order: Vec<_> = found.into_iter().collect();
    order.sort_by_key(|((ufo, _), _)| Some(ufo) != first.as_ref());

    let mut strikes: Vec<BitmapStrike> = Vec::new();
    let mut used = BTreeSet::new();
    for ((ufo, stem), paths) in order {
        let shown = format!("{ufo}{DIR}{stem}");
        let [bdf, record] = paths.each_ref().map(|p| p.as_ref().and_then(|p| font.files.0.get(p)));
        match read(font, &shown, bdf.map(|b| &**b), record.map(|b| &**b), warnings) {
            Ok(Some(strike)) => {
                if strikes.iter().any(|s| s.ppem == strike.ppem && s.depth == strike.depth) {
                    warnings.push(format!("{shown}: a second copy of strike {}, which is not kept", strike.label()));
                } else if strikes.len() >= MAX_STRIKES {
                    warnings.push(format!("{shown}: a font holds at most {MAX_STRIKES} strikes; the file is kept as it is"));
                    continue;
                } else {
                    strikes.push(strike);
                }
            }
            Ok(None) => {}
            Err(e) => {
                warnings.push(format!("{shown}: {e}; the files are kept as they are"));
                continue;
            }
        }
        used.extend(paths.into_iter().flatten());
    }
    strikes.sort_by_key(|s| (s.ppem, s.depth));
    let before = std::mem::replace(&mut font.bitmap_strikes, Arc::new(strikes));
    if let Err(e) = font.check() {
        font.bitmap_strikes = before;
        warnings.push(format!("the bitmap strikes were not read: {e}; their files are kept as they are"));
        return;
    }
    Arc::make_mut(&mut font.files).0.retain(|path, _| !used.contains(path));
}

/// The strike one pair of files holds; `None` when another program removed it (its BDF).
fn read(font: &Font, shown: &str, bdf: Option<&[u8]>, record: Option<&[u8]>, warnings: &mut Vec<String>) -> Result<Option<BitmapStrike>, String> {
    let record: Option<Result<Record, String>> = record.map(|bytes| {
        if bytes.len() > MAX_RECORD_BYTES {
            return Err("the record is too large".to_string());
        }
        serde_json::from_slice(bytes).map_err(|e| format!("the record does not read: {e}"))
    });
    let mut strike = match (record, bdf) {
        (Some(Ok(r)), None) if r.bdf.is_none() => r.strike,
        (Some(Ok(r)), None) => {
            warnings.push(format!("{shown}.bdf was removed, so strike {} was dropped", r.strike.label()));
            return Ok(None);
        }
        (Some(Ok(r)), Some(bytes)) if r.bdf == Some(checksum(bytes)) => r.strike,
        (record, Some(bytes)) => {
            let file = glyphcraft_io_bitmap::read_bdf(bytes).map_err(|e| e.to_string())?;
            warnings.extend(file.warnings.iter().map(|w| format!("{shown}.bdf: {w}")));
            match record {
                Some(Ok(r)) if r.strike.glyphs.iter().any(|g| !g.references.is_empty()) => {
                    warnings.push(format!("{shown}.bdf was changed by another program: its composite bitmaps are now plain ones"));
                }
                Some(Err(e)) => {
                    warnings.push(format!("{shown}.json: {e}; the strike was read from the BDF file, in which composite bitmaps are plain ones"));
                }
                _ => {}
            }
            from_bdf(font, shown, &file.font, warnings)
        }
        (Some(Err(e)), None) => return Err(e),
        (None, None) => return Ok(None),
    };

    // Glyphs another program removed or renamed, and what draws them.
    let had = strike.glyphs.len();
    strike.glyphs.retain(|g| font.glyph(&g.glyph).is_some());
    let gone = had.saturating_sub(strike.glyphs.len());
    if gone > 0 {
        warnings.push(format!(
            "{shown}: {gone} {bitmaps} dropped",
            bitmaps = glyphcraft_model::noun(gone, "bitmap of a glyph the font no longer has was", "bitmaps of glyphs the font no longer has were")
        ));
        let kept: HashSet<String> = strike.glyphs.iter().map(|g| g.glyph.clone()).collect();
        let mut cut = 0usize;
        for g in &mut strike.glyphs {
            let before = g.references.len();
            g.references.retain(|r| kept.contains(&r.glyph));
            cut += before.saturating_sub(g.references.len());
        }
        if cut > 0 {
            warnings.push(format!(
                "{shown}: {cut} {references} dropped",
                references = glyphcraft_model::noun(cut, "reference to those bitmaps was", "references to those bitmaps were")
            ));
        }
    }
    strike.check()?;
    Ok(Some(strike))
}

/// The strike of a BDF file, each bitmap on the glyph of its name, else of its code.
fn from_bdf(font: &Font, shown: &str, file: &BitmapFont, warnings: &mut Vec<String>) -> BitmapStrike {
    let mut by_code: HashMap<u32, &str> = HashMap::new();
    if file.codes_are_unicode() {
        for g in font.glyphs.iter() {
            for u in &g.unicodes {
                by_code.entry(*u).or_insert(g.name.as_str());
            }
        }
    }
    let mut strike = strike_of(file);
    let mut taken = HashSet::new();
    let mut left_out = 0usize;
    for g in &file.glyphs {
        let name = font.glyph(&g.name).map(|f| f.name.as_str()).or_else(|| g.encoding.and_then(|c| by_code.get(&c).copied()));
        match name {
            Some(name) if g.bitmap.depth == file.depth && taken.insert(name) => strike.glyphs.push(strike_glyph(name.to_string(), g)),
            _ => left_out += 1,
        }
    }
    if left_out > 0 {
        warnings.push(format!(
            "{shown}.bdf: {left_out} {bitmaps} dropped",
            bitmaps = glyphcraft_model::noun(left_out, "bitmap matches no glyph of its own and was", "bitmaps match no glyph of their own and were")
        ));
    }
    strike
}
