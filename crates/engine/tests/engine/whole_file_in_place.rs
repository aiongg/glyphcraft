//! `inPlace` of the commands that read one compiled font and write one: a WOFF or WOFF2 file stays
//! one, and a collection is not replaced by one of its fonts.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// The commands, the name of their input parameter and what else they need.
fn commands() -> Vec<(&'static str, &'static str, Value)> {
    vec![
        ("hints.remove", "input", json!({})),
        ("font.transform", "font", json!({"scale": 0.5})),
        ("font.subset", "font", json!({"keep": {"text": "A"}})),
        ("outlines.roundCoordinates", "input", json!({})),
        ("outlines.convertCurves", "input", json!({"to": "quadratic"})),
    ]
}

fn with(mut p: Value, key: &str, v: Value) -> Value {
    p[key] = v;
    p
}

#[test]
fn a_woff_file_changed_in_place_stays_one_and_another_output_is_a_plain_font() {
    let dir = glyphcraft_testkit::temp_dir("woff-in-place");
    let mut s = Session::with_document();
    let nodes = json!([{"x": 60, "y": 0}, {"x": 560, "y": 0}, {"x": 560, "y": 700}, {"x": 60, "y": 700}]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": nodes}));
    let ttf = dir.join("Font.ttf");
    run(&mut s, "file.exportStatic", json!({"destination": ttf, "timestamp": 0}));
    let metadata = dir.join("meta.xml");
    std::fs::write(&metadata, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<metadata version=\"1.0\"></metadata>\n").unwrap();

    for (format, magic) in [("woff", b"wOFF"), ("woff2", b"wOF2")] {
        for (id, input, params) in commands() {
            let web = dir.join(format!("{id}.{format}"));
            run(&mut s, "woff.compress", json!({"font": ttf, "format": format, "output": web, "metadata": metadata}));
            let params = with(params, input, json!(web));
            // `font.subset` keeps the container for a new file too.
            if id != "font.subset" {
                let out = dir.join(format!("{id}-{format}"));
                run(&mut s, id, with(params.clone(), "outputDir", json!(out)));
                let made: Vec<_> = std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().path()).collect();
                assert_eq!(made.len(), 1, "{id}: {made:?}");
                assert_eq!(made[0].extension().unwrap(), "ttf", "{id}");
                assert_eq!(&std::fs::read(&made[0]).unwrap()[..4], &[0, 1, 0, 0], "{id}");
            }
            run(&mut s, id, with(params, "inPlace", json!(true)));
            let bytes = std::fs::read(&web).unwrap();
            assert_eq!(&bytes[..4], magic, "{id}: the file keeps the container its name says");
            assert!(glyphcraft_tables::read(&bytes, 0).is_ok(), "{id}");
            let kept = dir.join("kept.xml");
            run(&mut s, "woff.decompress", json!({"font": web, "output": dir.join("back.ttf"), "extractMetadata": kept}));
            assert_eq!(std::fs::read(&kept).unwrap(), std::fs::read(&metadata).unwrap(), "{id}: the metadata stays");
        }
    }

    // A WOFF2 file can hold a collection, which one of its fonts must not replace.
    let ttc = dir.join("Both.ttc");
    run(&mut s, "collection.pack", json!({"fonts": [ttf, ttf], "output": ttc}));
    let web = dir.join("Both.woff2");
    run(&mut s, "woff.compress", json!({"font": ttc, "output": web}));
    for file in [&ttc, &web] {
        let before = std::fs::read(file).unwrap();
        for (id, input, params) in commands() {
            let p = with(with(params, input, json!(file)), "inPlace", json!(true));
            let e = s.execute(id, &p).unwrap_err().to_string();
            assert!(e.contains("collection"), "{id}: {e}");
            assert_eq!(std::fs::read(file).unwrap(), before, "{id}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
