//! `font.renameGlyphs` and `font.reorderGlyphs` on source files and compiled fonts (H5.test.5): renames follow
//! into components and kerning, names a list mentions that the font lacks are reported, a refused call writes
//! nothing and the input is never changed.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::io::{SaveFormat, open, save};
use glyphcraft_engine::model::{Component, Features, Font, Path, Shape, Snippet};
use serde_json::{Value, json};

/// A scratch folder of its own for a test.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("glyphcraft-order-it-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `.notdef`, `A`, `B` and `C`; `C` is a component of `A`; kerning between `A` and `B`.
fn source() -> Font {
    let mut f = Font::new("Order Sans");
    f.glyphs.retain(|g| g.name == ".notdef");
    for (name, cp) in [("A", 0x41), ("B", 0x42), ("C", 0x43)] {
        f.add_glyph(name, vec![cp], 600.0).unwrap();
        f.glyph_mut(name).unwrap().layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 500.0, 700.0)));
    }
    let mut c = f.glyph_mut("C").unwrap();
    c.layers[0].shapes.clear();
    c.layers[0].shapes.push(Shape::Component(Component::new("A", 0.0, 0.0)));
    drop(c);
    Arc::make_mut(&mut f.kerning).ltr.set("m01", "A", "B", -40.0);
    f
}

fn plist_array(names: &[Value]) -> glyphcraft_engine::model::plist::Array {
    use glyphcraft_engine::model::plist;
    let items = names.iter().filter_map(Value::as_str).map(|n| plist::Value::String(plist::Str::new(n))).collect();
    plist::Array { items, ..Default::default() }
}

fn write_source(d: &Dir) -> PathBuf {
    let path = d.at("Order.glyphcraft");
    save(&source(), &path, SaveFormat::Native).unwrap();
    path
}

fn ttf(d: &Dir) -> PathBuf {
    let out = glyphcraft_engine::compile::compile_ttf(&source(), &glyphcraft_engine::compile::Options::default()).unwrap();
    let path = d.at("Order.ttf");
    std::fs::write(&path, out.bytes).unwrap();
    path
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn names_of_source(path: &FsPath) -> Vec<String> {
    open(path, None).unwrap().0.glyphs.iter().map(|g| g.name.clone()).collect()
}

fn names_of_ttf(path: &FsPath) -> Vec<String> {
    let bytes = std::fs::read(path).unwrap();
    glyphcraft_tables::reorder::glyph_names(&glyphcraft_tables::read(&bytes, 0).unwrap()).unwrap()
}

#[test]
fn renaming_in_a_source_follows_into_components_and_kerning_and_reports_missing_names() {
    let d = Dir::new("rename");
    let input = write_source(&d);
    let before = std::fs::read(&input).unwrap();
    let mut s = Session::new();
    let r = run(&mut s, "font.renameGlyphs", json!({"font": input, "renames": {"A": "Alpha", "Nope": "Other"}, "output": d.at("out.glyphcraft")}));
    assert_eq!(r["renamed"], json!([{"from": "A", "to": "Alpha"}]), "{r}");
    assert_eq!(r["missing"], json!(["Nope"]), "{r}");
    let (font, _) = open(&d.at("out.glyphcraft"), None).unwrap();
    assert!(font.glyph("Alpha").is_some() && font.glyph("A").is_none());
    assert_eq!(font.glyph("Alpha").unwrap().unicodes, vec![0x41], "the code point stays");
    let c = font.glyph("C").unwrap();
    assert!(matches!(&c.layers[0].shapes[0], Shape::Component(comp) if comp.glyph == "Alpha"), "the component follows");
    assert_eq!(font.kerning.ltr.get("m01", "Alpha", "B"), Some(-40.0), "the kerning follows");
    assert_eq!(font.kerning.ltr.get("m01", "A", "B"), None);
    assert_eq!(std::fs::read(&input).unwrap(), before, "the input is never changed");
}

#[test]
fn a_goadb_renames_a_source_and_unknown_names_in_it_are_reported() {
    let d = Dir::new("goadb");
    let input = write_source(&d);
    // The GOADB renames from its second column to its first; Z is not in the font.
    std::fs::write(d.at("GOADB"), "# final source\n.notdef .notdef\nBeta B\nAlpha A\nZeta Z\n").unwrap();
    let mut s = Session::new();
    let r = run(&mut s, "font.renameGlyphs", json!({"font": input, "goadb": d.at("GOADB"), "order": true, "output": d.at("out.glyphcraft")}));
    assert_eq!(r["missing"], json!(["Z"]), "{r}");
    let names = names_of_source(&d.at("out.glyphcraft"));
    assert_eq!(names[..3], [".notdef", "Beta", "Alpha"], "`order` puts the glyphs in the GOADB's order: {names:?}");
    assert!(names.contains(&"C".to_string()), "a glyph the GOADB lacks stays: {names:?}");
    // `updateUnicodes` and `order` need a GOADB.
    let e = s.execute("font.renameGlyphs", &json!({"font": input, "order": true, "output": d.at("x.glyphcraft")})).unwrap_err().to_string();
    assert!(e.contains("goadb"), "{e}");
    assert!(!d.at("x.glyphcraft").exists());
}

#[test]
fn a_rename_that_clashes_or_names_a_bad_glyph_writes_nothing() {
    let d = Dir::new("clash");
    let input = write_source(&d);
    let mut s = Session::new();
    for renames in [json!({"A": "B"}), json!({"A": "X", "B": "X"}), json!({"A": ""})] {
        let r = s.execute("font.renameGlyphs", &json!({"font": input, "renames": renames, "output": d.at("bad.glyphcraft")}));
        assert!(r.is_err(), "{renames}: {r:?}");
        assert!(!d.at("bad.glyphcraft").exists(), "{renames}: a failed rename writes nothing");
    }
    // An output that exists is not replaced with noClobber.
    std::fs::write(d.at("there.glyphcraft"), b"keep").unwrap();
    let r = s.execute("font.renameGlyphs", &json!({"font": input, "renames": {"A": "Alpha"}, "output": d.at("there.glyphcraft"), "noClobber": true}));
    assert!(r.is_err());
    assert_eq!(std::fs::read(d.at("there.glyphcraft")).unwrap(), b"keep");
    assert!(s.execute("font.renameGlyphs", &json!({"font": d.at("missing.glyphcraft"), "renames": {"A": "B"}})).is_err(), "no such file");
}

/// A designspace saved beside its input names the same UFOs: writing it would change the input.
#[test]
fn a_changed_designspace_does_not_replace_the_ufos_of_its_input() {
    let d = Dir::new("own-ufos");
    let mut font = source();
    let mut bold = font.masters[0].clone();
    bold.id = "m02".into();
    bold.name = "Bold".into();
    Arc::make_mut(&mut font.masters).push(bold);
    let input = d.at("Order.designspace");
    save(&font, &input, SaveFormat::Designspace).unwrap();
    let ufo = std::fs::read_dir(&d.0).unwrap().map(|e| e.unwrap().path()).find(|p| p.extension().is_some_and(|x| x == "ufo")).unwrap();
    let lib = ufo.join("lib.plist");
    let before = std::fs::read(&lib).unwrap();
    let mut s = Session::new();
    for (id, p) in [
        ("font.reorderGlyphs", json!({"font": input, "order": ["C"]})),
        ("font.renameGlyphs", json!({"font": input, "renames": {"A": "Alpha"}})),
        ("font.transform", json!({"font": input, "scale": 0.5})),
        ("outlines.convertCurves", json!({"input": input, "to": "quadratic"})),
    ] {
        let e = s.execute(id, &p).unwrap_err().to_string();
        assert!(e.contains("UFO"), "{id}: {e}");
        assert_eq!(std::fs::read(&lib).unwrap(), before, "{id}");
    }
    std::fs::create_dir_all(d.at("elsewhere")).unwrap();
    run(&mut s, "font.reorderGlyphs", json!({"font": input, "order": ["C"], "outputDir": d.at("elsewhere")}));
    assert_eq!(std::fs::read(&lib).unwrap(), before);
    // In place it does what it was asked to, also when a second designspace names the UFOs.
    std::fs::copy(&input, d.at("Second.designspace")).unwrap();
    run(&mut s, "font.reorderGlyphs", json!({"font": input, "order": ["C"], "inPlace": true}));
    assert_ne!(std::fs::read(&lib).unwrap(), before);
}

#[test]
fn reordering_a_source_by_an_order_file_keeps_notdef_first_and_refuses_unknown_names() {
    let d = Dir::new("order-source");
    let input = write_source(&d);
    std::fs::write(d.at("order.txt"), "# my order\n\nC\n  B  # trailing comment\n").unwrap();
    let mut s = Session::new();
    let r = run(&mut s, "font.reorderGlyphs", json!({"font": input, "orderFile": d.at("order.txt"), "output": d.at("out.glyphcraft")}));
    assert!(r["order"].is_array(), "{r}");
    assert_eq!(names_of_source(&d.at("out.glyphcraft")), [".notdef", "C", "B", "A"], "glyphs the file leaves out follow in their old order");

    std::fs::write(d.at("bad.txt"), "C\nnope\n").unwrap();
    let e = s
        .execute("font.reorderGlyphs", &json!({"font": input, "orderFile": d.at("bad.txt"), "output": d.at("bad.glyphcraft")}))
        .unwrap_err()
        .to_string();
    assert!(e.contains("nope"), "the unknown name is reported: {e}");
    assert!(!d.at("bad.glyphcraft").exists());
    // One way to give the order, and a sort a source cannot do.
    for p in [json!({"order": ["C"], "orderFile": d.at("order.txt")}), json!({}), json!({"sort": "size"})] {
        let mut p = p;
        p["font"] = json!(input);
        p["output"] = json!(d.at("bad.glyphcraft"));
        assert!(s.execute("font.reorderGlyphs", &p).is_err(), "{p}");
    }
    // The font's own order parameter gives way to the new order, or it would undo it in an export.
    let mut font = source();
    let strings = ["**Mine**", "B", "gone", "C"].map(|n| Value::String(n.into()));
    Arc::make_mut(&mut font.info).params.set("glyphOrder", glyphcraft_engine::model::plist::Value::Array(plist_array(&strings)));
    let own = d.at("own.glyphcraft");
    save(&font, &own, SaveFormat::Native).unwrap();
    run(&mut s, "font.reorderGlyphs", json!({"font": own, "order": ["A"], "output": d.at("moved.glyphcraft")}));
    let (moved, _) = open(&d.at("moved.glyphcraft"), None).unwrap();
    let order: Vec<&str> = glyphcraft_engine::model::glyph_order(&moved).iter().map(|i| moved.glyphs.as_arcs()[*i].name.as_str()).collect();
    assert_eq!(order, [".notdef", "A", "B", "C"], "the rest follow in the order the parameter gave");
    assert_eq!(glyphcraft_engine::model::glyph_order_names(&moved), [".notdef", "A", "B", "C", "gone"]);

    run(&mut s, "font.reorderGlyphs", json!({"font": input, "sort": "name", "output": d.at("sorted.glyphcraft")}));
    let sorted = names_of_source(&d.at("sorted.glyphcraft"));
    assert_eq!(sorted[1..], ["A", "B", "C"], "{sorted:?}");
}

#[test]
fn reordering_a_compiled_font_by_an_order_file_and_renaming_it_by_a_map_file() {
    let d = Dir::new("compiled");
    let input = ttf(&d);
    let before = std::fs::read(&input).unwrap();
    std::fs::write(d.at("order.txt"), "C\nB\n").unwrap();
    let mut s = Session::new();
    let r = run(&mut s, "font.reorderGlyphs", json!({"font": input, "orderFile": d.at("order.txt"), "output": d.at("out.ttf")}));
    let names = names_of_ttf(&d.at("out.ttf"));
    assert_eq!(names[..4], [".notdef", "C", "B", "A"], "{names:?}");
    assert_eq!(r["order"].as_array().unwrap().len(), names.len(), "one [old, new] pair per glyph: {r}");
    // An unknown name in the file refuses the call and writes nothing.
    std::fs::write(d.at("bad.txt"), "C\nnope\n").unwrap();
    assert!(s.execute("font.reorderGlyphs", &json!({"font": input, "orderFile": d.at("bad.txt"), "output": d.at("bad.ttf")})).is_err());
    assert!(!d.at("bad.ttf").exists());

    // A map file: the new name, then the old one; names it lists that the font lacks are reported.
    std::fs::write(d.at("map.txt"), "Alpha A\nZed Z\n").unwrap();
    let r = run(&mut s, "font.renameGlyphs", json!({"font": input, "map": d.at("map.txt"), "output": d.at("renamed.ttf")}));
    assert_eq!(r["missing"], json!(["Z"]), "{r}");
    assert_eq!(r["renamed"], json!([{"from": "A", "to": "Alpha"}]), "{r}");
    assert!(names_of_ttf(&d.at("renamed.ttf")).contains(&"Alpha".to_string()));
    // A source file cannot be given to a command as a compiled font by mistake, and the input stays as it was.
    assert_eq!(std::fs::read(&input).unwrap(), before);
}

/// The `GSUB` table of the source's TrueType export.
fn gsub(font: &Font) -> Vec<u8> {
    let out = glyphcraft_engine::compile::compile_ttf(font, &glyphcraft_engine::compile::Options::default()).unwrap();
    let font = skrifa::FontRef::new(&out.bytes).unwrap();
    font.table_data(skrifa::Tag::new(b"GSUB")).unwrap().as_bytes().to_vec()
}

#[test]
fn renaming_in_a_source_rewrites_feature_code_that_compiles_to_the_same_gsub() {
    let d = Dir::new("feature-code");
    let mut f = source();
    let entry = |name: &str, code: &str| Snippet { name: name.into(), code: code.into(), ..Snippet::default() };
    f.features = Arc::new(Features {
        prefixes: Vec::new(),
        classes: vec![entry("Cl", "A-B")],
        features: vec![
            entry("liga", "# A and B\nsub A B by C;"),
            entry("salt", "sub [A-B] by [B - C];"),
            entry("ss01", "sub @Cl by C;"),
            entry("mark", "markClass C <anchor 0 700> @TOP;\npos base [A B] <anchor 250 700> mark @TOP;"),
        ],
    });
    let input = d.at("Features.glyphcraft");
    save(&f, &input, SaveFormat::Native).unwrap();
    let mut s = Session::new();
    let r = run(&mut s, "font.renameGlyphs", json!({"font": input, "renames": {"A": "B", "B": "A"}, "output": d.at("out.glyphcraft")}));
    assert_eq!(r["stillUsed"], json!([]), "a swapped name is not a left-over use: {r}");
    let (renamed, _) = open(&d.at("out.glyphcraft"), None).unwrap();
    assert_eq!(renamed.features.classes[0].code, "B A", "a range that no longer sorts is written out");
    assert_eq!(renamed.features.features[0].code, "# A and B\nsub B A by C;");
    assert_eq!(renamed.features.features[1].code, "sub [B A] by [A C];");
    assert_eq!(renamed.features.features[3].code, "markClass C <anchor 0 700> @TOP;\npos base [B A] <anchor 250 700> mark @TOP;");
    assert_eq!(gsub(&renamed), gsub(&f));

    // What cannot be rewritten is listed with its entry.
    let mut g = source();
    g.features = Arc::new(Features { features: vec![entry("kern", "pos [A $[name == B]] ${B:width};")], ..Features::default() });
    let input = d.at("Token.glyphcraft");
    save(&g, &input, SaveFormat::Native).unwrap();
    let r = run(&mut s, "font.renameGlyphs", json!({"font": input, "renames": {"B": "Beta"}, "output": d.at("token-out.glyphcraft")}));
    let (renamed, _) = open(&d.at("token-out.glyphcraft"), None).unwrap();
    assert_eq!(renamed.features.features[0].code, "pos [A $[name == B]] ${Beta:width};");
    assert_eq!(r["stillUsed"], json!([{"name": "B", "place": "feature `kern`"}]), "{r}");
}

/// The glyph name each code point of a compiled font maps to.
fn encoded(path: &FsPath) -> Vec<(u32, String)> {
    let font = glyphcraft_tables::read(&std::fs::read(path).unwrap(), 0).unwrap();
    let names = glyphcraft_tables::reorder::glyph_names(&font).unwrap();
    let codes = glyphcraft_tables::reorder::glyph_code_points(&font).unwrap();
    let mut out: Vec<(u32, String)> = codes.iter().zip(&names).flat_map(|(cps, n)| cps.iter().map(move |c| (*c, n.clone()))).collect();
    out.sort();
    out
}

#[test]
fn a_goadb_sets_the_code_points_of_a_compiled_font() {
    let d = Dir::new("unicodes");
    let input = ttf(&d);
    let e = |c: u32, n: &str| (c, n.to_string());
    assert_eq!(encoded(&input), [e(0x41, "A"), e(0x42, "B"), e(0x43, "C")]);
    // Alpha takes U+0391 and a code point past the BMP for U+0041; Beta has no third column and keeps
    // U+0042; the third line names a glyph by the final name the font already has.
    std::fs::write(d.at("GOADB"), "Beta B\nAlpha A uni0391,u1F600\nC C.old uni0063\nZeta Z uni005A\n").unwrap();
    let mut s = Session::new();
    let r = run(
        &mut s,
        "font.renameGlyphs",
        json!({"font": input, "goadb": d.at("GOADB"), "updateUnicodes": true, "order": true, "output": d.at("out.ttf")}),
    );
    assert_eq!(r["missing"], json!(["C.old", "Z"]), "{r}");
    assert_eq!(names_of_ttf(&d.at("out.ttf"))[..4], [".notdef", "Beta", "Alpha", "C"], "the new order applies too");
    assert_eq!(encoded(&d.at("out.ttf")), [e(0x42, "Beta"), e(0x63, "C"), e(0x391, "Alpha"), e(0x1F600, "Alpha")]);

    // Applied the other way, a line names its glyph by the final name.
    run(
        &mut s,
        "font.renameGlyphs",
        json!({"font": d.at("out.ttf"), "goadb": d.at("GOADB"), "reverse": true, "updateUnicodes": true, "output": d.at("back.ttf")}),
    );
    assert_eq!(encoded(&d.at("back.ttf")), [e(0x42, "B"), e(0x63, "C.old"), e(0x391, "A"), e(0x1F600, "A")]);

    // Without the switch the code points stay; one code point for two glyphs writes nothing.
    run(&mut s, "font.renameGlyphs", json!({"font": input, "goadb": d.at("GOADB"), "output": d.at("names.ttf")}));
    assert_eq!(encoded(&d.at("names.ttf")), [e(0x41, "Alpha"), e(0x42, "Beta"), e(0x43, "C")]);
    std::fs::write(d.at("twice"), "Beta B uni0061\nAlpha A uni0061\n").unwrap();
    let clash = json!({"font": input, "goadb": d.at("twice"), "updateUnicodes": true, "output": d.at("clash.ttf")});
    let error = s.execute("font.renameGlyphs", &clash).unwrap_err().to_string();
    assert!(error.contains("U+0061"), "{error}");
    assert!(!d.at("clash.ttf").exists());
}

/// A line of the GOADB still means its glyph when `renames` gives that glyph another name.
#[test]
fn goadb_code_points_and_order_follow_a_glyph_renamed_again() {
    let d = Dir::new("again");
    std::fs::write(d.at("GOADB"), "Beta B uni0392\nAlpha A uni0391\n").unwrap();
    let mut s = Session::new();
    // The second rename swaps the names the GOADB gave.
    let renames = json!({"Alpha": "Beta", "Beta": "Alpha"});
    for (input, name) in [(write_source(&d), "out.glyphcraft"), (ttf(&d), "out.ttf")] {
        let out = d.at(name);
        let p = json!({"font": input, "goadb": d.at("GOADB"), "renames": renames, "updateUnicodes": true, "order": true, "output": out});
        run(&mut s, "font.renameGlyphs", p);
        let (font, _) = open(&out, None).unwrap();
        let of = |glyph: &str| font.glyph(glyph).unwrap().unicodes.clone();
        assert_eq!((of("Beta"), of("Alpha")), (vec![0x391], vec![0x392]), "{name}: A is Beta now, and B is Alpha");
        let names: Vec<&str> = font.glyphs.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names[..3], [".notdef", "Alpha", "Beta"], "{name}: B comes first in the GOADB");
    }
}
