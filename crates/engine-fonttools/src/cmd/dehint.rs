//! `hints.remove` (M12.27; `glyphcraft_tables::dehint`).
//!
//! Whole-file commands follow [`super::file_io`]: paths in, the input never changed, the output
//! written atomically, a refusal on the web.
//!
//! A WOFF, WOFF2 or collection input gives a plain font file of the chosen face; `inPlace` keeps
//! the WOFF or WOFF2 container. A source opens
//! in a session of its own: `hint.ps.clearGlyphHints` removes the PostScript hints of its
//! layers, `hint.tt.removeHints` the TrueType instructions of its hint masters (the main
//! master, and in a font with a discrete axis one for each other value of it), and the document is
//! saved to the output. Its font-wide hinting data (zones, stems, font programs and settings)
//! stays: it belongs to the design as much as to the hints.

#[cfg(not(target_arch = "wasm32"))]
#[path = "dehint_source.rs"]
pub mod source;

use std::path::PathBuf;

use glyphcraft_tables::dehint::{DehintOptions, GaspMode, dehint_with_report};
use glyphcraft_tables::sfnt::{parse_tag, tag_str};
use glyphcraft_tables::{TableOrder, WriteOptions};
use serde_json::{Value, json};
use skrifa::MetadataProvider as _;

use super::file_io::{self, InputKind, OutputRequest};
use super::stamp::Stamp;
use super::{CommandSpec, FileParam, always, cmd};
use crate::params::Params;
use crate::{EngineError, Result, Session};

/// The commands of this module.
pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "hints.remove",
        "Remove Hinting",
        [],
        None,
        "{input: path, face?: int|name, glyphs?: selector, excludeGlyphs?: selector, keepFontHints?: bool, hintingTables?: [tag], keepFlex?: bool, gasp?: \"keep\"|\"smooth\"|\"remove\", timestamp?: \"keep\"|\"now\"|int, output?: path, outputDir?: path, inPlace?: bool, noClobber?: bool}. Removes hints from a compiled font or a source; the input is never changed without inPlace. A compiled font → {output, bytes, glyphsChanged, tablesRemoved, tablesChanged}. A source (face is a number there): the PostScript hints of every layer and the TrueType instructions of the hint masters (the main master, and with a discrete axis one for each other value of it) go; keepFontHints, hintingTables, keepFlex and gasp do not apply and are warned about; locked glyphs are left as they are and listed in `locked`, named or not; selector entries also take name ranges (a-b) and /CID, and an entry that names nothing is a warning → {output, glyphsChanged, layersCleared, instructionsRemoved, tablesRemoved: [], locked: [names], warnings}",
        always,
        remove_hints
    ).files(const { &[FileParam::read("input"), FileParam::write("output"), FileParam::write("outputDir")] }).writes_files()]
}

fn remove_hints(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("hints.remove", v)?;
    let input = PathBuf::from(p.str("input")?);
    let request = OutputRequest::from_params(&p)?;
    let keep_font_hints = p.bool_or("keepFontHints", false)?;
    let keep_flex = p.bool_or("keepFlex", false)?;
    let gasp = match p.opt_str("gasp")? {
        None => GaspMode::Keep,
        Some(text) => GaspMode::parse(text).map_err(|e| p.bad(e.to_string()))?,
    };
    let hinting_tables = match p.opt_strings("hintingTables")? {
        None => glyphcraft_tables::dehint::DEFAULT_HINTING_TABLES.to_vec(),
        Some(tags) => tags.iter().map(|t| parse_tag(t)).collect::<std::result::Result<_, _>>().map_err(|e| p.bad(e.to_string()))?,
    };

    let font_wide = keep_font_hints
        || keep_flex
        || gasp != GaspMode::Keep
        || hinting_tables.as_slice() != glyphcraft_tables::dehint::DEFAULT_HINTING_TABLES.as_slice();
    if input.is_dir() {
        return source::dehint(&p, &input, &request, font_wide);
    }
    let file = file_io::read_input(&input)?;
    match file.kind {
        InputKind::Other => return source::dehint(&p, &input, &request, font_wide),
        InputKind::Ttx => return Err(EngineError::Unsupported("removing hints from TTX files: compile the TTX first".into())),
        _ => {}
    }
    file_io::check_in_place(&file, &request)?;
    let face = face_index(&p, &file.bytes)?;
    let font = crate::cmd::file_io::input_font(&file.bytes, face)?;

    let selected = super::glyph_selector::sfnt_selection(&p, &font)?;
    let options = DehintOptions { glyphs: selected, keep_font_hints, hinting_tables, keep_flex, gasp };
    let (mut out, report) = dehint_with_report(&font, &options)?;
    Stamp::from_params(&p)?.apply(&font, &mut out);
    let bytes = file_io::in_container(&file, &request, glyphcraft_tables::write(&out, &WriteOptions { order: TableOrder::Keep })?)?;

    let extension = file_io::plain_extension(file.kind, out.is_cff());
    let path = file_io::output_path(&input, &request, ".dehinted", extension)?;
    file_io::write_output(&path, &bytes, &request)?;
    Ok(json!({
        "output": path.display().to_string(),
        "bytes": bytes.len(),
        "glyphsChanged": report.glyphs_changed,
        "tablesRemoved": report.tables_removed.iter().map(|t| tag_str(*t)).collect::<Vec<_>>(),
        "tablesChanged": report.tables_changed.iter().map(|t| tag_str(*t)).collect::<Vec<_>>(),
    }))
}

#[cfg(target_arch = "wasm32")]
mod source {
    use super::*;

    pub(super) fn dehint(_: &Params<'_>, _: &std::path::Path, _: &OutputRequest, _: bool) -> Result<Value> {
        Err(EngineError::Unsupported("reading and writing files by path in the browser".into()))
    }
}

/// `face`: an index, or a PostScript name looked up in the collection.
pub(super) fn face_index(p: &Params<'_>, bytes: &[u8]) -> Result<u32> {
    match p.get("face") {
        None => Ok(0),
        Some(Value::Number(n)) => {
            n.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| p.bad("`face` must be a face index or a PostScript name"))
        }
        Some(Value::String(name)) => {
            let count = crate::cmd::file_io::input_face_count(bytes)?;
            for i in 0..count {
                let Ok(font) = skrifa::FontRef::from_index(bytes, i) else { continue };
                let ps = font.localized_strings(skrifa::string::StringId::POSTSCRIPT_NAME).english_or_first().map(|s| s.chars().collect::<String>());
                if ps.as_deref() == Some(name.as_str()) {
                    return Ok(i);
                }
            }
            Err(p.bad(format!("no face is named `{name}`")))
        }
        Some(_) => Err(p.bad("`face` must be a face index or a PostScript name")),
    }
}

#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod tests {
    use super::*;
    use glyphcraft_engine::Session;
    use glyphcraft_tables::{Flavour, SfntFont};

    /// A TrueType font with one instructed glyph, `fpgm` and `prep`, built here.
    fn hinted_font() -> Vec<u8> {
        let mut glyph = Vec::new();
        for v in [1i16, 0, 0, 100, 100, 1] {
            glyph.extend(v.to_be_bytes());
        }
        glyph.extend(1u16.to_be_bytes());
        glyph.push(0xB0);
        glyph.extend([1, 1]);
        for v in [0i16, 100, 0, 100] {
            glyph.extend(v.to_be_bytes());
        }
        glyph.push(0);
        let mut loca = Vec::new();
        for o in [0u16, 0, (glyph.len() / 2) as u16] {
            loca.extend(o.to_be_bytes());
        }
        let mut head = vec![0u8; 54];
        head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
        let mut maxp = vec![0u8; 32];
        maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        maxp[4..6].copy_from_slice(&2u16.to_be_bytes());
        maxp[20..22].copy_from_slice(&3u16.to_be_bytes());
        let mut font = SfntFont::new(Flavour::TrueType);
        font.insert(*b"head", head);
        font.insert(*b"maxp", maxp);
        font.insert(*b"loca", loca);
        font.insert(*b"glyf", glyph);
        font.insert(*b"fpgm", vec![0xB0, 0, 0x2C, 0x2D]);
        font.insert(*b"prep", vec![0xB0, 1]);
        glyphcraft_tables::write(&font, &WriteOptions::default()).unwrap()
    }

    #[test]
    fn hints_remove_writes_a_font_without_hinting_and_leaves_the_input() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-dehint-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("A.ttf");
        let original = hinted_font();
        std::fs::write(&input, &original).unwrap();

        let mut session = Session::new();
        let result = session.execute("hints.remove", &json!({"input": input.display().to_string()})).unwrap();
        let output = dir.join("A.dehinted.ttf");
        assert_eq!(result["output"], json!(output.display().to_string()));
        assert_eq!(result["glyphsChanged"], json!(1));
        assert_eq!(result["tablesRemoved"], json!(["fpgm", "prep"]));
        assert_eq!(std::fs::read(&input).unwrap(), original, "the input is never changed");
        let out = glyphcraft_tables::read(&std::fs::read(&output).unwrap(), 0).unwrap();
        assert!(out.get(*b"fpgm").is_none() && out.get(*b"prep").is_none());

        let e = session.execute("hints.remove", &json!({"input": input.display().to_string(), "gasp": "bogus"})).unwrap_err();
        assert!(e.to_string().contains("gasp"), "{e}");
        let e = session.execute("hints.remove", &json!({"input": input.display().to_string(), "glyphs": "nosuch"})).unwrap_err();
        assert!(e.to_string().contains("nosuch"), "{e}");
        let kept = session
            .execute(
                "hints.remove",
                &json!({"input": input.display().to_string(), "glyphs": ["gid0"], "output": dir.join("B.ttf").display().to_string()}),
            )
            .unwrap();
        assert_eq!(kept["glyphsChanged"], json!(0), "glyph 0 has no program");
        assert_eq!(kept["tablesRemoved"], json!([]), "a selection keeps font-wide data");

        let source = dir.join("A.glyphs");
        std::fs::write(&source, "not a font").unwrap();
        assert!(session.execute("hints.remove", &json!({"input": source.display().to_string()})).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn hints_remove_clears_the_stored_hints_of_a_source() {
        use glyphcraft_hinting::{Edge, NodeRef, PsHint, ps_hints, set_ps_hints};
        let dir = std::env::temp_dir().join(format!("glyphcraft-dehint-source-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut drawn = Session::with_document();
        for glyph in ["A", "B"] {
            let nodes = json!([{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 100, "y": 700}, {"x": 0, "y": 700}]);
            drawn.execute("path.addPath", &json!({"glyph": glyph, "nodes": nodes})).unwrap();
        }
        drawn
            .edit("hints", |font| {
                for glyph in ["A", "B"] {
                    let mut g = font.glyph_mut(glyph)?;
                    let Some(layer) = g.layers.first_mut() else { continue };
                    let edge = |node| Edge::Node(NodeRef { path: 0, node });
                    set_ps_hints(layer, &[PsHint::stem(false, edge(0), edge(1))]).unwrap();
                }
                Ok(())
            })
            .unwrap();
        let input = dir.join("in.glyphcraft");
        crate::io::save(drawn.font().unwrap(), &input, crate::io::SaveFormat::Native).unwrap();
        let original = std::fs::read(&input).unwrap();
        let hints = |path: &std::path::Path, glyph: &str| {
            let (font, _) = crate::io::open(path, None).unwrap();
            ps_hints(&font.glyph(glyph).unwrap().layers[0]).unwrap().len()
        };

        let out = dir.join("out.glyphcraft");
        let params = json!({"input": input, "glyphs": "A nosuch", "keepFlex": true, "output": out});
        let r = Session::new().execute("hints.remove", &params).unwrap();
        assert_eq!(r["glyphsChanged"], json!(1), "{r}");
        assert_eq!((hints(&out, "A"), hints(&out, "B")), (0, 1));
        assert_eq!(r["warnings"].as_array().unwrap().len(), 2, "the compiled-font option and the unknown glyph: {r}");
        assert_eq!(std::fs::read(&input).unwrap(), original, "the input is never changed");
        assert!(Session::new().execute("hints.remove", &json!({"input": input, "output": out, "noClobber": true})).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }
}
