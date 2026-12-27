//! Import kerning from a legacy metrics file beside a Type 1 font: AFM (through the M5 reader in
//! `glyphcraft_spacing::afm`) or PFM (`glyphcraft_spacing::pfm`). Rows: `file.importMetricsFile`,
//! `pfm`.
//!
//! The pairs merge into the left-to-right kerning of each named master as glyph–glyph pairs, as
//! one undo step. AFM names glyphs; PFM gives character codes, which are found in the font by the
//! Unicode values its character set gives them, and its amounts are scaled from the file's units
//! per em to the font's. Pairs naming a glyph or code the font lacks are left out and listed.
//!
//! Opening a Type 1 font reads the AFM or PFM beside it the same way ([`import_beside`]): rows
//! `type1` and `pfm`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::pairs::{self, NewPair};
use glyphcraft_spacing::kerning::{Direction, Side};
use glyphcraft_spacing::kerning_text::VALUE_RANGE;
use glyphcraft_spacing::{afm, pfm, round_half_up};
use serde_json::Value;

use super::*;
use crate::params::Params;

/// Most unknown glyph names or codes listed in a result.
const MAX_REPORTED: usize = 1000;

pub fn clip(text: &str) -> String {
    text.chars().take(200).collect()
}

pub fn load(path: &str) -> Result<Vec<u8>> {
    crate::io::read_file(std::path::Path::new(path))
}

/// The pairs a file gives, mapped to the font's glyphs.
pub struct Plan {
    pub format: &'static str,
    pub face: Option<String>,
    pub in_file: usize,
    pub pairs: Vec<NewPair>,
    pub unknown_glyphs: Vec<String>,
    pub unknown_codes: Vec<u8>,
}

pub fn plan(p: &Params, font: &Font, bytes: &[u8]) -> Result<Plan> {
    if pfm::sniff(bytes) {
        let doc = pfm::read(bytes).map_err(|e| p.bad(format!("`path` (PFM): {e}")))?;
        return plan_pfm(p, font, &doc);
    }
    let text = match std::str::from_utf8(bytes) {
        Ok(t) => std::borrow::Cow::Borrowed(t),
        // Older AFM files are Latin-1.
        Err(_) => std::borrow::Cow::Owned(bytes.iter().map(|&b| char::from(b)).collect::<String>()),
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    if !afm::sniff(text) {
        return Err(p.bad("`path` is neither an AFM file (it starts with StartFontMetrics) nor a PFM file"));
    }
    let doc = afm::read(text).map_err(|e| p.bad(format!("`path` (AFM): {e}")))?;
    let mut out = Plan {
        format: "afm",
        face: doc.font_name.clone(),
        in_file: doc.pairs.len(),
        pairs: Vec::new(),
        unknown_glyphs: Vec::new(),
        unknown_codes: Vec::new(),
    };
    let mut seen = HashSet::new();
    for k in &doc.pairs {
        let mut known = true;
        for name in [&k.left, &k.right] {
            // A name starting with `@` would be stored as a group.
            if name.starts_with('@') || font.glyph(name).is_none() {
                known = false;
                if out.unknown_glyphs.len() < MAX_REPORTED && seen.insert(name.clone()) {
                    out.unknown_glyphs.push(name.clone());
                }
            }
        }
        if known {
            out.pairs.push(NewPair { left: Side::Glyph(k.left.clone()), right: Side::Glyph(k.right.clone()), value: k.value });
        }
    }
    Ok(out)
}

fn plan_pfm(p: &Params, font: &Font, doc: &pfm::Pfm) -> Result<Plan> {
    let mut by_unicode: HashMap<u32, &str> = HashMap::new();
    for g in font.glyphs.iter() {
        for u in &g.unicodes {
            by_unicode.entry(*u).or_insert(g.name.as_str());
        }
    }
    let glyph = |code: u8| pfm::unicodes(doc.char_set, code).into_iter().find_map(|u| by_unicode.get(&u).copied());
    let scale = f64::from(font.units_per_em) / f64::from(doc.units());
    let mut out = Plan {
        format: "pfm",
        face: doc.face.clone(),
        in_file: doc.pairs.len(),
        pairs: Vec::new(),
        unknown_glyphs: Vec::new(),
        unknown_codes: Vec::new(),
    };
    let mut seen = HashSet::new();
    for k in &doc.pairs {
        let (left, right) = (glyph(k.first), glyph(k.second));
        for (code, found) in [(k.first, left), (k.second, right)] {
            if found.is_none() && seen.insert(code) {
                out.unknown_codes.push(code);
            }
        }
        let (Some(left), Some(right)) = (left, right) else { continue };
        let value = round_half_up(f64::from(k.value) * scale);
        if !VALUE_RANGE.contains(&value) {
            return Err(p.bad(format!(
                "the pair of codes {} and {} is {value} {units} at the font's units per em; kerning values run from {} to {}",
                k.first,
                k.second,
                VALUE_RANGE.start(),
                VALUE_RANGE.end(),
                units = glyphcraft_model::noun(value, "unit", "units")
            )));
        }
        out.pairs.push(NewPair { left: Side::Glyph(left.to_string()), right: Side::Glyph(right.to_string()), value });
    }
    out.unknown_codes.sort_unstable();
    Ok(out)
}

/// The AFM, else the PFM, beside the font at `path`: the same name with that extension in either
/// letter case, a regular file the read roots allow.
fn companion(path: &std::path::Path) -> Option<std::path::PathBuf> {
    for ext in ["afm", "AFM", "pfm", "PFM"] {
        let candidate = path.with_extension(ext);
        if candidate == path || !candidate.is_file() || crate::file_access::check_read(&candidate).is_err() {
            continue;
        }
        return Some(candidate);
    }
    None
}

/// Reads the AFM or PFM beside the Type 1 font at `path` into the default master of `font`, the
/// font just read from `path`: its kerning pairs as glyph pairs, as `file.importMetricsFile`
/// reads them. Widths and other data in the file are ignored, so the font's own win. Returns the
/// file's name when one was read; a file that cannot be read or names glyphs the font lacks is
/// reported in `warnings` and does not stop the font from opening.
pub(crate) fn import_beside(path: &std::path::Path, font: &mut Font, warnings: &mut Vec<String>) -> Option<String> {
    let file = companion(path)?;
    let name = file.file_name()?.to_string_lossy().into_owned();
    let skipped = |why: String, warnings: &mut Vec<String>| {
        warnings.push(format!("the metrics file `{}` beside the font was not read: {why}", clip(&name)));
    };
    let params = Params::new("file.open", &Value::Null).ok()?;
    let bytes = match load(file.to_str()?) {
        Ok(b) => b,
        Err(e) => {
            skipped(e.to_string(), warnings);
            return None;
        }
    };
    let plan = match plan(&params, font, &bytes) {
        Ok(plan) => plan,
        Err(e) => {
            let why = match e {
                crate::EngineError::BadParams { message, .. } => message,
                other => other.to_string(),
            };
            skipped(why, warnings);
            return None;
        }
    };
    let master = font.default_master().ok()?.id.clone();
    let direction = Direction::Ltr;
    let paste = pairs::plan_paste(font, direction, &master, &plan.pairs);
    if !paste.added.is_empty() || !paste.conflicts.is_empty() {
        pairs::apply_paste(direction.table_mut(Arc::make_mut(&mut font.kerning)), direction, &master, &plan.pairs, &paste, true);
    }
    let missing = plan.unknown_glyphs.len() + plan.unknown_codes.len();
    if missing > 0 {
        warnings.push(format!(
            "{missing} {glyphs} of the kerning in `{}` {are} pairs were left out",
            clip(&name),
            glyphs = glyphcraft_model::noun(missing, "glyph or code", "glyphs or codes"),
            are = glyphcraft_model::noun(missing, "is not in the font, so its", "are not in the font, so their")
        ));
    }
    Some(name)
}
