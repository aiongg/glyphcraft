//! The session's glyph data, new glyphs' properties and places, and Last Changed stamps.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use glyphcraft_engine::Session;
use glyphcraft_engine::clock::fixed_clock;
use glyphcraft_engine::model::plist::{Str, Value as Plist};
use glyphcraft_engine::model::{Anchor, Component, PropSource, Shape, glyph_props};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn names(s: &Session) -> Vec<String> {
    s.font().unwrap().glyphs.iter().map(|g| g.name.clone()).collect()
}

fn set_param(s: &mut Session, name: &str, value: Plist) {
    s.edit("param", |f| {
        std::sync::Arc::make_mut(&mut f.info).params.set(name, value);
        Ok(())
    })
    .unwrap();
}

#[test]
fn new_glyph_gets_database_properties_and_its_place() {
    let mut s = Session::with_document();
    // Move `space` to the end: the stored order is kept, not re-sorted.
    s.edit("move", |f| {
        let a = f.glyphs.remove("space").unwrap();
        f.glyphs.insert(usize::MAX, glyphcraft_engine::model::Glyph::clone(&a));
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "glyph.newGlyph", json!({"name": "A-cy"}));
    assert_eq!(r["unicodes"], json!(["0410"]));
    let order = names(&s);
    let at = order.iter().position(|n| n == "A-cy").unwrap();
    assert_eq!(r["index"], json!(at));
    assert_eq!(order.get(at - 1).map(String::as_str), Some("z"), "after the Latin letters");
    assert_eq!(order.last().map(String::as_str), Some("space"), "the stored order stays as it was");

    let data = s.glyph_data().unwrap();
    let g = s.font().unwrap().glyph("A-cy").unwrap().clone();
    let p = glyph_props(&g, &data, false);
    assert_eq!((p.script.as_deref(), p.script.source), (Some("cyrillic"), PropSource::Database));
    assert_eq!(p.production_name.as_deref(), Some("uni0410"));

    // Explicit code points win; an alternate gets none.
    assert_eq!(run(&mut s, "glyph.newGlyph", json!({"name": "A-cy.alt"}))["unicodes"], json!([]));
    assert_eq!(run(&mut s, "glyph.newGlyph", json!({"name": "mine", "unicodes": ["E000"]}))["unicodes"], json!(["E000"]));
    // One undo step per new glyph.
    run(&mut s, "edit.undo", json!({}));
    assert!(s.font().unwrap().glyph("mine").is_none());
}

#[test]
fn custom_glyph_data_and_the_ignore_parameter() {
    let mut s = Session::with_document();
    let user = br#"<glyphData><glyph name="myStar" unicode="E100" category="Symbol"/></glyphData>"#;
    let problems = s.set_user_glyph_data(&[("GlyphData.xml", user), ("GlyphData-bad.xml", b"<glyphData><glyph")]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("GlyphData-bad.xml"), "{problems:?}");
    let own = br#"<glyphData><glyph name="myStar" unicode="E200" category="Letter"/></glyphData>"#;
    assert!(s.set_source_glyph_data(&[("GlyphData.xml", own)]).unwrap().is_empty());

    let cp = |s: &Session| s.glyph_data().unwrap().record("myStar").and_then(|r| r.unicode);
    assert_eq!(cp(&s), Some(0xE200), "the source's file wins over the user's");
    set_param(&mut s, "Ignore custom GlyphData file", Plist::Bool(true));
    assert_eq!(cp(&s), Some(0xE100), "the parameter turns the source's file off");
    assert_eq!(run(&mut s, "glyph.newGlyph", json!({"name": "myStar"}))["unicodes"], json!(["E100"]));
}

/// A mark keeps only its own anchors, so what it is built of gives it none to attach by, and alignment leaves it where it is.
/// Alignment after a command knows from the file beside the source that `zzhat` is one; the built-in data does not.
#[test]
fn alignment_reads_what_a_mark_is_from_the_documents_data() {
    let own = br#"<glyphData><glyph name="zzhat" unicode="E300" category="Mark" subCategory="Nonspacing"/></glyphData>"#;
    for (file, x) in [(None, 250.0), (Some(&own[..]), 30.0)] {
        let mut s = Session::with_document();
        if let Some(file) = file {
            assert!(s.set_source_glyph_data(&[("GlyphData.xml", file)]).unwrap().is_empty());
        }
        s.edit("letter", |f| {
            for (name, width, anchors, parts) in [
                ("zzbase", 480.0, vec![("top", 250.0, 500.0)], vec![]),
                ("zztick", 100.0, vec![("_top", 0.0, 500.0)], vec![]),
                ("zzhat", 100.0, vec![("top", 0.0, 700.0)], vec!["zztick"]),
                ("zzletter", 480.0, vec![], vec!["zzbase", "zzhat"]),
            ] {
                f.add_glyph(name, vec![], width)?;
                let mut glyph = f.glyph_mut(name)?;
                let layer = &mut glyph.layers[0];
                layer.anchors.extend(anchors.into_iter().map(|(name, x, y)| Anchor::new(name, x, y)));
                layer.shapes.extend(parts.into_iter().map(|part: &str| {
                    let x = if part == "zzhat" { 30.0 } else { 0.0 };
                    Shape::Component(Component::new(part, x, 0.0))
                }));
            }
            Ok(())
        })
        .unwrap();
        run(&mut s, "spacing.setWidth", json!({"glyphs": ["zzbase"], "value": 500}));
        let letter = s.font().unwrap().glyph("zzletter").unwrap().clone();
        let Some(Shape::Component(hat)) = letter.layers[0].shapes.get(1) else { panic!("{letter:?}") };
        assert_eq!(hat.affine().as_coeffs()[4..], [x, 0.0], "with a file: {}", file.is_some());
        // Slanted about the baseline, a part that attaches by an anchor above it would be moved by alignment, and one that
        // alignment leaves alone would not.
        let slant = json!({"glyph": "zzletter", "shapes": [1], "angle": 10, "origin": "baseline"});
        let freed = run(&mut s, "transform.slantRight", slant).get("freed").map(|freed| freed[0]["components"].clone());
        assert_eq!(freed, file.is_none().then(|| json!([1])));
    }
}

/// The slant for one script applies to a letter whose script only the file beside the source gives.
#[test]
fn align_selection_leans_by_the_script_from_the_documents_data() {
    let own = br#"<glyphData><glyph name="zzletter" unicode="E300" category="Letter" script="cyrillic"/></glyphData>"#;
    for (file, x) in [(None, 100.0), (Some(&own[..]), 100.0 + 500.0 * 10f64.to_radians().tan())] {
        let mut s = Session::with_document();
        if let Some(file) = file {
            assert!(s.set_source_glyph_data(&[("GlyphData.xml", file)]).unwrap().is_empty());
        }
        set_param(&mut s, "italicAngle", Plist::String(Str::new("cyrillic: 10")));
        s.edit("letter", |f| Ok(f.add_glyph("zzletter", vec![], 600.0)?)).unwrap();
        let nodes = json!([{"x": 100, "y": 0}, {"x": 300, "y": 0}, {"x": 300, "y": 100}]);
        run(&mut s, "path.addPath", json!({"glyph": "zzletter", "nodes": nodes}));
        run(&mut s, "anchor.add", json!({"glyph": "zzletter", "name": "top", "x": 0, "y": 500}));
        let out = run(&mut s, "path.alignSelection", json!({"glyph": "zzletter", "anchors": ["top"], "points": [[0, 0]]}));
        let got = out["x"].as_f64().unwrap();
        assert!((got - x).abs() <= 0.5, "with a file: {}: {got}", file.is_some());
    }
}

#[test]
fn edits_stamp_last_changed_unless_the_font_says_not_to() {
    let mut s = Session::with_document();
    let stamp = |s: &Session, g: &str| s.font().unwrap().glyph(g).unwrap().info.last_change.clone();
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["A"], "value": 630}));
    assert_eq!(stamp(&s, "A"), None, "a session without a clock stamps nothing");

    s.set_clock(Some(fixed_clock(1_791_460_800)));
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["A"], "value": 640}));
    assert_eq!(stamp(&s, "A").as_deref(), Some("2026-10-08 12:00:00 +0000"));
    assert_eq!(stamp(&s, "B"), None, "untouched glyphs keep theirs");
    run(&mut s, "glyph.newGlyph", json!({"name": "new"}));
    assert!(stamp(&s, "new").is_some());

    set_param(&mut s, "Write lastChange", Plist::Bool(false));
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["B"], "value": 640}));
    assert_eq!(stamp(&s, "B"), None);
    set_param(&mut s, "Write lastChange", Plist::String(Str::new("1")));
    set_param(&mut s, "Disable Last Change", Plist::Bool(true));
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["B"], "value": 650}));
    assert_eq!(stamp(&s, "B"), None);
}

/// The files of the settings folder's `Info` folder apply to new and opened documents, the groups named through them; a
/// broken one is reported and the others hold.
#[test]
fn the_settings_folders_info_folder_is_read() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-info-{}", std::process::id()));
    let info = dir.join("Info");
    std::fs::create_dir_all(&info).unwrap();
    let data: &[u8] = br#"<glyphData><glyph unicode="E123" name="myGlyph" category="Letter" script="latin"/></glyphData>"#;
    std::fs::write(info.join("GlyphData.xml"), data).unwrap();
    std::fs::write(info.join("GlyphData-bad.xml"), b"<glyphData><glyph").unwrap();
    std::fs::write(info.join("Other.xml"), b"<glyphData><glyph").unwrap();
    std::fs::write(info.join("Groups.plist"), b"\xff\xfe").unwrap();
    let mut s = Session::new();
    let problems = s.load_user_info(&dir);
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems.iter().any(|p| p.contains("GlyphData-bad.xml")) && problems.iter().any(|p| p.contains("Groups.plist")), "{problems:?}");
    run(&mut s, "file.new", json!({}));
    run(&mut s, "glyph.newGlyph", json!({"name": "myGlyph"}));
    assert_eq!(s.font().unwrap().glyph("myGlyph").unwrap().unicodes, [0xE123]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Filter files belong to the document opened beside them; a broken one is a warning.
#[test]
fn filter_files_beside_a_source_belong_to_that_document() {
    let root = std::env::temp_dir().join(format!("glyphcraft-filter-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (one, two) = (root.join("one"), root.join("two"));
    for (dir, title, glyph) in [(&one, "First", "A"), (&two, "Second", "B")] {
        std::fs::create_dir_all(dir).unwrap();
        let mut s = Session::new();
        run(&mut s, "file.new", json!({}));
        run(&mut s, "file.saveAs", json!({"path": dir.join("Font.glyphcraft")}));
        std::fs::write(dir.join(format!("CustomFilter {title}.plist")), format!("({{name = Mine; list = ({glyph});}})")).unwrap();
    }
    std::fs::write(two.join("CustomFilter Broken.plist"), "(").unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": one.join("Font.glyphcraft")}));
    let opened = run(&mut s, "file.open", json!({"path": two.join("Font.glyphcraft")}));
    assert!(opened["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("CustomFilter Broken.plist")), "{opened}");
    let found = run(&mut s, "fontView.queryGlyphs", json!({"entries": ["fileFilters/Second/Mine"]}));
    assert_eq!(found["glyphs"], json!(["B"]));
    assert!(s.execute("fontView.queryGlyphs", &json!({"entries": ["fileFilters/First/Mine"]})).is_err());
    // Read only: the filter commands do not reach them.
    assert!(s.execute("fontView.removeFilter", &json!({"filter": "fileFilters/Second/Mine"})).is_err());
    let _ = std::fs::remove_dir_all(&root);
}

/// The system-wide Info folder is read under the user's.
#[test]
fn the_users_info_files_win_over_the_system_wide_ones() {
    let root = std::env::temp_dir().join(format!("glyphcraft-system-info-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (system, user) = (root.join("system"), root.join("settings").join("Info"));
    std::fs::create_dir_all(&system).unwrap();
    std::fs::create_dir_all(&user).unwrap();
    let record = |name: &str, code: &str| format!(r#"<glyphData><glyph name="{name}" unicode="{code}" category="Letter"/></glyphData>"#);
    std::fs::write(system.join("GlyphData.xml"), record("shared", "E001")).unwrap();
    std::fs::write(system.join("GlyphData-only.xml"), record("systemOnly", "E002")).unwrap();
    std::fs::write(user.join("GlyphData.xml"), record("shared", "E003")).unwrap();
    std::fs::write(system.join("Groups.plist"), "{languages = ({name = Both; list = (A);}, {name = Shared; list = (C);});}").unwrap();
    std::fs::write(user.join("Groups.plist"), "{languages = ({name = Both; list = (B);});}").unwrap();
    let mut s = Session::new();
    assert_eq!(s.load_info(Some(&system), &root.join("settings")), Vec::<String>::new());
    run(&mut s, "file.new", json!({}));
    for (name, code) in [("shared", 0xE003), ("systemOnly", 0xE002)] {
        run(&mut s, "glyph.newGlyph", json!({"name": name}));
        assert_eq!(s.font().unwrap().glyph(name).unwrap().unicodes, [code], "{name}");
    }
    for (entry, glyph) in [("languages/Both", "B"), ("languages/Shared", "C")] {
        let found = run(&mut s, "fontView.queryGlyphs", json!({"entries": [entry]}));
        assert_eq!(found["glyphs"], json!([glyph]), "{entry}");
    }
    let _ = std::fs::remove_dir_all(&root);
}
