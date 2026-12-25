//! Compare commands across open documents: compareFonts.diff, compareFonts.useLeft,
//! compareFonts.useRight and compareFamily.report, on fonts built in code.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::guide_data::{self, Link};
use glyphcraft_engine::model::{Anchor, Component, Family, Font, Guide, Master, Path, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn font_of(s: &Session, i: usize) -> Arc<Font> {
    s.documents()[i].font.clone()
}

/// Two documents: "Left" with a drawn A (a box, a `top` anchor) and the pair A–V −40; "Right"
/// with A wider and empty, an x-height of 520 and the pair T–o −60. The first one is active.
fn two_documents() -> Session {
    let mut left = Font::new("Left");
    {
        let mut a = left.glyph_mut("A").unwrap();
        let l = a.layer_mut("m01").unwrap();
        l.shapes.push(Shape::Path(Path::rect(50.0, 0.0, 550.0, 700.0)));
        l.anchors.push(Anchor::new("top", 300.0, 700.0));
    }
    Arc::make_mut(&mut left.kerning).ltr.set("m01", "A", "V", -40.0);
    let mut right = Font::new("Right");
    right.glyph_mut("A").unwrap().layer_mut("m01").unwrap().width = 640.0;
    right.set_metric_pos("m01", "x-height", 520.0).unwrap();
    Arc::make_mut(&mut right.kerning).ltr.set("m01", "T", "o", -60.0);
    let mut s = Session::new();
    s.add_document(left, None).unwrap();
    s.add_document(right, None).unwrap();
    run(&mut s, "document.activate", json!({"index": 0}));
    s
}

fn sides() -> Value {
    json!({"left": {"document": 0}, "right": {"document": 1}})
}

fn with(mut base: Value, key: &str, v: Value) -> Value {
    base[key] = v;
    base
}

fn row<'a>(rows: &'a [Value], category: &str, key: &str) -> Option<&'a Value> {
    rows.iter().find(|r| r["category"] == category && r["key"] == key)
}

#[test]
fn compare_fonts_diff_lists_only_differing_rows_of_two_documents() {
    let mut s = two_documents();
    let out = run(&mut s, "compareFonts.diff", sides());
    assert_eq!(out["left"]["title"], "Untitled");
    assert_eq!(out["right"]["document"], 1);
    let rows = out["rows"].as_array().unwrap();
    let family = row(rows, "fontInfo", "familyName").expect("family names differ");
    assert_eq!((family["left"].clone(), family["right"].clone()), (json!("Left"), json!("Right")));
    assert!(row(rows, "fontInfo", "unitsPerEm").is_none(), "equal values are not listed");
    let x = row(rows, "masterMetrics", "metric:x-height").expect("x-heights differ");
    assert_eq!(x["right"]["pos"], 520.0);
    let a = row(rows, "glyph", "A").expect("A differs");
    assert_eq!(a["differences"], json!(["width", "shapes", "anchors"]));
    assert_eq!(a["left"]["paths"], 1);
    assert!(row(rows, "glyph", "B").is_none(), "identical glyphs are not listed");
    assert_eq!(row(rows, "kerning", "A V").unwrap()["right"], Value::Null);
    assert_eq!(row(rows, "kerning", "T o").unwrap()["left"], Value::Null);
    // Categories narrow the rows and keep the window's order.
    let only = run(&mut s, "compareFonts.diff", with(sides(), "categories", json!(["kerning", "glyph"])));
    let cats: Vec<&str> = only["rows"].as_array().unwrap().iter().map(|r| r["category"].as_str().unwrap()).collect();
    assert!(cats.windows(2).all(|w| w[0] == w[1] || (w[0] == "glyph" && w[1] == "kerning")), "{cats:?}");
    // One master against itself: nothing differs.
    assert_eq!(run(&mut s, "compareFonts.diff", json!({}))["rows"], json!([]));
}

#[test]
fn compare_fonts_use_left_copies_a_glyph_into_the_other_document_as_one_undo_step() {
    let mut s = two_documents();
    let out = run(&mut s, "compareFonts.useLeft", with(sides(), "row", json!({"category": "glyph", "key": "A"})));
    assert_eq!(out["changed"], true);
    assert_eq!(out["document"], 1);
    let (l, r) = (font_of(&s, 0), font_of(&s, 1));
    let (la, ra) = (l.glyph("A").unwrap().layer("m01").unwrap(), r.glyph("A").unwrap().layer("m01").unwrap());
    assert_eq!((ra.width, &ra.shapes, &ra.anchors), (la.width, &la.shapes, &la.anchors));
    assert_eq!(s.documents()[1].history.undo.len(), 1, "one undo step in the receiving document");
    assert!(s.documents()[0].history.undo.is_empty(), "the giving document is untouched");
    assert_eq!(s.doc().unwrap().title, s.documents()[0].title, "the active document stays active");
    let after = run(&mut s, "compareFonts.diff", with(sides(), "categories", json!(["glyph"])));
    assert_eq!(after["rows"], json!([]));
    // Copying again changes nothing.
    let again = run(&mut s, "compareFonts.useLeft", with(sides(), "row", json!({"category": "glyph", "key": "A"})));
    assert_eq!(again["changed"], false);
}

/// The guides that come with a drawing are linked to its nodes, not to those of the drawing that went.
#[test]
fn compare_fonts_use_left_keeps_the_links_of_the_guides_it_copies() {
    let mut s = two_documents();
    let mut guide = Guide { x: 100.0, angle: 90.0, ..Guide::default() };
    guide_data::set_links(&mut guide, &[Link::local(0, 1)]).unwrap();
    // The same guide in both, on drawings that have no node in common.
    for (document, x) in [(1, 100.0), (0, 110.0)] {
        run(&mut s, "document.activate", json!({"index": document}));
        s.edit("guide", |font| {
            let mut a = font.glyph_mut("A")?;
            let layer = a.layer_mut("m01").unwrap();
            layer.shapes = vec![Shape::Path(Path::rect(x, 0.0, x + 100.0, 700.0))];
            layer.info.guides = vec![guide.clone()];
            Ok(())
        })
        .unwrap();
    }
    run(&mut s, "path.insertNode", json!({"glyph": "A", "segment": [0, 3]}));
    let out = run(&mut s, "compareFonts.useLeft", with(sides(), "row", json!({"category": "glyph", "key": "A"})));
    let right = font_of(&s, 1);
    let layer = right.glyph("A").unwrap().layer("m01").unwrap();
    assert_eq!(layer.shapes, font_of(&s, 0).glyph("A").unwrap().layer("m01").unwrap().shapes);
    assert_eq!(guide_data::links(&layer.info.guides[0]), [Link::local(0, 1)], "{out}");
}

#[test]
fn compare_fonts_use_right_writes_kerning_metrics_and_font_info_to_the_left() {
    let mut s = two_documents();
    for (category, key) in [("kerning", "T o"), ("kerning", "A V"), ("masterMetrics", "metric:x-height"), ("fontInfo", "familyName")] {
        run(&mut s, "compareFonts.useRight", with(sides(), "row", json!({"category": category, "key": key})));
    }
    let l = font_of(&s, 0);
    assert_eq!(l.kerning.ltr.get("m01", "T", "o"), Some(-60.0));
    assert_eq!(l.kerning.ltr.get("m01", "A", "V"), None, "a pair the right lacks is removed on the left");
    assert_eq!(l.metric_pos(l.master("m01").unwrap(), "x-height", 0.0), 520.0);
    assert_eq!(l.family_name, "Right");
    assert_eq!(s.documents()[0].history.undo.len(), 4);
    assert!(s.documents()[1].history.undo.is_empty());
    let rest = run(&mut s, "compareFonts.diff", with(sides(), "categories", json!(["fontInfo", "masterMetrics", "kerning"])));
    assert_eq!(rest["rows"], json!([]));
}

#[test]
fn kerning_rows_keep_sides_with_spaces_apart() {
    let mut s = two_documents();
    let mut left = font_of(&s, 0).as_ref().clone();
    Arc::make_mut(&mut left.kerning).ltr.set("m01", "x y", "z", -10.0);
    Arc::make_mut(&mut left.kerning).ltr.set("m01", "x", "y z", -20.0);
    s.add_document(left, None).unwrap();
    let pair = json!({"left": {"document": 2}, "right": {"document": 1}});
    let out = run(&mut s, "compareFonts.diff", with(pair.clone(), "categories", json!(["kerning"])));
    let rows = out["rows"].as_array().unwrap();
    let spaced: Vec<&Value> = rows.iter().filter(|r| r["label"] == "x y z").collect();
    assert_eq!(spaced.len(), 2, "two pairs, two rows: {rows:?}");
    for r in &spaced {
        run(&mut s, "compareFonts.useLeft", with(pair.clone(), "row", (*r).clone()));
    }
    let right = font_of(&s, 1);
    assert_eq!(right.kerning.ltr.get("m01", "x y", "z"), Some(-10.0));
    assert_eq!(right.kerning.ltr.get("m01", "x", "y z"), Some(-20.0));
    assert_eq!(right.kerning.ltr.get("m01", "x", "y"), None);
}

#[test]
fn compare_fonts_use_left_refuses_a_value_the_giving_side_lacks_and_changes_nothing() {
    let mut s = two_documents();
    let mut right = font_of(&s, 1).as_ref().clone();
    right.add_glyph("Aring", vec![], 600.0).unwrap();
    s.add_document(right, None).unwrap();
    let before: Vec<Arc<Font>> = s.documents().iter().map(|d| d.font.clone()).collect();
    let pair = json!({"left": {"document": 0}, "right": {"document": 2}});
    for row in [
        json!({"category": "glyph", "key": "Aring"}),
        json!({"category": "glyph", "key": ""}),
        json!({"category": "kerning", "key": "A"}),
        json!({"category": "fontInfo", "key": "nonsense"}),
    ] {
        assert!(s.execute("compareFonts.useLeft", &with(pair.clone(), "row", row.clone())).is_err(), "{row}");
    }
    assert!(s.execute("compareFonts.useLeft", &json!({"left": {"document": 9}, "row": {"category": "glyph", "key": "A"}})).is_err());
    for (d, f) in s.documents().iter().zip(&before) {
        assert!(Arc::ptr_eq(&d.font, f), "a refused command changes nothing");
    }
}

#[test]
fn compare_fonts_refuses_a_side_with_an_unknown_key() {
    let mut s = two_documents();
    let e = s.execute("compareFonts.diff", &json!({"left": {"document": 0, "mastr": "Bold"}, "right": {"document": 1}})).unwrap_err().to_string();
    assert!(e.contains("mastr"), "{e}");
}

#[test]
fn compare_fonts_compares_two_masters_of_one_document() {
    let mut f = Font::new("Two");
    Arc::make_mut(&mut f.masters).push(Master { id: "m02".into(), name: "Bold".into(), ..Default::default() });
    f.glyph_mut("A").unwrap().layers.push(glyphcraft_engine::model::Layer::new("m02", 700.0));
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    let pair = json!({"left": {"master": "Regular"}, "right": {"master": "Bold"}});
    let out = run(&mut s, "compareFonts.diff", with(pair.clone(), "categories", json!(["glyph"])));
    let a = row(out["rows"].as_array().unwrap(), "glyph", "A").unwrap();
    assert_eq!(a["differences"], json!(["width"]));
    assert_eq!(row(out["rows"].as_array().unwrap(), "glyph", "B").unwrap()["differences"], json!(["missing"]));
    run(&mut s, "compareFonts.useLeft", with(pair, "row", json!({"category": "glyph", "key": "B"})));
    let f = font_of(&s, 0);
    assert_eq!(f.glyph("B").unwrap().layer("m02").unwrap().width, 600.0, "a missing master layer is added");
}

/// Two documents with the same glyph A; `change` edits the right one's A.
fn alike(change: impl FnOnce(&mut Font)) -> Session {
    let left = Font::new("Same");
    let mut right = Font::new("Same");
    change(&mut right);
    let mut s = Session::new();
    s.add_document(left, None).unwrap();
    s.add_document(right, None).unwrap();
    s
}

#[test]
fn compare_fonts_lists_and_copies_a_differing_code_point() {
    let mut s = alike(|f| f.glyph_mut("A").unwrap().unicodes = vec![0x41, 0x391]);
    let out = run(&mut s, "compareFonts.diff", sides());
    let rows = out["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    let a = row(rows, "glyph", "A").unwrap();
    assert_eq!(a["differences"], json!(["unicodes"]));
    assert_eq!(a["right"]["unicodes"], json!(["0041", "0391"]));
    run(&mut s, "compareFonts.useLeft", with(sides(), "row", json!({"category": "glyph", "key": "A"})));
    assert_eq!(font_of(&s, 1).glyph("A").unwrap().unicodes, font_of(&s, 0).glyph("A").unwrap().unicodes);
    assert_eq!(run(&mut s, "compareFonts.diff", sides())["rows"], json!([]));
}

#[test]
fn compare_fonts_lists_and_copies_glyph_attributes_and_special_layers() {
    let mut s = alike(|f| {
        let mut a = f.glyph_mut("A").unwrap();
        a.export = false;
        a.info.category = Some("Mark".into());
        a.info.metrics_keys.left = Some("=H".into());
        let l = a.layer_mut("m01").unwrap();
        l.info.guides.push(glyphcraft_engine::model::Guide { x: 10.0, ..Default::default() });
        let mut brace = glyphcraft_engine::model::Layer::new("m01", 600.0);
        brace.id = "brace-1".into();
        brace.info.name = Some("Color".into());
        brace.info.attrs.full_color = true;
        a.layers.push(brace);
    });
    let out = run(&mut s, "compareFonts.diff", sides());
    let a = row(out["rows"].as_array().unwrap(), "glyph", "A").unwrap();
    assert_eq!(a["differences"], json!(["category", "export", "metricsKeys", "guides", "specialLayers"]));
    assert_eq!((&a["right"]["export"], &a["right"]["guides"]), (&json!(false), &json!(1)));
    run(&mut s, "compareFonts.useRight", with(sides(), "row", json!({"category": "glyph", "key": "A"})));
    assert_eq!(run(&mut s, "compareFonts.diff", sides())["rows"], json!([]));
    let left = font_of(&s, 0);
    let g = left.glyph("A").unwrap();
    assert!(!g.export && g.layers.iter().any(|l| l.info.attrs.full_color && l.master == "m01" && l.id != "brace-1"));
    // Copying from a plain font removes the special layer again.
    s.add_document(Font::new("Same"), None).unwrap();
    run(
        &mut s,
        "compareFonts.useLeft",
        with(json!({"left": {"document": 2}, "right": {"document": 0}}), "row", json!({"category": "glyph", "key": "A"})),
    );
    let g = font_of(&s, 0).glyph("A").unwrap().clone();
    assert!(g.export && g.layers.iter().all(|l| l.is_master_layer()), "{:?}", g.layers);
    assert_eq!(s.documents()[0].history.undo.len(), 2);
}

#[test]
fn compare_family_report_shows_one_attribute_per_document_with_filters() {
    let mut s = two_documents();
    {
        // Left gets Aacute (A plus an anchor) and a left kerning group on A; Right has neither.
        let mut left = font_of(&s, 0).as_ref().clone();
        left.add_glyph("Aacute", vec![0xC1], 600.0).unwrap();
        let mut g = left.glyph_mut("Aacute").unwrap();
        g.layer_mut("m01").unwrap().shapes.push(Shape::Component(Component::new("A", 0.0, 0.0)));
        drop(g);
        left.glyph_mut("A").unwrap().kern_groups.left = Some("A".into());
        s.edit("setup", |f| {
            *f = left;
            Ok(())
        })
        .unwrap();
    }
    let report = |s: &mut Session, attribute: &str, filter: &str| run(s, "compareFamily.report", json!({"attribute": attribute, "filter": filter}));

    let out = report(&mut s, "componentNames", "all");
    assert_eq!(out["columns"].as_array().unwrap().len(), 2);
    assert_eq!(out["columns"][0]["master"], "m01");
    assert_eq!(out["rows"], json!([{"glyph": "Aacute", "cells": [["A"], {"missing": true}], "same": false}]));

    let out = report(&mut s, "leftKerningGroup", "all");
    assert_eq!(out["rows"], json!([{"glyph": "A", "cells": ["A", null], "same": false}]));

    let out = report(&mut s, "anchors", "ignoreIfMissingInOne");
    assert_eq!(out["rows"], json!([{"glyph": "A", "cells": [["top"], null], "same": false}]));

    let missing = report(&mut s, "glyphs", "missingInOne");
    let names: Vec<&str> = missing["rows"].as_array().unwrap().iter().map(|r| r["glyph"].as_str().unwrap()).collect();
    assert_eq!(names, ["Aacute"]);

    let all = report(&mut s, "glyphs", "all");
    assert_eq!(all["total"], font_of(&s, 0).glyphs.len());
    let page = run(&mut s, "compareFamily.report", json!({"attribute": "glyphs", "offset": 2, "limit": 3, "documents": [1, "Untitled"]}));
    assert_eq!(page["rows"].as_array().unwrap().len(), 3);
    assert_eq!(page["columns"][0]["document"], 1, "columns follow the order given");
    assert!(s.execute("compareFamily.report", &json!({"attribute": "colour"})).is_err());
}

/// The receiving master's special layers become the giving ones also when both have the same attributes, and a smart
/// glyph's layer brings the property its pole names.
#[test]
fn compare_fonts_use_left_replaces_special_layers_whose_attributes_agree() {
    use glyphcraft_engine::model::{Layer, PartProperty, SmartPole};
    let colored = |f: &mut Font, right: f64| {
        let mut l = Layer::new("m01", 600.0);
        l.id = format!("color-{right}");
        l.info.attrs.full_color = true;
        l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, right, 700.0)));
        f.glyph_mut("A").unwrap().layers.push(l);
    };
    let mut left = Font::new("Same");
    colored(&mut left, 500.0);
    {
        let mut b = left.glyph_mut("B").unwrap();
        b.info.parts.push(PartProperty {
            name: "Width".into(),
            bottom_value: 100.0,
            top_value: 300.0,
            bottom_name: None,
            top_name: None,
            extra: Default::default(),
        });
        let mut wide = Layer::new("m01", 800.0);
        wide.id = "wide".into();
        wide.info.attrs.smart_poles = vec![SmartPole { property: "Width".into(), top: true }];
        b.layers.push(wide);
    }
    let mut right = Font::new("Same");
    colored(&mut right, 300.0);
    let mut s = Session::new();
    s.add_document(left, None).unwrap();
    s.add_document(right, None).unwrap();
    let mut copy =
        |glyph: &str| run(&mut s, "compareFonts.useLeft", with(sides(), "row", json!({"category": "glyph", "key": glyph})))["changed"].clone();
    assert_eq!((copy("A"), copy("A")), (json!(true), json!(false)), "the second copy has nothing to change");
    assert_eq!((copy("B"), copy("B")), (json!(true), json!(false)));
    let (l, r) = (font_of(&s, 0), font_of(&s, 1));
    let color = |f: &Font| f.glyph("A").unwrap().layers.iter().find(|l| l.info.attrs.full_color).unwrap().shapes.clone();
    assert_eq!(color(&r), color(&l));
    assert_eq!(r.glyph("B").unwrap().info.parts, l.glyph("B").unwrap().info.parts);
}

/// Image paths are relative to their document's folder, so a copied layer's are rewritten for the receiving one's.
#[test]
fn compare_fonts_use_left_keeps_a_copied_layers_image_file() {
    use glyphcraft_engine::model::{Image, Layer};
    let mut left = Font::new("Same");
    let mut svg = Layer::new("m01", 600.0);
    svg.id = "svg-1".into();
    svg.info.attrs.svg = true;
    svg.info.image = Some(Image { path: Some("art/A.svg".into()), ..Default::default() });
    left.glyph_mut("A").unwrap().layers.push(svg);
    let mut s = Session::new();
    s.add_document(left, Some("/fonts/left/Left.glyphcraft".into())).unwrap();
    s.add_document(Font::new("Same"), Some("/fonts/right/Right.glyphcraft".into())).unwrap();
    s.add_document(Font::new("Same"), None).unwrap();
    for (document, expected) in [(1, "../left/art/A.svg"), (2, "/fonts/left/art/A.svg")] {
        let row = json!({"category": "glyph", "key": "A"});
        run(&mut s, "compareFonts.useLeft", json!({"left": {"document": 0}, "right": {"document": document}, "row": row}));
        let font = font_of(&s, document);
        let layer = font.glyph("A").unwrap().layers.iter().find(|l| l.info.attrs.svg).unwrap().clone();
        assert_eq!(layer.info.image.as_ref().unwrap().path.as_deref(), Some(expected));
    }
}

#[test]
fn masks_keep_what_they_do_between_documents_of_other_format_versions() {
    let masked = |version: u32| {
        let mut font = Font::new("Masked");
        font.source.glyphs_version = Some(version);
        let mut path = Path::rect(0.0, 0.0, 100.0, 100.0);
        path.info.attrs.mask = Some(2);
        font.glyph_mut("A").unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Path(path));
        font
    };
    let mask = |font: &Font, master: &str| {
        let l = font.glyph("A").unwrap().layer(master).unwrap().clone();
        let Some(Shape::Path(p)) = l.shapes.last() else { panic!("{l:?}") };
        (p.info.attrs.mask, p.info.attrs.extra.get(Family::Native, "maskMode").is_some())
    };
    for (from, to, want) in [(4, 3, (Some(2), true)), (3, 4, (Some(1), false))] {
        let mut s = Session::new();
        s.add_document(masked(from), None).unwrap();
        s.add_document(masked(to), None).unwrap();
        let glyphs = with(sides(), "categories", json!(["glyph"]));
        let rows = run(&mut s, "compareFonts.diff", glyphs.clone())["rows"].clone();
        assert!(row(rows.as_array().unwrap(), "glyph", "A").is_some(), "one intersects, the other subtracts");
        run(&mut s, "compareFonts.useLeft", with(sides(), "row", json!({"category": "glyph", "key": "A"})));
        assert_eq!(mask(&font_of(&s, 1), "m01"), want, "version {from} to {to}");
        assert_eq!(run(&mut s, "compareFonts.diff", glyphs)["rows"], json!([]));

        run(&mut s, "document.activate", json!({"index": 1}));
        let added = run(&mut s, "font.master.addFromOtherFont", json!({"sources": [{"font": 0, "master": 0}]}));
        assert_eq!(mask(&font_of(&s, 1), added["masters"][0]["id"].as_str().unwrap()), want, "version {from} to {to}: an added master");
    }
}
