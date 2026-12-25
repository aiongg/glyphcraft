//! Drawing files that become glyphs of their own: `file.importOutlines` with `as`, and `file.importPlan`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::Path as FilePath;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Axis, Font, Master, Path, Shape, metric};
use glyphcraft_testkit::{snapshot, temp_dir};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A font of two masters, `m01` with its ascender at 800 and `bold` with it at 900; both have the descender at -200 and the
/// cap height at 700.
fn two_masters() -> Session {
    let mut font = Font::new("Icons");
    let light = font.masters[0].clone();
    font.axes = Arc::new(vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }]);
    font.masters = Arc::new(vec![
        Master { location: vec![30.0], ..light.clone() },
        Master { id: "bold".into(), name: "Bold".into(), location: vec![120.0], ..light },
    ]);
    for (master, ascender) in [("m01", 800.0), ("bold", 900.0)] {
        for (kind, at) in [(metric::ASCENDER, ascender), (metric::DESCENDER, -200.0), (metric::CAP_HEIGHT, 700.0)] {
            font.set_metric_pos(master, kind, at).unwrap();
        }
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

/// Writes an SVG file with `head` on its root element and the path `d`; gives its path.
fn svg(dir: &FilePath, name: &str, head: &str, d: &str) -> String {
    let file = dir.join(name);
    std::fs::write(&file, format!(r#"<svg xmlns="http://www.w3.org/2000/svg" {head}><path fill-rule="evenodd" d="{d}"/></svg>"#)).unwrap();
    file.to_string_lossy().into_owned()
}

const ARTBOARD: &str = r#"viewBox="0 0 24 24""#;

fn paths(s: &Session, glyph: &str, layer: &str) -> Vec<Path> {
    let layer = s.font().unwrap().glyph(glyph).unwrap().layer(layer).unwrap();
    layer.shapes.iter().map(|shape| if let Shape::Path(path) = shape { path.clone() } else { panic!("no path") }).collect()
}

/// The box of a glyph's nodes, `[xMin, yMin, xMax, yMax]`.
fn reach(s: &Session, glyph: &str, layer: &str) -> [f64; 4] {
    let nodes: Vec<(f64, f64)> = paths(s, glyph, layer).iter().flat_map(|path| path.nodes.iter().map(|n| (n.x, n.y))).collect();
    let end = |of: fn(&(f64, f64)) -> f64, pick: fn(f64, f64) -> f64, from: f64| nodes.iter().map(of).fold(from, pick);
    [end(|n| n.0, f64::min, f64::MAX), end(|n| n.1, f64::min, f64::MAX), end(|n| n.0, f64::max, f64::MIN), end(|n| n.1, f64::max, f64::MIN)]
}

/// Twice the area a path runs around, negative for one that runs clockwise.
fn turns(path: &Path) -> f64 {
    let next = path.nodes.iter().cycle().skip(1);
    path.nodes.iter().zip(next).map(|(a, b)| a.x * b.y - b.x * a.y).sum()
}

/// Six icons of 24 × 24 become as high as the letters with ascender and descender, in every master: symbols with the codes from
/// E001 on in the order of the files, whatever they are called, in one undo step. A hole stays one.
#[test]
fn a_set_of_icons_comes_in_as_high_as_the_letters() {
    let dir = temp_dir("import-icons");
    let mut s = two_masters();
    let mut files: Vec<String> =
        ["home", "heart", "arrow", "flag", "pin"].map(|name| svg(&dir, &format!("{name}.svg"), ARTBOARD, "M0 0H24V24H0Z")).into();
    files.insert(3, svg(&dir, "ring.svg", ARTBOARD, "M2 2H22V22H2Z M8 8H16V16H8Z"));
    let before = snapshot(&s);
    let plan = s.query("file.importPlan", &json!({ "files": files })).unwrap();
    assert_eq!((&plan["as"], &plan["size"], &plan["width"], &plan["count"]), (&json!("icons"), &json!("artboard"), &json!("artboard"), &json!(6)));
    assert_eq!(plan["items"][3]["bounds"], json!([83.0, -117.0, 917.0, 717.0]));
    assert_eq!(snapshot(&s)["fonts"], before["fonts"], "a plan changes nothing");

    let v = run(&mut s, "file.importOutlines", json!({ "files": files, "as": "icons" }));
    assert_eq!(v["added"], json!(["home", "heart", "arrow", "ring", "flag", "pin"]), "{v}");
    let font = s.font().unwrap();
    for (at, name) in ["home", "heart", "arrow", "ring", "flag", "pin"].into_iter().enumerate() {
        let glyph = font.glyph(name).unwrap();
        assert_eq!((glyph.unicodes.as_slice(), glyph.info.category.as_deref()), ([0xE001 + at as u32].as_slice(), Some("Symbol")), "{name}");
        assert_eq!([glyph.layer("m01").unwrap().width, glyph.layer("bold").unwrap().width], [1000.0, 1100.0], "{name}");
    }
    assert_eq!(reach(&s, "home", "m01"), [0.0, -200.0, 1000.0, 800.0]);
    assert_eq!(reach(&s, "home", "bold"), [0.0, -200.0, 1100.0, 900.0]);
    assert_eq!(reach(&s, "ring", "m01"), [83.0, -117.0, 917.0, 717.0], "it keeps its size to the others");
    let ring = paths(&s, "ring", "bold");
    assert!(turns(&ring[0]) * turns(&ring[1]) < 0.0, "the middle of the ring is a hole");

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(snapshot(&s)["fonts"], before["fonts"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The other sizes and widths, a drawing without an artboard, and one in numbers too small for whole units.
#[test]
fn a_drawing_gets_the_size_and_the_width_one_chooses() {
    let dir = temp_dir("import-sizes");
    let half = svg(&dir, "half.svg", ARTBOARD, "M6 4H18V16H6Z");
    let bare = svg(&dir, "bare.svg", "", "M10 20H30V60H10Z");
    let tiny = svg(&dir, "tiny.svg", r#"viewBox="0 0 1 1""#, "M0 0H0.333V1H0Z");
    let cases = [
        (&half, json!({"size": "capHeight"}), [350.0, 0.0, 1050.0, 700.0], 1400.0),
        (&half, json!({"size": "original"}), [6.0, 0.0, 18.0, 12.0], 24.0),
        (&half, json!({"width": "sidebearings", "sidebearings": 30}), [30.0, 133.0, 530.0, 633.0], 560.0),
        (&bare, json!({}), [50.0, 0.0, 400.0, 700.0], 450.0),
        (&bare, json!({"size": "artboard"}), [50.0, 0.0, 400.0, 700.0], 450.0),
        (&tiny, json!({}), [0.0, -200.0, 333.0, 800.0], 1000.0),
    ];
    for (file, given, expected, width) in cases {
        let mut s = two_masters();
        let mut params = given.clone();
        params["files"] = json!([file]);
        params["as"] = json!("icons");
        params["names"] = json!(["drawing"]);
        params["unicodeFrom"] = json!("none");
        run(&mut s, "file.importOutlines", params);
        let glyph = s.font().unwrap().glyph("drawing").unwrap();
        assert_eq!((glyph.layer("m01").unwrap().width, glyph.unicodes.len()), (width, 0), "{file} {given}");
        assert_eq!(reach(&s, "drawing", "m01"), expected, "{file} {given}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Files called after characters are letters. One whose name is taken goes beside the glyph that is drawn, into the one that
/// is empty, or where one says; a second file of the same name gets a number, and a code is given once.
#[test]
fn a_name_that_is_taken_is_replaced_numbered_or_left_out() {
    let dir = temp_dir("import-taken");
    std::fs::create_dir_all(dir.join("more")).unwrap();
    let mut s = Session::with_document();
    run(&mut s, "path.addRectangle", json!({"glyph": "A", "x": 0, "y": 0, "width": 100, "height": 100}));
    let d = "M0 0H24V24H0Z";
    let [a, b, seven, again] = ["A.svg", "B.svg", "7.svg", "more/B.svg"].map(|name| svg(&dir, name, ARTBOARD, d));
    if s.font().unwrap().glyph("seven").is_some() {
        run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["seven"]}));
    }
    let files = json!([a, b, seven, again]);

    let v = run(&mut s, "file.importOutlines", json!({"files": files, "as": "glyphs"}));
    assert_eq!((&v["added"], &v["replaced"]), (&json!(["A.1", "seven", "B.1"]), &json!(["B"])), "{v}");
    let font = s.font().unwrap();
    assert_eq!(font.glyph("seven").unwrap().unicodes, [0x37]);
    assert_eq!(font.glyph("A.1").unwrap().unicodes, [0; 0], "A has the code");
    assert_eq!(font.glyph("B").unwrap().info.category, None, "the name says what it is");
    assert_eq!(reach(&s, "A", "m01"), [0.0, 0.0, 100.0, 100.0]);
    run(&mut s, "edit.undo", json!({}));

    let chosen = json!({"files": files, "as": "glyphs", "existing": ["replace", "skip", null, null]});
    let v = run(&mut s, "file.importOutlines", chosen);
    assert_eq!((&v["replaced"], &v["leftOut"]), (&json!(["A", "B"]), &json!([b])), "the second B finds its name free: {v}");
    assert_eq!(paths(&s, "A", "m01").len(), 1);
    assert_eq!(reach(&s, "A", "m01"), [0.0, -200.0, 1000.0, 800.0]);
    run(&mut s, "edit.undo", json!({}));

    run(&mut s, "glyph.toggleLocked", json!({"glyphs": ["A"], "locked": true}));
    let plan = s.query("file.importPlan", &json!({"files": files, "existing": "replace"})).unwrap();
    assert_eq!((&plan["as"], &plan["count"]), (&json!("glyphs"), &json!(3)), "{plan}");
    assert!(plan["items"][0]["error"].as_str().unwrap().contains("locked"), "{plan}");

    let missing = dir.join("missing.svg");
    for bad in [
        json!({"files": [missing], "as": "icons"}),
        json!({"files": files, "as": "pictures"}),
        json!({"files": files, "as": "icons", "names": ["one"]}),
        json!({"files": files, "as": "icons", "unicodeFrom": "D800"}),
        json!({"files": files, "as": "icons", "layer": "m01"}),
        json!({"files": [a], "as": "icons", "names": ["7up"]}),
    ] {
        let before = snapshot(&s);
        assert!(s.execute("file.importOutlines", &bad).is_err(), "{bad}");
        assert_eq!(snapshot(&s), before);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
