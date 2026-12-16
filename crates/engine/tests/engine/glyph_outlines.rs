//! `font.glyphOutlines` (H9.api.4): many glyphs' filled outlines in one call, paged, and only the changed ones
//! since a revision.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Component, Glyph, Layer, Path, Shape};
use serde_json::{Value, json};

fn outlines(s: &mut Session, params: Value) -> Value {
    s.execute("font.glyphOutlines", &params).unwrap_or_else(|e| panic!("font.glyphOutlines {params}: {e}"))
}

fn entry<'a>(r: &'a Value, name: &str) -> &'a Value {
    r["glyphs"].as_array().unwrap().iter().find(|g| g["name"] == name).unwrap_or_else(|| panic!("no entry for {name} in {r}"))
}

/// Draws `A` as a rectangle and adds `Acomp`, a composite of `A` shifted 100 units right, and `ghost`, with no layer.
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |f| {
        let master = f.masters[0].id.clone();
        {
            let mut a = f.glyph_mut("A").unwrap();
            let l = a.layer_mut(&master).unwrap();
            l.shapes = vec![Shape::Path(Path::rect(20.0, 0.0, 580.0, 700.0))];
            l.width = 600.0;
        }
        let mut comp = Glyph::new("Acomp");
        let mut l = Layer::new(&master, 800.0);
        l.shapes.push(Shape::Component(Component::new("A", 100.0, 0.0)));
        comp.layers.push(l);
        f.glyphs.push(comp);
        f.glyphs.push(Glyph::new("ghost"));
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn glyph_outlines_describe_drawn_empty_composite_and_missing_glyphs() {
    let mut s = session();
    let r = outlines(&mut s, json!({"glyphs": ["A", "space", "Acomp", "ghost"]}));
    assert_eq!(r["revision"], s.doc().unwrap().revision);
    assert_eq!(r["master"], s.font().unwrap().masters[0].id.as_str());
    assert_eq!(r["next"], Value::Null);
    let names: Vec<&str> = r["glyphs"].as_array().unwrap().iter().map(|g| g["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["A", "space", "Acomp", "ghost"]);

    let a = entry(&r, "A");
    assert_eq!(a["width"], 600.0);
    assert!(!a["outline"].as_str().unwrap().is_empty());
    assert_eq!(a["box"], json!([20.0, 0.0, 580.0, 700.0]));
    assert_eq!(a["empty"], false);
    assert_eq!(a["missing"], false);

    let space = entry(&r, "space");
    assert_eq!(space["empty"], true);
    assert_eq!(space["outline"], "");
    assert_eq!(space["box"], Value::Null);
    assert_eq!(space["missing"], false);

    let comp = entry(&r, "Acomp");
    assert_eq!(comp["width"], 800.0);
    assert_eq!(comp["box"], json!([120.0, 0.0, 680.0, 700.0]), "the component resolves to its base, shifted");

    let ghost = entry(&r, "ghost");
    assert_eq!(ghost["missing"], true);
    assert_eq!(ghost["outline"], "");
    assert_eq!(ghost["width"], Value::Null);
}

#[test]
fn glyph_outlines_page_through_the_font_in_glyph_order() {
    let mut s = session();
    let total = s.font().unwrap().glyphs.len();
    let order: Vec<String> = s.font().unwrap().glyphs.iter().map(|g| g.name.clone()).collect();

    let r = outlines(&mut s, json!({"from": 40, "count": 10}));
    let names: Vec<&str> = r["glyphs"].as_array().unwrap().iter().map(|g| g["name"].as_str().unwrap()).collect();
    assert_eq!(names, order[40..50].iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(r["next"], 50);

    let r = outlines(&mut s, json!({"from": 50, "count": 10}));
    assert_eq!(r["glyphs"].as_array().unwrap().len(), total - 50);
    assert_eq!(r["next"], Value::Null);

    let r = outlines(&mut s, json!({"from": total + 5}));
    assert!(r["glyphs"].as_array().unwrap().is_empty());
    assert_eq!(r["next"], Value::Null);
}

#[test]
fn glyph_outlines_cap_a_page_at_two_thousand_glyphs() {
    let mut s = session();
    s.edit("many", |f| {
        for i in 0..2100 {
            f.glyphs.push(Glyph::new(format!("g{i:04}")));
        }
        Ok(())
    })
    .unwrap();
    let total = s.font().unwrap().glyphs.len();
    let r = outlines(&mut s, json!({}));
    assert_eq!(r["glyphs"].as_array().unwrap().len(), 2000);
    assert_eq!(r["next"], 2000);
    let r = outlines(&mut s, json!({"from": 2000}));
    assert_eq!(r["glyphs"].as_array().unwrap().len(), total - 2000);
    assert_eq!(r["next"], Value::Null);

    assert!(s.execute("font.glyphOutlines", &json!({"count": 3000})).is_err(), "a count past 2,000 is refused");
    assert!(s.execute("font.glyphOutlines", &json!({"glyphs": ["A", "nope"]})).is_err(), "an unknown glyph is refused");
    assert!(s.execute("font.glyphOutlines", &json!({"master": "nope"})).is_err(), "an unknown master is refused");
}

#[test]
fn glyph_outlines_since_list_only_changed_glyphs() {
    let mut s = session();
    let before = s.doc().unwrap().revision;

    let r = outlines(&mut s, json!({"since": before}));
    assert!(r["glyphs"].as_array().unwrap().iter().all(|g| g["unchanged"] == true && g.get("outline").is_none()), "nothing changed since now: {r}");

    s.edit("move A", |f| {
        let master = f.masters[0].id.clone();
        let mut a = f.glyph_mut("A").unwrap();
        a.layer_mut(&master).unwrap().shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 500.0, 700.0))];
        Ok(())
    })
    .unwrap();
    let r = outlines(&mut s, json!({"glyphs": ["A", "Acomp", "B"], "since": before}));
    assert_eq!(entry(&r, "A")["box"], json!([0.0, 0.0, 500.0, 700.0]));
    assert_eq!(entry(&r, "Acomp")["box"], json!([100.0, 0.0, 600.0, 700.0]), "a composite whose base changed is listed in full");
    assert_eq!(entry(&r, "B"), &json!({"name": "B", "unchanged": true}));

    assert!(s.execute("font.glyphOutlines", &json!({"since": 999_999_999})).is_err(), "a revision not in the history is refused");
}
