//! PostScript autohinting of a compiled font file (M10.37, CFF2 in M10.37b): `autohint.ps.runFont`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_engine::Session;
use glyphcraft_engine::model::plist::openstep::parse_value;
use glyphcraft_engine::model::{AlignmentZone, Node, NodeKind, Param, Path as ModelPath, Shape};
use serde_json::{Value, json};
use skrifa::raw::ps::cff::CffFontRef;
use skrifa::raw::ps::cs::CommandSink;
use skrifa::raw::types::{F2Dot14, Fixed, Tag};
use skrifa::{FontRef, MetadataProvider as _};

/// `l`: a stem from x 100 to 180, 0 to 700 high; `o`: a box with a counter. The master has zones
/// at the baseline and at 700 and standard stems of 80.
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let n = |x, y| Node::new(x, y, NodeKind::Line);
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| Shape::Path(ModelPath::new(true, vec![n(x0, y0), n(x1, y0), n(x1, y1), n(x0, y1)]));
        font.glyph_mut("l")?.layer_mut("m01").unwrap().shapes = vec![rect(100.0, 0.0, 180.0, 700.0)];
        font.glyph_mut("o")?.layer_mut("m01").unwrap().shapes = vec![rect(50.0, 0.0, 450.0, 500.0), rect(130.0, 80.0, 370.0, 420.0)];
        let master = &mut Arc::make_mut(&mut font.masters)[0];
        master.zones = vec![AlignmentZone { pos: 0.0, size: -10.0 }, AlignmentZone { pos: 700.0, size: 10.0 }];
        for key in ["postscriptStemSnapH", "postscriptStemSnapV"] {
            master.params.0.push(Param::new(key, parse_value("(80)").unwrap()));
        }
        Ok(())
    })
    .unwrap();
    s
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-autohint-font-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A CFF export of the session's font, autohinted or not.
fn export(s: &mut Session, autohint: bool) -> Vec<u8> {
    let r = s.execute("file.exportStatic", &json!({"outlines": "cff", "autohint": autohint, "timestamp": 0})).unwrap();
    base64::engine::general_purpose::STANDARD.decode(r["fonts"][0]["files"][0]["dataBase64"].as_str().unwrap()).unwrap()
}

/// Every stem and drawing command of a glyph's charstring, in order.
#[derive(Default)]
struct Record(Vec<String>);

impl CommandSink for Record {
    fn move_to(&mut self, x: Fixed, y: Fixed) {
        self.0.push(format!("M {} {}", x.to_f64(), y.to_f64()));
    }
    fn line_to(&mut self, x: Fixed, y: Fixed) {
        self.0.push(format!("L {} {}", x.to_f64(), y.to_f64()));
    }
    fn curve_to(&mut self, a: Fixed, b: Fixed, c: Fixed, d: Fixed, x: Fixed, y: Fixed) {
        self.0.push(format!("C {} {} {} {} {} {}", a.to_f64(), b.to_f64(), c.to_f64(), d.to_f64(), x.to_f64(), y.to_f64()));
    }
    fn close(&mut self) {}
    fn hstem(&mut self, y: Fixed, dy: Fixed) {
        self.0.push(format!("hstem {} {}", y.to_f64(), dy.to_f64()));
    }
    fn vstem(&mut self, x: Fixed, dx: Fixed) {
        self.0.push(format!("vstem {} {}", x.to_f64(), dx.to_f64()));
    }
    fn hint_mask(&mut self, mask: &[u8]) {
        self.0.push(format!("hintmask {mask:?}"));
    }
}

fn glyph_commands(bytes: &[u8], ch: char) -> Vec<String> {
    let font = FontRef::new(bytes).unwrap();
    let gid = font.charmap().map(ch).unwrap();
    let table = font.table_data(Tag::new(b"CFF ")).unwrap();
    let cff = CffFontRef::new_cff(table.as_bytes(), 0, None).unwrap();
    let subfont = cff.subfont(0, &[]).unwrap();
    let mut rec = Record::default();
    let width = cff.evaluate_charstring(&subfont, gid, &[], &mut rec).unwrap();
    rec.0.insert(0, format!("width {width:?}"));
    rec.0
}

fn outline(cmds: &[String]) -> Vec<String> {
    cmds.iter().filter(|c| !c.contains("stem") && !c.starts_with("hintmask")).cloned().collect()
}

fn tables_except(bytes: &[u8], skip: &[u8; 4]) -> Vec<(Tag, Vec<u8>)> {
    let font = FontRef::new(bytes).unwrap();
    let mut out: Vec<(Tag, Vec<u8>)> = font
        .table_directory
        .table_records()
        .iter()
        .map(|r| r.tag())
        .filter(|t| *t != Tag::new(skip))
        .map(|t| (t, font.table_data(t).unwrap().as_bytes().to_vec()))
        .collect();
    // head.checkSumAdjustment covers the whole file, so it follows the changed outline table.
    for (tag, data) in &mut out {
        if *tag == Tag::new(b"head") {
            data[8..12].fill(0);
        }
    }
    out.sort_by_key(|(t, _)| *t);
    out
}

fn run(s: &mut Session, p: Value) -> Value {
    s.execute("autohint.ps.runFont", &p).unwrap_or_else(|e| panic!("autohint.ps.runFont: {e}"))
}

#[test]
fn autohint_ps_run_font_hints_an_otf_as_the_export_does_and_keeps_the_rest() {
    let dir = scratch("run");
    let mut s = session();
    let plain = dir.join("Plain.otf");
    std::fs::write(&plain, export(&mut s, false)).unwrap();
    let before = std::fs::read(&plain).unwrap();

    let r = run(&mut s, json!({"font": plain, "timestamp": "keep"}));
    let output = dir.join("Plain.autohinted.otf");
    assert_eq!((&r["output"], &r["written"]), (&json!(output), &json!(true)), "{r}");
    let hinted: Vec<&str> = r["hinted"].as_array().unwrap().iter().map(|h| h["glyph"].as_str().unwrap()).collect();
    assert!(hinted.contains(&"l") && hinted.contains(&"o"), "{r}");
    assert_eq!(std::fs::read(&plain).unwrap(), before, "the input is left as it was");

    // The same stems and masks as an export with autohinting on, on the same outline.
    let out = std::fs::read(&output).unwrap();
    let exported = export(&mut s, true);
    for ch in ['l', 'o'] {
        let ours = glyph_commands(&out, ch);
        assert_eq!(ours, glyph_commands(&exported, ch), "{ch}");
        assert_eq!(outline(&ours), outline(&glyph_commands(&before, ch)), "{ch} draws as it did");
    }
    assert!(glyph_commands(&out, 'l').contains(&"vstem 100 180".to_string()));
    assert_eq!(tables_except(&out, b"CFF "), tables_except(&before, b"CFF "), "every other table keeps its bytes");

    // Glyph selection, hintAll and dryRun.
    let again = dir.join("Again.otf");
    let r = run(&mut s, json!({"font": output, "output": again, "hintAll": false, "glyphs": ["l"]}));
    assert_eq!((r["hinted"].as_array().unwrap().len(), &r["skipped"][0]["glyph"]), (0, &json!("l")), "{r}");
    let r = run(&mut s, json!({"font": plain, "dryRun": true, "excludeGlyphs": ["o"]}));
    assert_eq!(r["written"], json!(false));
    assert!(r["hinted"].as_array().unwrap().iter().all(|h| h["glyph"] != "o"), "{r}");

    // Refusals write nothing.
    let refused = dir.join("Refused.otf");
    for bad in [
        json!({"font": plain, "output": refused, "glyphs": ["nope"]}),
        json!({"font": plain, "output": refused, "overlap": "some"}),
        json!({"font": plain, "output": refused, "maxSegments": 0}),
        json!({"font": dir.join("missing.otf"), "output": refused}),
    ] {
        assert!(s.execute("autohint.ps.runFont", &bad).is_err(), "{bad}");
    }
    assert!(!refused.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn autohint_ps_run_font_refuses_a_truetype_font() {
    let dir = scratch("ttf");
    let mut s = session();
    let r = s.execute("file.exportStatic", &json!({"outlines": "truetype", "autohint": false, "timestamp": 0})).unwrap();
    let bytes = base64::engine::general_purpose::STANDARD.decode(r["fonts"][0]["files"][0]["dataBase64"].as_str().unwrap()).unwrap();
    let ttf: &Path = &dir.join("Plain.ttf");
    std::fs::write(ttf, bytes).unwrap();
    let e = s.execute("autohint.ps.runFont", &json!({"font": ttf})).unwrap_err().to_string();
    assert!(e.contains("CFF"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every stem command of a glyph's charstring, sorted.
fn stems(cmds: &[String]) -> Vec<String> {
    let mut out: Vec<String> = cmds.iter().filter(|c| c.contains("stem")).cloned().collect();
    out.sort();
    out
}

#[test]
fn autohint_ps_run_font_hints_an_overlapping_glyph_on_its_overlap_free_outline() {
    let dir = scratch("overlap");
    let mut s = session();
    // `l` as two overlapping stems, 100 to 180 and 140 to 220: one stem 100 to 220 once the
    // overlap is removed.
    s.edit("overlap", |font| {
        let n = |x, y| Node::new(x, y, NodeKind::Line);
        let rect = |x0: f64, x1: f64| Shape::Path(ModelPath::new(true, vec![n(x0, 0.0), n(x1, 0.0), n(x1, 700.0), n(x0, 700.0)]));
        font.glyph_mut("l")?.layer_mut("m01").unwrap().shapes = vec![rect(100.0, 180.0), rect(140.0, 220.0)];
        Ok(())
    })
    .unwrap();
    let export_kept = |s: &mut Session| {
        let r = s.execute("file.exportStatic", &json!({"outlines": "cff", "autohint": false, "removeOverlap": false, "timestamp": 0})).unwrap();
        base64::engine::general_purpose::STANDARD.decode(r["fonts"][0]["files"][0]["dataBase64"].as_str().unwrap()).unwrap()
    };
    let plain = dir.join("Overlap.otf");
    std::fs::write(&plain, export_kept(&mut s)).unwrap();
    let before = std::fs::read(&plain).unwrap();
    assert_eq!(glyph_commands(&before, 'l').iter().filter(|c| c.starts_with("M ")).count(), 2, "the export keeps both contours");

    let forced = dir.join("Forced.otf");
    let r = run(&mut s, json!({"font": plain, "output": forced, "overlap": "all"}));
    assert!(r["hinted"].as_array().unwrap().iter().any(|h| h["glyph"] == "l"), "{r}");
    let ours = glyph_commands(&std::fs::read(&forced).unwrap(), 'l');
    assert_eq!(outline(&ours), outline(&glyph_commands(&before, 'l')), "only the hints change");

    // The stems the source autohinter stores with overlap handling on, written by an export.
    s.execute("autohint.ps.run", &json!({"glyphs": ["l"], "overlap": "all", "hintAll": true})).unwrap();
    let source = glyph_commands(&export_kept(&mut s), 'l');
    assert!(!stems(&source).is_empty(), "{source:?}");
    assert_eq!(stems(&ours), stems(&source));

    // Naming the glyph in overlapGlyphs hints it the same way.
    let listed = dir.join("Listed.otf");
    run(&mut s, json!({"font": plain, "output": listed, "overlapGlyphs": ["l"]}));
    assert_eq!(glyph_commands(&std::fs::read(&listed).unwrap(), 'l'), ours);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The two-master test font with `A` as a box with a counter: stems of 80 in Regular, and in
/// Bold vertical stems of 120 and horizontal ones of 100, with zones and standard stems to match.
fn variable_session(dir: &Path) -> Session {
    let path = dir.join("TestSans.glyphs");
    std::fs::write(&path, crate::export::TWO_MASTERS).unwrap();
    let mut s = Session::new();
    s.execute("file.open", &json!({ "path": path })).unwrap();
    s.edit("setup", |font| {
        let n = |x, y| Node::new(x, y, NodeKind::Line);
        let outer = |x0: f64, y0: f64, x1: f64, y1: f64| Shape::Path(ModelPath::new(true, vec![n(x0, y0), n(x1, y0), n(x1, y1), n(x0, y1)]));
        let inner = |x0: f64, y0: f64, x1: f64, y1: f64| Shape::Path(ModelPath::new(true, vec![n(x0, y0), n(x0, y1), n(x1, y1), n(x1, y0)]));
        {
            let mut a = font.glyph_mut("A")?;
            a.layer_mut("m01").unwrap().shapes = vec![outer(50.0, 0.0, 450.0, 500.0), inner(130.0, 80.0, 370.0, 420.0)];
            a.layer_mut("m02").unwrap().shapes = vec![outer(50.0, 0.0, 550.0, 500.0), inner(170.0, 100.0, 430.0, 400.0)];
        }
        for (master, (h, v)) in Arc::make_mut(&mut font.masters).iter_mut().zip([("(80)", "(80)"), ("(100)", "(120)")]) {
            master.zones = vec![AlignmentZone { pos: 0.0, size: -10.0 }, AlignmentZone { pos: 500.0, size: 10.0 }];
            master.params.0.push(Param::new("postscriptStemSnapH", parse_value(h).unwrap()));
            master.params.0.push(Param::new("postscriptStemSnapV", parse_value(v).unwrap()));
        }
        Ok(())
    })
    .unwrap();
    s
}

/// A CFF2 variable export of the session's font, autohinted or not.
fn variable_export(s: &Session, autohint: bool) -> Vec<u8> {
    use glyphcraft_engine::compile::var::{VarFlavour, VariableOptions, compile_variable};
    use glyphcraft_engine::compile::{HintingOptions, Options};
    let options = Options { hinting: HintingOptions { autohint, strip: false }, ..Options::default() };
    let var = VariableOptions { flavour: VarFlavour::Cff2, ..VariableOptions::default() };
    compile_variable(s.font().unwrap(), None, &options, &var).unwrap().compiled.bytes
}

/// Every stem, mask and drawing command of a glyph's CFF2 charstring at normalized `wght`.
fn cff2_commands(bytes: &[u8], ch: char, wght: f64) -> Vec<String> {
    let font = FontRef::new(bytes).unwrap();
    let gid = font.charmap().map(ch).unwrap();
    let table = font.table_data(Tag::new(b"CFF2")).unwrap();
    let cff = CffFontRef::new_cff2(table.as_bytes(), None).unwrap();
    let coords = [F2Dot14::from_f64(wght)];
    let subfont = cff.subfont(0, &coords).unwrap();
    let mut rec = Record::default();
    cff.evaluate_charstring(&subfont, gid, &coords, &mut rec).unwrap();
    rec.0
}

#[test]
fn autohint_ps_run_font_hints_a_cff2_font_as_the_variable_export_does() {
    let dir = scratch("cff2");
    let mut s = variable_session(&dir);
    let plain = dir.join("PlainVF.otf");
    std::fs::write(&plain, variable_export(&s, false)).unwrap();
    let before = std::fs::read(&plain).unwrap();
    assert!(!cff2_commands(&before, 'A', 0.0).iter().any(|c| c.contains("stem")), "the input is unhinted");

    let r = run(&mut s, json!({"font": plain, "timestamp": "keep"}));
    let hinted: Vec<&str> = r["hinted"].as_array().unwrap().iter().map(|h| h["glyph"].as_str().unwrap()).collect();
    assert!(hinted.contains(&"A"), "{r}");
    let out = std::fs::read(dir.join("PlainVF.autohinted.otf")).unwrap();

    // At each master, the stems and masks of the variable export with autohinting on.
    let exported = variable_export(&s, true);
    for wght in [0.0, 1.0] {
        let ours = cff2_commands(&out, 'A', wght);
        assert!(ours.iter().any(|c| c.starts_with("vstem")) && ours.iter().any(|c| c.starts_with("hstem")), "at {wght}: {ours:?}");
        assert_eq!(ours, cff2_commands(&exported, 'A', wght), "at {wght}");
    }
    assert!(cff2_commands(&out, 'A', 1.0).contains(&"vstem 50 170".to_string()), "{:?}", cff2_commands(&out, 'A', 1.0));
    // The outline draws as it did, at the masters and between them; every other table is kept.
    for wght in [0.0, 0.5, 1.0] {
        assert_eq!(outline(&cff2_commands(&out, 'A', wght)), outline(&cff2_commands(&before, 'A', wght)), "at {wght}");
    }
    assert_eq!(tables_except(&out, b"CFF2"), tables_except(&before, b"CFF2"), "every other table keeps its bytes");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn autohint_ps_run_font_hints_a_cff2_font_on_its_overlap_free_outlines() {
    let dir = scratch("cff2-overlap");
    let mut s = variable_session(&dir);
    // `A` as two overlapping strokes: 100 to 220 once merged in Regular, 100 to 240 in Bold.
    s.edit("overlap", |font| {
        let n = |x, y| Node::new(x, y, NodeKind::Line);
        let stroke = |x: f64| Shape::Path(ModelPath::new(true, vec![n(x, 0.0), n(x + 80.0, 0.0), n(x + 80.0, 500.0), n(x, 500.0)]));
        let mut a = font.glyph_mut("A")?;
        a.layer_mut("m01").unwrap().shapes = vec![stroke(100.0), stroke(140.0)];
        a.layer_mut("m02").unwrap().shapes = vec![stroke(100.0), stroke(160.0)];
        Ok(())
    })
    .unwrap();
    let plain = dir.join("PlainVF.otf");
    std::fs::write(&plain, variable_export(&s, false)).unwrap();
    let before = std::fs::read(&plain).unwrap();
    let exported = variable_export(&s, true);
    let mut hint = |name: &str, options: Value| {
        let output = dir.join(name);
        let mut p = json!({"font": plain, "output": output});
        p.as_object_mut().unwrap().extend(options.as_object().unwrap().clone());
        let r = run(&mut s, p);
        assert!(r["hinted"].as_array().unwrap().iter().any(|h| h["glyph"] == "A"), "{r}");
        assert!(!r["warnings"].to_string().contains("hinted with its overlaps"), "{r}");
        std::fs::read(&output).unwrap()
    };
    let vertical =
        |bytes: &[u8], wght: f64| -> Vec<String> { cff2_commands(bytes, 'A', wght).into_iter().filter(|c| c.starts_with("vstem")).collect() };

    // By default, as with every way of asking for it, both masters get the merged stem.
    let auto = hint("Auto.otf", json!({}));
    for (name, options) in
        [("All.otf", json!({"overlap": "all"})), ("Listed.otf", json!({"overlapGlyphs": ["A"]})), ("Loose.otf", json!({"looseOverlapMapping": true}))]
    {
        let out = hint(name, options);
        for wght in [0.0, 1.0] {
            assert_eq!(cff2_commands(&out, 'A', wght), cff2_commands(&auto, 'A', wght), "{name} at {wght}");
        }
    }
    let as_drawn = hint("None.otf", json!({"overlap": "none", "overlapGlyphs": ["A"]}));
    for (wght, merged) in [(0.0, "vstem 100 220"), (1.0, "vstem 100 240")] {
        assert_eq!(vertical(&auto, wght), [merged], "at {wght}");
        assert_eq!(cff2_commands(&auto, 'A', wght), cff2_commands(&exported, 'A', wght), "as the variable export hints it, at {wght}");
        assert_ne!(vertical(&as_drawn, wght), [merged], "at {wght}");
    }
    // The outline keeps both contours, at the masters and between them.
    for wght in [0.0, 0.5, 1.0] {
        let kept = outline(&cff2_commands(&before, 'A', wght));
        assert_eq!(kept.iter().filter(|c| c.starts_with("M ")).count(), 2);
        for out in [&auto, &as_drawn] {
            assert_eq!(outline(&cff2_commands(out, 'A', wght)), kept, "at {wght}");
        }
    }
    let refused = dir.join("Refused.otf");
    assert!(s.execute("autohint.ps.runFont", &json!({"font": plain, "output": refused, "overlap": "some"})).is_err());
    assert!(!refused.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The `CFF ` table of an OpenType font.
fn cff_table(otf: &[u8]) -> Vec<u8> {
    FontRef::new(otf).unwrap().table_data(Tag::new(b"CFF ")).unwrap().as_bytes().to_vec()
}

/// The stems and drawing commands of glyph `gid` of a bare `CFF ` table.
fn bare_commands(table: &[u8], gid: u32) -> Vec<String> {
    let cff = CffFontRef::new_cff(table, 0, None).unwrap();
    let subfont = cff.subfont(0, &[]).unwrap();
    let mut rec = Record::default();
    cff.evaluate_charstring(&subfont, skrifa::GlyphId::new(gid), &[], &mut rec).unwrap();
    rec.0
}

#[test]
fn autohint_ps_run_font_takes_a_bare_cff_table_and_writes_one() {
    let dir = scratch("bare");
    let mut s = session();
    let otf = export(&mut s, false);
    let table = cff_table(&otf);
    let bare = dir.join("Bare.cff");
    std::fs::write(&bare, &table).unwrap();

    let r = run(&mut s, json!({"font": bare}));
    let output = dir.join("Bare.autohinted.cff");
    assert_eq!(r["output"], json!(output), "{r}");
    let written = std::fs::read(&output).unwrap();
    assert_eq!(written[..2], [1, 0], "a bare table, no sfnt around it");
    assert_eq!(std::fs::read(&bare).unwrap(), table, "the input is left as it was");
    let gid = FontRef::new(&otf).unwrap().charmap().map('l').unwrap().to_u32();
    let (before, after) = (bare_commands(&table, gid), bare_commands(&written, gid));
    assert_eq!(outline(&after), outline(&before));
    assert!(!stems(&after).is_empty() && stems(&before).is_empty(), "{after:?}");

    assert!(s.execute("autohint.ps.runFont", &json!({"font": bare, "face": 1})).is_err(), "it holds one font");
    let dry = run(&mut s, json!({"font": bare, "dryRun": true, "output": dir.join("No.cff")}));
    assert_eq!(dry["written"], json!(false), "{dry}");
    assert!(!dir.join("No.cff").exists());
}

/// A Type 1 font whose `A` is a stem 80 wide and 700 high, in the plain-text form the reader
/// takes after `eexec`.
fn type1_text() -> String {
    let zeros = format!("{}\n", "0".repeat(64)).repeat(8);
    format!(
        "%!PS-AdobeFont-1.0: HintTest-Regular 001.000\n11 dict begin\n/FontName /HintTest-Regular def\n/PaintType 0 def\n\
/FontType 1 def\n/FontMatrix [0.001 0 0 0.001 0 0] readonly def\n/Encoding StandardEncoding def\n\
/FontBBox {{0 0 700 700}} readonly def\ncurrentdict end\n%currentfile eexec\n\
dup\n/Private 9 dict dup begin\n/RD{{string currentfile exch readstring pop}}executeonly def\n/ND{{noaccess def}}executeonly def\n\
/NP{{noaccess put}}executeonly def\n/BlueValues [-10 0 700 710] def\n/StdHW [80] def\n/StdVW [80] def\n/lenIV 4 def\n\
/Subrs 1 array\ndup 0 ## RD {{ return }} NP\nND\n2 index /CharStrings 2 dict dup begin\n\
/.notdef ## RD {{ 0 500 hsbw endchar }} ND\n\
/A ## RD {{ 0 280 hsbw 100 0 rmoveto 80 0 rlineto 0 700 rlineto -80 0 rlineto closepath endchar }} ND\n\
end\nend\nreadonly put\nnoaccess put\ndup /FontName get exch definefont pop\nmark currentfile closefile\n{zeros}cleartomark\n"
    )
}

#[test]
fn autohint_ps_run_font_writes_a_hinted_bare_cff_table_for_a_type_1_font() {
    let dir = scratch("type1");
    let pfa = dir.join("T.pfa");
    std::fs::write(&pfa, type1_text()).unwrap();
    let mut s = Session::new();

    for refused in [json!({"font": pfa, "inPlace": true}), json!({"font": pfa, "face": "Other"})] {
        assert!(s.execute("autohint.ps.runFont", &refused).is_err(), "{refused}");
    }
    assert_eq!(std::fs::read_to_string(&pfa).unwrap(), type1_text());

    let r = run(&mut s, json!({"font": pfa}));
    let output = dir.join("T.autohinted.cff");
    assert_eq!(r["output"], json!(output), "{r}");
    assert!(r["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("Type 1")), "{r}");
    assert!(r["hinted"].as_array().unwrap().iter().any(|h| h["glyph"] == "A"), "{r}");
    let written = std::fs::read(&output).unwrap();
    assert_eq!(written[..2], [1, 0]);
    let a = bare_commands(&written, 1);
    assert!(a.iter().any(|c| c == "vstem 100 180"), "{a:?}");
}

/// The contours a glyph's commands draw, each from its moveto, without the hints.
fn contours(cmds: &[String]) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    for c in outline(cmds) {
        if c.starts_with("M ") {
            out.push(Vec::new());
        }
        if let Some(contour) = out.last_mut() {
            contour.push(c);
        }
    }
    out
}

#[test]
fn autohint_ps_run_font_reorders_contours_only_with_allow_changes() {
    let dir = scratch("changes");
    let mut s = session();
    s.edit("contours", |font| {
        let n = |x, y| Node::new(x, y, NodeKind::Line);
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| Shape::Path(ModelPath::new(true, vec![n(x0, y0), n(x1, y0), n(x1, y1), n(x0, y1)]));
        // Two boxes on their own, then a box and its counter.
        font.glyph_mut("o")?.layer_mut("m01").unwrap().shapes = vec![
            rect(1000.0, 1000.0, 1080.0, 1080.0),
            rect(2000.0, 2000.0, 2080.0, 2080.0),
            rect(0.0, 0.0, 400.0, 500.0),
            Shape::Path(ModelPath::new(true, vec![n(80.0, 80.0), n(80.0, 420.0), n(320.0, 420.0), n(320.0, 80.0)])),
        ];
        Ok(())
    })
    .unwrap();
    let plain = dir.join("P.otf");
    std::fs::write(&plain, export(&mut s, false)).unwrap();
    let drawn = contours(&glyph_commands(&std::fs::read(&plain).unwrap(), 'o'));
    assert_eq!(drawn.len(), 4);

    let entry = |r: &Value| r["hinted"].as_array().unwrap().iter().find(|h| h["glyph"] == "o").cloned().unwrap();
    let kept = run(&mut s, json!({"font": plain, "output": dir.join("Kept.otf")}));
    assert_eq!(entry(&kept).get("outlineChanged"), None, "{kept}");
    assert_eq!(contours(&glyph_commands(&std::fs::read(dir.join("Kept.otf")).unwrap(), 'o')), drawn);

    let r = run(&mut s, json!({"font": plain, "output": dir.join("Moved.otf"), "allowChanges": true}));
    assert_eq!(entry(&r)["outlineChanged"], json!(true), "{r}");
    let moved = contours(&glyph_commands(&std::fs::read(dir.join("Moved.otf")).unwrap(), 'o'));
    assert_ne!(moved, drawn, "{r}");
    let sorted = |mut c: Vec<Vec<String>>| {
        c.sort();
        c
    };
    assert_eq!(sorted(moved), sorted(drawn), "the same contours in another order");
}
