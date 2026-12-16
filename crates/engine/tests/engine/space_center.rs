//! Space Center headless: every token of the text syntax, the layout answer, and matrix entry.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

/// n, o, e, a, H drawn as rectangles and encoded; a.sc; o in the left group `round`, e in the right group `round`.
fn session() -> Session {
    let mut s = Session::with_document();
    for (name, code, x, width) in
        [("n", "006E", 50, 400), ("o", "006F", 40, 420), ("e", "0065", 45, 410), ("a", "0061", 60, 380), ("H", "0048", 80, 500)]
    {
        s.execute("path.addRectangle", &json!({"glyph": name, "x": x, "y": 0, "width": width, "height": 500})).unwrap();
        s.execute("glyph.setUnicodes", &json!({"glyphs": [name], "unicodes": [code]})).unwrap();
    }
    s.execute("glyph.newGlyph", &json!({"name": "a.sc"})).unwrap();
    s.execute("path.addRectangle", &json!({"glyph": "a.sc", "x": 30, "y": 0, "width": 300, "height": 400})).unwrap();
    s.edit("setup", |font| {
        font.glyph_mut("o")?.kern_groups.left = Some("round".into());
        font.glyph_mut("e")?.kern_groups.right = Some("round".into());
        Ok(())
    })
    .unwrap();
    s
}

fn layout(s: &mut Session, p: Value) -> Value {
    s.query("spaceCenter.layout", &p).unwrap()
}

fn names(r: &Value) -> Vec<&str> {
    r["glyphs"].as_array().unwrap().iter().map(|g| g["glyph"].as_str().unwrap()).collect()
}

#[test]
fn each_token_of_the_input_syntax() {
    let mut s = session();
    let r = layout(&mut s, json!({"text": "n/a.sc /!\\no/H"}));
    assert_eq!(names(&r), ["n", "a.sc", "o", "H"]);
    assert_eq!(r["lines"], json!(2));

    let r = layout(&mut s, json!({"text": "/?/!", "current": "H", "selection": ["n", "o"]}));
    assert_eq!(names(&r), ["H", "n", "o"]);

    let mut group: Vec<String> = names(&layout(&mut s, json!({"text": "/:round"}))).into_iter().map(String::from).collect();
    group.sort();
    assert_eq!(group, ["e", "o"]);

    let r = layout(&mut s, json!({"text": "n\ne"}));
    assert_eq!((names(&r), r["lines"].clone()), (vec!["n", "e"], json!(2)));
}

#[test]
fn unknown_names_and_layers_are_reported() {
    let mut s = session();
    let r = layout(&mut s, json!({"text": "/:nothing/n@Nowhere"}));
    assert_eq!(r["problems"].as_array().unwrap().len(), 2, "{r}");
    assert!(r["problems"][0].as_str().unwrap().contains("nothing"));
    assert_eq!(names(&r), ["n"], "an unknown layer still shows the glyph from the master");
    assert!(s.query("spaceCenter.layout", &json!({"text": "n", "master": "nope"})).is_err());
    assert!(s.query("spaceCenter.layout", &json!({"text": "n", "current": "nope"})).is_err());
    assert!(s.query("spaceCenter.layout", &json!({"text": "n", "direction": "up"})).is_err());
}

#[test]
fn layout_answers_advances_sidebearings_and_suffix() {
    let mut s = session();
    let r = layout(&mut s, json!({"text": "na", "suffix": "sc", "before": "H"}));
    assert_eq!(r["count"], json!(2));
    assert_eq!(r["replaced"], json!(1), "a is shown as a.sc");
    assert_eq!(names(&r), ["n", "a.sc"]);
    // `n` keeps the 600-unit advance the new font gives it; its rectangle spans 50 to 450.
    let n = &r["glyphs"][0];
    assert_eq!((n["left"].as_f64(), n["right"].as_f64()), (Some(50.0), Some(150.0)));
    assert_eq!(n["advance"].as_f64(), Some(600.0));
}

#[test]
fn matrix_entry_sets_the_right_value_and_refusals_change_nothing() {
    let mut s = session();
    let left = |s: &mut Session, g: &str| layout(s, json!({"text": format!("/{g}")}))["glyphs"][0]["left"].as_f64().unwrap();
    let e = left(&mut s, "e");
    let r = s.execute("spaceCenter.setValue", &json!({"glyph": "n", "row": "left", "text": "=e+10"})).unwrap();
    assert_eq!(r["value"].as_f64(), Some(e + 10.0));
    assert_eq!(left(&mut s, "n"), e + 10.0);

    s.execute("spaceCenter.setValue", &json!({"glyph": "o", "row": "width", "text": "612.5"})).unwrap();
    let r = layout(&mut s, json!({"text": "o"}));
    assert_eq!(r["glyphs"][0]["advance"].as_f64(), Some(613.0), "halves round up");

    let before = left(&mut s, "n");
    for bad in [
        json!({"glyph": "n", "row": "left", "text": "=zzz"}),
        json!({"glyph": "n", "row": "left", "text": "x"}),
        json!({"glyph": "n", "row": "up", "text": "1"}),
        json!({"glyph": "nope", "row": "left", "text": "1"}),
        json!({"glyph": "n", "row": "width", "text": "99999999"}),
    ] {
        assert!(s.execute("spaceCenter.setValue", &bad).is_err(), "{bad}");
    }
    assert_eq!(left(&mut s, "n"), before);
}
