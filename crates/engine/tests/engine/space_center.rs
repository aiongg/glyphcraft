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

#[test]
fn waterfall_gives_a_row_for_each_size_and_one_line() {
    let mut s = session();
    let r = layout(&mut s, json!({"text": "no\nn", "lineMode": "waterfall", "size": 30}));
    assert_eq!((r["lineMode"].clone(), r["lines"].clone(), r["count"].clone()), (json!("waterfall"), json!(1), json!(3)));
    let rows = r["rows"].as_array().unwrap();
    let sizes: Vec<f64> = rows.iter().map(|row| row["size"].as_f64().unwrap()).collect();
    assert_eq!(sizes, [9.0, 10.0, 12.0, 14.0, 18.0, 24.0, 30.0]);
    assert!(rows.iter().all(|row| row["columns"] == json!([0, 3]) && row["line"] == 0));
    // The row's length at its size: the line's length in font units scaled by size over the em.
    let (units, points) = (rows[6]["length"].as_f64().unwrap(), rows[6]["points"].as_f64().unwrap());
    assert!((points - units * 30.0 / 1000.0).abs() < 1e-9, "{units} {points}");

    // Single is one line too, at one size; multi keeps its own line breaks.
    let r = layout(&mut s, json!({"text": "no\nn", "lineMode": "single"}));
    assert_eq!((r["lines"].clone(), r["rows"].as_array().unwrap().len(), r["size"].clone()), (json!(1), 1, json!(72.0)));
    assert_eq!(layout(&mut s, json!({"text": "no\nn"}))["rows"].as_array().unwrap().len(), 2);
    for bad in [json!({"lineMode": "grid"}), json!({"size": 3}), json!({"size": 1001}), json!({"width": 0})] {
        let mut p = json!({"text": "n"});
        p.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        assert!(s.query("spaceCenter.layout", &p).is_err(), "{p}");
    }
}

#[test]
fn multi_line_text_wraps_at_the_width_after_a_space() {
    let mut s = session();
    let unwrapped = layout(&mut s, json!({"text": "no no"}));
    assert_eq!(unwrapped["lines"], json!(1));
    let advance = |i: usize| unwrapped["glyphs"][i]["advance"].as_f64().unwrap();
    // Wide enough for "no", not for the second "no": the line breaks after the space between them.
    let width = advance(0) + advance(1) + 1.0;
    let r = layout(&mut s, json!({"text": "no no", "width": width}));
    assert_eq!(r["lines"], json!(2));
    let rows = r["rows"].as_array().unwrap();
    assert_eq!((rows[0]["columns"].clone(), rows[1]["columns"].clone()), (json!([0, 3]), json!([3, 5])));
    let lines: Vec<_> = r["glyphs"].as_array().unwrap().iter().map(|g| g["line"].clone()).collect();
    assert_eq!(lines, [0, 0, 0, 1, 1].map(|l| json!(l)));
}

#[test]
fn right_to_left_rows_are_cut_from_the_reading_start() {
    let mut s = session();
    let unwrapped = layout(&mut s, json!({"text": "no no", "direction": "rtl"}));
    let advance = |i: usize| unwrapped["glyphs"][i]["advance"].as_f64().unwrap();
    let width = advance(0) + advance(1) + 1.0;
    let r = layout(&mut s, json!({"text": "no no", "direction": "rtl", "width": width}));
    let rows = r["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{r}");
    assert_eq!((rows[0]["columns"].clone(), rows[1]["columns"].clone()), (json!([0, 3]), json!([3, 5])), "the first row holds the first word read");
    assert_eq!(rows[0]["length"].as_f64().unwrap(), advance(0) + advance(1) + advance(2), "the space hangs at the row's end");
    let lines: Vec<_> = r["glyphs"].as_array().unwrap().iter().map(|g| g["line"].clone()).collect();
    assert_eq!(lines, [0, 0, 0, 1, 1].map(|l| json!(l)));
}

#[test]
fn rows_break_after_the_space_glyph_and_not_after_a_no_break_space() {
    let mut s = session();
    s.execute("glyph.newGlyph", &json!({"name": "nbspace"})).unwrap();
    s.execute("glyph.setUnicodes", &json!({"glyphs": ["nbspace"], "unicodes": ["00A0"]})).unwrap();
    let text = "n no\u{a0}no";
    let unwrapped = layout(&mut s, json!({"text": text}));
    assert_eq!(names(&unwrapped), ["n", "space", "n", "o", "nbspace", "n", "o"]);
    let advance = |i: usize| unwrapped["glyphs"][i]["advance"].as_f64().unwrap();
    // Room for everything up to the no-break space: the row ends after the space instead.
    let width = (0..5).map(advance).sum::<f64>() + 1.0;
    let r = layout(&mut s, json!({"text": text, "width": width}));
    assert_eq!(r["rows"][0]["columns"], json!([0, 2]), "{r}");
}

#[test]
fn overlays_are_listed_for_each_glyph_that_has_the_layer() {
    let mut s = session();
    s.edit("alt layer", |font| {
        let mut glyph = font.glyph_mut("n")?;
        let mut alt = glyph.layers[0].clone();
        alt.id = "n-alt".into();
        alt.info.name = Some("Alt".into());
        glyph.layers.push(alt);
        Ok(())
    })
    .unwrap();
    let r = layout(&mut s, json!({"text": "no", "overlays": ["Alt", "Alt", " Nowhere "]}));
    assert_eq!(r["overlays"], json!(["Alt", "Nowhere"]));
    assert_eq!(r["glyphs"][0]["overlays"], json!([{"name": "Alt", "layer": "n-alt"}]));
    assert_eq!(r["glyphs"][1]["overlays"], json!([]), "o has no such layer");
    assert!(layout(&mut s, json!({"text": "no"}))["glyphs"][0].get("overlays").is_none());
    let nine: Vec<String> = (0..9).map(|i| format!("L{i}")).collect();
    assert!(s.query("spaceCenter.layout", &json!({"text": "n", "overlays": nine})).is_err());
}
