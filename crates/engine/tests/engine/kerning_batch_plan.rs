//! What the kerning batch dialogs and the Kerning window's row menu work out headless: typed
//! values for several rows, batch plans from each source with dedupe and the cap, vertical pair
//! counts, row-menu items and the rows a batch preview lists.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::Font;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn query(s: &mut Session, id: &str, p: Value) -> Value {
    s.query(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// Pairs of `m01`: A V −100, T o −50, @T @o −60 (T and Tcaron in right group T, o in left group
/// o). A second master `m02` (Bold) stores V A −30. Vertical: two pairs in m01, one in m02.
fn font() -> Font {
    let mut f = Font::new("Batch");
    f.add_glyph("Tcaron", vec![], 600.0).unwrap();
    for (glyph, right, left) in [("T", Some("T"), None), ("Tcaron", Some("T"), None), ("o", None, Some("o"))] {
        let mut g = f.glyph_mut(glyph).unwrap();
        g.kern_groups.right = right.map(str::to_string);
        g.kern_groups.left = left.map(str::to_string);
    }
    let mut bold = f.masters[0].clone();
    bold.id = "m02".into();
    bold.name = "Bold".into();
    Arc::make_mut(&mut f.masters).push(bold);
    let k = Arc::make_mut(&mut f.kerning);
    k.ltr.set("m01", "A", "V", -100.0);
    k.ltr.set("m01", "T", "o", -50.0);
    k.ltr.set("m01", "@MMK_L_T", "@MMK_R_o", -60.0);
    k.ltr.set("m02", "V", "A", -30.0);
    k.vertical.set("m01", "A", "V", -10.0);
    k.vertical.set("m01", "T", "o", -20.0);
    k.vertical.set("m02", "V", "A", -5.0);
    f
}

fn session(f: Font) -> Session {
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn ltr(s: &Session, master: &str, first: &str, second: &str) -> Option<f64> {
    s.font().unwrap().kerning.ltr.get(master, first, second)
}

fn pairs(plan: &Value) -> Vec<(String, String)> {
    plan["pairs"].as_array().unwrap().iter().map(|p| (p[0].as_str().unwrap().to_string(), p[1].as_str().unwrap().to_string())).collect()
}

fn pair(l: &str, r: &str) -> (String, String) {
    (l.to_string(), r.to_string())
}

#[test]
fn a_typed_value_sets_adds_or_scales_several_pairs() {
    let mut s = session(font());
    let both = json!([{"left": "A", "right": "V"}, {"left": "T", "right": "o"}]);
    run(&mut s, "kerning.setPairs", json!({"pairs": both, "text": "*0.9"}));
    assert_eq!(ltr(&s, "m01", "A", "V"), Some(-90.0), "*0.9 on -100");
    assert_eq!(ltr(&s, "m01", "T", "o"), Some(-45.0));
    run(&mut s, "kerning.setPairs", json!({"pairs": both, "text": "+10"}));
    assert_eq!(ltr(&s, "m01", "A", "V"), Some(-80.0));
    run(&mut s, "kerning.setPairs", json!({"pairs": both, "text": " -5 "}));
    assert_eq!(ltr(&s, "m01", "A", "V"), Some(-85.0), "a leading minus adds");
    run(&mut s, "kerning.setPairs", json!({"pairs": both, "text": "=-10"}));
    assert_eq!((ltr(&s, "m01", "A", "V"), ltr(&s, "m01", "T", "o")), (Some(-10.0), Some(-10.0)));
    run(&mut s, "kerning.setPairs", json!({"pairs": both, "text": "5"}));
    assert_eq!(ltr(&s, "m01", "T", "o"), Some(5.0));

    let before = s.font().unwrap().kerning.clone();
    for bad in ["wide", "*inf", "", "=", "+1e999"] {
        assert!(s.execute("kerning.setPairs", &json!({"pairs": both, "text": bad})).is_err(), "{bad:?}");
    }
    assert!(s.execute("kerning.setPairs", &json!({"pairs": both, "text": "5", "value": 5})).is_err(), "text with value");
    assert_eq!(s.font().unwrap().kerning, before, "refused texts change nothing");
}

#[test]
fn a_batch_plan_takes_its_pairs_from_each_source_without_repeats() {
    let mut s = session(font());
    // Selected glyphs each with each; a repeated glyph counts once.
    let plan = query(&mut s, "kerning.batchPlan", json!({"kind": "autoKern", "source": "glyphs", "glyphs": ["A", "V", "A"]}));
    assert_eq!(plan["command"], "kerning.autoKern");
    assert_eq!(pairs(&plan), [pair("A", "A"), pair("A", "V"), pair("V", "A"), pair("V", "V")]);
    assert_eq!((plan["count"].as_u64(), plan["capped"].as_bool()), (Some(4), Some(false)));
    assert_eq!(plan["params"]["pairs"], plan["pairs"]);
    assert_eq!(plan["params"]["direction"], "ltr");
    assert!(plan["params"].get("masters").is_none(), "every master by default");

    // Selected glyphs with a typed list, both orders: A–V, A–A, then V–A (repeat of none) and A–A again.
    let plan = query(
        &mut s,
        "kerning.batchPlan",
        json!({"kind": "autoKern", "source": "typed", "glyphs": ["A"], "typed": "V, A V", "order": "both", "master": "m02",
               "settings": {"separation": 80, "onlyCloser": true}}),
    );
    assert_eq!(pairs(&plan), [pair("A", "V"), pair("A", "A"), pair("V", "A")]);
    assert_eq!(plan["params"]["masters"], json!(["m02"]));
    assert_eq!((plan["params"]["separation"].as_f64(), plan["params"]["onlyCloser"].as_bool()), (Some(80.0), Some(true)));
    let typed_groups = query(&mut s, "kerning.batchPlan", json!({"kind": "autoKern", "source": "typed", "glyphs": ["T"], "typed": "@o"}));
    assert_eq!(pairs(&typed_groups), [pair("T", "@o")]);

    // Filters by name, one with a space as the whole text; a repeated name and one inside a folder.
    run(&mut s, "fontView.addListFilter", json!({"name": "Round", "glyphs": ["o", "V"]}));
    run(&mut s, "fontView.addListFilter", json!({"name": "Two Words", "glyphs": ["T"]}));
    run(&mut s, "fontView.addFilterFolder", json!({"name": "Work"}));
    run(&mut s, "fontView.addListFilter", json!({"name": "Caps", "glyphs": ["A"], "folder": "Work"}));
    let mut typed =
        |text: &str| pairs(&query(&mut s, "kerning.batchPlan", json!({"kind": "autoKern", "source": "typed", "glyphs": ["A"], "typed": text})));
    assert_eq!(typed("Round, T Round @o Work/Caps"), [pair("A", "o"), pair("A", "V"), pair("A", "T"), pair("A", "@o"), pair("A", "A")]);
    assert_eq!(typed("Two Words"), [pair("A", "T")]);
    assert_eq!(typed("@o Round"), [pair("A", "@o"), pair("A", "o"), pair("A", "V")], "a list may start with a group and name a filter");
    assert_eq!(typed("@o Round"), [pair("A", "@o"), pair("A", "o")], "a group first");

    // Every stored pair over the masters, once each.
    let plan = query(&mut s, "kerning.batchPlan", json!({"kind": "autoKern", "source": "all"}));
    assert_eq!(pairs(&plan), [pair("A", "V"), pair("T", "o"), pair("@T", "@o"), pair("V", "A")]);
    // Kern to Distance reads the stored pairs by itself.
    let plan = query(&mut s, "kerning.batchPlan", json!({"kind": "kernToDistance", "settings": {"distance": 40}}));
    assert!(plan["params"].get("pairs").is_none());
    assert_eq!(plan["params"]["distance"].as_f64(), Some(40.0));

    // A pair list: its pair rows, the picked ones only; phrases are left out.
    let list = "A V\nHamburg\nT o\n";
    let plan = query(&mut s, "kerning.batchPlan", json!({"kind": "autoKern", "source": "list", "list": list}));
    assert_eq!(pairs(&plan), [pair("A", "V"), pair("T", "o")]);
    let plan = query(&mut s, "kerning.batchPlan", json!({"kind": "autoKern", "source": "list", "list": list, "selected": [2]}));
    assert_eq!(pairs(&plan), [pair("T", "o")]);

    // Remove Pairs and Vertical Kerning name no pairs.
    let plan = query(
        &mut s,
        "kerning.batchPlan",
        json!({"kind": "removeByRule", "glyphs": ["A"], "direction": "vertical", "settings": {"smallerThan": 15, "onlySelected": true}}),
    );
    assert_eq!(plan["command"], "kerning.removePairsByRule");
    assert_eq!(plan["params"], json!({"direction": "vertical", "smallerThan": 15.0, "glyphs": ["A"]}));
    let plan = query(&mut s, "kerning.batchPlan", json!({"kind": "verticalFromHorizontal", "master": "m01"}));
    assert_eq!(plan["params"], json!({"masters": ["m01"]}));

    for bad in [
        json!({"kind": "autoKern", "source": "typed", "glyphs": ["A"], "typed": "nothingNamedThis"}),
        json!({"kind": "autoKern", "source": "typed", "glyphs": ["A"], "typed": "x".repeat(10_001)}),
        json!({"kind": "autoKern", "source": "glyphs", "glyphs": ["missing"]}),
        json!({"kind": "autoKern", "direction": "vertical"}),
        json!({"kind": "autoKern", "settings": {"distance": 4}}),
        json!({"kind": "autoKern", "settings": {"round": "five"}}),
        json!({"kind": "kernToDistance"}),
        json!({"kind": "removeByRule"}),
        json!({"kind": "autoKern", "source": "list", "list": "A V\n", "selected": [3]}),
        json!({"kind": "spacing"}),
    ] {
        assert!(s.query("kerning.batchPlan", &bad).is_err(), "{bad}");
    }
}

#[test]
fn a_batch_plan_over_the_cap_keeps_the_first_pairs_and_says_so() {
    let mut f = font();
    for i in 0..100 {
        f.add_glyph(&format!("g{i:03}"), vec![], 500.0).unwrap();
    }
    let names: Vec<String> = f.glyphs.iter().map(|g| g.name.clone()).collect();
    assert!(names.len() * names.len() > 20_000);
    let mut s = session(f);
    let plan =
        query(&mut s, "kerning.batchPlan", json!({"kind": "kernToDistance", "source": "glyphs", "glyphs": names, "settings": {"distance": 20}}));
    assert_eq!((plan["count"].as_u64(), plan["capped"].as_bool()), (Some(20_000), Some(true)));
    assert_eq!(plan["params"]["pairs"].as_array().unwrap().len(), 20_000);
    assert_eq!(pairs(&plan)[0], pair(&names[0], &names[0]));
}

#[test]
fn vertical_counts_list_the_pairs_each_master_stores() {
    let mut s = session(font());
    let out = query(&mut s, "kerning.verticalCounts", json!({}));
    assert_eq!(out["total"], 3);
    assert_eq!(out["masters"][0], json!({"master": "m01", "name": out["masters"][0]["name"], "count": 2, "linked": null}));
    assert_eq!(out["masters"][1]["count"], 1);
    assert_eq!(out["masters"][1]["name"], "Bold");
}

#[test]
fn row_actions_follow_the_pressed_row_and_the_selection() {
    let mut s = session(font());
    let enabled = |out: &Value| -> Vec<String> {
        out["items"].as_array().unwrap().iter().filter(|i| i["enabled"] == true).map(|i| i["id"].as_str().unwrap().to_string()).collect()
    };
    let out = query(&mut s, "kerning.rowActions", json!({"current": {"left": "@T", "right": "o"}}));
    assert_eq!(enabled(&out), ["showAll", "renameLeft", "exception"]);
    let rename = out["items"].as_array().unwrap().iter().find(|i| i["id"] == "renameLeft").unwrap();
    assert_eq!(rename["command"], "kerning.renameGroup");
    assert_eq!(rename["params"]["from"], "T");
    assert_eq!(rename["params"]["side"], "left");

    let out =
        query(&mut s, "kerning.rowActions", json!({"current": {"left": "A", "right": "V"}, "pairs": [{"left": "A", "right": "V"}], "master": "m02"}));
    assert_eq!(enabled(&out), ["showAll", "copy", "delete", "deleteAll"]);
    let all = out["items"].as_array().unwrap().iter().find(|i| i["id"] == "deleteAll").unwrap();
    assert_eq!(all["params"], json!({"pairs": [{"left": "A", "right": "V"}], "master": "m02", "direction": "ltr", "allMasters": true}));

    let out = query(&mut s, "kerning.rowActions", json!({}));
    assert!(enabled(&out).is_empty());
    assert!(s.query("kerning.rowActions", &json!({"current": {"left": "@", "right": "V"}})).is_err());
}

#[test]
fn a_batch_preview_lists_its_changes_as_rows() {
    let mut s = session(font());
    let before = s.font().unwrap().kerning.clone();
    let out = run(&mut s, "kerning.removePairsByRule", json!({"smallerThan": 55, "masters": ["m01"], "apply": false}));
    assert_eq!(
        out["rows"],
        json!([{"left": "T", "right": "o", "master": "m01", "gap": null, "now": -50.0, "new": null, "classValue": null}]),
        "only T o is smaller than 55 in size"
    );
    assert_eq!(s.font().unwrap().kerning, before, "a preview changes nothing");
    let applied = run(&mut s, "kerning.removePairsByRule", json!({"smallerThan": 55, "masters": ["m01"]}));
    assert!(applied.get("rows").is_none(), "only previews list rows");
    assert_eq!(ltr(&s, "m01", "T", "o"), None);
}
