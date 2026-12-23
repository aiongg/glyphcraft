// Tests may unwrap and index, unlike shipped code.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::string_slice)]

use std::sync::Arc;

use glyphcraft_hinting::imported::{ImportedProgram, imported_program, numbers_turned, set_imported_program};
use glyphcraft_model::{Component, Font, Node, NodeKind, Path, Shape};
use glyphcraft_plist::{Dict, Value};

use super::*;
use crate::Files;
use crate::ufo::{read_reporting, write};

const H_PROGRAM: &str = "SVTCA[0]\nPUSHB[ ] 0\nMDAP[1]";
const HC_PROGRAM: &str = "SVTCA[1]\nPUSHB[ ] 1\nMDAP[0]";
const FPGM: &str = "PUSHB[ ] 0\nFDEF[ ]\nPOP[ ]\nENDF[ ]";
const PREP: &str = "PUSHB[ ] 1\nPUSHB[ ] 0\nCALL[ ]";
const H_ID: &str = "w600l50+0l150+0l150+700l50+700|";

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

fn s(b: &[u8]) -> String {
    String::from_utf8(b.to_vec()).unwrap()
}

/// A hinted UFO: `H` with a program, `Hc` (a component of `H`, with the specification's
/// component and glyph flags) with one, and the font programs, control values and `maxp` values.
fn hinted() -> Files {
    let mut font = Font::new("TT Hints");
    fresh(&mut font, "H", 600.0);
    fresh(&mut font, "Hc", 600.0);
    {
        let mut h = font.glyph_mut("H").unwrap();
        h.layers[0].shapes = vec![Shape::Path(Path::rect(50.0, 0.0, 150.0, 700.0))];
        set_imported_program(&mut h.layers[0], H_PROGRAM.into());
    }
    {
        let mut g = font.glyph_mut("Hc").unwrap();
        let l = &mut g.layers[0];
        let mut c = Component::new("H", 10.0, 0.0);
        c.info.identifier = Some("comp-1".into());
        l.shapes = vec![Shape::Component(c)];
        let mut flags = Dict::new();
        flags.insert("public.truetype.overlap", Value::Bool(true));
        flags.insert("public.truetype.roundOffsetToGrid", Value::Bool(false));
        flags.insert("public.truetype.useMyMetrics", Value::Bool(true));
        let mut libs = Dict::new();
        libs.insert("comp-1", Value::Dict(flags));
        l.info.user_data.0.insert("public.objectLibs", Value::Dict(libs));
        l.info.user_data.0.insert("public.truetype.overlap", Value::Bool(true));
        set_imported_program(l, HC_PROGRAM.into());
    }
    let m = &mut Arc::make_mut(&mut font.masters)[0];
    m.params.set(CVT_TABLE, string("5, 0, -20"));
    m.params.set(FPGM_TABLE_ASSEMBLY, string(FPGM));
    m.params.set(PREP_TABLE_ASSEMBLY, string(PREP));
    let mut maxp = Dict::new();
    maxp.insert("maxStackElements", int(64));
    maxp.insert("maxStorage", int(3));
    m.user_data.0.insert(MAXP_KEY, Value::Dict(maxp));
    write(&font).unwrap()
}

/// Reads `files` and checks that writing gives them back unchanged.
fn unchanged(files: &Files) -> (Font, Vec<String>) {
    let (font, warnings) = read_reporting(files).unwrap();
    let out = write(&font).unwrap();
    assert_eq!(out.keys().collect::<Vec<_>>(), files.keys().collect::<Vec<_>>());
    for (path, bytes) in files {
        assert_eq!(s(bytes), s(&out[path]), "{path}");
    }
    (font, warnings)
}

fn edit(files: &mut Files, path: &str, from: &str, to: &str) {
    let text = s(&files[path]);
    assert!(text.contains(from), "{path} lacks {from:?}:\n{text}");
    files.insert(path.into(), text.replacen(from, to, 1).into_bytes());
}

fn program<'a>(font: &'a Font, glyph: &str) -> ImportedProgram<'a> {
    imported_program(&font.glyph(glyph).unwrap().layers[0])
}

#[test]
fn a_hinted_ufo_reads_into_the_imported_hinting_and_writes_back_unchanged() {
    let files = hinted();
    let lib = s(&files["lib.plist"]);
    assert!(lib.contains("<key>public.truetype.instructions</key>"), "{lib}");
    for needle in ["<key>controlValue</key>", "<key>fontProgram</key>", "<key>controlValueProgram</key>", "<key>maxStorage</key>"] {
        assert!(lib.contains(needle), "{needle}: {lib}");
    }
    assert!(!lib.contains(MAXP_KEY) && !lib.contains("customParameter.GSFontMaster.cvt Table"), "{lib}");
    let h = s(&files["glyphs/H_.glif"]);
    assert!(h.contains(&format!("<string>{H_ID}</string>")) && h.contains("<string>1</string>"), "{h}");
    assert!(!h.contains(IMPORTED_GLYPH_PROGRAM_KEY) && !h.contains(IMPORTED_OUTLINE_KEY), "{h}");
    let hc = s(&files["glyphs/H_c.glif"]);
    // The base glyph adds its points, not its advance.
    let base = H_ID.trim_start_matches("w600");
    assert!(hc.contains(&format!("<string>w600[{base}(+1+0+0+1+10+0)]</string>")), "{hc}");

    let (font, warnings) = unchanged(&files);
    assert!(warnings.is_empty(), "{warnings:?}");
    let m = &font.masters[0];
    assert_eq!(m.params.get(CVT_TABLE).and_then(Value::as_str), Some("5, 0, -20"));
    assert_eq!(m.params.get(FPGM_TABLE_ASSEMBLY).and_then(Value::as_str), Some(FPGM));
    assert_eq!(m.params.get(PREP_TABLE_ASSEMBLY).and_then(Value::as_str), Some(PREP));
    let maxp = m.user_data.get(MAXP_KEY).and_then(Value::as_dict).unwrap();
    assert_eq!(maxp.get("maxStorage").and_then(Value::as_num), Some(Num::Int(3)));
    assert!(m.user_data.get(INSTRUCTIONS).is_none());
    assert_eq!(program(&font, "H"), ImportedProgram::Current(H_PROGRAM));
    assert_eq!(program(&font, "Hc"), ImportedProgram::Current(HC_PROGRAM));
    let hc = &font.glyph("Hc").unwrap().layers[0];
    assert!(hc.info.user_data.get(INSTRUCTIONS).is_none());
    assert!(hc.info.user_data.get("public.truetype.overlap").is_some(), "the glyph flag stays user data");
}

#[test]
fn a_sparse_control_value_table_is_read_with_zeros_and_written_as_it_was() {
    let mut files = hinted();
    let lib = s(&files["lib.plist"]);
    let at = lib.find("<key>1</key>").unwrap();
    let end = at + lib[at..].find("</integer>").unwrap() + "</integer>".len();
    let line_start = lib[..at].rfind('\n').unwrap();
    let sparse = format!("{}{}", &lib[..line_start], &lib[end..]);
    files.insert("lib.plist".into(), sparse.into_bytes());
    let (font, warnings) = unchanged(&files);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(font.masters[0].params.get(CVT_TABLE).and_then(Value::as_str), Some("5, 0, -20"));
}

#[test]
fn a_program_whose_id_names_another_outline_stays_user_data_with_a_warning() {
    let mut files = hinted();
    edit(&mut files, "glyphs/H_.glif", H_ID, "w600l50+0l150+0l150+701l50+700|");
    let (font, warnings) = unchanged(&files);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("`H` (its id does not match the outline)"), "{warnings:?}");
    assert_eq!(program(&font, "H"), ImportedProgram::Absent);
    assert_eq!(program(&font, "Hc"), ImportedProgram::Current(HC_PROGRAM));
}

#[test]
fn hinting_set_beside_a_dictionary_that_cannot_be_used_is_saved() {
    let mut files = hinted();
    edit(&mut files, "glyphs/H_.glif", H_ID, "w1|");
    edit(&mut files, "lib.plist", "<key>maxStorage</key>", "<key>maxNonsense</key>");
    let (mut font, warnings) = unchanged(&files);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    set_imported_program(&mut font.glyph_mut("H").unwrap().layers[0], HC_PROGRAM.into());
    Arc::make_mut(&mut font.masters)[0].params.set(CVT_TABLE, string("7"));
    let (back, _) = read_reporting(&write(&font).unwrap()).unwrap();
    assert_eq!(program(&back, "H"), ImportedProgram::Current(HC_PROGRAM));
    assert_eq!(back.masters[0].params.get(CVT_TABLE).and_then(Value::as_str), Some("7"));
}

#[test]
fn control_values_beside_a_program_that_does_not_assemble_are_read_back() {
    let (mut font, _) = read_reporting(&hinted()).unwrap();
    Arc::make_mut(&mut font.masters)[0].params.set(PREP_TABLE_ASSEMBLY, string("NOSUCH[ ]"));
    let (back, _) = read_reporting(&write(&font).unwrap()).unwrap();
    let params = &back.masters[0].params;
    assert_eq!(params.get(CVT_TABLE).and_then(Value::as_str), Some("5, 0, -20"));
    assert_eq!(params.get(PREP_TABLE_ASSEMBLY).and_then(Value::as_str), Some("NOSUCH[ ]"));
}

#[test]
fn a_marks_program_names_the_advance_its_file_states() {
    let mut font = Font::new("Mark");
    fresh(&mut font, "H", 600.0);
    {
        let mut h = font.glyph_mut("H").unwrap();
        h.info.category = Some("Mark".into());
        h.info.sub_category = Some("Nonspacing".into());
        h.layers[0].shapes = vec![Shape::Path(Path::rect(50.0, 0.0, 150.0, 700.0))];
        set_imported_program(&mut h.layers[0], H_PROGRAM.into());
    }
    let files = write(&font).unwrap();
    assert!(s(&files["glyphs/H_.glif"]).contains(&H_ID.replace("w600", "w0")), "{}", s(&files["glyphs/H_.glif"]));
    let (back, warnings) = unchanged(&files);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!((program(&back, "H"), back.glyph("H").unwrap().layers[0].width), (ImportedProgram::Current(H_PROGRAM), 600.0));
}

#[test]
fn hostile_assembly_is_refused_with_a_message_and_kept_as_it_was() {
    let mut files = hinted();
    edit(&mut files, "glyphs/H_.glif", "MDAP[1]", "FOO[ ] 1 2");
    let (font, warnings) = unchanged(&files);
    assert!(warnings.len() == 1 && warnings[0].contains("`H` (its assembly cannot be assembled"), "{warnings:?}");
    assert_eq!(program(&font, "H"), ImportedProgram::Absent);

    let mut files = hinted();
    let huge = "POP[ ]\n".repeat(MAX_CONTROL_TEXT / 7 + 1);
    edit(&mut files, "glyphs/H_.glif", "MDAP[1]", &huge);
    edit(&mut files, "lib.plist", "ENDF[ ]", &format!("ENDF[ ]\n{huge}"));
    let (font, warnings) = read_reporting(&files).unwrap();
    assert!(warnings.len() == 1 && warnings[0].contains("`H` (its assembly is longer than"), "{warnings:?}");
    assert!(warnings[0].contains("the font programs of master") && warnings[0].contains("its fontProgram is longer than"), "{warnings:?}");
    assert_eq!(program(&font, "H"), ImportedProgram::Absent);
    let m = &font.masters[0];
    assert!(m.params.get(FPGM_TABLE_ASSEMBLY).is_none() && m.params.get(CVT_TABLE).is_none(), "the whole dictionary stays as read");
    assert!(m.user_data.get(INSTRUCTIONS).is_some());
}

#[test]
fn a_changed_outline_keeps_its_program_under_glyphcrafts_keys_only() {
    let (mut font, _) = read_reporting(&hinted()).unwrap();
    {
        let mut h = font.glyph_mut("H").unwrap();
        let Shape::Path(p) = &mut h.layers[0].shapes[0] else { panic!("H is a path") };
        p.nodes[2].y = 720.0;
    }
    let out = write(&font).unwrap();
    let h = s(&out["glyphs/H_.glif"]);
    assert!(!h.contains(INSTRUCTIONS) && h.contains(IMPORTED_GLYPH_PROGRAM_KEY), "{h}");
    // The composite's own components did not change, so its program is still written.
    assert!(s(&out["glyphs/H_c.glif"]).contains(INSTRUCTIONS));
}

/// A compiler reverses a source's contours, so a program and its id may be made for the points
/// turned round: the first stays first. The composite's id has its base's points the same way.
#[test]
fn a_program_made_for_the_reversed_contours_is_read_and_written_back() {
    let mut files = hinted();
    let turned = "l50+0l50+700l150+700l150+0|";
    let as_drawn = H_ID.trim_start_matches("w600");
    edit(&mut files, "glyphs/H_.glif", as_drawn, turned);
    edit(&mut files, "glyphs/H_c.glif", as_drawn, turned);
    let (font, warnings) = unchanged(&files);
    assert!(warnings.is_empty(), "{warnings:?}");
    for (name, text) in [("H", H_PROGRAM), ("Hc", HC_PROGRAM)] {
        assert_eq!(program(&font, name), ImportedProgram::Current(text));
        assert!(numbers_turned(&font.glyph(name).unwrap().layers[0]), "{name}");
    }
}

#[test]
fn a_long_id_is_the_sha512_of_its_text() {
    let mut font = Font::new("Long");
    fresh(&mut font, "O", 1000.0);
    let contour = |pts: &[(f64, f64, bool)]| {
        let nodes = pts.iter().map(|(x, y, off)| Node::new(*x, *y, if *off { NodeKind::OffCurve } else { NodeKind::QCurve })).collect();
        Shape::Path(Path::new(true, nodes))
    };
    let outer = [
        (50.4, 350.5, false),
        (50.0, 0.0, true),
        (250.0, 0.0, false),
        (450.0, 0.0, true),
        (450.0, 350.0, false),
        (450.0, 700.0, true),
        (250.0, 700.0, false),
        (50.0, 700.0, true),
    ];
    let inner = [
        (150.0, 350.0, false),
        (150.0, 600.0, true),
        (250.0, 600.0, false),
        (350.0, 600.0, true),
        (350.0, 350.0, false),
        (350.0, -1000.0, true),
        (250.0, -100.0, false),
        (150.0, -1000.0, true),
    ];
    font.glyph_mut("O").unwrap().layers[0].shapes = vec![contour(&outer), contour(&inner)];
    let layer = &font.glyph("O").unwrap().layers[0];
    // The text is 128 characters, the first length that is hashed (Python's hashlib gives this).
    assert_eq!(
        outline_id(&font, layer).as_deref(),
        Some("6e54a0c0c88ba20c75bb37485a0da5e3895d3ae5a9b662cd59c4d5174d6a879331df10b68214641859da4c3e76a3577c9d81da7d7cb5e5584bf0917ae6b91ea9")
    );
}

#[test]
fn scale_values_print_as_python_prints_floats() {
    assert_eq!(python_float(0.5), "+0.5");
    assert_eq!(python_float(1.0), "+1.0");
    assert_eq!(python_float(0.0), "+0.0");
    assert_eq!(python_float(-0.70709228515625), "-0.70709228515625");
    assert_eq!(python_float(1.0 / 16384.0), "+6.103515625e-05");
}
