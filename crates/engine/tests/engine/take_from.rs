//! `document.takeFrom`: letters and pairs of another font, or of the document as it was, taken into it as one undo
//! step, with everything that follows a change made by a command.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::path::{Path as FilePath, PathBuf};
use std::sync::Arc;

use glyphcraft_engine::model::corner::CornerHint;
use glyphcraft_engine::model::plist::{Dict, Str, Value as Plist};
use glyphcraft_engine::model::smart::component_shapes;
use glyphcraft_engine::model::{
    Alignment, Anchor, Axis, AxisRule, Component, ComponentInfo, ComponentInfoBox, Font, Glyph, GlyphInfo, GlyphInfoBox, GlyphTable, Hoi, HoiAxis,
    HoiCurve, KernGroups, Kerning, Layer, LayerAttrs, LayerInfo, LayerInfoBox, Master, PaletteEntry, Param, PartProperty, Path, Shape, SmartPole,
    SmartValue,
};
use glyphcraft_engine::other_font::{Matched, What};
use glyphcraft_engine::{Session, doc_ref};
use glyphcraft_hinting::{Edge, NodeRef, PsHint, ps_hints, set_ps_hints};
use glyphcraft_testkit::temp_dir;
use serde_json::{Value, json};

const MASTERS: [&str; 2] = ["light", "bold"];

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn glyph(name: &str, code: Option<u32>, layer: impl Fn(&str, f64) -> Layer) -> Arc<Glyph> {
    let mut glyph = Glyph::new(name);
    glyph.unicodes.extend(code);
    glyph.layers = MASTERS.iter().zip([0.0, 40.0]).map(|(id, more)| layer(id, more)).collect();
    Arc::new(glyph)
}

/// n, o and z; `odieresis` built from o and a mark that stands on its anchor; `ohand` with an o placed by hand; the
/// group `o` kerned with n.
fn font() -> Font {
    let drawn =
        |id: &str, width: f64, from: f64, to: f64| Layer { shapes: vec![Shape::Path(Path::rect(from, 0.0, to, 500.0))], ..Layer::new(id, width) };
    let mut f = Font::new("Take");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let master = |id: &str, at: f64| Master { id: id.into(), name: id.to_uppercase(), location: PerAxis::as_read(vec![at]), ..Master::default() };
    f.masters = Arc::new(vec![master("light", 300.0), master("bold", 700.0)]);
    let mut o = glyph("o", Some(0x6F), |id, more| Layer {
        anchors: vec![Anchor::new("top", 240.0 + more / 2.0, 500.0)],
        ..drawn(id, 480.0 + more, 40.0, 440.0 + more)
    });
    Arc::make_mut(&mut o).kern_groups = KernGroups { left: Some("o".into()), right: Some("o".into()), ..KernGroups::default() };
    let mark = |id: &str, _: f64| Layer {
        shapes: vec![Shape::Path(Path::rect(-100.0, 520.0, 100.0, 600.0))],
        anchors: vec![Anchor::new("_top", 0.0, 500.0)],
        ..Layer::new(id, 0.0)
    };
    let built = |id: &str, more: f64| {
        let parts = [Component::new("o", 0.0, 0.0), Component::new("dieresiscomb", 240.0 + more / 2.0, 0.0)];
        Layer { shapes: parts.into_iter().map(Shape::Component).collect(), ..Layer::new(id, 480.0 + more) }
    };
    let by_hand = |id: &str, more: f64| {
        let mut part = Component::new("o", 40.0, 0.0);
        part.info.alignment = Alignment::Disabled;
        Layer { shapes: vec![Shape::Component(part)], ..Layer::new(id, 560.0 + more) }
    };
    f.glyphs = GlyphTable::from_glyphs(vec![
        glyph("n", Some(0x6E), |id, more| drawn(id, 500.0 + more, 50.0, 450.0 + more)),
        o,
        glyph("z", Some(0x7A), |id, more| drawn(id, 400.0 + more, 30.0, 370.0 + more)),
        glyph("dieresiscomb", Some(0x308), mark),
        glyph("odieresis", Some(0xF6), built),
        glyph("ohand", None, by_hand),
    ]);
    for id in MASTERS {
        Arc::make_mut(&mut f.kerning).ltr.set(id, "@MMK_L_o", "n", -20.0);
    }
    f
}

fn open(font: Font) -> Session {
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

/// The document `mine` in front of the open font `there`, and the reference of that one.
fn beside(there: Font, mine: Font) -> (Session, String) {
    let mut s = open(there);
    let there = doc_ref::of(s.doc().unwrap().id);
    s.add_document(mine, None).unwrap();
    (s, there)
}

/// `font` written to a file called `name` in a folder of the test's own.
fn file(test: &str, name: &str, font: Font) -> PathBuf {
    let path = temp_dir(&format!("take-from-{test}")).join(name);
    run(&mut open(font), "file.saveAs", json!({ "path": path }));
    path
}

/// The document of [`font`], saved at `path`.
fn document(path: &FilePath) -> Session {
    let mut s = open(font());
    run(&mut s, "file.saveAs", json!({ "path": path }));
    s
}

type State = (Vec<(String, Vec<u32>, KernGroups, Vec<Layer>)>, Kerning);

fn state(s: &Session) -> State {
    let font = s.font().unwrap();
    let glyphs = font.glyphs.iter().map(|g| (g.name.clone(), g.unicodes.clone(), g.kern_groups.clone(), g.layers.clone())).collect();
    (glyphs, Kerning::clone(&font.kerning))
}

fn layer(s: &Session, glyph: &str, master: &str) -> Layer {
    s.font().unwrap().glyph(glyph).unwrap().layer(master).unwrap().clone()
}

/// Where the part `at` of a letter stands.
fn place(s: &Session, glyph: &str, at: usize) -> (f64, f64) {
    let Shape::Component(part) = &layer(s, glyph, "light").shapes[at] else { panic!("no part") };
    let [.., x, y] = part.affine().as_coeffs();
    (x, y)
}

fn width(glyph: &str, master: &str, value: f64) -> (&'static str, Value) {
    ("spacing.setWidth", json!({"glyphs": [glyph], "layer": master, "value": value}))
}

fn wider_o() -> Vec<(&'static str, Value)> {
    vec![width("o", "light", 680.0), width("o", "bold", 720.0)]
}

/// A change made by commands, what is taken back of it, the parts that come along, and the same done by hand.
struct Row {
    name: &'static str,
    change: Vec<(&'static str, Value)>,
    take: Value,
    along: &'static [&'static str],
    by_hand: Vec<(&'static str, Value)>,
}

fn rows() -> Vec<Row> {
    let row = |name, change, take, by_hand| Row { name, change, take, along: &[], by_hand };
    let o_back = || vec![width("o", "light", 480.0), width("o", "bold", 520.0)];
    let place = |x: f64| ("component.setTransform", json!({"glyph": "ohand", "layer": "light", "component": 0, "x": x}));
    let pair = |value: f64| ("kerning.setPair", json!({"left": "@o", "right": "n", "value": value, "master": "light"}));
    let group = |name: Value| ("kerning.setRightGroup", json!({"glyphs": ["o"], "group": name}));
    let new = json!({"left": "n", "right": "z", "value": 15, "master": "bold"});
    let taken_pair = || json!({"pairs": [{"left": "@o", "right": "n"}]});
    vec![
        row("a letter alone", vec![width("n", "light", 700.0)], json!({"glyphs": ["n"]}), vec![width("n", "light", 500.0)]),
        row("a letter others are built from", wider_o(), json!({"glyphs": ["o"]}), o_back()),
        Row { along: &["o"], ..row("a letter made of parts", wider_o(), json!({"glyphs": ["odieresis"]}), o_back()) },
        row("without its parts", wider_o(), json!({"glyphs": ["odieresis"], "parts": false}), vec![]),
        row("one master", wider_o(), json!({"glyphs": ["o"], "master": "light"}), vec![width("o", "light", 480.0)]),
        row("a part placed by hand", vec![place(90.0)], json!({"glyphs": ["ohand"]}), vec![place(40.0)]),
        row("a letter that is gone", vec![("glyph.removeGlyph", json!({"glyphs": ["z"]}))], json!({"glyphs": ["z"]}), vec![("edit.undo", json!({}))]),
        row("a pair with a group", vec![pair(-90.0)], taken_pair(), vec![pair(-20.0)]),
        row(
            "a pair that was not there",
            vec![("kerning.setPair", new)],
            json!({"pairs": [{"left": "n", "right": "z"}]}),
            vec![("kerning.removePair", json!({"left": "n", "right": "z", "master": "bold"}))],
        ),
        row("the group of a pair", vec![group(Value::Null)], taken_pair(), vec![group(json!("o"))]),
    ]
}

#[test]
fn what_is_taken_is_what_the_same_change_by_hand_gives() {
    let dir = temp_dir("take-from-rows");
    for (i, row) in rows().into_iter().enumerate() {
        // From the document as it was saved, and from its file as if it were another font.
        for from_file in [false, true] {
            let path = dir.join(format!("{i}-{from_file}.glyphcraft"));
            let (mut s, mut hand) = (document(&path), document(&dir.join(format!("{i}-{from_file}-hand.glyphcraft"))));
            let saved = state(&s);
            for (id, p) in &row.change {
                run(&mut s, id, p.clone());
                run(&mut hand, id, p.clone());
            }
            assert!(state(&s) != saved, "{}: nothing changed", row.name);
            let (before, steps) = (Arc::clone(&s.doc().unwrap().font), s.doc().unwrap().history.undo.len());
            let mut take = row.take.clone();
            if from_file {
                take["path"] = json!(path);
            }
            let reply = run(&mut s, "document.takeFrom", take);
            assert_eq!(reply["parts"], json!(row.along), "{}: {reply}", row.name);
            for (id, p) in &row.by_hand {
                run(&mut hand, id, p.clone());
            }
            assert!(state(&s) == state(&hand), "{} (from a file: {from_file})", row.name);
            assert_eq!(s.journal().last().unwrap().0, "document.takeFrom");
            let made = s.doc().unwrap().history.undo.len() - steps;
            assert!(made == 1 || row.by_hand.is_empty(), "{}: {made} steps", row.name);
            if made > 0 {
                run(&mut s, "edit.undo", json!({}));
            }
            assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{}: undo", row.name);
        }
    }
}

/// A file can hold a letter whose mark stands elsewhere than alignment would put it.
#[test]
fn parts_stay_where_the_other_font_has_them() {
    let mut there = font();
    for layer in &mut there.glyph_mut("odieresis").unwrap().layers {
        layer.shapes[1] = Shape::Component(Component::new("dieresiscomb", 300.0, 30.0));
    }
    let path = file("place", "There.glyphcraft", there);
    let mut s = open(font());
    assert_eq!(place(&s, "odieresis", 1), (240.0, 0.0));
    run(&mut s, "document.takeFrom", json!({"path": path, "glyphs": ["odieresis"]}));
    assert_eq!(place(&s, "odieresis", 1), (300.0, 30.0));
}

/// The letters both the document and `there` have that differ by themselves.
fn differences(s: &Session, there: &Font) -> Vec<String> {
    let (matched, data) = (Matched::of(s.font().unwrap(), there), s.glyph_data().unwrap());
    let mut black = 0;
    let mut differs = |a: &Arc<Glyph>, b: &Arc<Glyph>| matched.what(&data, a, b, &mut black).0 != What::default();
    matched.both.iter().filter(|(a, b)| differs(a, b)).map(|(a, _)| a.name.clone()).collect()
}

/// The other font's o is wider, and its odieresis was not made to follow: once o is taken nothing differs any more, though
/// here odieresis would follow o.
#[test]
fn a_letter_built_from_a_taken_one_stays_as_the_other_font_has_it() {
    let mut there = font();
    for layer in &mut there.glyph_mut("o").unwrap().layers {
        layer.width += 200.0;
    }
    let path = file("stale", "There.glyphcraft", there.clone());
    let mut s = open(font());
    assert_eq!(differences(&s, &there), ["o"]);
    run(&mut s, "document.takeFrom", json!({"path": path, "glyphs": ["o"]}));
    assert_eq!((layer(&s, "o", "light").width, layer(&s, "odieresis", "light").width), (680.0, 480.0));
    assert_eq!(differences(&s, &there), Vec::<String>::new());
}

/// A file states whole units where alignment works out parts of one. Taking that letter would change nothing, so it is no
/// difference; a whole unit is one, and so is part of a unit where a component is placed by hand.
#[test]
fn a_mark_that_alignment_puts_back_is_no_difference() {
    let with = |y: f64, alignment: Alignment| {
        let mut font = font();
        for layer in &mut font.glyph_mut("odieresis").unwrap().layers {
            let Some(Shape::Component(mark)) = layer.shapes.get_mut(1) else { panic!("no mark") };
            let [.., x, _] = mark.affine().as_coeffs();
            *mark = Component::new("dieresiscomb", x, y);
            mark.info.alignment = alignment;
        }
        font
    };
    let s = open(font());
    assert_eq!(differences(&s, &with(0.225, Alignment::Default)), Vec::<String>::new());
    assert_eq!(differences(&s, &with(1.0, Alignment::Default)), ["odieresis"]);
    assert_eq!(differences(&s, &with(0.225, Alignment::Disabled)), ["odieresis"]);
}

/// A layer beside the drawings comes back from an earlier state of the document alone, and at every master alone; what
/// it is built from comes with it.
#[test]
fn a_layer_that_comes_back_brings_what_it_is_built_from() {
    let mut f = font();
    let part = Shape::Component(Component::new("n.part", 0.0, 0.0));
    f.glyphs.push(Glyph::clone(&glyph("n.part", None, |id, more| Layer {
        shapes: vec![Shape::Path(Path::rect(0.0, 0.0, 50.0, 300.0))],
        ..Layer::new(id, 100.0 + more)
    })));
    let beside = Layer { master: "light".into(), shapes: vec![part], ..Layer::new("beside", 500.0) };
    f.glyph_mut("n").unwrap().layers.push(beside);
    let path = temp_dir("take-from-layers").join("Mine.glyphcraft");
    let mut s = open(f);
    run(&mut s, "file.saveAs", json!({ "path": path }));
    s.edit("both gone", |font| {
        font.glyphs.remove("n.part");
        font.glyph_mut("n")?.layers.retain(Layer::is_master_layer);
        Ok(())
    })
    .unwrap();
    let back = |s: &Session| s.font().unwrap().glyph("n").unwrap().layers.iter().any(|l| l.id == "beside");
    for take in [json!({"glyphs": ["n"], "path": path}), json!({"glyphs": ["n"], "master": "light"})] {
        let reply = run(&mut s, "document.takeFrom", take.clone());
        assert_eq!((&reply["parts"], back(&s)), (&json!([]), false), "{take}: {reply}");
    }
    let reply = run(&mut s, "document.takeFrom", json!({"glyphs": ["n"]}));
    assert_eq!((&reply["parts"], &reply["added"], back(&s)), (&json!(["n.part"]), &json!(["n.part"]), true), "{reply}");
    assert!(s.font().unwrap().glyph("n.part").is_some());
}

#[test]
fn hints_of_a_taken_letter_stay_on_their_own_nodes() {
    let node = |n: usize| Edge::Node(NodeRef::new(0, n));
    let mut hinted = font();
    set_ps_hints(hinted.glyph_mut("n").unwrap().layer_mut("light").unwrap(), &[PsHint::stem(true, node(0), node(3))]).unwrap();
    let mut other = open(hinted.clone());
    run(&mut other, "path.insertNode", json!({"glyph": "n", "layer": "light", "segment": [0, 1]}));
    let path = temp_dir("take-from-hints").join("There.glyphcraft");
    run(&mut other, "file.saveAs", json!({ "path": path }));
    let mut s = open(hinted);
    let edges = |s: &Session| ps_hints(&layer(s, "n", "light")).unwrap()[0].1.edges(&layer(s, "n", "light")).unwrap();
    let was = edges(&s);
    run(&mut s, "document.takeFrom", json!({"path": path, "glyphs": ["n"]}));
    assert_eq!(layer(&s, "n", "light").shapes, layer(&other, "n", "light").shapes);
    assert_eq!(edges(&s), was);
}

#[test]
fn a_locked_letter_stays_and_is_listed_and_the_others_are_taken() {
    let mut s = document(&temp_dir("take-from-locked").join("Mine.glyphcraft"));
    for (id, p) in [width("n", "light", 700.0), width("z", "light", 700.0), ("glyph.toggleLocked", json!({"glyphs": ["n"], "locked": true}))] {
        run(&mut s, id, p);
    }
    let reply = run(&mut s, "document.takeFrom", json!({"glyphs": ["n", "z"]}));
    assert_eq!((&reply["glyphs"], &reply["skipped"][0]["glyph"]), (&json!(["z"]), &json!("n")), "{reply}");
    assert_eq!((layer(&s, "n", "light").width, layer(&s, "z", "light").width), (700.0, 400.0));
}

/// The first letter of a pair set from top to bottom faces it with its lower side.
#[test]
fn pairs_bring_their_letters_and_groups_in_the_spelling_of_the_font() {
    let mut there = font();
    let mut w = Glyph::clone(there.glyph("z").unwrap());
    (w.name, w.unicodes) = ("w".into(), vec![0x77]);
    there.glyphs.push(w);
    there.glyph_mut("n").unwrap().kern_groups = KernGroups { right: Some("n".into()), bottom: Some("b".into()), ..KernGroups::default() };
    let kerning = Arc::make_mut(&mut there.kerning);
    kerning.vertical.set("light", "@MMK_T_b", "o", -30.0);
    kerning.ltr.set("light", "@MMK_L_n", "w", -40.0);
    let path = file("pairs", "There.glyphcraft", there);

    let mut mine = font();
    mine.kerning = Arc::default();
    Arc::make_mut(&mut mine.kerning).ltr.set("light", "public.kern1.o", "n", -20.0);
    let mut s = open(mine);
    let pairs = json!([{"left": "@b", "right": "o", "direction": "vertical"}, {"left": "@n", "right": "w"}]);
    let refused = s.execute("document.takeFrom", &json!({"path": path, "pairs": pairs})).unwrap_err().to_string();
    assert!(refused.contains("`w`"), "{refused}");
    let reply = run(&mut s, "document.takeFrom", json!({"path": path, "pairs": pairs, "glyphs": ["w"]}));
    assert_eq!((&reply["added"], &reply["pairs"]), (&json!(["w"]), &json!(2)), "{reply}");
    let font = s.font().unwrap();
    assert_eq!(font.kerning.vertical.get("light", "@MMK_T_b", "o"), Some(-30.0));
    assert_eq!(font.kerning.ltr.get("light", "public.kern1.n", "w"), Some(-40.0));
    let groups = &font.glyph("n").unwrap().kern_groups;
    assert_eq!((groups.bottom.as_deref(), groups.top.as_deref(), groups.right.as_deref()), (Some("b"), None, Some("n")));
}

#[test]
fn a_version_and_a_file_with_other_units_are_taken_from() {
    let dir = temp_dir("take-from-units");
    let mut s = open(font());
    s.set_versions_dir(Some(dir.join("Versions")));
    run(&mut s, "settings.set", json!({"id": "user.useVersions", "value": true}));
    run(&mut s, "file.saveAs", json!({ "path": dir.join("Mine.glyphcraft") }));
    let (id, p) = width("n", "light", 700.0);
    run(&mut s, id, p);
    run(&mut s, "file.save", json!({}));
    let version = run(&mut s, "file.listVersions", json!({}))["versions"][0]["version"].clone();
    run(&mut s, "document.takeFrom", json!({"version": version, "glyphs": ["n"]}));
    assert_eq!(layer(&s, "n", "light").width, 500.0);

    let mut large = open(font());
    run(&mut large, "font.info.scaleToUnitsPerEm", json!({"unitsPerEm": 2000}));
    let path = dir.join("Large.glyphcraft");
    run(&mut large, "file.saveAs", json!({ "path": path }));
    assert_eq!(layer(&large, "z", "light").width, 800.0);
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["z"]}));
    run(&mut s, "document.takeFrom", json!({"path": path, "glyphs": ["z"]}));
    assert_eq!(layer(&s, "z", "light").width, 400.0);
}

#[test]
fn an_open_font_gives_the_glyphs_the_document_lacks_and_leaves_those_it_has() {
    let mut large = open(font());
    run(&mut large, "font.info.scaleToUnitsPerEm", json!({"unitsPerEm": 2000}));
    let (mut s, there) = beside(Font::clone(large.font().unwrap()), font());
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["odieresis"]}));
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["dieresiscomb"]}));
    let (id, p) = width("o", "light", 700.0);
    run(&mut s, id, p);
    let before = Arc::clone(&s.doc().unwrap().font);
    let had = layer(&s, "o", "light");

    // What odieresis is made of differs here, and `parts` is not given.
    let reply = run(&mut s, "document.takeFrom", json!({"sourceDocument": there, "glyphs": ["o", "odieresis"], "onExisting": "keep"}));
    assert_eq!(reply["existing"], json!(["o"]));
    assert_eq!(reply["added"], json!(["dieresiscomb", "odieresis"]));
    assert_eq!(layer(&s, "o", "light"), had, "the font keeps its own o");
    assert_eq!(layer(&s, "dieresiscomb", "bold").anchors[0].y, 500.0, "in the units of the document");
    assert_eq!(s.font().unwrap().glyph("odieresis").unwrap().unicodes, [0xF6]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap().glyphs.len(), before.glyphs.len(), "one step");
}

/// A font with these masters, by id, name and weight, and these glyphs.
fn other(masters: &[(&str, &str, f64)], glyphs: Vec<Glyph>) -> Font {
    let mut f = Font::new("Other");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let master =
        |&(id, name, at): &(&str, &str, f64)| Master { id: id.into(), name: name.into(), location: PerAxis::as_read(vec![at]), ..Master::default() };
    f.masters = Arc::new(masters.iter().map(master).collect());
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    f
}

/// The layer `id` under `master`, with a box `wide` units wide.
fn layer_of(id: &str, master: &str, wide: f64, attrs: LayerAttrs) -> Layer {
    let info = LayerInfoBox::new(LayerInfo { attrs, ..LayerInfo::default() });
    Layer { id: id.into(), info, shapes: vec![Shape::Path(Path::rect(0.0, 0.0, wide, 100.0))], ..Layer::new(master, 600.0) }
}

fn glyph_of(name: &str, layers: Vec<Layer>) -> Glyph {
    Glyph { layers, ..Glyph::new(name) }
}

/// The other font has one master, whose id and the id of a pole say something else here.
#[test]
fn a_smart_glyph_of_another_font_comes_with_its_poles_to_every_master() {
    let pole = |top: bool| LayerAttrs { smart_poles: vec![SmartPole { property: "Width".into(), top }], ..LayerAttrs::default() };
    let mut part = glyph_of("_part.bar", vec![layer_of("one", "one", 100.0, pole(false)), layer_of("light", "one", 300.0, pole(true))]);
    let width =
        PartProperty { name: "Width".into(), bottom_value: 0.0, top_value: 100.0, bottom_name: None, top_name: None, extra: Default::default() };
    part.info = GlyphInfoBox::new(GlyphInfo { parts: vec![width], ..GlyphInfo::default() });
    let mut bar = Component::new("_part.bar", 0.0, 0.0);
    let value = SmartValue { property: "Width".into(), value: 50.0 };
    bar.info = ComponentInfoBox::new(ComponentInfo { smart_values: vec![value], ..ComponentInfo::default() });
    let host = Layer { shapes: vec![Shape::Component(bar)], ..Layer::new("one", 600.0) };
    let there = other(&[("one", "Light", 300.0)], vec![part, glyph_of("host", vec![host])]);
    let (mut s, there) = beside(there, font());

    let reply = run(&mut s, "document.takeFrom", json!({"sourceDocument": there, "glyphs": ["host"], "parts": "missing"}));
    assert_eq!(reply["added"], json!(["_part.bar", "host"]));
    let font = s.font().unwrap();
    for master in MASTERS {
        let Shape::Component(bar) = &font.glyph("host").unwrap().layer(master).unwrap().shapes[0] else { panic!("no component") };
        let shapes = component_shapes(font, bar, master, &mut 10).unwrap().unwrap();
        let Shape::Path(path) = &shapes[0] else { panic!("no path") };
        assert_eq!(path.nodes.iter().map(|n| n.x).fold(0.0, f64::max), 200.0, "between its poles at {master}");
    }
}

#[test]
fn a_glyph_of_another_font_comes_with_the_layers_that_mean_the_same_here() {
    let glyphs = || {
        let place = LayerAttrs { coordinates: PerAxis::as_read(vec![Some(500.0)]), ..LayerAttrs::default() };
        let range = LayerAttrs { axis_rules: PerAxis::as_read(vec![AxisRule { min: Some(600.0), max: None }]), ..LayerAttrs::default() };
        let color = LayerAttrs { color_palette: Some(PaletteEntry::Index(1)), ..LayerAttrs::default() };
        let plain = LayerAttrs::default;
        let q = vec![
            layer_of("a", "a", 100.0, plain()),
            layer_of("b", "b", 200.0, plain()),
            layer_of("mid", "a", 150.0, place),
            layer_of("wide", "b", 210.0, range),
            layer_of("color", "a", 110.0, color),
            layer_of("kept", "a", 120.0, plain()),
        ];
        // Nothing is drawn at the master the font starts from.
        vec![glyph_of("q", q), glyph_of("r", vec![layer_of("b", "b", 200.0, plain())])]
    };
    let take = |bold: f64| {
        let (mut s, there) = beside(other(&[("a", "Light", 300.0), ("b", "Bold", bold)], glyphs()), font());
        let reply = run(&mut s, "document.takeFrom", json!({"sourceDocument": there, "glyphs": ["q", "r"], "parts": "missing"}));
        (s, reply)
    };
    let beside_of = |s: &Session| -> Vec<String> {
        let q = s.font().unwrap().glyph("q").unwrap();
        let mut ids: Vec<String> = q.layers.iter().filter(|l| !l.is_master_layer()).map(|l| l.id.clone()).collect();
        ids.sort();
        ids
    };
    let (s, reply) = take(700.0);
    assert_eq!(beside_of(&s), ["color", "mid", "wide"], "a kept version has no part in the font");
    assert!(reply.get("warnings").is_none(), "{reply}");
    let font = s.font().unwrap();
    let mid = font.glyph("q").unwrap().layers.iter().find(|l| l.id == "mid").unwrap();
    assert_eq!((mid.master.as_str(), mid.info.attrs.coordinates.at_place(&font.axes, 0)), ("light", Some(500.0)));
    assert_eq!(MASTERS.map(|master| layer(&s, "r", master).shapes.len()), [1, 1], "a drawing at every master");

    // The bold masters stand elsewhere, so 500 is another weight there.
    let (s, reply) = take(900.0);
    assert_eq!(beside_of(&s), ["color"]);
    assert!(reply["warnings"][0].as_str().unwrap().contains("`q`"), "{reply}");
}

/// Light goes with light, bold gets the drawing of Thin, and nothing here is drawn from Black.
#[test]
fn a_component_of_another_font_is_drawn_from_the_layer_that_came() {
    let masters = [("thin", "Thin", 100.0), ("a", "Light", 300.0), ("black", "Black", 900.0)];
    let drawings = || masters.map(|(id, ..)| layer_of(id, id, 100.0, LayerAttrs::default()));
    let mut q = glyph_of("q", drawings().into());
    q.layers.extend([("kept", "a"), ("far", "black")].map(|(id, master)| layer_of(id, master, 50.0, LayerAttrs::default())));
    let host = |pinned: &str| {
        let mut layers = drawings();
        for layer in &mut layers {
            let mut part = Component::new("q", 0.0, 0.0);
            part.info.master_id = Some(pinned.into());
            layer.shapes = vec![Shape::Component(part)];
        }
        glyph_of(&format!("from.{pinned}"), layers.into())
    };
    let hosts = ["kept", "thin", "far", "black"];
    let there = other(&masters, std::iter::once(q).chain(hosts.map(host)).collect());
    let (mut s, there) = beside(there, font());

    let glyphs = hosts.map(|pinned| format!("from.{pinned}"));
    let reply = run(&mut s, "document.takeFrom", json!({"sourceDocument": there, "glyphs": glyphs}));
    let pins = |glyph: &str| {
        MASTERS.map(|master| {
            let Some(Shape::Component(part)) = layer(&s, glyph, master).shapes.pop() else { panic!("no component") };
            part.info.master_id.clone()
        })
    };
    assert_eq!(pins("from.kept"), [Some("kept".to_string()), Some("kept".to_string())]);
    assert_eq!(pins("from.thin"), [Some("bold".to_string()), Some("bold".to_string())]);
    assert_eq!((pins("from.far"), pins("from.black")), ([None, None], [None, None]));
    let warnings = reply["warnings"].as_array().unwrap();
    assert!(warnings.len() == 1 && warnings[0].as_str().unwrap().contains("components of `from.far`, `from.black` are"), "{reply}");
}

#[test]
fn a_location_or_a_curve_on_an_axis_that_means_something_else_here_is_left_out() {
    let glyphs = || {
        let drawings = || ["a", "b"].map(|id| layer_of(id, id, 100.0, LayerAttrs::default()));
        let mut host = drawings();
        let mut bent = drawings();
        for (layer, curved) in host.iter_mut().zip(&mut bent) {
            let mut part = Component::new("q", 0.0, 0.0);
            part.set_location(&[("wght".to_string(), 900.0)].into());
            layer.shapes = vec![Shape::Component(part)];
            let Shape::Path(path) = &mut curved.shapes[0] else { panic!("no path") };
            path.nodes[0].info.hoi = Hoi(vec![HoiAxis { axis: "wght".into(), curve: HoiCurve::Point { x: 10.0, y: 10.0 } }]);
        }
        vec![glyph_of("q", drawings().into()), glyph_of("host", host.into()), glyph_of("bent", bent.into())]
    };
    // The bold master here stands at 700.
    for (bold, stays) in [(700.0, true), (900.0, false)] {
        let (mut s, there) = beside(other(&[("a", "Light", 300.0), ("b", "Bold", bold)], glyphs()), font());
        let reply = run(&mut s, "document.takeFrom", json!({"sourceDocument": there, "glyphs": ["host", "bent"]}));
        for master in MASTERS {
            let (host, bent) = (layer(&s, "host", master), layer(&s, "bent", master));
            let (Shape::Component(part), Shape::Path(path)) = (&host.shapes[0], &bent.shapes[0]) else { panic!("not as drawn") };
            assert_eq!(part.location().is_some(), stays, "{bold} at {master}");
            assert_eq!(path.nodes[0].info.hoi.get("wght").is_some(), stays, "{bold} at {master}");
        }
        let named = reply["warnings"][0].as_str().is_some_and(|text| text.contains("curves of `host`, `bent` are"));
        assert_eq!(named, !stays, "{reply}");
    }
}

/// Both masters here get the layers of the one there.
#[test]
fn a_glyph_that_would_get_too_many_layers_is_refused() {
    let color = || LayerAttrs { color_palette: Some(PaletteEntry::Index(1)), ..LayerAttrs::default() };
    let mut layers = vec![layer_of("one", "one", 100.0, LayerAttrs::default())];
    layers.extend((0..2048).map(|n| layer_of(&format!("color{n}"), "one", 100.0, color())));
    let (mut s, there) = beside(other(&[("one", "Light", 300.0)], vec![glyph_of("q", layers)]), font());
    let before = Arc::clone(&s.doc().unwrap().font);
    let error = s.execute("document.takeFrom", &json!({"sourceDocument": there, "glyphs": ["q"]})).unwrap_err().to_string();
    assert!(error.contains("`q` would have more than 4096 layers"), "{error}");
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));
}

/// The corner on z is named in no component.
#[test]
fn a_corner_comes_along_with_the_glyph_it_stands_on() {
    let with_corner = |wide: f64| {
        let mut f = font();
        f.glyphs.push(glyph_of("_corner.foot", MASTERS.iter().map(|id| layer_of(id, id, wide, LayerAttrs::default())).collect()));
        for layer in &mut f.glyph_mut("z").unwrap().layers {
            layer.info.hints.push(CornerHint::new("_corner.foot", 0, 0).to_hint());
        }
        f
    };
    // One the font lacks, as From Font takes it.
    let (mut s, there) = beside(with_corner(50.0), font());
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["z"]}));
    let reply = run(&mut s, "document.takeFrom", json!({"sourceDocument": there, "glyphs": ["z"], "parts": "missing"}));
    assert_eq!(reply["added"], json!(["_corner.foot", "z"]));
    // One that differs, as Compare takes it.
    let (mut s, there) = beside(with_corner(50.0), with_corner(80.0));
    let reply = run(&mut s, "document.takeFrom", json!({"sourceDocument": there, "glyphs": ["z"]}));
    assert_eq!(reply["parts"], json!(["_corner.foot"]));
    assert_eq!(layer(&s, "_corner.foot", "bold").shapes, vec![Shape::Path(Path::rect(0.0, 0.0, 50.0, 100.0))]);
}

/// One font has optical sizes and calls its weights 20 and 80 inside; people see 400 and 700 in both.
#[test]
fn an_added_glyph_gets_the_drawing_of_the_weight_people_see() {
    let bar = |masters: &[(&str, &str, f64)]| glyph_of("q", masters.iter().map(|(id, _, at)| layer_of(id, id, *at, LayerAttrs::default())).collect());
    let plain = [("b", "Bold", 700.0), ("r", "Regular", 400.0)];
    let sized = [("s", "6pt Regular", 6.0, 20.0), ("l", "72pt Regular", 72.0, 20.0), ("k", "72pt Bold", 72.0, 80.0)];
    let with_sizes = |glyphs: Vec<Glyph>| {
        let mut f = other(&[], glyphs);
        let axis = |name: &str, tag: &str| Axis { name: name.into(), tag: tag.into(), ..Axis::default() };
        f.axes = vec![axis("Optical Size", "opsz"), axis("Weight", "wght")].into();
        let master = |&(id, name, size, at): &(&str, &str, f64, f64)| Master {
            id: id.into(),
            name: name.into(),
            location: f.axes.at([size, at]),
            ..Master::default()
        };
        f.masters = Arc::new(sized.iter().map(master).collect());
        let (mut points, mut maps) = (Dict::new(), Dict::new());
        for (seen, inner) in [("400", "20"), ("700", "80")] {
            points.insert(seen, Plist::String(Str::new(inner)));
        }
        maps.insert("wght", Plist::Dict(points));
        Arc::make_mut(&mut f.info).params.0.push(Param::new("Axis Mappings", Plist::Dict(maps)));
        f
    };
    let wide = |s: &Session, id: &str| {
        let Shape::Path(path) = &s.font().unwrap().glyph("q").unwrap().layer(id).unwrap().shapes[0] else { panic!("no path") };
        path.nodes.iter().map(|n| n.x).fold(0.0, f64::max)
    };

    let (mut s, there) = beside(other(&plain, vec![bar(&plain)]), with_sizes(Vec::new()));
    run(&mut s, "document.takeFrom", json!({"sourceDocument": there, "glyphs": ["q"]}));
    assert_eq!(["s", "l", "k"].map(|id| wide(&s, id)), [400.0, 400.0, 700.0]);

    let own = [("s", "", 1.0), ("l", "", 2.0), ("k", "", 3.0)];
    let (sizes, narrow) = (with_sizes(vec![bar(&own)]), other(&plain, Vec::new()));
    let matched = Matched::of(&narrow, &sizes);
    assert_eq!((matched.goes_with("b"), matched.goes_with("r")), (Some("k"), None), "two there are Regular");
    let (mut s, there) = beside(sizes, narrow);
    run(&mut s, "document.takeFrom", json!({"sourceDocument": there, "glyphs": ["q"]}));
    assert_eq!(wide(&s, "b"), 3.0);
}

#[test]
fn what_cannot_be_taken_is_refused_and_changes_nothing() {
    let path = temp_dir("take-from-refused").join("Mine.glyphcraft");
    let mut s = document(&path);
    let (id, p) = width("n", "light", 700.0);
    run(&mut s, id, p);
    let before = Arc::clone(&s.doc().unwrap().font);
    let own = doc_ref::of(s.doc().unwrap().id);
    for (params, why) in [
        (json!({}), "name the glyphs or the pairs"),
        (json!({"path": path, "version": "x", "glyphs": ["n"]}), "give one of"),
        (json!({"sourceDocument": own, "glyphs": ["n"]}), "name another open one"),
        (json!({"sourceDocument": 0, "glyphs": ["n"]}), "`sourceDocument`"),
        (json!({"glyphs": ["n"], "onExisting": "ask"}), "`onExisting`"),
        (json!({"glyphs": ["n"], "parts": "some"}), "`parts`"),
        (json!({"version": "x", "glyphs": ["n"]}), "no versions"),
        (json!({"path": path.with_file_name("None.ufo"), "glyphs": ["n"]}), "None.ufo"),
        (json!({"glyphs": ["n", "nope"]}), "no glyph `nope`"),
        (json!({"glyphs": ["n"], "master": "nope"}), "no master `nope`"),
        (json!({"glyphs": ["n"], "pairs": [{"left": "z", "right": "z"}]}), "neither font has"),
        (json!({"glyphs": ["n"], "pairs": [{"left": "z"}]}), "`right` is required"),
        (json!({"glyphs": ["n"], "pairs": ["z"]}), "object"),
    ] {
        let error = s.execute("document.takeFrom", &params).unwrap_err().to_string();
        assert!(error.contains(why), "{params}: {error}");
        assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{params}");
    }
}
