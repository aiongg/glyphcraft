//! One shape in many glyphs (`glyph.shapePlaces`, `glyph.addShape`): the places letter by letter, in a font whose two
//! masters have other stems and another ascender, and what hangs there afterwards.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_engine::{EngineError, Session, work};
use glyphcraft_model::attach::{Attachment, CapHint, SegmentHint, cap_hint, fit_layer};
use glyphcraft_model::corner::{CornerAlignment, CornerHint, corner_hint};
use glyphcraft_model::{Anchor, AxisRule, Component, Font, Glyph, Layer, MAX_LAYER_HINTS, Master, Node, NodeKind, Path, PerAxis, Shape};
use glyphcraft_testkit::{snapshot, temp_dir};
use serde_json::{Value, json};

const MASTERS: [&str; 2] = ["light", "bold"];

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn run_err(s: &mut Session, id: &str, p: Value) -> String {
    let before = snapshot(s);
    let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} succeeded")).to_string();
    assert_eq!(snapshot(s), before, "{id} {p} failed but changed the session");
    e
}

fn lines(closed: bool, points: &[(f64, f64)]) -> Shape {
    Shape::Path(Path::new(closed, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))
}

fn bar(x: f64, w: f64, y0: f64, y1: f64) -> Shape {
    lines(true, &[(x, y0), (x + w, y0), (x + w, y1), (x, y1)])
}

fn round(r: f64) -> Shape {
    let k = r * 0.55;
    let quarter = |c1: (f64, f64), c2: (f64, f64), end: (f64, f64)| [(c1, NodeKind::OffCurve), (c2, NodeKind::OffCurve), (end, NodeKind::Curve)];
    let parts = [
        quarter((k, -10.0), (r, r - 10.0 - k), (r, r - 10.0)),
        quarter((r, r - 10.0 + k), (k, 2.0 * r - 10.0), (0.0, 2.0 * r - 10.0)),
        quarter((-k, 2.0 * r - 10.0), (-r, r - 10.0 + k), (-r, r - 10.0)),
        quarter((-r, r - 10.0 - k), (-k, -10.0), (0.0, -10.0)),
    ];
    Shape::Path(Path::new(true, parts.iter().flatten().map(|&((x, y), kind)| Node::new(x, y, kind)).collect()))
}

/// What stands in a glyph in one of the masters: `w` is the width of a stem, 80 or 160.
fn drawing(name: &str, w: f64) -> Vec<Shape> {
    let bold = w > 100.0;
    let (reach, high, inward) = if bold { (60.0, 80.0, 20.0) } else { (40.0, 60.0, 10.0) };
    let above = |light: f64, heavy: f64| if bold { heavy } else { light };
    match name {
        // A serif for the left foot, one for the right foot, another shape, one too large for any stem, and a cap.
        "_corner.serif" => vec![lines(false, &[(0.0, high), (-reach, high), (-reach, 0.0), (inward, 0.0)])],
        "_corner.right" => vec![lines(false, &[(-inward, 0.0), (reach, 0.0), (reach, high), (0.0, high)])],
        "_corner.other" => vec![lines(false, &[(0.0, 30.0), (-30.0, 0.0), (15.0, 0.0)])],
        "_corner.large" => vec![lines(false, &[(0.0, 60.0), (-60.0, 0.0), (45.0, 0.0)])],
        "_corner.gone" => Vec::from_iter((!bold).then(|| lines(false, &[(0.0, 30.0), (-30.0, 0.0), (15.0, 0.0)]))),
        "_cap.flat" => vec![lines(false, &[(0.0, 20.0), (-40.0, 20.0), (-40.0, -30.0), (140.0, -30.0), (140.0, 20.0), (100.0, 20.0)])],
        // Two stems under one bar, which is their common head.
        "n" => vec![lines(
            true,
            &[(50.0, 0.0), (50.0 + w, 0.0), (50.0 + w, 380.0), (400.0, 380.0), (400.0, 0.0), (400.0 + w, 0.0), (400.0 + w, 500.0), (50.0, 500.0)],
        )],
        "I" | "one" | "H" | "K" => vec![bar(50.0, w, 0.0, 700.0)],
        "l" => vec![bar(50.0, w, 0.0, above(800.0, 832.0))],
        // Far above the line in one master, and in both.
        "k" => vec![bar(50.0, w, 0.0, above(800.0, 860.0))],
        "b" => vec![bar(50.0, w, 0.0, 860.0)],
        "i" => vec![bar(50.0, w, 0.0, 500.0), bar(50.0, w, 600.0, 700.0)],
        "E" => vec![lines(
            true,
            &[(50.0, 0.0), (450.0, 0.0), (450.0, w), (50.0 + w, w), (50.0 + w, 700.0 - w), (450.0, 700.0 - w), (450.0, 700.0), (50.0, 700.0)],
        )],
        "V" => vec![lines(true, &[(200.0, 0.0), (300.0, 0.0), (420.0 + w, 700.0), (420.0, 700.0), (250.0, 160.0), (80.0, 700.0), (80.0 - w, 700.0)])],
        "o" => vec![round(100.0 + w)],
        "J" => vec![lines(true, &[(50.0, 0.0), (50.0 + w, 40.0), (50.0 + w, 700.0), (50.0, 700.0)])],
        // Cut at an angle in the bold master only.
        "N" => vec![lines(true, &[(50.0, 0.0), (50.0 + w, above(0.0, 60.0)), (50.0 + w, 700.0), (50.0, 700.0)])],
        "L" => vec![lines(true, &[(50.0, 700.0), (50.0 + w, 700.0), (50.0 + w, 0.0), (50.0, 0.0)])],
        "S" => vec![lines(true, &[(50.0, 0.0), (50.0 + w, 0.0), (225.0 + w, 700.0), (225.0, 700.0)])],
        // Its serifs are drawn.
        "T" => vec![lines(
            true,
            &[(0.0, 0.0), (100.0 + w, 0.0), (100.0 + w, 40.0), (50.0 + w, 40.0), (50.0 + w, 700.0), (50.0, 700.0), (50.0, 40.0), (0.0, 40.0)],
        )],
        // One node more in the bold master.
        "M" if bold => vec![lines(true, &[(50.0, 0.0), (50.0 + w, 0.0), (50.0 + w, 300.0), (50.0 + w, 700.0), (50.0, 700.0)])],
        "M" => vec![bar(50.0, w, 0.0, 700.0)],
        // A node in the middle of the foot.
        "F" => vec![lines(true, &[(50.0, 0.0), (50.0 + w / 2.0, 0.0), (50.0 + w, 0.0), (50.0 + w, 700.0), (50.0, 700.0)])],
        "eacute" => vec![Shape::Component(Component::new("n", 0.0, 0.0))],
        _ => Vec::new(),
    }
}

const NAMES: [&str; 26] = [
    "_corner.serif",
    "_corner.right",
    "_corner.other",
    "_corner.large",
    "_corner.gone",
    "_cap.flat",
    "n",
    "I",
    "one",
    "H",
    "K",
    "l",
    "k",
    "b",
    "i",
    "E",
    "V",
    "o",
    "J",
    "N",
    "L",
    "S",
    "T",
    "M",
    "F",
    "eacute",
];

type Drawn = fn(f64) -> Vec<Shape>;

fn session() -> Session {
    with(&[])
}

/// The font with these glyphs as well, drawn like the others for the width of a stem.
fn with(more: &[(&str, Drawn)]) -> Session {
    let mut f = Font::new("Places");
    let first = f.masters[0].clone();
    let master = |id: &str| Master { id: id.into(), name: id.to_uppercase(), ..first.clone() };
    f.masters = Arc::new(MASTERS.map(master).to_vec());
    // The bold ascender stands higher.
    Arc::make_mut(&mut f.masters)[1].metric_values.on_mut(f.metrics[0].id).unwrap().pos = 826.0;
    let glyphs: Vec<Arc<Glyph>> = NAMES
        .iter()
        .chain(&["space"])
        .map(|name| {
            let mut g = Glyph::new(*name);
            for (id, w) in MASTERS.iter().zip([80.0, 160.0]) {
                let mut l = Layer::new(*id, 600.0);
                l.shapes = drawing(name, w);
                g.layers.push(l);
            }
            g.info.locked = *name == "K";
            Arc::new(g)
        })
        .chain(more.iter().map(|(name, drawn)| {
            let mut g = Glyph::new(*name);
            for (id, w) in MASTERS.iter().zip([80.0, 160.0]) {
                let mut l = Layer::new(*id, 600.0);
                l.shapes = drawn(w);
                g.layers.push(l);
            }
            Arc::new(g)
        }))
        .collect();
    f.glyphs = glyphcraft_model::GlyphTable::from_glyphs(glyphs);
    if let Shape::Path(path) = &mut f.glyph_mut("H").unwrap().layers[1].shapes[0] {
        path.info.locked = true;
    }
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

/// The group of a glyph, or why it is not possible, and its places: first node, side, whether mirrored, and state.
fn told(s: &mut Session, glyph: &str, shape: &str, height: &str, extra: Value) -> (String, Vec<(u64, String, bool, String)>) {
    let mut p = json!({"shape": shape, "height": height, "glyphs": [glyph]});
    p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    let r = run(s, "glyph.shapePlaces", p);
    let g = &r["glyphs"][0];
    let word = |v: &Value| v.as_str().unwrap().to_string();
    let places = g["places"].as_array().unwrap().iter().map(|p| {
        let state = if p["state"] == "no" { word(&p["why"]) } else { word(&p["state"]) };
        (p["nodes"][0][1].as_u64().unwrap(), word(&p["side"]), p["mirrored"].as_bool().unwrap(), state)
    });
    (word(g.get("why").unwrap_or(&g["group"])), places.collect())
}

/// A serif at the feet and heads of each letter, and in each other case the reason.
#[test]
fn every_letter_has_the_places_it_should() {
    let mut s = session();
    let free = |node: u64, side: &str| (node, side.to_string(), side == "right", "free".to_string());
    // At a head the left corner is the mirrored one.
    let head = |node: u64, side: &str| (node, side.to_string(), side == "left", "free".to_string());
    let no = |node: u64, side: &str, why: &str| (node, side.to_string(), side == "right", why.to_string());
    let feet = || vec![free(0, "left"), free(1, "right")];
    let cases = [
        ("n", "baseline", "included", vec![free(0, "left"), free(1, "right"), free(4, "left"), free(5, "right")]),
        // The bar goes on from each outer corner, as at the head of `E`.
        ("n", "xHeight", "included", vec![head(7, "left"), head(6, "right")]),
        ("I", "baseline", "included", feet()),
        ("I", "capHeight", "included", vec![head(3, "left"), head(2, "right")]),
        ("one", "baseline", "otherGlyphs", feet()),
        ("l", "ascender", "included", vec![head(3, "left"), head(2, "right")]),
        ("k", "ascender", "included", vec![head(3, "left"), head(2, "right")]),
        ("b", "ascender", "nothing", vec![]),
        ("i", "xHeight", "included", vec![head(3, "left"), head(2, "right")]),
        ("E", "baseline", "included", vec![free(0, "left")]),
        ("V", "baseline", "joined", vec![]),
        ("o", "baseline", "round", vec![]),
        ("J", "baseline", "slanted", vec![]),
        ("N", "baseline", "slanted", vec![no(0, "left", "slanted"), no(1, "right", "slanted")]),
        ("L", "baseline", "direction", vec![]),
        ("S", "baseline", "included", feet()),
        ("T", "baseline", "ownDrawing", vec![no(0, "left", "ownDrawing"), no(1, "right", "ownDrawing")]),
        ("H", "baseline", "lockedPath", vec![no(0, "left", "lockedPath"), no(1, "right", "lockedPath")]),
        ("K", "baseline", "locked", vec![]),
        ("eacute", "baseline", "parts", vec![]),
        ("space", "baseline", "empty", vec![]),
        ("_corner.serif", "baseline", "itself", vec![]),
        ("I", "descender", "nothing", vec![]),
    ];
    for (glyph, height, group, places) in cases {
        assert_eq!(told(&mut s, glyph, "_corner.serif", height, json!({})), (group.to_string(), places), "{glyph} {height}");
    }
    // From where the drawing leaves the stem to the line, and the other way round.
    let r = run(&mut s, "glyph.shapePlaces", json!({"shape": "_corner.serif", "height": "baseline", "glyphs": ["T"]}));
    let drawings: Vec<&Value> = r["glyphs"][0]["places"].as_array().unwrap().iter().map(|p| &p["drawings"]).collect();
    assert_eq!(drawings, [&json!([{"first": [0, 6], "last": [0, 0]}]), &json!([{"first": [0, 1], "last": [0, 3]}])]);
    // The shape drawn for the right foot would have to be mirrored on the other side.
    let turned = told(&mut s, "I", "_corner.right", "baseline", json!({})).1;
    assert_eq!(turned.iter().map(|p| (p.2, p.3.as_str())).collect::<Vec<_>>(), [(true, "rightOnly"), (false, "free")]);
    // One side only.
    assert_eq!(told(&mut s, "I", "_corner.serif", "baseline", json!({"side": "right"})).1, [free(1, "right")]);
    assert_eq!(told(&mut s, "E", "_corner.serif", "baseline", json!({"side": "right"})), ("side".to_string(), vec![]));
    // On both corners it is too large for the light stem, on one it fits.
    assert_eq!(told(&mut s, "I", "_corner.large", "baseline", json!({})).0, "short");
    assert_eq!(told(&mut s, "I", "_corner.large", "baseline", json!({"side": "left"})).0, "included");
    assert_eq!(told(&mut s, "I", "_corner.gone", "baseline", json!({})).0, "noShape");
    // A cap takes a whole end with nothing in between.
    assert_eq!(told(&mut s, "I", "_cap.flat", "baseline", json!({})), ("included".into(), vec![(0, "both".into(), false, "free".into())]));
    assert_eq!(told(&mut s, "I", "_cap.flat", "capHeight", json!({})), ("included".into(), vec![(2, "both".into(), false, "free".into())]));
    assert_eq!(told(&mut s, "E", "_cap.flat", "baseline", json!({})).0, "side");
    assert_eq!(told(&mut s, "F", "_cap.flat", "baseline", json!({})).0, "between");
}

/// The layer that is the cause is named, one drawn otherwise is left out, and what follows its parts is not listed.
#[test]
fn the_reply_says_which_layers_and_glyphs_take_part() {
    let mut s = session();
    let r = run(&mut s, "glyph.shapePlaces", json!({"shape": "_corner.serif", "height": "baseline"}));
    let names: Vec<&str> = r["glyphs"].as_array().unwrap().iter().map(|g| g["glyph"].as_str().unwrap()).collect();
    assert_eq!(names, NAMES.into_iter().filter(|n| !n.starts_with('_') && *n != "eacute").collect::<Vec<_>>());
    assert_eq!(r["stopped"], Value::Null);
    let of = |name: &str| r["glyphs"].as_array().unwrap().iter().find(|g| g["glyph"] == name).unwrap().clone();
    assert_eq!(of("N")["places"][0]["layer"], "bold");
    assert_eq!(of("M")["skipped"][0]["layer"], "bold");
    assert_eq!(of("M")["skipped"][0]["why"], "shapes");
    assert_eq!(of("M")["group"], "included");
    // Each master at its own place.
    let right = &of("n")["places"][3];
    assert_eq!(right["layers"], json!([{"layer": "light", "at": [[480.0, 0.0]]}, {"layer": "bold", "at": [[560.0, 0.0]]}]));
    assert_eq!((of("n")["add"].clone(), of("T")["add"].clone()), (json!(4), json!(0)));
    // Only the master that is named.
    assert_eq!(told(&mut s, "N", "_corner.serif", "baseline", json!({"layer": "light"})).0, "included");
    assert_eq!(told(&mut s, "N", "_corner.serif", "baseline", json!({"layer": "bold"})).0, "slanted");
    // The kind goes by the source.
    assert_eq!(told(&mut s, "one", "_corner.serif", "baseline", json!({"source": "one"})).0, "included");
    assert_eq!(told(&mut s, "I", "_corner.serif", "baseline", json!({"source": "n"})).0, "otherGlyphs");
}

fn layer<'s>(s: &'s Session, glyph: &str, master: &str) -> &'s Layer {
    s.font().unwrap().glyph(glyph).unwrap().layer(master).unwrap()
}

fn corners(s: &Session, glyph: &str, master: &str) -> Vec<CornerHint> {
    layer(s, glyph, master).info.hints.iter().map(|h| corner_hint(h).unwrap().unwrap()).collect()
}

/// The nodes of the first path with everything fitted.
fn fitted(s: &Session, glyph: &str, master: &str) -> Vec<(f64, f64)> {
    let fit = fit_layer(s.font().unwrap(), layer(s, glyph, master)).unwrap().unwrap();
    assert!(fit.failed.is_empty(), "{glyph} {master}: {:?}", fit.failed);
    let Shape::Path(path) = &fit.shapes[0] else { panic!("no path") };
    path.nodes.iter().map(|n| (n.x, n.y)).collect()
}

fn steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// Every foot stands on the line with its serif outward, at the size the shape has in each master, also under a leaning
/// stem; one undo step takes all of it back, and a saved font keeps it.
#[test]
fn a_serif_is_hung_on_every_foot_in_every_master() {
    {
        let (shape, mut s) = ("_corner.serif", session());
        let (before, was) = (snapshot(&s)["fonts"].clone(), steps(&s));
        let p = json!({"shape": shape, "height": "baseline", "glyphs": ["n", "S", "E", "one", "T", "V", "K", "M"]});
        let r = run(&mut s, "glyph.addShape", p.clone());
        assert_eq!(r["glyphs"], json!(["n", "S", "E", "one", "M"]), "{shape}: {r}");
        assert_eq!((r["places"].clone(), r["replaced"].clone()), (json!(11), json!(0)));
        let skipped: Vec<(&str, &str)> =
            r["skipped"].as_array().unwrap().iter().map(|e| (e["glyph"].as_str().unwrap(), e["why"].as_str().unwrap())).collect();
        assert_eq!(skipped, [("T", "ownDrawing"), ("V", "joined"), ("K", "locked"), ("M", "shapes")]);
        assert_eq!(steps(&s), was + 1);

        for (master, w, reach, high) in [("light", 80.0, 40.0, 60.0), ("bold", 160.0, 60.0, 80.0)] {
            let nodes = fitted(&s, "n", master);
            for foot in [50.0, 400.0] {
                for at in
                    [(foot - reach, 0.0), (foot - reach, high), (foot, high), (foot + w, high), (foot + w + reach, high), (foot + w + reach, 0.0)]
                {
                    assert!(nodes.contains(&at), "{shape}, {master}: no {at:?} in {nodes:?}");
                }
            }
            assert!(nodes.iter().all(|n| n.1 >= 0.0), "{shape}, {master}: {nodes:?}");
            let nodes = fitted(&s, "S", master);
            for at in [(50.0 - reach, 0.0), (50.0 - reach, high), (50.0 + w + reach, 0.0), (50.0 + w + reach, high)] {
                assert!(nodes.contains(&at), "{shape} under a leaning stem, {master}: no {at:?} in {nodes:?}");
            }
        }
        assert_eq!(layer(&s, "M", "bold").info.hints.len(), 0);

        // A second run finds nothing to do.
        let again = run(&mut s, "glyph.addShape", json!({"shape": shape, "height": "baseline", "glyphs": ["n"]}));
        assert_eq!((again["glyphs"].clone(), again["skipped"][0]["why"].clone()), (json!([]), json!("has")));
        assert_eq!(steps(&s), was + 1);

        let path = temp_dir("shape-places").join(format!("{shape}.glyphs")).to_string_lossy().into_owned();
        run(&mut s, "file.saveAs", json!({"path": path}));
        let after = snapshot(&s)["fonts"].clone();
        let mut opened = Session::new();
        run(&mut opened, "file.open", json!({"path": path}));
        for glyph in ["n", "S", "E"] {
            for master in MASTERS {
                assert_eq!(fitted(&opened, glyph, master), fitted(&s, glyph, master), "{glyph} {master}");
            }
        }
        run(&mut s, "edit.undo", json!({}));
        let glyphs = |fonts: &Value| fonts[0]["glyphs"].clone();
        assert!(glyphs(&before).is_array() && glyphs(&snapshot(&s)["fonts"]) == glyphs(&before), "{shape}: undo");
        run(&mut s, "edit.redo", json!({}));
        assert_eq!(snapshot(&s)["fonts"], after);
    }
}

/// A shape drawn for the right foot stands there as the other one does, and the left foot says why it stays plain.
#[test]
fn a_shape_drawn_for_the_right_foot_goes_there() {
    let mut s = session();
    let r = run(&mut s, "glyph.addShape", json!({"shape": "_corner.right", "height": "baseline", "glyphs": ["I", "S", "E"]}));
    assert_eq!((r["glyphs"].clone(), r["places"].clone()), (json!(["I", "S"]), json!(2)), "{r}");
    let left: Vec<[&str; 3]> =
        r["skipped"].as_array().unwrap().iter().map(|e| ["glyph", "why", "side"].map(|k| e[k].as_str().unwrap_or(""))).collect();
    assert_eq!(left, [["I", "rightOnly", "left"], ["S", "rightOnly", "left"], ["E", "rightOnly", ""]]);
    for (master, w, reach, high) in [("light", 80.0, 40.0, 60.0), ("bold", 160.0, 60.0, 80.0)] {
        for glyph in ["I", "S"] {
            let nodes = fitted(&s, glyph, master);
            for at in [(50.0 + w + reach, 0.0), (50.0 + w + reach, high)] {
                assert!(nodes.contains(&at), "{glyph} {master}: no {at:?} in {nodes:?}");
            }
        }
    }
}

/// However the source is aligned, the shape stands outward and on the line at each corner, foot and head.
#[test]
fn the_alignment_of_the_source_turns_nothing_over() {
    for mode in ["left", "right", "both", "none"] {
        for (add, set, key, shape) in [
            ("cornerComponent.add", "cornerComponent.setAlignment", "corners", "_corner.serif"),
            ("capComponent.add", "capComponent.setAlignment", "caps", "_cap.flat"),
        ] {
            let mut s = session();
            let what = add.split('C').next().unwrap();
            let points = if what == "corner" { json!([[0, 0]]) } else { json!([[0, 0], [0, 1]]) };
            for layer in MASTERS {
                run(&mut s, add, json!({"glyph": "I", "layer": layer, "points": points, what: shape}));
                run(&mut s, set, json!({"glyph": "I", "layer": layer, key: [0], "mode": mode}));
                if what == "cap" {
                    // As wide as each stem, so that both sides reach equally far.
                    run(&mut s, "capComponent.setFit", json!({"glyph": "I", "layer": layer, key: [0], "fit": true}));
                }
            }
            for height in ["baseline", "capHeight"] {
                run(&mut s, "glyph.addShape", json!({"shape": shape, "height": height, "glyphs": ["one"], "source": "I"}));
            }
            for master in MASTERS {
                let nodes = fitted(&s, "one", master);
                let w = if master == "bold" { 160.0 } else { 80.0 };
                let out = |low: bool| {
                    let near = nodes.iter().filter(|n| (n.1 < 350.0) == low);
                    near.fold((0.0f64, 0.0f64), |(l, r), n| (l.max(50.0 - n.0), r.max(n.0 - 50.0 - w)))
                };
                let (foot, head) = (out(true), out(false));
                assert!(foot.0 > 5.0 && (foot.0 - foot.1).abs() <= 1.0 && foot == head, "{shape} {mode} {master}: {foot:?} {head:?} {nodes:?}");
                let (low, high) = nodes.iter().fold((0.0f64, 700.0f64), |(l, h), n| (l.min(n.1), h.max(n.1)));
                assert!((low + high - 700.0).abs() <= 1.0 && low >= -40.0, "{shape} {mode} {master}: {nodes:?}");
            }
        }
    }
}

/// What components draw is ink, and their stems are theirs; the two corners of a cap lie on one path.
#[test]
fn components_and_overlaps_are_seen() {
    let mut s = with(&[
        ("arm", |w| vec![bar(50.0 + w, 300.0, 0.0, 90.0)]),
        ("L.part", |w| vec![bar(50.0, w, 0.0, 700.0), Shape::Component(Component::new("arm", 0.0, 0.0))]),
        ("I.stroke", |w| vec![Shape::Component(Component::new("I", 0.0, 0.0)), bar(20.0, w + 60.0, 300.0, 360.0)]),
        ("I.bars", |w| vec![bar(50.0, w / 2.0 + 10.0, 0.0, 700.0), bar(50.0 + w / 2.0, w / 2.0, 0.0, 700.0)]),
    ]);
    let places = |s: &mut Session, glyph: &str, shape: &str| {
        let (group, places) = told(s, glyph, shape, "baseline", json!({}));
        (group, places.into_iter().map(|p| (p.1, p.3)).collect::<Vec<_>>())
    };
    let free = |sides: &[&str]| sides.iter().map(|side| (side.to_string(), "free".to_string())).collect::<Vec<_>>();
    assert_eq!(places(&mut s, "L.part", "_corner.serif"), ("included".into(), free(&["left"])));
    assert_eq!(places(&mut s, "I.stroke", "_corner.serif"), ("parts".into(), vec![]));
    assert_eq!(places(&mut s, "I.bars", "_corner.serif"), ("included".into(), free(&["left", "right"])));
    assert_eq!(places(&mut s, "I.bars", "_cap.flat"), ("twoPaths".into(), vec![]));
}

/// A component that covers a corner in one master only takes that corner, and where it has the other half of the foot, no cap
/// goes there.
#[test]
fn a_component_that_covers_a_corner_is_named_with_its_layer() {
    let mut s = with(&[
        ("arm", |w| vec![bar(if w > 100.0 { 50.0 + w } else { 600.0 }, 300.0, 0.0, 90.0)]),
        ("L.part", |w| vec![bar(50.0, w, 0.0, 700.0), Shape::Component(Component::new("arm", 0.0, 0.0))]),
        ("half", |w| vec![bar(50.0 + w, 20.0, 0.0, 700.0)]),
        ("I.half", |w| vec![bar(50.0, w, 0.0, 700.0), Shape::Component(Component::new("half", 0.0, 0.0))]),
    ]);
    let r = run(&mut s, "glyph.shapePlaces", json!({"shape": "_corner.serif", "height": "baseline", "glyphs": ["L.part"]}));
    let places = r["glyphs"][0]["places"].as_array().unwrap();
    assert_eq!(places.iter().map(|p| &p["state"]).collect::<Vec<_>>(), ["free", "no"], "{r}");
    assert_eq!((&places[1]["why"], &places[1]["layer"]), (&json!("joined"), &json!("bold")), "{r}");
    assert_eq!(told(&mut s, "I.half", "_corner.serif", "baseline", json!({})).0, "included");
    assert_eq!(told(&mut s, "I.half", "_cap.flat", "baseline", json!({})).0, "parts");
}

/// Two shapes share the level edge between them only where both can be there.
#[test]
fn a_corner_that_gets_no_shape_takes_no_room() {
    let mut s = with(&[
        ("_corner.wide", |_| vec![lines(false, &[(-45.0, 0.0), (40.0, 0.0), (40.0, 60.0), (0.0, 60.0)])]),
        ("_corner.long", |_| vec![lines(false, &[(0.0, 60.0), (-40.0, 60.0), (-40.0, 0.0), (45.0, 0.0)])]),
        ("I.short", |w| vec![lines(true, &[(50.0, 0.0), (50.0 + w, 0.0), (50.0 + w, 30.0), (50.0 + w, 700.0), (50.0, 700.0)])]),
    ]);
    for (glyph, shape, wanted) in [
        ("I", "_corner.wide", ["rightOnly", "free"]),
        ("I.short", "_corner.long", ["free", "short"]),
        ("I", "_corner.long", ["short", "short"]),
        ("I", "_corner.large", ["short", "short"]),
    ] {
        let states: Vec<String> = told(&mut s, glyph, shape, "baseline", json!({})).1.into_iter().map(|p| p.3).collect();
        assert_eq!(states, wanted, "{shape} on {glyph}");
    }
    // A shape that hangs on the other corner takes its room, whichever side is asked for.
    run(&mut s, "cornerComponent.add", json!({"glyph": "I", "layer": "light", "points": [[0, 1]], "corner": "_corner.other"}));
    let r = run(&mut s, "glyph.shapePlaces", json!({"shape": "_corner.long", "height": "baseline", "side": "left", "glyphs": ["I"]}));
    let place = &r["glyphs"][0]["places"][0];
    assert_eq!((&place["why"], &place["layer"]), (&json!("short"), &json!("light")), "{r}");
}

/// Components are paid for as they are read: many large ones that stand apart, and some that are too large to be read at all.
/// The glyph says so, and the next one is looked at.
#[test]
fn large_components_that_touch_nothing_are_too_complex() {
    let comb = |_: f64| {
        let mut points: Vec<(f64, f64)> = (0..499).map(|i| (5000.0 + f64::from(i), f64::from(i % 2))).collect();
        points.extend((0..501).rev().map(|i| (5000.0 + f64::from(i), 100.0)));
        vec![lines(true, &points)]
    };
    let many = |name: &str, count: usize| (0..count).map(|_| Shape::Component(Component::new(name, 0.0, 0.0))).collect::<Vec<_>>();
    let mut font =
        with(&[("comb", comb), ("hundred", |_| vec![]), ("thousand", |_| vec![]), ("A", |_| vec![]), ("B", |_| vec![]), ("C", |_| vec![])])
            .font()
            .unwrap()
            .clone();
    for (glyph, part, count, own) in [
        ("hundred", "comb", 100, false),
        ("thousand", "comb", 1000, false),
        ("A", "hundred", 6, true),
        ("B", "thousand", 6, true),
        ("C", "thousand", 1, true),
    ] {
        let mut glyph = font.glyph_mut(glyph).unwrap();
        for layer in glyph.layers.iter_mut() {
            layer.shapes = Vec::from_iter(own.then(|| bar(50.0, 80.0, 0.0, 700.0)));
            layer.shapes.extend(many(part, count));
        }
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    let r = run(&mut s, "glyph.shapePlaces", json!({"shape": "_corner.serif", "height": "baseline", "glyphs": ["A", "B", "I"]}));
    let told: Vec<&Value> = r["glyphs"].as_array().unwrap().iter().map(|g| g.get("why").unwrap_or(&g["group"])).collect();
    assert_eq!(told, ["tooComplex", "tooComplex", "included"]);
    // A filter that measures the stems with the components leaves the glyph as it is, also where a single one is too large to be
    // drawn, and goes on with the next one.
    let r = run(&mut s, "filter.changeWeight", json!({"glyphs": ["A", "C", "I"], "amount": 10}));
    assert_eq!(r["glyphs"], json!(["I"]), "{r}");
    for (skipped, glyph) in r["skipped"].as_array().unwrap().iter().zip(["A", "C"]) {
        assert_eq!(skipped["glyph"], glyph, "{r}");
        assert!(skipped["reason"].as_str().unwrap().contains("too many points"), "{r}");
    }
}

/// A shape that hung before still hangs afterwards, on its own edge: a cap that would take the edge of a segment component
/// stays away.
#[test]
fn a_new_shape_pushes_out_none_that_fitted() {
    let s = with(&[("_segment.wave", |_| vec![lines(false, &[(0.0, 0.0), (100.0, 30.0), (200.0, 0.0)])])]);
    let mut font = s.font().unwrap().clone();
    for layer in font.glyph_mut("_segment.wave").unwrap().layers.iter_mut() {
        layer.anchors = vec![Anchor::new("start", 0.0, 0.0), Anchor::new("end", 200.0, 0.0)];
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    for layer in MASTERS {
        run(&mut s, "segmentComponent.add", json!({"glyph": "I", "layer": layer, "segments": [[0, 1]], "segmentGlyph": "_segment.wave"}));
    }
    let was = steps(&s);
    let before = fitted(&s, "I", "bold");
    let r = run(&mut s, "glyph.addShape", json!({"shape": "_cap.flat", "height": "baseline", "glyphs": ["I"]}));
    assert_eq!((&r["glyphs"], &r["skipped"][0]["why"], &r["skipped"][0]["layer"]), (&json!([]), &json!("unfitted"), &json!("light")), "{r}");
    assert!(r["skipped"][0]["detail"].as_str().unwrap().contains("_segment.wave"), "{r}");
    assert_eq!((steps(&s), fitted(&s, "I", "bold")), (was, before));
    // At the other end of the stem it is in nobody's way.
    let r = run(&mut s, "glyph.addShape", json!({"shape": "_cap.flat", "height": "capHeight", "glyphs": ["I"]}));
    assert_eq!(r["glyphs"], json!(["I"]), "{r}");
    fitted(&s, "I", "bold");
    // One whose glyph the font does not have is not there to be pushed out.
    let mut font = s.font().unwrap().clone();
    for layer in font.glyph_mut("one").unwrap().layers.iter_mut() {
        layer.info.hints = (0..4).map(|node| Attachment::Segment(SegmentHint::new("_segment.gone", 0, node)).to_hint()).collect();
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    assert_eq!(told(&mut s, "one", "_cap.flat", "baseline", json!({})).1.first().map(|p| p.3.as_str()), Some("free"));
}

/// Of three feet, the one whose cap would leave a brush no edge is refused, and the others get theirs.
#[test]
fn only_the_place_that_pushes_a_shape_out_is_refused() {
    let mut s = with(&[
        ("_brush.rod", |_| vec![bar(0.0, 100.0, -10.0, 10.0)]),
        ("m", |w| {
            let last = [(550.0, 0.0), (550.0 + w, 0.0), (550.0 + w, 20.0), (550.0 + w, 700.0), (550.0, 700.0)];
            vec![bar(50.0, w, 0.0, 700.0), bar(300.0, w, 0.0, 700.0), lines(true, &last)]
        }),
    ]);
    let mut font = s.font().unwrap().clone();
    for layer in font.glyph_mut("_brush.rod").unwrap().layers.iter_mut() {
        layer.anchors = vec![Anchor::new("start", 0.0, 0.0), Anchor::new("end", 100.0, 0.0)];
    }
    s = Session::new();
    s.add_document(font.clone(), None).unwrap();
    for layer in MASTERS {
        run(&mut s, "brush.add", json!({"glyph": "m", "layer": layer, "segments": [[2, 2]], "brush": "_brush.rod"}));
    }
    let r = run(&mut s, "glyph.shapePlaces", json!({"shape": "_cap.flat", "height": "baseline", "glyphs": ["m"]}));
    let places = r["glyphs"][0]["places"].as_array().unwrap();
    assert_eq!(places.iter().map(|p| &p["state"]).collect::<Vec<_>>(), ["free", "free", "no"], "{r}");
    assert!(places[2]["detail"].as_str().unwrap().contains("_brush.rod"), "{r}");
    let r = run(&mut s, "glyph.addShape", json!({"shape": "_cap.flat", "height": "baseline", "glyphs": ["m"]}));
    assert_eq!((&r["places"], &r["skipped"][0]["why"]), (&json!(2), &json!("unfitted")), "{r}");
    for master in MASTERS {
        fitted(&s, "m", master);
    }
    // The bold layer has room for the feet that the light one takes, and for no more. `hung`: how many feet have the cap already.
    let cap = |foot: usize| CapHint { fit: true, ..CapHint::new("_cap.flat", foot, 3) }.to_hint();
    let other = Attachment::Segment(SegmentHint::new("_segment.gone", 0, 0)).to_hint();
    for (hung, room, wanted) in [([0, 0], 2, ["free", "free", "no"]), ([2, 1], 1, ["has", "free", "no"])] {
        let mut font = font.clone();
        for (layer, hung) in font.glyph_mut("m").unwrap().layers.iter_mut().zip(hung) {
            layer.info.hints = (0..hung).map(cap).collect();
            if layer.id == "bold" {
                layer.info.hints.resize(MAX_LAYER_HINTS - room, other.clone());
            }
        }
        s = Session::new();
        s.add_document(font, None).unwrap();
        run(&mut s, "brush.add", json!({"glyph": "m", "layer": "light", "segments": [[2, 2]], "brush": "_brush.rod"}));
        let r = run(&mut s, "glyph.shapePlaces", json!({"shape": "_cap.flat", "height": "baseline", "glyphs": ["m"]}));
        let places = r["glyphs"][0]["places"].as_array().unwrap();
        assert_eq!(places.iter().map(|p| &p["state"]).collect::<Vec<_>>(), wanted, "{r}");
    }
}

/// What cannot be fitted or has no room is no free place, and the command says the same as the query.
#[test]
fn the_query_and_the_command_agree_on_what_cannot_be_hung() {
    let mut s = with(&[
        ("_cap.closed", |_| vec![bar(0.0, 100.0, -30.0, 20.0)]),
        // A node close above the right corner in both masters.
        ("I.short", |w| vec![lines(true, &[(50.0, 0.0), (50.0 + w, 0.0), (50.0 + w, 30.0), (50.0 + w, 700.0), (50.0, 700.0)])]),
    ]);
    let was = steps(&s);
    assert_eq!(told(&mut s, "I", "_cap.closed", "baseline", json!({})).0, "unfitted");
    let r = run(&mut s, "glyph.addShape", json!({"shape": "_cap.closed", "height": "baseline", "glyphs": ["I"]}));
    assert_eq!((r["glyphs"].clone(), r["skipped"][0]["why"].clone()), (json!([]), json!("unfitted")), "{r}");
    assert!(r["skipped"][0]["detail"].as_str().unwrap().contains("closed"), "{r}");
    assert_eq!(steps(&s), was);

    // One foot of two: the other one is told.
    let r = run(&mut s, "glyph.addShape", json!({"shape": "_corner.serif", "height": "baseline", "glyphs": ["I.short"]}));
    assert_eq!((r["glyphs"].clone(), r["places"].clone()), (json!(["I.short"]), json!(1)), "{r}");
    let left = &r["skipped"][0];
    assert_eq!([&left["why"], &left["side"], &left["nodes"]], [&json!("short"), &json!("right"), &json!([[0, 1]])]);

    // A layer full of hints, one of them a cap: two corners in its place are one too many.
    let mut font = s.font().unwrap().clone();
    let mut hints = vec![CapHint { fit: true, ..CapHint::new("_cap.flat", 0, 3) }.to_hint()];
    hints.resize(MAX_LAYER_HINTS, CornerHint::new("_corner.other", 9, 0).to_hint());
    font.glyph_mut("one").unwrap().layers[0].info.hints = hints;
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    let p = json!({"shape": "_corner.serif", "height": "baseline", "glyphs": ["one"], "replace": true});
    let r = run(&mut s, "glyph.addShape", p);
    assert_eq!((r["glyphs"].clone(), r["skipped"][0]["why"].clone()), (json!([]), json!("full")), "{r}");
    assert_eq!(layer(&s, "one", "light").info.hints.len(), MAX_LAYER_HINTS);
}

/// An intermediate layer gets the shape with the masters; an alternate for a part of the range is left alone and named.
#[test]
fn intermediate_layers_take_part_and_alternates_do_not() {
    let mut font = session().font().unwrap().clone();
    {
        let mut glyph = font.glyph_mut("I").unwrap();
        let mut middle = glyph.layers[0].clone();
        middle.id = "middle".into();
        middle.info.attrs.coordinates = glyphcraft_model::PerAxis::as_read(vec![Some(500.0)]);
        let mut other = glyph.layers[0].clone();
        other.id = "other".into();
        other.info.attrs.axis_rules = glyphcraft_model::PerAxis::as_read(vec![AxisRule { min: Some(600.0), max: None }]);
        glyph.layers.extend([middle, other]);
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    let r = run(&mut s, "glyph.addShape", json!({"shape": "_corner.serif", "height": "baseline", "glyphs": ["I"]}));
    assert_eq!(
        r["skipped"].as_array().unwrap().iter().map(|e| (&e["layer"], &e["why"])).collect::<Vec<_>>(),
        [(&json!("other"), &json!("alternate"))]
    );
    let hints = |id: &str| s.font().unwrap().glyph("I").unwrap().layers.iter().find(|l| l.id == id).unwrap().info.hints.len();
    assert_eq!(["light", "bold", "middle", "other"].map(hints), [2, 2, 2, 0]);
}

/// The left head is a right foot upside down.
#[test]
fn a_serif_at_the_head_points_down_and_outward() {
    let mut s = session();
    run(&mut s, "glyph.addShape", json!({"shape": "_corner.serif", "height": "capHeight", "glyphs": ["I"]}));
    let nodes = fitted(&s, "I", "light");
    for at in [(10.0, 700.0), (10.0, 640.0), (50.0, 640.0), (130.0, 640.0), (170.0, 640.0), (170.0, 700.0)] {
        assert!(nodes.contains(&at), "no {at:?} in {nodes:?}");
    }
}

/// Another shape gives way only where that is asked for; one that hangs in one master only comes to the others.
#[test]
fn another_shape_gives_way_when_asked() {
    let mut s = session();
    for glyph in ["I", "one"] {
        run(&mut s, "cornerComponent.add", json!({"glyph": glyph, "layer": "light", "points": [[0, 0]], "corner": "_corner.other"}));
    }
    run(&mut s, "cornerComponent.add", json!({"glyph": "I", "layer": "bold", "points": [[0, 1]], "corner": "_corner.serif", "mirrored": "auto"}));
    let kept = corners(&s, "I", "bold")[0].clone();
    let states: Vec<String> = told(&mut s, "I", "_corner.serif", "baseline", json!({})).1.into_iter().map(|p| p.3).collect();
    assert_eq!(states, ["otherShape", "free"]);

    let names = |s: &Session, glyph: &str, master: &str| corners(s, glyph, master).into_iter().map(|c| c.name).collect::<Vec<_>>();
    let p = |replace: Value| json!({"shape": "_corner.serif", "height": "baseline", "glyphs": ["I", "one"], "replace": replace});
    let r = run(&mut s, "glyph.addShape", p(json!(false)));
    assert_eq!((r["places"].clone(), r["replaced"].clone()), (json!(2), json!(0)));
    assert_eq!(names(&s, "I", "light"), ["_corner.other", "_corner.serif"]);
    assert_eq!(corners(&s, "I", "bold"), [kept], "the one that hung there is not touched");
    run(&mut s, "edit.undo", json!({}));

    let r = run(&mut s, "glyph.addShape", p(json!(["one"])));
    assert_eq!((r["places"].clone(), r["replaced"].clone()), (json!(3), json!(1)));
    assert_eq!(names(&s, "I", "light"), ["_corner.other", "_corner.serif"]);
    assert_eq!(names(&s, "one", "light"), ["_corner.serif", "_corner.serif"]);
    assert_eq!(names(&s, "one", "bold"), ["_corner.serif", "_corner.serif"]);

    // A cap takes both corners, and gives them back.
    run(&mut s, "glyph.addShape", json!({"shape": "_cap.flat", "height": "baseline", "glyphs": ["one"], "replace": true}));
    for master in MASTERS {
        let hints = &layer(&s, "one", master).info.hints;
        assert_eq!(hints.len(), 1, "{master}");
        let cap = cap_hint(&hints[0]).unwrap().unwrap();
        assert!(cap.fit && cap.alignment == CornerAlignment::Both, "{cap:?}");
        let nodes = fitted(&s, "one", master);
        assert!(nodes.iter().any(|n| n.0 < 50.0) && nodes.iter().any(|n| n.1 < 0.0), "{master}: {nodes:?}");
    }
    run(&mut s, "glyph.addShape", p(json!(true)));
    assert_eq!(names(&s, "one", "bold"), ["_corner.serif", "_corner.serif"]);
}

/// A drawn serif gives way only where that is asked for. The shape then hangs on the plain corner of each master, and what hung
/// elsewhere on the path stays on its node.
#[test]
fn a_drawn_serif_gives_way_when_asked() {
    let mut s = session();
    run(&mut s, "hint.ps.addVerticalHint", json!({"glyph": "T", "layer": "light", "nodes": [[0, 5], [0, 4]]}));
    for master in MASTERS {
        run(&mut s, "cornerComponent.add", json!({"glyph": "T", "layer": master, "points": [[0, 4]], "corner": "_corner.other"}));
    }
    let p = |more: Value| {
        let mut p = json!({"shape": "_corner.serif", "height": "baseline", "glyphs": ["T"]});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    };
    let nodes = |s: &Session, master: &str| -> Vec<(f64, f64)> {
        let Shape::Path(path) = &layer(s, "T", master).shapes[0] else { panic!("no path") };
        path.nodes.iter().map(|n| (n.x, n.y)).collect()
    };
    let was = (steps(&s), snapshot(&s)["fonts"].clone(), nodes(&s, "light"));
    let r = run(&mut s, "glyph.addShape", p(json!({})));
    assert_eq!((&r["glyphs"], &r["skipped"][0]["why"]), (&json!([]), &json!("ownDrawing")), "{r}");
    assert_eq!((steps(&s), nodes(&s, "light")), (was.0, was.2.clone()));

    // Both feet, one of them with what stays of the other, and a cap on both.
    let (l, r_light, r_bold) = (50.0, 130.0, 210.0);
    let top = |right: f64| [(right, 700.0), (l, 700.0)];
    for (more, places, light, bold) in [
        (
            json!({"replace": true}),
            2,
            vec![(l, 0.0), (r_light, 0.0), top(r_light)[0], top(r_light)[1]],
            vec![(l, 0.0), (r_bold, 0.0), top(r_bold)[0], top(r_bold)[1]],
        ),
        (
            json!({"replace": ["T"], "side": "left"}),
            1,
            vec![(l, 0.0), (180.0, 0.0), (180.0, 40.0), (r_light, 40.0), top(r_light)[0], top(r_light)[1]],
            vec![(l, 0.0), (260.0, 0.0), (260.0, 40.0), (r_bold, 40.0), top(r_bold)[0], top(r_bold)[1]],
        ),
        (
            json!({"replace": true, "side": "right"}),
            1,
            vec![(0.0, 0.0), (r_light, 0.0), top(r_light)[0], top(r_light)[1], (l, 40.0), (0.0, 40.0)],
            vec![(0.0, 0.0), (r_bold, 0.0), top(r_bold)[0], top(r_bold)[1], (l, 40.0), (0.0, 40.0)],
        ),
        (
            json!({"replace": true, "shape": "_cap.flat"}),
            1,
            vec![(l, 0.0), (r_light, 0.0), top(r_light)[0], top(r_light)[1]],
            vec![(l, 0.0), (r_bold, 0.0), top(r_bold)[0], top(r_bold)[1]],
        ),
    ] {
        let r = run(&mut s, "glyph.addShape", p(more.clone()));
        let told = (&r["glyphs"], &r["places"], &r["replaced"], &r["skipped"]);
        assert_eq!(told, (&json!(["T"]), &json!(places), &json!(places), &json!([])), "{more}: {r}");
        assert_eq!(steps(&s), was.0 + 1, "{more}");
        for (master, plain) in [("light", &light), ("bold", &bold)] {
            assert_eq!(nodes(&s, master), *plain, "{more}, {master}");
            let l = layer(&s, "T", master);
            // The other corner shape is at the head as before.
            let at = |hint: &CornerHint| match hint.target {
                glyphcraft_model::corner::CornerTarget::Node { node, .. } => nodes(&s, master)[(node + 1) % plain.len()],
                other => panic!("{other:?}"),
            };
            let attached = l.info.hints.iter().filter_map(|h| corner_hint(h).ok().flatten());
            let other: Vec<_> = attached.filter(|c| c.name == "_corner.other").map(|c| at(&c)).collect();
            assert_eq!(other, [(if master == "light" { r_light } else { r_bold }, 700.0)], "{more}, {master}");
            let fit = fit_layer(s.font().unwrap(), l).unwrap().unwrap();
            assert!(fit.failed.is_empty(), "{more}, {master}: {:?}", fit.failed);
        }
        let hints = glyphcraft_hinting::ps_hints(layer(&s, "T", "light")).unwrap();
        let edge = |e: glyphcraft_hinting::Edge| match e {
            glyphcraft_hinting::Edge::Node(r) => r.check(layer(&s, "T", "light")).map(|n| (n.x, n.y)).unwrap(),
            glyphcraft_hinting::Edge::Value(v) => panic!("{more}: the stem lost its node at {v}"),
        };
        assert_eq!((edge(hints[0].1.origin), edge(hints[0].1.other.unwrap())), ((l, 700.0), (r_light, 700.0)), "{more}");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(snapshot(&s)["fonts"], was.1, "{more}");
    }
    run(&mut s, "glyph.addShape", p(json!({"replace": true})));
    for at in [(10.0, 0.0), (10.0, 60.0), (50.0, 60.0), (130.0, 60.0), (170.0, 60.0), (170.0, 0.0)] {
        assert!(fitted(&s, "T", "light").contains(&at), "no {at:?}");
    }
    let r = run(&mut s, "glyph.addShape", p(json!({"replace": true})));
    assert_eq!((&r["glyphs"], &r["skipped"][0]["why"]), (&json!([]), &json!("has")), "{r}");
}

/// Where the shape would not hang afterwards the drawing stays, with the reason, and the other corner gets the shape.
#[test]
fn a_drawn_serif_stays_where_the_shape_does_not_fit() {
    type Change = fn(&mut Glyph);
    fn path(g: &mut Glyph, layer: usize) -> &mut Path {
        let Shape::Path(p) = &mut g.layers[layer].shapes[0] else { panic!("no path") };
        p
    }
    /// One more node on the left side of the stem, 200 above its foot, and the node below it at `below` in each master.
    fn on_the_stem(g: &mut Glyph, below: [(f64, f64); 2]) {
        for (layer, (x, y)) in below.into_iter().enumerate() {
            let nodes = &mut path(g, layer).nodes;
            nodes.insert(6, Node::new(50.0, 200.0, NodeKind::Line));
            (nodes[7].x, nodes[7].y) = (x, y);
        }
    }
    /// An intermediate layer drawn as the light master.
    fn between(g: &mut Glyph) {
        let mut middle = g.layers[0].clone();
        middle.id = "middle".into();
        middle.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
        g.layers.push(middle);
    }
    let nothing: Change = |_| {};
    // The change, the shape, more parameters, how many places take it, and why the others do not, with their first nodes afterwards.
    type Case = (Change, &'static str, Value, u64, &'static [(&'static str, u64)]);
    let cases: [Case; 9] = [
        // Two of them are too large for the light stem.
        (nothing, "_corner.large", json!({}), 0, &[("short", 0), ("short", 1)]),
        (nothing, "_corner.right", json!({}), 1, &[("rightOnly", 0)]),
        (|g| path(g, 1).nodes[7].locked = true, "_corner.serif", json!({}), 1, &[("lockedNode", 0)]),
        (|g| path(g, 1).info.locked = true, "_corner.serif", json!({}), 0, &[("lockedPath", 0), ("lockedPath", 1)]),
        // The other master would no longer match.
        (nothing, "_corner.serif", json!({"layer": "bold"}), 0, &[("unmatched", 0), ("unmatched", 1)]),
        // The left side of the stem is a curve, which is straight in the light master only.
        (
            |g| {
                for (layer, bend) in [(0, 50.0), (1, 80.0)] {
                    let nodes = &mut path(g, layer).nodes;
                    nodes[6].kind = NodeKind::Curve;
                    nodes.splice(6..6, [Node::new(bend, 500.0, NodeKind::OffCurve), Node::new(50.0, 200.0, NodeKind::OffCurve)]);
                }
            },
            "_corner.serif",
            json!({}),
            1,
            &[("bent", 0)],
        ),
        // The node above the serif is on the stem in the light master and a part of the serif in the bold one.
        (|g| on_the_stem(g, [(50.0, 40.0), (20.0, 60.0)]), "_corner.serif", json!({}), 1, &[("unlike", 0)]),
        // So it is on an intermediate layer, where no end is looked for.
        (
            |g| {
                on_the_stem(g, [(50.0, 40.0); 2]);
                between(g);
                let node = &mut path(g, 2).nodes[7];
                (node.x, node.y) = (35.0, 50.0);
            },
            "_corner.serif",
            json!({}),
            1,
            &[("unlike", 0)],
        ),
        // Drawn alike on all three, both feet take the shape.
        (
            |g| {
                on_the_stem(g, [(50.0, 40.0); 2]);
                between(g);
            },
            "_corner.serif",
            json!({}),
            2,
            &[],
        ),
    ];
    for (change, shape, more, places, left) in cases {
        let mut font = session().font().unwrap().clone();
        change(&mut font.glyph_mut("T").unwrap());
        let mut s = Session::new();
        s.add_document(font, None).unwrap();
        let was = layer(&s, "T", "light").shapes.clone();
        // The query names the layer that has another drawing.
        let r = run(&mut s, "glyph.shapePlaces", json!({"shape": shape, "height": "baseline", "glyphs": ["T"]}));
        let unlike = r["glyphs"][0]["places"].as_array().unwrap().iter().filter(|p| p.get("unlike").is_some()).count();
        let other = left.iter().filter(|(why, _)| ["unlike", "bent"].contains(why)).count();
        assert_eq!(unlike, other, "{left:?}: {r}");
        let mut p = json!({"shape": shape, "height": "baseline", "glyphs": ["T"], "replace": true});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let r = run(&mut s, "glyph.addShape", p);
        assert_eq!(r["places"], json!(places), "{left:?}: {r}");
        let told: Vec<&str> = r["skipped"].as_array().unwrap().iter().map(|e| e["why"].as_str().unwrap()).collect();
        if places == 0 {
            // One entry for a glyph that stays as it is.
            assert_eq!(told, [left[0].0], "{r}");
            assert_eq!(layer(&s, "T", "light").shapes, was);
        } else {
            let nodes: Vec<(&str, u64)> =
                r["skipped"].as_array().unwrap().iter().map(|e| (e["why"].as_str().unwrap(), e["nodes"][0][1].as_u64().unwrap())).collect();
            assert_eq!(nodes, left, "{r}");
            let fit = fit_layer(s.font().unwrap(), layer(&s, "T", "bold")).unwrap().unwrap();
            assert!(fit.failed.is_empty(), "{left:?}: {:?}", fit.failed);
        }
    }
}

/// The size comes from the source, from each master its own, and without the sign that mirrors it there.
#[test]
fn the_shape_has_the_size_it_has_in_the_source() {
    let mut s = session();
    for (master, scale) in [("light", 50), ("bold", 75)] {
        run(&mut s, "cornerComponent.add", json!({"glyph": "I", "layer": master, "points": [[0, 1]], "corner": "_corner.serif", "mirrored": "auto"}));
        run(&mut s, "cornerComponent.setScale", json!({"glyph": "I", "layer": master, "corners": [0], "scaleX": -scale, "scaleY": scale + 10}));
    }
    run(&mut s, "glyph.addShape", json!({"shape": "_corner.serif", "height": "baseline", "glyphs": ["E", "l"], "source": "I"}));
    let scales = |glyph: &str, master: &str| corners(&s, glyph, master).iter().map(|c| (c.scale.x, c.scale.y)).collect::<Vec<_>>();
    assert_eq!(scales("l", "light"), [(0.5, 0.6), (-0.5, 0.6)]);
    assert_eq!(scales("l", "bold"), [(0.75, 0.85), (-0.75, 0.85)]);
    assert_eq!(scales("E", "bold"), [(0.75, 0.85)]);
}

/// A corner shape added by hand is mirrored where it has to be, or as one says.
#[test]
fn a_corner_added_to_a_node_can_mirror_itself() {
    let mut s = session();
    // Left and right foot, then right and left head. One drawn for the right foot cannot be mirrored: a place that would need it
    // is refused, by the command for many glyphs too.
    let (left, right) = (CornerAlignment::Left, CornerAlignment::Right);
    let cases = [
        ("_corner.serif", 0, "baseline", "left", Some((false, left))),
        ("_corner.serif", 1, "baseline", "right", Some((true, right))),
        ("_corner.serif", 2, "capHeight", "right", Some((false, left))),
        ("_corner.serif", 3, "capHeight", "left", Some((true, right))),
        ("_corner.right", 0, "baseline", "left", None),
        ("_corner.right", 1, "baseline", "right", Some((false, right))),
        ("_corner.right", 2, "capHeight", "right", None),
        ("_corner.right", 3, "capHeight", "left", Some((false, right))),
    ];
    for (shape, node, height, side, wanted) in cases {
        let one = json!({"glyph": "I", "layer": "light", "points": [[0, node]], "corner": shape, "mirrored": "auto", "matchLayers": true});
        let many = json!({"shape": shape, "height": height, "side": side, "glyphs": ["I"]});
        let Some(wanted) = wanted else {
            let e = run_err(&mut s, "cornerComponent.add", one);
            assert!(e.contains(&format!("[0, {node}]: The shape is drawn for the other side")), "{shape} on node {node}: {e}");
            let r = run(&mut s, "glyph.addShape", many);
            assert_eq!((&r["glyphs"], &r["skipped"][0]["why"]), (&json!([]), &json!("rightOnly")), "{shape} on node {node}: {r}");
            continue;
        };
        for (id, p) in [("cornerComponent.add", one), ("glyph.addShape", many)] {
            run(&mut s, id, p);
            for master in MASTERS {
                let c = corners(&s, "I", master)[0].clone();
                assert_eq!((c.scale.x < 0.0, c.alignment), wanted, "{id}: {shape} on node {node}, {master}");
                assert_eq!(c.scale.y, 1.0);
            }
            run(&mut s, "edit.undo", json!({}));
        }
    }
    // One place that is refused takes the others with it; by the word of the user it is mirrored all the same.
    let p = |mirrored: Value| json!({"glyph": "I", "layer": "light", "points": [[0, 1], [0, 0]], "corner": "_corner.right", "mirrored": mirrored});
    run_err(&mut s, "cornerComponent.add", p(json!("auto")));
    for (word, scale) in [(true, -1.0), (false, 1.0)] {
        run(&mut s, "cornerComponent.add", p(json!(word)));
        assert!(corners(&s, "I", "light").iter().all(|c| c.scale.x == scale));
        run(&mut s, "edit.undo", json!({}));
    }
    // Under a stem that leans by 50 degrees the level edge is still the level one.
    let mut leaning = with(&[("X.leg", |w| vec![lines(true, &[(0.0, 0.0), (w * 2.0, 0.0), (834.0 + w * 2.0, 700.0), (834.0, 700.0)])])]);
    run(&mut leaning, "cornerComponent.add", json!({"glyph": "X.leg", "points": [[0, 1]], "corner": "_corner.serif", "mirrored": "auto"}));
    assert_eq!(corners(&leaning, "X.leg", "light")[0].scale.x, -1.0);
    for (value, scale) in [(json!(true), -1.0), (json!(false), 1.0), (Value::Null, 1.0)] {
        run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 1]], "corner": "_corner.serif", "mirrored": value}));
        assert_eq!(corners(&s, "I", "light")[0].scale.x, scale, "{value}");
    }
    let e = run_err(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 1]], "corner": "_corner.serif", "mirrored": "yes"}));
    assert!(e.contains("mirrored"), "{e}");
}

/// What is refused changes nothing, and so does a run that is cancelled.
#[test]
fn refusals_and_a_cancel_change_nothing() {
    let mut s = session();
    let cases = [
        (json!({"shape": "I", "height": "baseline", "glyphs": ["n"]}), "neither"),
        (json!({"shape": "_corner.none", "height": "baseline", "glyphs": ["n"]}), "no glyph"),
        (json!({"shape": "_corner.serif", "height": "top", "glyphs": ["n"]}), "`height`"),
        (json!({"shape": "_corner.serif", "height": "baseline", "side": "up", "glyphs": ["n"]}), "`side`"),
        (json!({"shape": "_cap.flat", "height": "baseline", "side": "left", "glyphs": ["n"]}), "`side`"),
        (json!({"shape": "_corner.serif", "height": "baseline", "glyphs": []}), "`glyphs`"),
        (json!({"shape": "_corner.serif", "height": "baseline"}), "`glyphs`"),
        (json!({"shape": "_corner.serif", "height": "baseline", "glyphs": ["n"], "layer": "thin"}), "`layer`"),
        (json!({"shape": "_corner.serif", "height": "baseline", "glyphs": ["n"], "source": "zz"}), "`source`"),
        (json!({"shape": "_corner.serif", "height": "baseline", "glyphs": ["n"], "replace": ["I"]}), "`replace`"),
        (json!({"shape": "_corner.serif", "height": "baseline", "glyphs": ["n"], "replace": 3}), "`replace`"),
    ];
    for (p, wanted) in cases {
        let e = run_err(&mut s, "glyph.addShape", p.clone());
        assert!(e.contains(wanted), "{p}: {e}");
    }
    let before = snapshot(&s);
    let token = work::Token::new();
    assert!(token.cancel());
    let p = json!({"shape": "_corner.serif", "height": "baseline", "glyphs": ["n", "I"]});
    let r = work::with(token, None, || s.execute("glyph.addShape", &p));
    assert!(matches!(r, Err(EngineError::Cancelled)), "{r:?}");
    assert_eq!(snapshot(&s), before);
    // In the middle: the first glyph is done when the second one begins.
    for id in ["glyph.addShape", "glyph.shapePlaces"] {
        let (token, seen) = (work::Token::new(), Rc::new(RefCell::new(Vec::new())));
        let (stop, log) = (token.clone(), Rc::clone(&seen));
        let report: work::Report = Rc::new(move |done, total, name: &str| {
            log.borrow_mut().push((done, total, name.to_string()));
            if name == "I" {
                stop.cancel();
            }
        });
        let p = json!({"shape": "_corner.serif", "height": "baseline", "glyphs": ["n", "I", "S"]});
        let r = work::with(token, Some(report), || s.execute(id, &p));
        assert!(matches!(r, Err(EngineError::Cancelled)), "{id}: {r:?}");
        assert_eq!(*seen.borrow(), [(1, 3, "n".to_string()), (2, 3, "I".to_string())], "{id}");
        assert_eq!(snapshot(&s), before, "{id}");
    }
}
