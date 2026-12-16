//! TrueType hinting read from a UFO's `public.truetype.instructions` keys (H3.ufo.1): the
//! compiled font carries the lib's programs, and a changed outline drops its glyph program.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::compile::{Options, compile_ttf};
use glyphcraft_engine::model::plist::{Dict, Number, Str, Value as PValue};
use glyphcraft_engine::model::{Font, Path, Shape};
use glyphcraft_hinting::imported::set_imported_program;
use glyphcraft_hinting::settings::{CVT_TABLE, FPGM_TABLE_ASSEMBLY, PREP_TABLE_ASSEMBLY};
use skrifa::FontRef;
use skrifa::raw::TableProvider as _;
use skrifa::raw::types::Tag;

const H_PROGRAM: &str = "SVTCA[0]\nPUSHB[ ] 0\nMDAP[1]";
const FPGM: &str = "PUSHB[ ] 0\nFDEF[ ]\nPOP[ ]\nENDF[ ]";
const PREP: &str = "PUSHB[ ] 1\nPUSHB[ ] 0\nCALL[ ]";

/// The glyph `name` (a new font has some glyphs already) with one empty layer of width `width`.
fn fresh(font: &mut Font, name: &str, width: f64) {
    if font.glyph(name).is_none() {
        font.add_glyph(name, Vec::new(), width).unwrap();
    }
    let mut g = font.glyph_mut(name).unwrap();
    g.layers.truncate(1);
    g.layers[0].shapes.clear();
    g.layers[0].anchors.clear();
    g.layers[0].width = width;
}

/// A hinted UFO written in code, read back: its hinting comes from the UFO keys alone.
fn read_hinted() -> Font {
    let mut f = Font::new("UFO Hints");
    fresh(&mut f, "H", 600.0);
    {
        let mut h = f.glyph_mut("H").unwrap();
        h.layers[0].shapes = vec![Shape::Path(Path::rect(50.0, 0.0, 150.0, 700.0))];
        set_imported_program(&mut h.layers[0], H_PROGRAM.into());
    }
    let m = &mut Arc::make_mut(&mut f.masters)[0];
    m.params.set(CVT_TABLE, PValue::String(Str::new("10, -20")));
    m.params.set(FPGM_TABLE_ASSEMBLY, PValue::String(Str::new(FPGM)));
    m.params.set(PREP_TABLE_ASSEMBLY, PValue::String(Str::new(PREP)));
    let mut maxp = Dict::new();
    maxp.insert("maxStorage", PValue::Number(Number::int(7)));
    m.user_data.0.insert(glyphcraft_io_ufo::ttkeys::MAXP_KEY, PValue::Dict(maxp));
    let files = glyphcraft_io_ufo::ufo::write(&f).unwrap();
    let glif = String::from_utf8(files["glyphs/H_.glif"].clone()).unwrap();
    assert!(glif.contains("public.truetype.instructions") && !glif.contains("com.glyphcraft.ttGlyphProgram"), "{glif}");
    let (font, warnings) = glyphcraft_io_ufo::ufo::read_reporting(&files).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    font
}

fn table(bytes: &[u8], tag: &[u8; 4]) -> Vec<u8> {
    FontRef::new(bytes).unwrap().table_data(Tag::new(tag)).map(|d| d.as_bytes().to_vec()).unwrap_or_default()
}

fn h_program(bytes: &[u8]) -> Vec<u8> {
    let font = FontRef::new(bytes).unwrap();
    let gid = skrifa::MetadataProvider::charmap(&font).map('H').unwrap();
    match font.loca(None).unwrap().get_glyf(gid, &font.glyf().unwrap()).unwrap() {
        Some(skrifa::raw::tables::glyf::Glyph::Simple(g)) => g.instructions().to_vec(),
        _ => Vec::new(),
    }
}

#[test]
fn a_hinted_ufo_compiles_to_the_programs_of_its_lib() {
    let font = read_hinted();
    let out = compile_ttf(&font, &Options::default()).unwrap();
    // SVTCA[0], PUSHB[ ] 0, MDAP[1].
    assert_eq!(h_program(&out.bytes), [0x00, 0xB0, 0x00, 0x2F]);
    assert_eq!(table(&out.bytes, b"fpgm"), [0xB0, 0x00, 0x2C, 0x21, 0x2D]);
    assert_eq!(table(&out.bytes, b"prep"), [0xB0, 0x01, 0xB0, 0x00, 0x2B]);
    assert_eq!(table(&out.bytes, b"cvt "), [0x00, 0x0A, 0xFF, 0xEC]);
    let maxp = FontRef::new(&out.bytes).unwrap().maxp().unwrap();
    assert_eq!(maxp.max_storage(), Some(7), "the UFO's stated maxStorage is above what the programs use");
    assert_eq!(maxp.max_function_defs(), Some(1));
}

#[test]
fn a_changed_outline_drops_the_glyph_program_with_a_warning() {
    let mut font = read_hinted();
    {
        let mut h = font.glyph_mut("H").unwrap();
        let Shape::Path(p) = &mut h.layers[0].shapes[0] else { panic!("H is a path") };
        p.nodes[2].y = 720.0;
    }
    let out = compile_ttf(&font, &Options::default()).unwrap();
    assert!(h_program(&out.bytes).is_empty());
    assert!(
        out.warnings.iter().any(|w| w.contains("imported TrueType programs of `H` were left out, since their outlines changed")),
        "{:?}",
        out.warnings
    );
    assert!(!table(&out.bytes, b"fpgm").is_empty(), "the font programs stay");
}
