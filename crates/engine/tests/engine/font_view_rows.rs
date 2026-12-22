//! Font View's List View as data: rows, cell text, sort and paging (H11.fv.1), cell editing (H11.fv.2) and sidebar
//! entry selection (H11.fv.3).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{ColorLabel, Font, Glyph, GlyphTable, Layer, Master, Path, Shape};
use serde_json::{Value, json};

fn glyph(name: &str, width: Option<f64>, unicode: Option<u32>) -> Glyph {
    let mut g = Glyph::new(name);
    if let Some(w) = width {
        let mut l = Layer::new("m", w);
        l.shapes = vec![Shape::Path(Path::rect(20.0, 0.0, w - 30.0, 700.0))];
        g.layers.push(l);
    }
    g.unicodes = unicode.into_iter().collect();
    g
}

fn font(glyphs: Vec<Glyph>) -> Font {
    let mut f = Font::new("Rows");
    f.masters = Arc::new(vec![Master { id: "m".into(), name: "Regular".into(), ..Master::default() }]);
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    f
}

fn session(f: Font) -> Session {
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn names(rows: &Value) -> Vec<String> {
    rows["rows"].as_array().unwrap().iter().map(|r| r["glyph"].as_str().unwrap().to_string()).collect()
}

fn four() -> Session {
    session(font(vec![
        glyph("a", Some(300.0), Some(0x42)),
        glyph("b", Some(500.0), None),
        glyph("c", Some(500.0), Some(0x41)),
        glyph("d", None, None),
    ]))
}

#[test]
fn sorting_by_width_descending_puts_ties_in_glyph_order_and_glyphs_without_a_width_last() {
    let mut s = four();
    let r = s.execute("fontView.listRows", &json!({"columns": ["name", "width"], "sort": {"column": "width", "ascending": false}})).unwrap();
    assert_eq!(names(&r), ["b", "c", "a", "d"]);
    assert_eq!(r["rows"][0]["cells"], json!(["b", "500"]));
    assert_eq!(r["rows"][3]["cells"], json!(["d", ""]));
    assert_eq!(r["columns"][1], json!({"id": "width", "label": "Width", "numeric": true}));
    // Ascending keeps the empty width last too.
    let r = s.execute("fontView.listRows", &json!({"columns": ["width"], "sort": {"column": "width"}})).unwrap();
    assert_eq!(names(&r), ["a", "b", "c", "d"]);
}

#[test]
fn glyphs_without_a_unicode_sort_last_in_both_directions() {
    let mut s = four();
    let up = s.execute("fontView.listRows", &json!({"columns": ["unicode"], "sort": {"column": "unicode", "ascending": true}})).unwrap();
    assert_eq!(names(&up), ["c", "a", "b", "d"]);
    let down = s.execute("fontView.listRows", &json!({"columns": ["unicode"], "sort": {"column": "unicode", "ascending": false}})).unwrap();
    assert_eq!(names(&down), ["a", "c", "b", "d"]);
    assert_eq!(up["rows"][0]["cells"], json!(["0041"]));
}

#[test]
fn colour_column_gives_the_label_name_and_side_bearings_read_the_outline() {
    let mut a = glyph("a", Some(300.0), None);
    a.info.color = Some(ColorLabel::Index(0));
    let mut b = glyph("b", Some(400.0), None);
    b.info.color = Some(ColorLabel::Rgba([1.0, 0.0, 0.5, 1.0]));
    b.info.tags = vec!["round".into(), "base".into()];
    let mut s = session(font(vec![a, b]));
    let r = s.execute("fontView.listRows", &json!({"columns": ["color", "tags", "lsb", "rsb", "export"]})).unwrap();
    assert_eq!(r["rows"][0]["cells"], json!(["Red", "", "20", "30", "Yes"]));
    assert_eq!(r["rows"][1]["cells"], json!(["#FF0080FF", "round, base", "20", "30", "Yes"]));
}

#[test]
fn pages_follow_next_until_the_list_ends() {
    let mut s = four();
    let first = s.execute("fontView.listRows", &json!({"columns": ["id"], "count": 3})).unwrap();
    assert_eq!(names(&first), ["a", "b", "c"]);
    assert_eq!(first["total"], 4);
    assert_eq!(first["next"], 3);
    let rest = s.execute("fontView.listRows", &json!({"columns": ["id"], "from": 3, "count": 3})).unwrap();
    assert_eq!(names(&rest), ["d"]);
    assert_eq!(rest["rows"][0]["cells"], json!(["3"]));
    assert_eq!(rest["next"], Value::Null);
}

#[test]
fn named_glyphs_keep_their_order_and_unknown_columns_are_refused() {
    let mut s = four();
    let r = s.execute("fontView.listRows", &json!({"glyphs": ["c", "a"], "columns": ["name"]})).unwrap();
    assert_eq!(names(&r), ["c", "a"]);
    assert!(s.query("fontView.listRows", &json!({"columns": ["nope"]})).is_err());
    assert!(s.query("fontView.listRows", &json!({"glyphs": ["zz"]})).is_err());
    assert!(s.query("fontView.listRows", &json!({"count": 0})).is_err());
}

#[test]
fn visible_glyphs_follow_the_search_and_the_sort() {
    let mut s = four();
    let all = s.execute("fontView.visibleGlyphs", &json!({})).unwrap();
    assert_eq!(all["glyphs"], json!(["a", "b", "c", "d"]));
    let sorted = s.execute("fontView.visibleGlyphs", &json!({"sort": {"column": "unicode"}})).unwrap();
    assert_eq!(sorted["glyphs"], json!(["c", "a", "b", "d"]));
    let searched = s.execute("fontView.visibleGlyphs", &json!({"query": {"search": "b"}, "sort": {"column": "name", "ascending": false}})).unwrap();
    assert!(searched["glyphs"].as_array().unwrap().contains(&json!("b")));
}
