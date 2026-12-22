//! Which format a save writes and which paths it rewrites: a UFO keeps its image names when saved
//! into another folder; `audit.fix` in place and `source.merge` write the format of the file they
//! read, which for a native file holding a compiled font is the native one.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::{Image, SourceFormat};
use glyphcraft_testkit::{rect, temp_dir};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

const CHECK: &str = "check.sources.unnecessaryInfoFields";

/// A document with one glyph and a font info field the check above wants cleared.
fn document() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    s.edit("setup", |font| {
        Arc::make_mut(&mut font.info).params.set("year", glyphcraft_model::plist::Value::Number(glyphcraft_model::plist::Number::int(2026)));
        Ok(())
    })
    .unwrap();
    s
}

fn unnecessary(path: &std::path::Path) -> usize {
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": path}));
    let r = run(&mut s, "audit.run", json!({"checks": [CHECK]}));
    r["results"].as_array().unwrap().iter().filter(|x| x["check"] == CHECK).count()
}

#[test]
fn a_ufo_saved_into_another_folder_keeps_its_image_names() {
    let dir = temp_dir("format-picks-images");
    let mut s = document();
    run(&mut s, "file.saveAs", json!({"path": dir.join("one/X.ufo")}));
    // In a UFO's document a bare name is a file of its images folder, there or missing.
    s.edit("image", |font| {
        let mut g = font.glyph_mut("A").unwrap();
        let layer = g.layers.first_mut().unwrap();
        layer.info.image = Some(Image { path: Some("a.png".into()), ..Default::default() });
        Ok(())
    })
    .unwrap();
    run(&mut s, "file.save", json!({}));
    run(&mut s, "file.saveAs", json!({"path": dir.join("two/deeper/Y.ufo")}));
    let font = s.font().unwrap();
    let image = font.glyph("A").unwrap().layers.first().unwrap().info.image.clone().unwrap();
    assert_eq!(image.path.as_deref(), Some("a.png"));
}

/// The names under which the font, its first master and its first instance have the monospaced flag.
fn fixed_pitch_names(font: &glyphcraft_model::Font) -> Vec<String> {
    let lists = [&font.info.params, &font.masters[0].params, &font.instances[0].params];
    lists.iter().flat_map(|l| l.0.iter()).map(|p| p.name.clone()).filter(|n| n.ends_with("sFixedPitch")).collect()
}

/// `isFixedPitch` gives every glyph of a `.glyphs` source the advance of the space, and none of a
/// UFO's: a UFO or designspace saved as `.glyphs` has the long name, in the document and the file.
#[test]
fn a_ufo_source_saved_as_glyphs_keeps_its_advances() {
    let dir = temp_dir("format-picks-fixed-pitch");
    let (short, long) = (vec!["isFixedPitch"; 3], vec!["postscriptIsFixedPitch"; 3]);
    let cases = [
        (SourceFormat::Ufo, "A.glyphs", &long),
        (SourceFormat::Designspace, "B.glyphspackage", &long),
        (SourceFormat::Designspace, "C.glyphcraft", &short),
        (SourceFormat::Glyphs, "D.glyphs", &short),
    ];
    for (from, name, expected) in cases {
        let mut s = document();
        s.edit("fixed pitch", |font| {
            font.source.format = from;
            let on = || glyphcraft_model::plist::Value::Number(glyphcraft_model::plist::Number::int(1));
            Arc::make_mut(&mut font.info).params.set("isFixedPitch", on());
            Arc::make_mut(&mut font.masters)[0].params.set("isFixedPitch", on());
            let mut instance = glyphcraft_model::Instance { name: "Regular".into(), ..Default::default() };
            instance.params.set("isFixedPitch", on());
            font.instances = Arc::new(vec![instance]);
            Ok(())
        })
        .unwrap();
        // A write that no document follows, then Save As.
        let direct = dir.join("direct").join(name);
        std::fs::create_dir_all(dir.join("direct")).unwrap();
        let format = glyphcraft_engine::io::SaveFormat::of_path(&direct).unwrap();
        glyphcraft_engine::io::save(s.font().unwrap(), &direct, format).unwrap();
        run(&mut s, "file.saveAs", json!({"path": dir.join(name)}));
        assert_eq!(&fixed_pitch_names(s.font().unwrap()), expected, "{name}: the document");
        for path in [direct, dir.join(name)] {
            let mut read = Session::new();
            run(&mut read, "file.open", json!({"path": path}));
            assert_eq!(&fixed_pitch_names(read.font().unwrap()), expected, "{}", path.display());
        }
    }
}

#[test]
fn audit_fix_in_place_keeps_the_format_of_the_file() {
    let dir = temp_dir("format-picks-fix");
    for (name, marker) in [("F.glyphspackage", "fontinfo.plist"), ("F.ufo", "metainfo.plist")] {
        let path = dir.join(name);
        let mut s = document();
        run(&mut s, "file.saveAs", json!({"path": path}));
        assert_eq!(unnecessary(&path), 1, "{name}");
        run(&mut Session::new(), "audit.fix", json!({"target": path, "checks": [CHECK], "safeOnly": false, "inPlace": true}));
        assert!(path.join(marker).is_file(), "{name} is still the same kind of folder");
        assert_eq!(unnecessary(&path), 0, "{name}");
    }
}

#[test]
fn a_native_file_holding_a_compiled_font_is_fixed_in_place_as_a_native_file() {
    let dir = temp_dir("format-picks-native");
    let mut s = document();
    s.edit("compiled origin", |font| {
        font.source.format = SourceFormat::Binary;
        Ok(())
    })
    .unwrap();
    let path = dir.join("F.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": path}));
    let before = std::fs::read(&path).unwrap();
    run(&mut Session::new(), "audit.fix", json!({"target": path, "checks": [CHECK], "safeOnly": false, "inPlace": true}));
    let after = std::fs::read(&path).unwrap();
    assert_ne!(before, after);
    assert_eq!(unnecessary(&path), 0);
    // Still a native file, not a source folder or a .glyphs text.
    assert!(path.is_file());
}

#[test]
fn a_file_named_for_another_format_than_it_holds_is_refused() {
    let dir = temp_dir("format-picks-mismatch");
    let mut s = document();
    run(&mut s, "file.saveAs", json!({"path": dir.join("F.glyphcraft")}));
    std::fs::copy(dir.join("F.glyphcraft"), dir.join("G.glyphs")).unwrap();
    let before = std::fs::read(dir.join("G.glyphs")).unwrap();
    let e = Session::new()
        .execute("audit.fix", &json!({"target": dir.join("G.glyphs"), "checks": [CHECK], "safeOnly": false, "inPlace": true}))
        .unwrap_err();
    assert!(e.to_string().contains("holds"), "{e}");
    assert_eq!(std::fs::read(dir.join("G.glyphs")).unwrap(), before);
}

#[test]
fn merging_into_a_native_file_writes_a_native_file() {
    let dir = temp_dir("format-picks-merge");
    let mut s = document();
    s.edit("compiled origin", |font| {
        font.source.format = SourceFormat::Binary;
        Ok(())
    })
    .unwrap();
    run(&mut s, "file.saveAs", json!({"path": dir.join("A.glyphcraft")}));
    s.edit("rename", |font| {
        font.family_name = "Other".into();
        Ok(())
    })
    .unwrap();
    run(&mut s, "file.saveAs", json!({"path": dir.join("B.glyphcraft")}));
    let r = run(
        &mut Session::new(),
        "source.merge",
        json!({"base": dir.join("A.glyphcraft"), "other": dir.join("B.glyphcraft"), "take": "all", "output": dir.join("C.glyphcraft")}),
    );
    assert_eq!(r["format"], "glyphcraft", "{r}");
    let mut check = Session::new();
    run(&mut check, "file.open", json!({"path": dir.join("C.glyphcraft")}));
    assert_eq!(check.font().unwrap().family_name, "Other");
}
