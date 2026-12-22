//! A WOFF2 file with transformed tables opens, is inspected and lists its table directory.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

#[test]
fn a_woff2_file_opens_view_only() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-woff2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Session::with_document();
    let ttf = dir.join("Untitled.ttf");
    run(&mut s, "file.exportStatic", json!({ "destination": ttf, "timestamp": 0 }));
    let woff2 = dir.join("Untitled.woff2");
    let wrapped = glyphcraft_decompile::container::woff2::encode(&std::fs::read(&ttf).unwrap(), &Default::default()).unwrap();
    std::fs::write(&woff2, wrapped).unwrap();

    let from_ttf = run(&mut s, "file.open", json!({ "path": ttf }));
    let opened = run(&mut s, "file.open", json!({ "path": woff2 }));
    assert_eq!((opened["format"].as_str(), opened["viewOnly"].as_bool()), (Some("binary"), Some(true)));
    assert_eq!(opened["glyphs"], from_ttf["glyphs"]);

    let info = run(&mut s, "font.inspect", json!({ "input": woff2, "sections": ["format", "names"] }));
    assert_eq!((info["format"]["kind"].as_str(), info["names"]["family"].as_str()), (Some("WOFF2"), Some("Untitled")));

    let tables = run(&mut s, "tables.list", json!({ "font": woff2, "sort": "tag" }));
    assert_eq!(tables["format"], "WOFF2");
    let rows = tables["faces"][0]["tables"].as_array().unwrap();
    let row = |t: &str| rows.iter().find(|r| r["tag"] == t).unwrap();
    assert!(row("glyf")["transformLength"].is_u64(), "glyf is stored transformed");
    assert_eq!(row("loca")["transformLength"], 0);
    assert!(row("cmap").get("transformLength").is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The outline of `A` in the open document, as the layer inspector reports it.
fn outline(s: &mut Session) -> Value {
    run(s, "layer.inspect", json!({ "glyph": "A" }))["shapes"].clone()
}

/// `woff.compress` wraps an exported font as WOFF2 and as WOFF; each wrapped file opens with the glyphs and the outline
/// the font itself opens with, and lists as one member of its own format.
#[test]
fn a_compressed_font_opens_as_the_font_it_wraps() {
    let dir = glyphcraft_testkit::temp_dir("woff-compress-open");
    let mut s = Session::with_document();
    let nodes = json!([{"x": 60, "y": 0}, {"x": 560, "y": 0}, {"x": 560, "y": 700}, {"x": 60, "y": 700}]);
    run(&mut s, "path.addPath", json!({ "glyph": "A", "nodes": nodes }));
    let ttf = dir.join("Wrapped.ttf");
    run(&mut s, "file.exportStatic", json!({ "destination": ttf, "timestamp": 0 }));
    let ttf_size = std::fs::metadata(&ttf).unwrap().len();

    let listed = run(&mut s, "collection.list", json!({ "file": ttf }));
    assert_eq!(listed["format"], "ttf", "{listed}");
    let members = listed["members"].as_array().unwrap();
    assert_eq!(members.len(), 1, "a single font is one member: {listed}");
    assert_eq!((members[0]["index"].as_u64(), members[0]["flavour"].as_str()), (Some(0), Some("truetype")), "{listed}");
    assert_eq!(members[0]["shared"], json!([]), "{listed}");
    assert!(members[0]["tables"].as_array().unwrap().contains(&json!("glyf")), "{listed}");

    let from_ttf = run(&mut s, "file.open", json!({ "path": ttf }));
    let shape = outline(&mut s);
    assert!(!shape.as_array().unwrap().is_empty(), "the exported A has its rectangle");

    for format in ["woff2", "woff"] {
        let out = dir.join(format!("out-{format}"));
        std::fs::create_dir_all(&out).unwrap();
        let r = run(&mut s, "woff.compress", json!({ "font": ttf, "format": format, "outputDir": out }));
        let packed = out.join(format!("Wrapped.{format}"));
        assert_eq!(r["output"], packed.to_string_lossy().as_ref(), "{r}");
        assert_eq!(r["format"], format);
        assert_eq!(r["originalSize"].as_u64(), Some(ttf_size), "{r}");
        assert_eq!(r["size"].as_u64(), Some(std::fs::metadata(&packed).unwrap().len()), "{r}");
        assert!(r["tables"].as_array().unwrap().iter().any(|t| t["tag"] == "glyf"), "{r}");

        let listed = run(&mut s, "collection.list", json!({ "file": packed }));
        assert_eq!(listed["format"], format, "{listed}");
        assert_eq!(listed["members"].as_array().unwrap().len(), 1, "{listed}");
        assert_eq!(listed["members"][0]["postscriptName"], members[0]["postscriptName"], "{listed}");

        let opened = run(&mut s, "file.open", json!({ "path": packed }));
        assert_eq!((opened["format"].as_str(), opened["viewOnly"].as_bool()), (Some("binary"), Some(true)), "{format}: {opened}");
        assert_eq!(opened["glyphs"], from_ttf["glyphs"], "{format}");
        assert_eq!(outline(&mut s), shape, "{format}: the same outline");

        // A second call that may not overwrite is refused and leaves the file as it was.
        let before = std::fs::read(&packed).unwrap();
        assert!(s.execute("woff.compress", &json!({ "font": ttf, "format": format, "outputDir": out, "noClobber": true })).is_err());
        assert_eq!(std::fs::read(&packed).unwrap(), before, "{format}");
    }

    let text = dir.join("notes.txt");
    std::fs::write(&text, "not a font").unwrap();
    assert!(s.execute("collection.list", &json!({ "file": text })).is_err());
    assert!(s.execute("collection.list", &json!({ "file": dir.join("missing.ttf") })).is_err());
    assert!(s.execute("woff.compress", &json!({ "font": text })).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}
