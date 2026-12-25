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
fn tags_split_on_commas_and_choices_take_labels() {
    let mut s = four();
    s.execute("fontView.setCell", &json!({"glyphs": ["a"], "column": "tags", "text": "round, base,"})).unwrap();
    assert_eq!(s.font().unwrap().glyph("a").unwrap().info.tags, ["base", "round"]);
    s.execute("fontView.setCell", &json!({"glyphs": ["a"], "column": "case", "text": "Small Caps"})).unwrap();
    let r = s.execute("fontView.listRows", &json!({"glyphs": ["a"], "columns": ["case", "tags"]})).unwrap();
    assert_eq!(r["rows"][0]["cells"], json!(["smallCaps", "base, round"]));
    assert!(s.execute("fontView.setCell", &json!({"glyphs": ["a"], "column": "id", "text": "4"})).is_err());
}

#[test]
fn the_category_cell_is_a_pop_up_naming_the_automatic_value() {
    let mut s = four();
    let e = s.execute("fontView.cellEditor", &json!({"glyphs": ["a"], "column": "category"})).unwrap();
    assert_eq!(e["kind"], "choice");
    assert_eq!(e["current"], "");
    assert_eq!(e["mixed"], false);
    let choices = e["choices"].as_array().unwrap();
    assert_eq!(choices[0], json!({"value": "", "label": "Automatic (Letter)"}));
    assert_eq!(choices[1], json!({"value": "Letter", "label": "Letter"}));
    assert_eq!(choices.len(), 9);
    // A stored value shows as the current entry; differing glyphs are mixed.
    s.execute("fontView.setCell", &json!({"glyphs": ["a"], "column": "category", "text": "Symbol"})).unwrap();
    let e = s.execute("fontView.cellEditor", &json!({"glyphs": ["a"], "column": "category"})).unwrap();
    assert_eq!(e["current"], "Symbol");
    let e = s.execute("fontView.cellEditor", &json!({"glyphs": ["a", "b"], "column": "width"})).unwrap();
    assert_eq!((e["kind"].as_str(), e["mixed"].as_bool()), (Some("text"), Some(true)));
    let e = s.execute("fontView.cellEditor", &json!({"glyphs": ["a", "b"], "column": "name"})).unwrap();
    assert_eq!(e["kind"], "none");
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

#[test]
fn tab_moves_between_text_cells_and_return_moves_down_the_shown_order() {
    let mut s = four();
    let columns = json!(["name", "category", "width", "tags"]);
    let next = |s: &mut Session, params: Value| s.execute("fontView.nextCell", &params).unwrap();
    assert_eq!(
        next(&mut s, json!({"glyph": "a", "column": "width", "direction": "tab", "columns": columns})),
        json!({"glyph": "a", "column": "tags"})
    );
    assert_eq!(next(&mut s, json!({"glyph": "a", "column": "width", "direction": "backtab", "columns": columns})), Value::Null);
    assert_eq!(
        next(&mut s, json!({"glyph": "a", "column": "width", "direction": "return", "order": ["c", "a", "b"]})),
        json!({"glyph": "b", "column": "width"})
    );
    assert_eq!(next(&mut s, json!({"glyph": "a", "column": "width", "direction": "return", "selected": ["a", "b"]})), Value::Null);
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
fn shift_click_ranges_stay_in_the_clicked_section() {
    let mut s = session(font(vec![
        glyph("A", Some(600.0), Some(0x41)),
        glyph("a", Some(500.0), Some(0x61)),
        glyph("one", Some(500.0), Some(0x31)),
        glyph("period", Some(200.0), Some(0x2E)),
        glyph("plus", Some(500.0), Some(0x2B)),
    ]));
    let tree = s.execute("fontView.queryGlyphs", &json!({"sidebar": true})).unwrap();
    let mut all = Vec::new();
    sidebar_paths(&tree["sidebar"], &mut all);
    let categories: Vec<Vec<String>> = all.iter().filter(|p| p[0] == "categories").cloned().collect();
    let other = all.iter().find(|p| p[0] != "categories" && p[0] != "all").cloned().unwrap();
    assert!(categories.len() >= 3, "{categories:?}");
    let (first, last) = (categories[0].join("/"), categories[categories.len() - 1].join("/"));

    let r = s
        .execute("fontView.selectEntries", &json!({"current": [other.join("/"), first], "clicked": last, "mode": "range", "selected": ["a", "plus"]}))
        .unwrap();
    let entries: Vec<String> = r["entries"].as_array().unwrap().iter().map(|e| e.as_str().unwrap().to_string()).collect();
    // The other section's entry stays; the categories span from the anchor to the clicked entry, the anchor last.
    let mut expected = vec![other.join("/")];
    expected.extend(joined(&categories[1..]));
    expected.push(first.clone());
    assert_eq!(entries, expected);

    // Clicking in a section without a selected entry adds the clicked one; All clears everything.
    let r = s.execute("fontView.selectEntries", &json!({"current": [first], "clicked": other.join("/"), "mode": "range"})).unwrap();
    assert_eq!(r["entries"], json!([first, other.join("/")]));
    let r = s.execute("fontView.selectEntries", &json!({"current": [first], "clicked": "all", "mode": "toggle", "selected": ["a"]})).unwrap();
    assert_eq!(r["entries"], json!([]));
    assert_eq!(r["glyphs"], json!(["a"]));
}

#[test]
fn info_for_selection_opens_smart_glyph_settings_or_the_panel() {
    let mut s = session(font(vec![
        glyph("a", Some(500.0), None),
        glyph("_part.stem", Some(100.0), None),
        glyph("uni2F08", Some(1000.0), None),
        glyph("kiyeokCho-ko", Some(1000.0), None),
        glyph("ga-ko", Some(1000.0), None),
    ]));
    let r = s.execute("selection.infoCommand", &json!({"front": "editView", "glyph": "_part.stem"})).unwrap();
    assert_eq!(r, json!({"action": "command", "command": "smartGlyph.showSettings"}));
    // A CJK radical and a Hangul Jamo are smart glyphs too; a syllable is not.
    for name in ["uni2F08", "kiyeokCho-ko"] {
        let r = s.execute("selection.infoCommand", &json!({"front": "editView", "glyph": name})).unwrap();
        assert_eq!(r["command"], "smartGlyph.showSettings", "{name}");
    }
    for name in ["a", "ga-ko"] {
        let r = s.execute("selection.infoCommand", &json!({"front": "editView", "glyph": name})).unwrap();
        assert_eq!(r["action"], "panel", "{name}");
    }
    let r = s.execute("selection.infoCommand", &json!({"front": "fontView"})).unwrap();
    assert_eq!(r["panel"], "selectionInfo");
}

#[test]
fn glyph_order_headers_come_back_as_sections_and_a_section_without_a_shown_glyph_is_left_out() {
    let mut f = font(vec![glyph("a", Some(300.0), None), glyph("b", None, None), glyph("c", None, None), glyph("d", None, None)]);
    let order = "**First**\nc\na\n**Second**\nb\n**Gone**\nzz\n**Last**";
    Arc::make_mut(&mut f.info)
        .params
        .set("glyphOrder", glyphcraft_engine::model::plist::Value::String(glyphcraft_engine::model::plist::Str::new(order)));
    let mut s = session(f);
    let all = json!([{"title": "First", "at": 0}, {"title": "Second", "at": 2}, {"title": "Last", "at": 3}]);
    let r = s.execute("fontView.queryGlyphs", &json!({})).unwrap();
    assert_eq!(r["glyphs"], json!(["c", "a", "b", "d"]));
    assert_eq!(r["sections"], all);
    assert_eq!(s.execute("fontView.visibleGlyphs", &json!({})).unwrap()["sections"], all);
    // Searching empties First; the others move up.
    let r = s.execute("fontView.visibleGlyphs", &json!({"query": {"search": "b"}})).unwrap();
    assert_eq!(r["sections"], json!([{"title": "Second", "at": 0}]));
    // A sort or a list filter decides the order, so there are no sections.
    let r = s.execute("fontView.visibleGlyphs", &json!({"sort": {"column": "name"}})).unwrap();
    assert!(r.get("sections").is_none(), "{r}");
    s.execute("fontView.addListFilter", &json!({"name": "L", "glyphs": ["b", "c"]})).unwrap();
    let r = s.execute("fontView.queryGlyphs", &json!({"entries": ["filters/L"]})).unwrap();
    assert_eq!(r["glyphs"], json!(["b", "c"]));
    assert!(r.get("sections").is_none(), "{r}");
}

#[test]
fn a_character_typed_into_a_list_filter_becomes_its_glyph_name() {
    // The font's own glyph named `1` keeps that word; `2` names none and becomes `two`.
    let mut s = session(font(vec![glyph("1", None, None)]));
    s.execute("fontView.addListFilter", &json!({"name": "C", "glyphs": "A é beh-ar 字 1 2 eacute"})).unwrap();
    let missing = |s: &mut Session| s.execute("fontView.listMissingGlyphs", &json!({"entry": "filters/C"})).unwrap()["missing"].clone();
    assert_eq!(missing(&mut s), json!(["A", "eacute", "beh-ar", "uni5B57", "two"]));
    s.execute("fontView.editFilter", &json!({"filter": "C", "glyphs": ["ü"]})).unwrap();
    assert_eq!(missing(&mut s), json!(["udieresis"]));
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

#[test]
fn a_side_bearing_just_below_zero_shows_as_zero() {
    let mut a = glyph("a", Some(300.0), None);
    a.layers[0].shapes = vec![Shape::Path(Path::rect(-0.4, 0.0, 300.4, 700.0))];
    let mut s = session(font(vec![a]));
    let r = s.execute("fontView.listRows", &json!({"columns": ["lsb", "rsb"]})).unwrap();
    assert_eq!(r["rows"][0]["cells"], json!(["0", "0"]));
}

/// The columns show what the spacing commands behind them set.
#[test]
fn side_bearings_are_measured_along_the_italic_angle() {
    let mut f = font(vec![glyph("a", Some(300.0), None)]);
    f.set_metric_pos("m", metric::ITALIC_ANGLE, 20.0).unwrap();
    let mut s = session(f);
    s.execute("spacing.setLeftSidebearing", &json!({"glyphs": ["a"], "value": 40})).unwrap();
    s.execute("spacing.setRightSidebearing", &json!({"glyphs": ["a"], "value": 30})).unwrap();
    let r = s.execute("fontView.listRows", &json!({"columns": ["lsb", "rsb"]})).unwrap();
    assert_eq!(r["rows"][0]["cells"], json!(["40", "30"]));
}
