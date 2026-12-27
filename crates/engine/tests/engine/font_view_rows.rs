//! Font View's List View as data: rows, cell text, sort and paging (H11.fv.1), cell editing (H11.fv.2) and sidebar
//! entry selection (H11.fv.3).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{ColorLabel, Font, Glyph, GlyphTable, Layer, Master, Path, Shape, metric};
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
fn named_glyphs_keep_their_order_and_unknown_columns_are_refused() {
    let mut s = four();
    let r = s.execute("fontView.listRows", &json!({"glyphs": ["c", "a"], "columns": ["name"]})).unwrap();
    assert_eq!(names(&r), ["c", "a"]);
    assert!(s.query("fontView.listRows", &json!({"columns": ["nope"]})).is_err());
    assert!(s.query("fontView.listRows", &json!({"glyphs": ["zz"]})).is_err());
    assert!(s.query("fontView.listRows", &json!({"count": 0})).is_err());
}

fn width_of(s: &Session, name: &str) -> f64 {
    s.font().unwrap().glyph(name).unwrap().layer("m").unwrap().width
}

#[test]
fn a_width_typed_into_two_selected_rows_sets_both_in_one_undo_step() {
    let mut s = four();
    let r = s.execute("fontView.setCell", &json!({"glyphs": ["a", "b"], "column": "width", "text": " 500 "})).unwrap();
    assert_eq!(r["command"], "spacing.setWidth");
    assert_eq!(r["changed"], true);
    assert_eq!((width_of(&s, "a"), width_of(&s, "b")), (500.0, 500.0));
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!((width_of(&s, "a"), width_of(&s, "b")), (300.0, 500.0));
    // An empty metric sets nothing.
    let r = s.execute("fontView.setCell", &json!({"glyphs": ["a"], "column": "width", "text": ""})).unwrap();
    assert_eq!(r["command"], Value::Null);
    assert_eq!(r["changed"], false);
}

#[test]
fn a_components_cell_builds_the_composite() {
    let mut s = session(font(vec![glyph("A", Some(600.0), Some(0x41)), glyph("acutecomb", Some(0.0), None), glyph("Aacute", Some(600.0), None)]));
    // The test glyph's own rectangle is a path; the components come in beside it.
    let r = s.execute("fontView.setCell", &json!({"glyphs": ["Aacute"], "column": "components", "text": "A acutecomb"})).unwrap();
    assert_eq!(r["command"], "glyph.setComponents");
    let rows = s.execute("fontView.listRows", &json!({"glyphs": ["Aacute"], "columns": ["components"]})).unwrap();
    assert_eq!(rows["rows"][0]["cells"], json!(["A, acutecomb"]));
}

/// The sidebar's entries, depth first, sections left out.
fn sidebar_paths(items: &Value, out: &mut Vec<Vec<String>>) {
    for item in items.as_array().into_iter().flatten() {
        let path: Vec<String> = item["path"].as_array().unwrap().iter().map(|p| p.as_str().unwrap().to_string()).collect();
        if item["kind"] != "section" {
            out.push(path);
        }
        sidebar_paths(&item["children"], out);
    }
}

fn joined(paths: &[Vec<String>]) -> Vec<String> {
    paths.iter().map(|p| p.join("/")).collect()
}

#[test]
fn cjk_blocks_under_han_count_and_list_missing_glyphs_by_name_or_code_point() {
    // 20 glyphs of the main block, one of them encoded under another name, and 10 of Extension A known by name only.
    let mut glyphs: Vec<Glyph> = (0x4E00..0x4E13).map(|c| glyph(&format!("uni{c:04X}"), None, Some(c))).collect();
    glyphs.push(glyph("zi", None, Some(0x4E20)));
    glyphs.extend((0x3400..0x340A).map(|c| glyph(&format!("uni{c:04X}"), None, None)));
    let mut s = session(font(glyphs));
    let r = s.execute("fontView.queryGlyphs", &json!({"sidebar": true})).unwrap();
    let block = |id: &str| {
        let languages = r["sidebar"].as_array().unwrap().iter().find(|i| i["path"] == json!(["languages"])).unwrap();
        let han = languages["children"].as_array().unwrap().iter().find(|i| i["path"] == json!(["languages", "han"])).unwrap();
        let item = han["children"].as_array().unwrap().iter().find(|i| i["path"] == json!(["languages", "han", id])).unwrap();
        (item["count"].as_u64().unwrap(), item["present"].as_u64().unwrap(), item["expected"].as_u64().unwrap())
    };
    assert_eq!(block("cjk-unified"), (20, 20, 20_992));
    assert_eq!(block("cjk-ext-a"), (10, 10, 6_592));
    assert_eq!(block("cjk-ext-b"), (0, 0, 42_720));

    let r = s.execute("fontView.queryGlyphs", &json!({"entries": ["languages/han/cjk-ext-a"]})).unwrap();
    assert_eq!(r["count"], 10);
    let r = s.execute("fontView.listMissingGlyphs", &json!({"entry": "languages/han/cjk-unified"})).unwrap();
    assert_eq!((r["present"].clone(), r["expected"].clone()), (json!(20), json!(20_992)));
    let missing = r["missing"].as_array().unwrap();
    assert_eq!(missing.len(), 20_972);
    assert_eq!(missing[0], "uni4E13");
    assert!(!missing.contains(&json!("uni4E20")), "the code point is there as `zi`");

    let r = s.execute("fontView.generateMissingGlyphs", &json!({"entry": "languages/han/cjk-ext-a", "glyphs": ["uni340A", "uni340A"]})).unwrap();
    assert_eq!(r["added"], json!(["uni340A"]));
    assert_eq!(s.font().unwrap().glyph("uni340A").unwrap().unicodes, [0x340A]);
    assert!(s.execute("fontView.generateMissingGlyphs", &json!({"entry": "languages/han/cjk-ext-a", "glyphs": ["uni3400"]})).is_err());
    assert!(s.query("fontView.queryGlyphs", &json!({"entries": ["languages/han/cjk-nope"]})).is_err());
}

#[test]
fn vertical_columns_edit_three_glyphs_take_keys_and_refuse_a_bad_value() {
    let mut s = Session::with_document();
    for (name, top) in [("n", 500.0), ("o", 520.0), ("H", 700.0)] {
        s.execute("path.addPath", &json!({"glyph": name, "nodes": glyphcraft_testkit::rect(50.0, 0.0, 430.0, top)})).unwrap();
    }
    let three = json!(["n", "o", "H"]);
    let set = |s: &mut Session, glyphs: &Value, column: &str, text: &str| {
        s.execute("fontView.setCell", &json!({"glyphs": glyphs, "column": column, "text": text}))
    };
    let cells = |s: &mut Session, column: &str| -> Vec<String> {
        let r = s.execute("fontView.listRows", &json!({"glyphs": ["n", "o", "H"], "columns": [column]})).unwrap();
        r["rows"].as_array().unwrap().iter().map(|r| r["cells"][0].as_str().unwrap().to_string()).collect()
    };
    for (column, text) in [("tsb", "100"), ("bsb", "40"), ("vertWidth", "900"), ("vertOrigin", "30"), ("topGroup", "t"), ("bottomGroup", "u")] {
        let kind = s.execute("fontView.cellEditor", &json!({"glyphs": three, "column": column})).unwrap()["kind"].clone();
        assert_eq!(kind, "text", "{column}");
        let steps = s.doc().unwrap().history.undo.len();
        set(&mut s, &three, column, text).unwrap();
        assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1, "{column} is one undo step");
        assert_eq!(cells(&mut s, column), [text, text, text], "{column}");
    }
    // Moving the vertical origin moved every top sidebearing; a key then copies one glyph's to another.
    let h = cells(&mut s, "tsb")[2].clone();
    set(&mut s, &json!(["o"]), "tsb", "70").unwrap();
    set(&mut s, &json!(["n"]), "tsb", "=o").unwrap();
    assert_eq!(cells(&mut s, "tsb"), ["70".to_string(), "70".to_string(), h]);

    let before = s.doc().unwrap().font.clone();
    assert!(set(&mut s, &three, "vertWidth", "=|o").is_err());
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().font), "a refused value changes nothing");

    let next = s.execute("fontView.nextCell", &json!({"column": "tsb", "glyph": "n", "direction": "tab", "columns": ["tsb", "bsb"]})).unwrap();
    assert_eq!(next, json!({"glyph": "n", "column": "bsb"}));
    let r = s.execute("fontView.listRows", &json!({"glyphs": ["n"]})).unwrap();
    assert!(!r["columns"].as_array().unwrap().iter().any(|c| c["id"] == "tsb"), "vertical columns only when asked");
}

#[test]
fn components_typed_into_two_rows_are_one_undo_step() {
    let mut s = session(font(vec![
        glyph("A", Some(600.0), Some(0x41)),
        glyph("acutecomb", Some(0.0), None),
        glyph("one", Some(600.0), None),
        glyph("two", Some(600.0), None),
    ]));
    let cells = |s: &mut Session| {
        let r = s.execute("fontView.listRows", &json!({"glyphs": ["one", "two"], "columns": ["components"]})).unwrap();
        [r["rows"][0]["cells"][0].clone(), r["rows"][1]["cells"][0].clone()]
    };
    let steps = s.doc().unwrap().history.undo.len();
    let r = s.execute("fontView.setCell", &json!({"glyphs": ["one", "two"], "column": "components", "text": "A, acutecomb"})).unwrap();
    assert_eq!(r["changed"], true);
    assert_eq!(cells(&mut s), [json!("A, acutecomb"), json!("A, acutecomb")]);
    assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(cells(&mut s), [json!(""), json!("")], "one undo takes both back");
}
