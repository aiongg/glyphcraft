//! Part of `cmd::tables_file`: what more than one area uses of it.

use std::path::PathBuf;

use glyphcraft_container::{Extras, woff, woff2};
use glyphcraft_tables::{SfntFont, TableOrder, TablesError, Tag, WriteOptions};
use serde_json::Value;

use super::file_io::{self, InputKind, OutputRequest};
use super::*;
use crate::EngineError;
use crate::params::Params;

// ── Reading and writing a font in its container ─────────────────────────────────────────────────

/// How the font was stored, so it can be stored the same way again.
pub enum Wrap {
    Plain,
    Woff(Extras),
    Woff2(woff2::Options),
    /// The members of the collection and the index of the one edited.
    Collection(Vec<SfntFont>, usize),
}

pub struct Loaded {
    pub path: PathBuf,
    pub font: SfntFont,
    pub wrap: Wrap,
}

pub fn tables_err(e: impl Into<TablesError>) -> EngineError {
    EngineError::Tables(e.into())
}

/// The font at `params[key]`, member `params[face_key]` of a collection.
pub fn load(p: &Params<'_>, key: &str, face_key: &str) -> Result<Loaded> {
    let path = PathBuf::from(p.str(key)?);
    let input = file_io::read_input(&path)?;
    let face = p.get(face_key);
    // A file holding one font accepts that font's index (0) or its PostScript name.
    let plain_face = |p: &Params<'_>, font: &SfntFont| -> Result<()> {
        match face {
            None => Ok(()),
            Some(v) if v.as_u64() == Some(0) || v.as_str() == Some("0") => Ok(()),
            Some(Value::String(name)) if postscript_name(font).as_deref() == Some(name.as_str()) => Ok(()),
            Some(_) => Err(p.bad(format!("{} holds one font: `{face_key}` can only be 0 or its PostScript name", path.display()))),
        }
    };
    let (font, wrap) = match input.kind {
        InputKind::TrueType | InputKind::Cff => {
            let font = crate::cmd::file_io::input_font(&input.bytes, 0)?;
            plain_face(p, &font)?;
            (font, Wrap::Plain)
        }
        InputKind::Woff => {
            let unwrapped = woff::decode(&input.bytes).map_err(file_io::input_error)?;
            let font = file_io::input_font(&unwrapped.sfnt, 0)?;
            plain_face(p, &font)?;
            let extras = Extras { version: Some(unwrapped.version), metadata: unwrapped.metadata, private: unwrapped.private };
            (font, Wrap::Woff(extras))
        }
        InputKind::Woff2 => {
            let dir = woff2::directory(&input.bytes).map_err(file_io::input_error)?;
            let transformed = |tag: &Tag| dir.tables.iter().any(|t| &t.tag == tag && t.transformed());
            let (transform_glyf, transform_hmtx) = (transformed(b"glyf"), transformed(b"hmtx"));
            let unwrapped = woff2::decode(&input.bytes).map_err(file_io::input_error)?;
            let font = file_io::input_font(&unwrapped.sfnt, 0)?;
            plain_face(p, &font)?;
            let extras = Extras { version: Some(unwrapped.version), metadata: unwrapped.metadata, private: unwrapped.private };
            (font, Wrap::Woff2(woff2::Options { transform_glyf, transform_hmtx, extras }))
        }
        InputKind::Collection => {
            let fonts = glyphcraft_tables::collection::unpack(&input.bytes).map_err(file_io::input_error)?;
            let index = member(p, face_key, &fonts)?;
            let font = fonts.get(index).cloned().ok_or_else(|| p.bad(format!("the collection has no font number {index}")))?;
            (font, Wrap::Collection(fonts, index))
        }
        InputKind::Ttx | InputKind::Other => {
            return Err(EngineError::Input(format!("{} is not a compiled font (TrueType, OpenType, WOFF, WOFF2 or collection)", path.display())));
        }
    };
    Ok(Loaded { path, font, wrap })
}

/// The member a `face` parameter names: an index, or a PostScript name (name ID 6).
pub fn member(p: &Params<'_>, key: &str, fonts: &[SfntFont]) -> Result<usize> {
    match p.get(key) {
        None => Ok(0),
        Some(Value::Number(n)) => {
            let index = n
                .as_u64()
                .and_then(|i| usize::try_from(i).ok())
                .ok_or_else(|| p.bad(format!("`{key}` must be a member index or a PostScript name")))?;
            if index >= fonts.len() {
                return Err(p.bad(format!(
                    "the collection has {} {fonts}; `{key}` {index} does not exist",
                    fonts.len(),
                    fonts = glyphcraft_model::noun(fonts.len(), "font", "fonts")
                )));
            }
            Ok(index)
        }
        Some(Value::String(name)) => {
            if let Ok(index) = name.parse::<usize>() {
                if index >= fonts.len() {
                    return Err(p.bad(format!(
                        "the collection has {} {fonts}; `{key}` {index} does not exist",
                        fonts.len(),
                        fonts = glyphcraft_model::noun(fonts.len(), "font", "fonts")
                    )));
                }
                return Ok(index);
            }
            fonts
                .iter()
                .position(|f| postscript_name(f).as_deref() == Some(name.as_str()))
                .ok_or_else(|| p.bad(format!("no member of the collection is named `{name}`")))
        }
        Some(_) => Err(p.bad(format!("`{key}` must be a member index or a PostScript name"))),
    }
}

/// Name ID 6 of a font, read from its `name` table.
pub fn postscript_name(font: &SfntFont) -> Option<String> {
    use skrifa::raw::FontRead as _;
    let name = skrifa::raw::tables::name::Name::read(skrifa::raw::FontData::new(font.get(*b"name")?)).ok()?;
    let strings = name.string_data();
    name.name_record().iter().filter(|r| r.name_id().to_u16() == 6).find_map(|r| r.string(strings).ok().map(|s| s.chars().collect()))
}

/// The bytes of `font` stored as `wrap` says.
pub fn save(wrap: &Wrap, font: &SfntFont, order: TableOrder) -> Result<Vec<u8>> {
    match wrap {
        Wrap::Plain => Ok(glyphcraft_tables::write(font, &WriteOptions { order })?),
        Wrap::Woff(extras) => {
            let sfnt = glyphcraft_tables::write(font, &WriteOptions { order })?;
            woff::encode(&sfnt, extras).map_err(tables_err)
        }
        Wrap::Woff2(options) => {
            let sfnt = glyphcraft_tables::write(font, &WriteOptions { order })?;
            woff2::encode(&sfnt, options).map_err(tables_err)
        }
        Wrap::Collection(fonts, index) => {
            let mut fonts = fonts.clone();
            if let Some(slot) = fonts.get_mut(*index) {
                *slot = font.clone();
            }
            Ok(glyphcraft_tables::collection::pack(&fonts, &glyphcraft_tables::collection::PackOptions::default())?)
        }
    }
}

/// Writes the edited font where the output parameters say; `suffix` names the operation in a
/// derived file name.
pub fn write_font(p: &Params<'_>, loaded: &Loaded, font: &SfntFont, order: TableOrder, suffix: &str) -> Result<PathBuf> {
    let req = OutputRequest::from_params(p)?;
    let bytes = save(&loaded.wrap, font, order)?;
    let out = file_io::output_path(&loaded.path, &req, suffix, None)?;
    file_io::write_output(&out, &bytes, &req)?;
    Ok(out)
}
