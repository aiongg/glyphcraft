#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_model::{Component, Font, Path, Shape};
use serde_json::json;

use glyphcraft_engine::Session;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("glyphcraft-glyph-order-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn source() -> Font {
    let mut f = Font::new("Order Sans");
    // .notdef and the three letters only: the new font's alphabet would add Z and space.
    f.glyphs.retain(|g| g.name == ".notdef");
    for (name, cp) in [("A", 0x41), ("B", 0x42), ("C", 0x43)] {
        f.add_glyph(name, vec![cp], 600.0).unwrap();
        f.glyph_mut(name).unwrap().layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 500.0, 700.0)));
    }
    f.glyph_mut("C").unwrap().layers[0].shapes.clear();
    f.glyph_mut("C").unwrap().layers[0].shapes.push(Shape::Component(Component::new("A", 0.0, 0.0)));
    Arc::make_mut(&mut f.kerning).ltr.set("m01", "A", "B", -40.0);
    f
}

fn ttf(dir: &std::path::Path) -> PathBuf {
    let f = source();
    let out = glyphcraft_compile::compile_ttf(&f, &glyphcraft_compile::Options::default()).unwrap();
    let path = dir.join("Order.ttf");
    std::fs::write(&path, out.bytes).unwrap();
    path
}

fn names(path: &std::path::Path) -> Vec<String> {
    let bytes = std::fs::read(path).unwrap();
    glyphcraft_tables::reorder::glyph_names(&glyphcraft_tables::read(&bytes, 0).unwrap()).unwrap()
}

#[test]
fn font_rename_glyphs_renames_a_compiled_font_by_goadb_and_pairs() {
    let d = dir("rename");
    let input = ttf(&d);
    let before = std::fs::read(&input).unwrap();
    std::fs::write(d.join("GlyphOrderAndAliasDB"), "# final source\n.notdef .notdef\nAlpha A uni0041\nBeta B\nZeta Z\n").unwrap();
    let mut s = Session::new();
    let r = s
        .execute(
            "font.renameGlyphs",
            &json!({"font": input, "goadb": d.join("GlyphOrderAndAliasDB"), "renames": {"Beta": "Bee"}, "output": d.join("out.ttf")}),
        )
        .unwrap();
    assert_eq!(r["missing"], json!(["Z"]), "{r}");
    let out = names(&d.join("out.ttf"));
    assert!(out.contains(&"Alpha".to_string()) && out.contains(&"Bee".to_string()) && !out.contains(&"A".to_string()), "{out:?}");
    assert_eq!(std::fs::read(&input).unwrap(), before, "the input is never changed");

    let clash = s.execute("font.renameGlyphs", &json!({"font": input, "renames": {"A": "B"}, "output": d.join("clash.ttf")}));
    assert!(clash.is_err());
    assert!(!d.join("clash.ttf").exists(), "a failed rename writes nothing");
}

#[test]
fn font_reorder_glyphs_reorders_a_compiled_font_and_a_source() {
    let d = dir("reorder");
    let input = ttf(&d);
    let mut s = Session::new();
    let r = s.execute("font.reorderGlyphs", &json!({"font": input, "order": ["C", "B"], "output": d.join("out.ttf")})).unwrap();
    let out = names(&d.join("out.ttf"));
    assert_eq!(out[..3], [".notdef", "C", "B"], "{out:?}");
    assert_eq!(r["order"][1][1], json!(1), "pairs are [old index, new index]: {r}");
    let sorted = s.execute("font.reorderGlyphs", &json!({"font": d.join("out.ttf"), "sort": "unicode", "output": d.join("sorted.ttf")})).unwrap();
    assert!(sorted["output"].is_string());
    assert_eq!(names(&d.join("sorted.ttf"))[1..4], ["A", "B", "C"]);
    assert!(s.execute("font.reorderGlyphs", &json!({"font": input, "order": ["nope"], "output": d.join("bad.ttf")})).is_err());
    assert!(s.execute("font.reorderGlyphs", &json!({"font": input, "order": ["A"], "sort": "name"})).is_err(), "one way to give the order");

    // A source: the glyphs move and the kerning keeps its names.
    let src = d.join("Order.glyphcraft");
    crate::io::save(&source(), &src, crate::io::SaveFormat::Native).unwrap();
    s.execute("font.reorderGlyphs", &json!({"font": src, "order": ["C"], "output": d.join("moved.glyphcraft")})).unwrap();
    let (moved, _) = crate::io::open(&d.join("moved.glyphcraft"), None).unwrap();
    let order: Vec<&str> = moved.glyphs.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(order.iter().position(|n| *n == "C"), Some(order.iter().position(|n| *n == ".notdef").map_or(0, |i| i + 1)), "{order:?}");
}

#[test]
fn font_rename_glyphs_renames_a_source_with_its_references() {
    let d = dir("rename-source");
    let src = d.join("Order.glyphcraft");
    crate::io::save(&source(), &src, crate::io::SaveFormat::Native).unwrap();
    let mut s = Session::new();
    s.execute("font.renameGlyphs", &json!({"font": src, "renames": {"A": "Alpha"}, "output": d.join("out.glyphcraft")})).unwrap();
    let (font, _) = crate::io::open(&d.join("out.glyphcraft"), None).unwrap();
    assert!(font.glyph("Alpha").is_some() && font.glyph("A").is_none());
    let c = font.glyph("C").unwrap();
    assert!(matches!(&c.layers[0].shapes[0], Shape::Component(comp) if comp.glyph == "Alpha"), "components follow");
}

#[test]
fn font_rename_glyphs_keeps_given_names_over_production_names_and_reverses_before_renames() {
    let d = dir("rename-precedence");
    let src = d.join("Order.glyphcraft");
    crate::io::save(&source(), &src, crate::io::SaveFormat::Native).unwrap();
    let mut s = Session::new();
    let given = json!({"font": src, "renames": {"A": "Alpha"}, "productionNames": true, "output": d.join("out.glyphcraft")});
    s.execute("font.renameGlyphs", &given).unwrap();
    let (font, _) = crate::io::open(&d.join("out.glyphcraft"), None).unwrap();
    assert!(font.glyph("Alpha").is_some(), "a production name does not undo a given one");

    // A GOADB without .notdef leaves it first.
    std::fs::write(d.join("order"), "B B\nA A\n").unwrap();
    s.execute("font.renameGlyphs", &json!({"font": src, "goadb": d.join("order"), "order": true, "output": d.join("ordered.glyphcraft")})).unwrap();
    let (font, _) = crate::io::open(&d.join("ordered.glyphcraft"), None).unwrap();
    let first: Vec<&str> = font.glyphs.iter().take(3).map(|g| g.name.as_str()).collect();
    assert_eq!(first, [".notdef", "B", "A"]);

    // Reversed, `renames` names glyphs by what the GOADB turned them into.
    let input = ttf(&d);
    std::fs::write(d.join("goadb"), "A alpha\n").unwrap();
    let back = json!({"font": input, "goadb": d.join("goadb"), "reverse": true, "renames": {"alpha": "Aaa"}, "output": d.join("out.ttf")});
    let r = s.execute("font.renameGlyphs", &back).unwrap();
    assert_eq!(r["missing"], json!([]), "{r}");
    assert!(names(&d.join("out.ttf")).contains(&"Aaa".to_string()));
}

#[test]
fn default_names_say_the_operation_and_sources_keep_their_ufos() {
    let d = dir("names");
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let input = ttf(&d);
    let mut s = Session::new();
    s.execute("font.renameGlyphs", &json!({"font": input, "renames": {"A": "Alpha"}})).unwrap();
    s.execute("font.reorderGlyphs", &json!({"font": input, "order": ["C"]})).unwrap();
    assert!(names(&d.join("Order.renamed.ttf")).contains(&"Alpha".to_string()));
    assert_eq!(names(&d.join("Order.reordered.ttf"))[1], "C");

    let ds = d.join("Order.designspace");
    crate::io::save(&source(), &ds, crate::io::SaveFormat::Designspace).unwrap();
    let before = crate::io::open(&ds, None).unwrap().0;
    let rename = json!({"font": ds, "renames": {"A": "Alpha"}});
    assert!(s.execute("font.renameGlyphs", &rename).is_err(), "the copy's UFOs would be the input's");
    assert_eq!(crate::io::open(&ds, None).unwrap().0.glyph("A").map(|g| g.name.clone()), before.glyph("A").map(|g| g.name.clone()));
    let new = d.join("new");
    s.execute("font.renameGlyphs", &json!({"font": ds, "renames": {"A": "Alpha"}, "outputDir": new})).unwrap();
    assert!(crate::io::open(&new.join("Order.renamed.designspace"), None).unwrap().0.glyph("Alpha").is_some());
    let _ = std::fs::remove_dir_all(&d);
}

/// A source that is a folder is read like one that is a file, by every command that also takes compiled fonts.
#[test]
fn sources_stored_as_folders_are_renamed_reordered_listed_measured_and_compared() {
    let d = dir("folders");
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let mut s = Session::new();
    for (extension, format) in [("ufo", crate::io::SaveFormat::Ufo), ("glyphspackage", crate::io::SaveFormat::GlyphsPackage)] {
        let src = d.join(format!("Order.{extension}"));
        crate::io::save(&source(), &src, format).unwrap();
        let renamed = d.join(format!("Renamed.{extension}"));
        s.execute("font.renameGlyphs", &json!({"font": src, "renames": {"A": "Alpha"}, "output": renamed})).unwrap();
        let (font, _) = crate::io::open(&renamed, None).unwrap();
        assert!(font.glyph("Alpha").is_some() && font.glyph("A").is_none(), "{extension}");
        let reordered = d.join(format!("Reordered.{extension}"));
        s.execute("font.reorderGlyphs", &json!({"font": src, "order": ["C", "B"], "output": reordered})).unwrap();
        let (font, _) = crate::io::open(&reordered, None).unwrap();
        assert_eq!(font.glyphs.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), [".notdef", "C", "B", "A"], "{extension}");
        let r = s.execute("font.listGlyphs", &json!({"font": src, "columns": ["cid", "fd"], "glyphs": "A"})).unwrap();
        assert_eq!(r["glyphs"][0]["cid"], serde_json::Value::Null, "{extension}: {r}");
        let r = s.execute("font.reportMetrics", &json!({"font": src, "format": "json", "glyphs": "A"})).unwrap();
        assert_eq!(r["glyphs"][0]["advance"], 600.0, "{extension}: {r}");
        let r = s.execute("font.compareGlyphs", &json!({"a": src, "b": renamed, "what": ["positioning"]}));
        assert!(r.is_ok(), "{extension}: {r:?}");
    }
    let _ = std::fs::remove_dir_all(&d);
}
