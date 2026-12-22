//! `font.referenceGlyph`: the glyph of a reference font to draw against, scaled to the edited font.
//!
//! Rows: `font.referenceGlyph`, `view.setReferenceFont`, `palette.referenceFont`.
//!
//! A reference font is an untrusted file opened read-only through [`crate::io::open`], with its size
//! and model limits. It never joins the session, and it is never written. The session keeps the last
//! [`MAX_KEPT`] fonts read, each for as long as the size and modification time of its files stay the same: a
//! folder's files, and for a designspace also those of the UFOs it names.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_geom::Affine;
use glyphcraft_model::{Font, Glyph};
use serde_json::{Value, json};

use super::layer_display::resolved;
use super::*;
use crate::io::{Stamp, document_stamp};
use crate::params::Params;

/// Most reference fonts the session keeps read.
const MAX_KEPT: usize = 8;
/// Bytes of the `character` and `language` parameters.
const MAX_FIELD_BYTES: usize = 64;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "font.referenceGlyph",
            "Describe Reference Glyph",
            [],
            None,
            "{path: path (a font file or source, read and never changed), glyph: a glyph of the edited font, character?: string (its first character chooses the reference glyph; empty: by the edited glyph), language?: string (a code such as \"TRK\"; empty: none)} the reference font's glyph to draw behind `glyph`: found by `character`, else by the first code point of `glyph`, else by its name, then its NAME.loclCODE form when the font has one; from the first master (the default master), components resolved → {found: name | null, outline: SVG path data scaled to the edited font's units per em (empty when nothing is drawn), width: the scaled advance width | null, unitsPerEm: the reference font's own}. The last 8 fonts read are kept until their files change",
            has_doc,
            reference_glyph
        )
        .files(const { &[FileParam::read("path")] }),
    ]
}

/// A reference font as read.
struct Reference {
    path: PathBuf,
    /// The files as they were when they were read ([`document_stamp`]).
    stamp: Option<Stamp>,
    font: Font,
    by_code: BTreeMap<u32, String>,
}

/// The reference fonts read, the last used at the end.
#[derive(Default)]
struct Kept(Vec<Arc<Reference>>);

impl Reference {
    fn new(path: &Path, stamp: Option<Stamp>, font: Font) -> Self {
        let mut by_code = BTreeMap::new();
        for g in font.glyphs.iter() {
            for &u in &g.unicodes {
                by_code.entry(u).or_insert_with(|| g.name.clone());
            }
        }
        Self { path: path.to_path_buf(), stamp, font, by_code }
    }

    /// The glyph to draw behind `edited`: by `character` when it is not empty, else by the edited glyph's first code
    /// point, else by its name; then its localised form for `language` when the font has one.
    fn glyph_for(&self, edited: &Glyph, character: &str, language: &str) -> Option<&Glyph> {
        let code = character.chars().next().map(u32::from).or_else(|| edited.unicodes.first().copied());
        let base = match code {
            Some(u) => self.by_code.get(&u).and_then(|n| self.font.glyph(n)),
            None => self.font.glyph(&edited.name),
        }?;
        let lang = language.trim();
        if !lang.is_empty()
            && let Some(local) = self.font.glyph(&format!("{}.locl{}", base.name, lang.to_uppercase()))
        {
            return Some(local);
        }
        Some(base)
    }
}

/// The font at `path`: the kept one while the file is unchanged, else read again.
fn read(s: &mut Session, path: &Path) -> Result<Arc<Reference>> {
    let kept = &mut s.slot_mut::<Kept>().0;
    if let Some(i) = kept.iter().position(|r| r.path == path) {
        let found = kept.remove(i);
        if found.stamp == document_stamp(path, &found.font, found.font.source.format) {
            kept.push(Arc::clone(&found));
            return Ok(found);
        }
    }
    let before = crate::io::stamp(path);
    let (font, _) = crate::io::open(path, None)?;
    let stamp = document_stamp(path, &font, font.source.format);
    // A file that changed while it was read, or has no stamp, cannot be told apart from a later one: not kept.
    let keep = stamp.is_some() && before == crate::io::stamp(path);
    let read = Arc::new(Reference::new(path, stamp, font));
    if keep {
        let kept = &mut s.slot_mut::<Kept>().0;
        if kept.len() >= MAX_KEPT {
            kept.remove(0);
        }
        kept.push(Arc::clone(&read));
    }
    Ok(read)
}

fn field<'a>(p: &Params<'a>, key: &str) -> Result<&'a str> {
    let v = p.opt_str(key)?.unwrap_or("");
    if v.len() > MAX_FIELD_BYTES || v.chars().any(char::is_control) {
        return Err(p.bad(format!("`{key}` must be at most {MAX_FIELD_BYTES} bytes without control characters")));
    }
    Ok(v)
}

fn reference_glyph(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.referenceGlyph", v)?;
    let path = p.str("path")?;
    if path.trim().is_empty() || path.chars().any(char::is_control) {
        return Err(p.bad("`path` must be a file path"));
    }
    let name = p.str("glyph")?;
    let character = field(&p, "character")?;
    let language = field(&p, "language")?;
    let (upm, edited) = {
        let font = &s.doc()?.font;
        let edited = font.glyph(name).cloned().ok_or_else(|| p.bad(format!("there is no glyph `{}`", name.escape_default())))?;
        (f64::from(font.units_per_em.max(1)), edited)
    };
    let reference = read(s, Path::new(path))?;
    let units = reference.font.units_per_em.max(1);
    let Some(glyph) = reference.glyph_for(&edited, character, language) else {
        return Ok(json!({"found": null, "outline": "", "width": null, "unitsPerEm": units}));
    };
    let k = upm / f64::from(units);
    let default = reference.font.default_master().ok().map(|m| m.id.as_str());
    let layer = default.and_then(|m| glyph.layer(m)).or_else(|| glyph.layers.first());
    let outline = layer.map(|l| Affine::scale(k) * resolved(&reference.font, &l.shapes, &l.master));
    Ok(json!({
        "found": glyph.name,
        "outline": outline.map(|o| o.to_svg()).unwrap_or_default(),
        "width": layer.map(|l| l.width * k),
        "unitsPerEm": units,
    }))
}
