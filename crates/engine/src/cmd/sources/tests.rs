//! Behaviour tests of `source.diff`, `source.merge` and `font.compareGlyphs` on two versions of a
//! synthetic source that differ in every part.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_model::{
    Axis, Extra, Features, Font, Glyph, Instance, KernFirst, KernTable, Kerning, Layer, MasterKerning, Path as Contour, Property, PropertyValue,
    Shape, Snippet,
};
use serde_json::{Value, json};

use crate::Session;
use crate::io::SaveFormat;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("glyphcraft-sources-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn snippet(name: &str, code: &str) -> Snippet {
    serde_json::from_value(json!({ "name": name, "code": code })).unwrap()
}

fn instance(name: &str, wght: f64) -> Instance {
    serde_json::from_value(json!({ "name": name, "location": [wght] })).unwrap()
}

fn kern(entries: &[(&str, &str, &str, f64)]) -> Kerning {
    let table = entries
        .iter()
        .map(|(m, first, second, v)| MasterKerning {
            master: m.to_string(),
            firsts: vec![KernFirst { first: first.to_string(), seconds: vec![(second.to_string(), *v)] }],
        })
        .collect();
    Kerning { ltr: KernTable::new(table), ..Kerning::default() }
}

fn set_glyph(font: &mut Font, name: &str, f: impl FnOnce(&mut Glyph)) {
    let mut g = font.glyphs.get_mut(name).unwrap();
    f(&mut g);
}

/// Version A: two masters on a weight axis, one instance, a designer, a kerning pair with a
/// kerning group, a feature.
fn version_a() -> Font {
    let mut f = Font::new("Sample");
    f.axes = Arc::new(vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }]);
    let mut masters = (*f.masters).clone();
    masters[0].location = vec![400.0];
    let mut bold = masters[0].clone();
    bold.id = "m02".into();
    bold.name = "Bold".into();
    bold.location = vec![700.0];
    masters.push(bold);
    f.masters = Arc::new(masters);
    f.instances = Arc::new(vec![instance("Regular", 400.0)]);
    Arc::make_mut(&mut f.info).properties.0.push(Property {
        key: "designers".into(),
        value: PropertyValue::Single("Ann".into()),
        extra: Extra::new(),
    });
    for name in ["A", "B", "C"] {
        set_glyph(&mut f, name, |g| {
            g.layers[0].shapes.push(Shape::Path(Contour::rect(50.0, 0.0, 550.0, 700.0)));
            let mut bold = Layer::new("m02", 650.0);
            bold.shapes.push(Shape::Path(Contour::rect(40.0, 0.0, 610.0, 700.0)));
            g.layers.push(bold);
        });
    }
    // C is told apart from B by its code point only; make its drawing its own too.
    set_glyph(&mut f, "C", |g| g.layers[0].shapes.push(Shape::Path(Contour::rect(200.0, 200.0, 300.0, 300.0))));
    set_glyph(&mut f, "A", |g| g.kern_groups.left = Some("A".into()));
    f.kerning = Arc::new(kern(&[("m01", "A", "V", -50.0)]));
    f.features = Arc::new(Features { features: vec![snippet("liga", "sub f i by fi;")], ..Features::default() });
    f
}

/// Version B: A changed in every part.
fn version_b() -> Font {
    let mut f = version_a();
    f.family_name = "Sample Pro".into();
    Arc::make_mut(&mut f.info).properties.0[0].value = PropertyValue::Single("Ann and Bo".into());
    Arc::make_mut(&mut f.axes)[0].hidden = true;
    let masters = Arc::make_mut(&mut f.masters);
    masters[1].name = "Heavy".into();
    let mut black = masters[1].clone();
    black.id = "m03".into();
    black.name = "Black".into();
    black.location = vec![900.0];
    masters.push(black);
    Arc::make_mut(&mut f.instances).push(instance("Bold", 700.0));
    set_glyph(&mut f, "A", |g| {
        g.layers[0].shapes = vec![Shape::Path(Contour::rect(60.0, 0.0, 560.0, 700.0))];
        g.layers.push(Layer::new("m03", 700.0));
        g.kern_groups.left = Some("A2".into());
    });
    set_glyph(&mut f, "C", |g| g.name = "C.alt".into());
    set_glyph(&mut f, "a", |g| g.unicodes = vec![0x61, 0xAA]);
    set_glyph(&mut f, "space", |g| g.layers[0].width = 260.0);
    f.glyphs.remove("B");
    let mut dcroat = Glyph::new("Dcroat");
    dcroat.unicodes.push(0x110);
    dcroat.layers.push(Layer::new("m01", 700.0));
    f.glyphs.push(dcroat);
    f.kerning = Arc::new(kern(&[("m01", "A", "V", -60.0), ("m02", "T", "o", -30.0)]));
    let features = Arc::make_mut(&mut f.features);
    features.features[0].code = "sub f l by fl;".into();
    features.classes.push(snippet("caps", "A B C"));
    f
}

fn save(font: &Font, path: &Path) {
    crate::io::save(font, path, SaveFormat::of_path(path).unwrap()).unwrap();
}

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn pair(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let d = dir(name);
    let (a, b) = (d.join("A.glyphcraft"), d.join("B.glyphcraft"));
    save(&version_a(), &a);
    save(&version_b(), &b);
    (a, b, d)
}

#[test]
fn source_diff_of_a_source_with_itself_is_empty() {
    let (a, _, _) = pair("self");
    let r = run(&mut Session::new(), "source.diff", json!({ "a": a, "b": a }));
    assert_eq!(r["same"], json!(true));
    assert_eq!(r["changes"], json!([]));
}

#[test]
fn source_diff_lists_changes_in_every_part() {
    let (a, b, _) = pair("parts");
    let r = run(&mut Session::new(), "source.diff", json!({ "a": a, "b": b }));
    assert_eq!(r["same"], json!(false));
    for part in ["glyphs", "info", "masters", "instances", "axes", "kerning", "features"] {
        assert!(r["summary"][part].as_u64().unwrap() > 0, "no change in {part}: {}", r["summary"]);
    }
    let changes = r["changes"].as_array().unwrap();
    let find = |kind: &str, glyph: &str, field: Option<&str>| {
        changes.iter().any(|c| c["kind"] == kind && c["glyph"] == glyph && field.is_none_or(|f| c["field"] == f))
    };
    assert!(find("renamed", "C.alt", Some("name")), "C to C.alt is a rename");
    assert!(find("removed", "B", None));
    assert!(find("added", "Dcroat", None));
    assert!(find("changed", "A", Some("outlines")));
    assert!(find("added", "A", Some("layer")), "the layer of the added master");
    assert!(find("changed", "a", Some("unicodes")));
    assert!(find("changed", "space", Some("width")));
    assert!(changes.iter().any(|c| c["part"] == "masters" && c["master"] == "Bold" && c["field"] == "name" && c["b"] == "Heavy"));
    assert!(changes.iter().any(|c| c["part"] == "masters" && c["kind"] == "added" && c["master"] == "Black"));
    assert!(changes.iter().any(|c| c["part"] == "kerning" && c["field"] == "ltr A V" && c["a"] == json!(-50.0) && c["b"] == json!(-60.0)));
    // Ids are stable: the same comparison gives the same ids.
    let again = run(&mut Session::new(), "source.diff", json!({ "a": a, "b": b }));
    assert_eq!(r["changes"], again["changes"]);
    // A tolerance hides outline moves smaller than it.
    let near = run(&mut Session::new(), "source.diff", json!({ "a": a, "b": b, "parts": ["glyphs"], "glyphs": ["A"], "tolerance": 20 }));
    assert!(!near["changes"].as_array().unwrap().iter().any(|c| c["field"] == "outlines"));
}

#[test]
fn source_merge_take_all_turns_a_into_b() {
    let (a, b, d) = pair("all");
    let out = d.join("merged.glyphcraft");
    let mut s = Session::new();
    let r = run(&mut s, "source.merge", json!({ "base": a, "other": b, "take": "all", "output": out }));
    assert!(!r["applied"].as_array().unwrap().is_empty());
    let check = run(&mut s, "source.diff", json!({ "a": out, "b": b }));
    assert_eq!(check["changes"], json!([]), "the merge left differences");
    assert_eq!(check["same"], json!(true));
    // BASE is untouched.
    let base = run(&mut s, "source.diff", json!({ "a": a, "b": a }));
    assert_eq!(base["same"], json!(true));
    assert_eq!(crate::io::open(&a, None).unwrap().0.family_name, "Sample");
}

#[test]
fn source_merge_applies_only_the_chosen_change() {
    let (a, b, d) = pair("one");
    let mut s = Session::new();
    let diff = run(&mut s, "source.diff", json!({ "a": a, "b": b, "parts": ["info"] }));
    let id = diff["changes"].as_array().unwrap().iter().find(|c| c["field"] == "familyName").unwrap()["id"].clone();
    let out = d.join("one.glyphcraft");
    run(&mut s, "source.merge", json!({ "base": a, "other": b, "take": [id], "output": out }));
    let merged = crate::io::open(&out, None).unwrap().0;
    assert_eq!(merged.family_name, "Sample Pro");
    assert!(merged.glyph("B").is_some(), "the glyph removal was not taken");
    assert_eq!(merged.masters.len(), 2);
}

#[test]
fn source_merge_refuses_a_stale_change_and_writes_nothing() {
    let (a, b, d) = pair("stale");
    let mut s = Session::new();
    let diff = run(&mut s, "source.diff", json!({ "a": a, "b": b }));
    let id = diff["changes"].as_array().unwrap().iter().find(|c| c["field"] == "familyName").unwrap()["id"].clone();
    // BASE changes after the comparison.
    let mut changed = version_a();
    changed.family_name = "Sample Two".into();
    save(&changed, &a);
    let out = d.join("stale.glyphcraft");
    let err = s.execute("source.merge", &json!({ "base": a, "other": b, "take": [id], "output": out })).unwrap_err().to_string();
    assert!(err.contains("nothing was written"), "{err}");
    assert!(!out.exists());
    // An unknown part is refused before anything is read.
    let err = s.execute("source.merge", &json!({ "base": a, "other": b, "take": "all", "parts": ["hints"], "output": out })).unwrap_err();
    assert!(err.to_string().contains("unknown part"));
    assert!(!out.exists());
}

#[test]
fn source_merge_keeps_a_designspace_out_of_bases_folder_however_it_is_spelled() {
    let d = dir("beside");
    std::fs::create_dir_all(d.join("sub")).unwrap();
    let (a, b) = (d.join("A.designspace"), d.join("B.glyphcraft"));
    save(&version_a(), &a);
    save(&version_b(), &b);
    let out = d.join("sub").join("..").join("M.designspace");
    let err = Session::new().execute("source.merge", &json!({ "base": a, "other": b, "take": "all", "output": out })).unwrap_err();
    assert!(err.to_string().contains("would replace the input's"), "{err}");
    assert!(!d.join("M.designspace").exists());
}

#[test]
fn source_merge_writes_base_format_and_needs_in_place_to_replace_base() {
    let d = dir("format");
    let (a, b) = (d.join("A.glyphs"), d.join("B.glyphcraft"));
    save(&version_a(), &a);
    save(&version_b(), &b);
    let mut s = Session::new();
    let err = s.execute("source.merge", &json!({ "base": a, "other": b, "take": "all", "output": a })).unwrap_err();
    assert!(err.to_string().contains("inPlace"), "{err}");
    let err = s.execute("source.merge", &json!({ "base": a, "other": b, "take": "all", "output": d.join("x.ufo") })).unwrap_err();
    assert!(err.to_string().contains("format"), "{err}");
    let err = s.execute("source.merge", &json!({ "base": a, "other": b, "take": ["info:000000000000"], "inPlace": true })).unwrap_err();
    assert!(err.to_string().contains("nothing was written"), "{err}");
    let out = d.join("M.glyphs");
    let r = run(&mut s, "source.merge", json!({ "base": a, "other": b, "take": "all", "output": out }));
    assert_eq!(r["format"], json!("glyphs"));
    let merged = crate::io::open(&out, None).unwrap().0;
    assert_eq!(merged.source.format, glyphcraft_model::SourceFormat::Glyphs);
    assert_eq!(merged.family_name, "Sample Pro");
    assert!(merged.glyph("C.alt").is_some() && merged.glyph("B").is_none());
}

#[test]
fn font_compare_glyphs_reports_and_copies_differences_to_the_background() {
    let (a, b, _) = pair("glyphs");
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": a }));
    let r = run(&mut s, "font.compareGlyphs", json!({ "a": a, "b": b, "differencesToBackground": true }));
    assert_eq!(r["same"], json!(false));
    assert_eq!(r["onlyInA"], json!(["B", "C"]));
    assert_eq!(r["onlyInB"], json!(["C.alt", "Dcroat"]));
    assert_eq!(r["outlines"], json!([{ "glyph": "A", "master": "Regular" }]));
    assert_eq!(r["names"], json!([{ "glyph": "a", "a": [0x61], "b": [0x61, 0xAA] }]));
    assert_eq!(r["copiedToBackground"], json!(1));
    let font = s.font().unwrap();
    let bg = font.glyph("A").unwrap().layer("m01").unwrap().info.background.clone().unwrap();
    assert_eq!(bg.shapes, vec![Shape::Path(Contour::rect(60.0, 0.0, 560.0, 700.0))]);
    // Near matching accepts the 10-unit move.
    let near = run(&mut s, "font.compareGlyphs", json!({ "a": a, "b": b, "what": ["outlines"], "tolerance": 10 }));
    assert_eq!(near["outlines"], json!([]));
    assert!(s.execute("font.compareGlyphs", &json!({ "a": a, "b": b, "what": ["kerning"] })).is_err());
}

#[test]
fn font_compare_glyphs_leaves_a_locked_glyph_out_of_the_background_copy() {
    let (a, b, _) = pair("glyphs-locked");
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": a }));
    run(&mut s, "glyph.toggleLocked", json!({ "glyphs": ["A"], "locked": true }));
    let before = s.doc().unwrap().font.clone();
    let r = run(&mut s, "font.compareGlyphs", json!({ "a": a, "b": b, "differencesToBackground": true }));
    assert_eq!(r["copiedToBackground"], json!(0));
    assert_eq!(r["skipped"], json!([{ "glyph": "A", "reason": "the glyph is locked" }]));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "nothing else differs, so nothing changes");
}

/// A font with an f_i or f_l ligature, A V kerning of `kern`, and one 12 pixel strike.
fn layout_version(ligature: &str, kern_value: f64, pixels: u8) -> Font {
    let mut f = Font::new("Layout");
    for name in ["f_i", "f_l"] {
        let mut g = Glyph::new(name);
        g.layers.push(Layer::new("m01", 500.0));
        f.glyphs.push(g);
    }
    let second = if ligature == "f_i" { "i" } else { "l" };
    f.features = Arc::new(Features { features: vec![snippet("liga", &format!("sub f {second} by {ligature};"))], ..Features::default() });
    f.kerning = Arc::new(kern(&[("m01", "A", "V", kern_value)]));
    let mut strike = glyphcraft_model::BitmapStrike::new(12, 1);
    let bitmap = |glyph: &str, data: u8| glyphcraft_model::StrikeGlyph {
        glyph: glyph.into(),
        code: None,
        advance: 8,
        scalable_width: None,
        width: 8,
        height: 1,
        left: 0,
        bottom: 0,
        data: vec![data],
        references: Vec::new(),
    };
    strike.glyphs.push(bitmap("A", pixels));
    strike.glyphs.push(bitmap("B", 0xFF));
    if ligature == "f_l" {
        strike.glyphs.push(bitmap("C", 0x0F));
    }
    f.bitmap_strikes = Arc::new(vec![strike]);
    f
}

#[test]
fn font_compare_glyphs_compares_substitutions_positioning_and_bitmaps() {
    let d = dir("compare-layout");
    let (a, b) = (d.join("A.glyphs"), d.join("B.glyphs"));
    save(&layout_version("f_i", -50.0, 0xF0), &a);
    save(&layout_version("f_l", -60.0, 0xF0), &b);
    let mut s = Session::new();
    let r = run(&mut s, "font.compareGlyphs", json!({ "a": a, "b": b, "what": ["substitutions", "positioning"] }));
    assert_eq!(r["same"], json!(false));
    assert_eq!(r["substitutions"], json!([{ "glyph": "f", "onlyInA": ["liga: f i -> f_i"], "onlyInB": ["liga: f l -> f_l"] }]), "{r}");
    let kern = &r["positioning"][0];
    assert_eq!(kern["glyph"], json!("A"), "{r}");
    assert!(kern["onlyInA"][0].as_str().unwrap().contains("-50") && kern["onlyInB"][0].as_str().unwrap().contains("-60"), "{r}");
    let same = run(&mut s, "font.compareGlyphs", json!({ "a": a, "b": a, "what": ["substitutions", "positioning"] }));
    assert_eq!((same["same"].clone(), same["substitutions"].clone()), (json!(true), json!([])));

    let x = layout_version("f_i", -50.0, 0xF0);
    let mut y = layout_version("f_l", -50.0, 0xAA);
    let rows = super::compare_extra::compare_bitmaps(&x, &y).unwrap();
    let kinds: Vec<(Value, Value)> = rows.iter().map(|r| (r["glyph"].clone(), r["difference"].clone())).collect();
    assert_eq!(kinds, [(json!("A"), json!("pixels")), (json!("C"), json!("onlyInB"))]);
    Arc::make_mut(&mut y.bitmap_strikes)[0].ppem = 16;
    let rows = super::compare_extra::compare_bitmaps(&x, &y).unwrap();
    let kinds: Vec<Value> = rows.iter().map(|r| r["difference"].clone()).collect();
    assert_eq!(kinds, [json!("strikeOnlyInA"), json!("strikeOnlyInB")]);
}

#[test]
fn a_merge_never_replaces_other_and_keeps_the_ufos_of_both() {
    let d = dir("keeps-other");
    let (a, b) = (d.join("A.designspace"), d.join("b").join("B.designspace"));
    std::fs::create_dir_all(d.join("b")).unwrap();
    std::fs::create_dir_all(d.join("c")).unwrap();
    crate::io::save(&version_a(), &a, SaveFormat::Designspace).unwrap();
    let mut other = version_a();
    set_glyph(&mut other, "A", |g| g.layers[0].width += 40.0);
    crate::io::save(&other, &b, SaveFormat::Designspace).unwrap();
    let mut s = Session::new();
    let mut merge = |out: PathBuf| s.execute("source.merge", &json!({ "base": a, "other": b, "take": "all", "output": out }));
    assert!(merge(b.clone()).is_err(), "OTHER itself");
    assert!(merge(d.join("b").join("Out.designspace")).is_err(), "beside OTHER");
    assert!(merge(d.join("c").join("..").join("Out.designspace")).is_err(), "beside BASE, its folder spelled another way");
    assert!(!d.join("Out.designspace").exists() && !d.join("b").join("Out.designspace").exists());
    merge(d.join("c").join("Out.designspace")).unwrap();
    let _ = std::fs::remove_dir_all(&d);
}
