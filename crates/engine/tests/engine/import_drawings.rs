//! Drawing files that become glyphs of their own, or a part of one: `file.importOutlines` with `as`, and `file.importPlan`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::path::Path as FilePath;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::import_drawings::{Drawings, Existing};
use glyphcraft_engine::model::{Axis, Color, Dimension, Font, Master, Path, Shape, metric};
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
    font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    font.masters = Arc::new(vec![
        Master { location: PerAxis::as_read(vec![30.0]), ..light.clone() },
        Master { id: "bold".into(), name: "Bold".into(), location: PerAxis::as_read(vec![120.0]), ..light },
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
/// E000 on in the order of the files, whatever they are called, in one undo step. A hole stays one.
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
        assert_eq!((glyph.unicodes.as_slice(), glyph.info.category.as_deref()), ([0xE000 + at as u32].as_slice(), Some("Symbol")), "{name}");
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

/// An SVG in several colors becomes a color icon: a full-color layer above the plain drawing in every master, holes included, at
/// the same place. The file imported again takes the place of the icon, colors and all, and one in one color has no such layer.
#[test]
fn an_icon_in_several_colors_gets_a_color_layer() {
    let dir = temp_dir("import-colors");
    let mut s = two_masters();
    let file = dir.join("flag.svg");
    let write = |shapes: &str| std::fs::write(&file, format!(r#"<svg xmlns="http://www.w3.org/2000/svg" {ARTBOARD}>{shapes}</svg>"#)).unwrap();
    write(concat!(
        r##"<path fill="#ff0000" fill-rule="evenodd" d="M0 0H24V24H0Z M6 6H18V18H6Z"/><path fill="#0000ff" d="M6 6H18V18H6Z"/>"##,
        r##"<linearGradient id="g"><stop stop-color="#00ff00"/><stop offset="1" stop-color="#ffff00"/></linearGradient>"##,
        r##"<path fill="url(#g)" d="M0 12H6V18H0Z"/>"##
    ));
    let files = json!({"files": [file], "as": "icons"});
    run(&mut s, "file.importOutlines", files.clone());
    let color = |s: &Session, master: &str| -> Vec<Path> {
        let glyph = s.font().unwrap().glyph("flag").unwrap().clone();
        let layers: Vec<_> = glyph.layers.iter().filter(|l| l.master == master && l.info.attrs.full_color).collect();
        assert!(layers.len() < 2, "{master}");
        layers.iter().flat_map(|l| l.shapes.iter()).filter_map(|shape| if let Shape::Path(p) = shape { Some(p.clone()) } else { None }).collect()
    };
    for master in ["m01", "bold"] {
        let shapes = color(&s, master);
        let fills: Vec<_> = shapes.iter().map(|p| p.info.attrs.fill_color).collect();
        let (red, blue) = (Some(Color::Rgba([1.0, 0.0, 0.0, 1.0])), Some(Color::Rgba([0.0, 0.0, 1.0, 1.0])));
        assert_eq!(fills, [red, red, blue, None], "{master}");
        assert!(turns(&shapes[0]) * turns(&shapes[1]) < 0.0, "the blue box stands in a hole");
        assert!(shapes[3].info.attrs.gradient.is_some());
    }
    let corners: Vec<(f64, f64)> = color(&s, "m01")[2].nodes.iter().map(|n| (n.x, n.y)).collect();
    assert!(corners.contains(&(250.0, 50.0)) && corners.contains(&(750.0, 550.0)), "{corners:?}");

    write(r##"<path fill="#ff0000" d="M0 0H24V24H0Z"/>"##);
    let again = run(&mut s, "file.importOutlines", files);
    assert_eq!(again["replaced"], json!(["flag"]), "{again}");
    assert!(color(&s, "m01").is_empty() && color(&s, "bold").is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// An icon keeps its lines: a white one is cut out of the box below it, with the same points in every master, and a black one
/// has its thickness, which counts for the size of the drawing.
#[test]
fn the_lines_of_an_icon_are_in_the_glyph() {
    let dir = temp_dir("import-lines");
    let mut s = two_masters();
    let write = |name: &str, body: &str| {
        let file = dir.join(name);
        std::fs::write(&file, format!(r#"<svg xmlns="http://www.w3.org/2000/svg" {ARTBOARD}>{body}</svg>"#)).unwrap();
        file.to_string_lossy().into_owned()
    };
    let flap = r##"<path d="m3 7 9 6 9-6" fill="none" stroke="#fff" stroke-width="2"/>"##;
    let mail = write("mail.svg", &format!(r#"<rect x="2" y="5" width="20" height="14" rx="2"/>{flap}"#));
    let minus = write("minus.svg", r#"<path d="M4 12H20" fill="none" stroke="black" stroke-width="2"/>"#);
    let files = [mail.clone(), minus];
    let plan = s.query("file.importPlan", &json!({ "files": files })).unwrap();
    assert_eq!(plan["items"][1]["bounds"], json!([167.0, 258.0, 833.0, 342.0]), "{plan}");
    run(&mut s, "file.importOutlines", json!({ "files": files, "as": "icons" }));

    // The artboard of 24 units is as high as ascender and descender.
    let at = |x: f64, y: f64| glyphcraft_geom::Point::new(x * 1000.0 / 24.0, 800.0 - y * 1000.0 / 24.0);
    let filled = |s: &Session, glyph: &str, x: f64, y: f64| {
        let winding = |path: &Path| glyphcraft_geom::Shape::winding(&path.to_bez().unwrap(), at(x, y));
        paths(s, glyph, "m01").iter().map(winding).sum::<i32>() != 0
    };
    assert!(filled(&s, "mail", 12.0, 6.0) && filled(&s, "mail", 12.0, 17.0), "the box above and below the flap");
    assert!(!filled(&s, "mail", 12.0, 13.0), "the flap");
    let kinds = |s: &Session, layer: &str| paths(s, "mail", layer).iter().map(|p| p.nodes.iter().map(|n| n.kind).collect()).collect::<Vec<Vec<_>>>();
    assert_eq!(kinds(&s, "m01"), kinds(&s, "bold"));
    let width = paths(&s, "minus", "m01")[0].info.attrs.stroke_width.clone();
    assert!(matches!(width, Some(Dimension::Number(w)) if (w - 2000.0 / 24.0).abs() < 1e-6), "{width:?}");

    // Into a glyph with a drawing the white line cuts its own box only.
    let before = paths(&s, "minus", "m01");
    run(&mut s, "file.importOutlines", json!({ "files": [mail], "as": "part", "glyphs": ["minus"], "layer": "m01" }));
    let after = paths(&s, "minus", "m01");
    assert_eq!(after[..before.len()], before[..]);
    assert!(after.len() > before.len() && after.iter().all(|path| path.info.attrs.mask.is_none()));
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

/// [`two_masters`] with a g that is drawn in `m01` only, a locked k that is drawn there too, and an empty h.
fn with_letters() -> Session {
    let mut s = two_masters();
    // The new family's own letters lack the second master's layer.
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["g", "h", "k"]}));
    for (name, code) in [("g", "0067"), ("h", "0068"), ("k", "006B")] {
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": [code], "width": 640}));
    }
    for name in ["g", "k"] {
        run(&mut s, "path.addRectangle", json!({"glyph": name, "layer": "m01", "x": 50, "y": 0, "width": 400, "height": 500}));
    }
    run(&mut s, "glyph.toggleLocked", json!({"glyphs": ["k"], "locked": true}));
    s
}

fn widths(s: &Session, glyph: &str) -> [f64; 2] {
    let glyph = s.font().unwrap().glyph(glyph).unwrap();
    ["m01", "bold"].map(|layer| glyph.layer(layer).unwrap().width)
}

/// A file becomes a part of a glyph beside what is drawn there, as high as an icon would be, and the glyph keeps its width,
/// code and category: in the master in use, in all masters when asked, each at its own height, and in all of them while the
/// glyph is empty. The reply selects the new paths, and it is one undo step.
#[test]
fn a_drawing_becomes_a_part_of_a_glyph() {
    let dir = temp_dir("import-part");
    let icon = svg(&dir, "K-logo.svg", ARTBOARD, "M0 0H24V24H0Z");
    let part = |glyph: &str, more: Value| {
        let mut params = json!({"files": [icon], "as": "part", "glyphs": [glyph]});
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        params
    };
    let mut s = with_letters();
    let before = snapshot(&s);
    let plan = s.query("file.importPlan", &part("g", json!({"layer": "bold"}))).unwrap();
    assert_eq!((&plan["as"], &plan["size"], &plan["width"], &plan["count"]), (&json!("part"), &json!("artboard"), &json!("keep"), &json!(1)));
    let item = &plan["items"][0];
    assert_eq!((&item["glyph"], &item["unicode"], &item["advance"]), (&json!("g"), &json!("0067"), &json!(640.0)), "{plan}");
    assert_eq!(item["bounds"], json!([0.0, -200.0, 1100.0, 900.0]), "at the height of the layer's master");

    let v = run(&mut s, "file.importOutlines", part("g", json!({"layer": "m01"})));
    assert_eq!(
        (&v["imported"][0]["layers"], &v["selection"]["glyph"], &v["selection"]["shapes"]),
        (&json!(["m01"]), &json!("g"), &json!([1])),
        "{v}"
    );
    assert!(v.get("replaced").is_none(), "no glyph is new: {v}");
    assert_eq!((paths(&s, "g", "m01").len(), paths(&s, "g", "bold").len(), widths(&s, "g")), (2, 0, [640.0; 2]));
    assert_eq!(reach(&s, "g", "m01"), [0.0, -200.0, 1000.0, 800.0]);
    let g = s.font().unwrap().glyph("g").unwrap();
    assert_eq!((g.unicodes.as_slice(), g.info.category.as_deref()), ([0x67].as_slice(), None));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(snapshot(&s)["fonts"], before["fonts"]);

    let v = run(&mut s, "file.importOutlines", part("g", json!({"layer": "bold", "allMasters": true, "width": "artboard"})));
    assert_eq!(v["selection"]["shapes"], json!([0]), "the place in the layer in use: {v}");
    assert_eq!((paths(&s, "g", "m01").len(), widths(&s, "g")), (2, [1000.0, 1100.0]));
    assert_eq!(reach(&s, "g", "bold"), [0.0, -200.0, 1100.0, 900.0]);

    run(&mut s, "file.importOutlines", part("h", json!({"layer": "bold"})));
    assert_eq!(widths(&s, "h"), [1000.0, 1100.0], "an empty glyph gets the width of the artboard");
    assert_eq!([reach(&s, "h", "m01"), reach(&s, "h", "bold")], [[0.0, -200.0, 1000.0, 800.0], [0.0, -200.0, 1100.0, 900.0]]);

    let mut s = with_letters();
    run(&mut s, "file.importOutlines", part("h", json!({"layer": "m01", "side": "background", "width": "artboard"})));
    let h = s.font().unwrap().glyph("h").unwrap();
    let behind = |layer: &str| h.layer(layer).unwrap().info.background.as_ref().map_or(0, |back| back.shapes.len());
    assert_eq!((behind("m01"), behind("bold"), widths(&s, "h")), (1, 0, [640.0; 2]), "a background goes with no other and has no width");

    let two = json!({"files": [icon, icon], "as": "part", "glyphs": ["g"]});
    for bad in [
        part("k", json!({})),
        part("nothing", json!({})),
        part("g", json!({"layer": "thin"})),
        part("g", json!({"names": ["a"]})),
        part("g", json!({"unicodeFrom": "E001"})),
        two,
        json!({"files": [icon], "as": "part"}),
        json!({"files": [icon], "as": "icons", "width": "keep"}),
        json!({"files": [icon], "as": "icons", "allMasters": true}),
    ] {
        let before = snapshot(&s);
        assert!(s.execute("file.importOutlines", &bad).is_err(), "{bad}");
        assert_eq!(snapshot(&s), before);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// What `edit.copy` gives a drawing app as SVG has an artboard as small as the outline. In the units of the file it comes
/// back at its height, and into the glyph it was copied from at its place.
#[test]
fn a_copied_letter_comes_back_at_its_height() {
    let dir = temp_dir("import-copied");
    let mut s = with_letters();
    let copied = run(&mut s, "edit.copy", json!({"glyph": "g", "layer": "m01"}));
    let file = dir.join("x.svg");
    std::fs::write(&file, copied["svg"].as_str().unwrap()).unwrap();
    let import = |glyph: &str| json!({"files": [file], "as": "part", "glyphs": [glyph], "layer": "m01", "size": "original"});
    run(&mut s, "file.importOutlines", import("h"));
    assert_eq!((reach(&s, "h", "m01"), widths(&s, "h")), ([0.0, 0.0, 400.0, 500.0], [400.0; 2]));
    run(&mut s, "file.importOutlines", import("g"));
    let (g, places) = (paths(&s, "g", "m01"), [50.0, 0.0, 450.0, 500.0]);
    assert_eq!((g.len(), reach(&s, "g", "m01"), widths(&s, "g")), (2, places, [640.0; 2]));
    let _ = std::fs::remove_dir_all(&dir);
}

/// One choice for all files whose names are taken: a file that can take no other's place goes beside it, and each file can
/// still do something else.
#[test]
fn names_in_use_get_one_choice_for_all() {
    let dir = temp_dir("import-names");
    let files = ["g.svg", "h.svg", "k.svg", "new.svg"].map(|name| svg(&dir, name, ARTBOARD, "M0 0H24V24H0Z"));
    let s = with_letters();
    let (font, data) = (s.font().unwrap(), s.glyph_data().unwrap());
    let drawings = Drawings::read(files.iter().map(String::as_str));
    let mut settings = drawings.usual(font);
    let done = |settings: &_| {
        let plan = drawings.plan(font, &data, settings);
        let glyphs: Vec<Option<String>> = plan.items.iter().map(|item| item.glyph.clone()).collect();
        (plan.done_by_all(), glyphs)
    };
    let names = |names: [&str; 4]| names.map(|name| (!name.is_empty()).then(|| name.to_string())).to_vec();
    assert_eq!(done(&settings), (None, names(["g.1", "h", "k.1", "new"])), "h is empty");
    for (every, expected) in
        [(Existing::Replace, ["g", "h", "k.1", "new"]), (Existing::Skip, ["", "", "", "new"]), (Existing::Add, ["g.1", "h.1", "k.1", "new"])]
    {
        let plan = drawings.plan(font, &data, &settings);
        settings.existing.extend(plan.for_all(every));
        assert_eq!(done(&settings), (Some(every), names(expected)));
    }
    settings.existing.insert(0, Existing::Skip);
    assert_eq!(done(&settings), (None, names(["", "h.1", "k.1", "new"])));
    let _ = std::fs::remove_dir_all(&dir);
}

/// With `iconNames`, typing the name of an icon gives the icon, the longest name first; a name with a character that
/// cannot be typed stays out.
#[test]
fn typing_the_name_of_an_icon_gives_the_icon() {
    let dir = temp_dir("icon-names");
    let mut s = Session::with_document();
    let files = ["home", "home-outline", "by"].map(|name| svg(&dir, &format!("{name}.svg"), ARTBOARD, "M0 0H24V24H0Z"));
    run(&mut s, "file.importOutlines", json!({ "files": files, "as": "icons" }));
    let glyphs = s.font().unwrap().glyphs.len();
    let out = run(&mut s, "file.exportStatic", json!({ "iconNames": true }));
    let data = out["fonts"][0]["files"][0]["dataBase64"].as_str().unwrap();
    let data = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, data).unwrap();
    let order: Vec<String> = serde_json::from_value(out["glyphOrder"].clone()).unwrap();
    let shaper = glyphcraft_shaping::ShapingFont::new(std::sync::Arc::from(data.as_slice()), &Default::default()).unwrap();
    for (typed, icon) in [("home", "home"), ("home-outline", "home-outline"), ("by", "by")] {
        let glyphs = glyphcraft_shaping::shape(&shaper, &glyphcraft_shaping::ShapeRequest::new(typed)).unwrap();
        let names: Vec<&str> = glyphs.iter().map(|g| order[usize::from(g.glyph)].as_str()).collect();
        assert_eq!(names, [icon], "{typed}");
    }
    assert_eq!(s.font().unwrap().glyphs.len(), glyphs, "the font itself stays as it is");
}
