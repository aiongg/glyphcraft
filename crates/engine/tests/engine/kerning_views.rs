//! The kerning review views as queries: the Kerning Pairs Preview's rows and order, the Kerning
//! Groups Editor's groups, members and group-pair combinations, and the Pairs & Phrases rows with
//! stored values and an auto-kerning proposal.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::Font;
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn query(s: &mut Session, id: &str, p: Value) -> Value {
    s.query(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn set(f: &mut Font, master: &str, first: &str, second: &str, value: f64) {
    Arc::make_mut(&mut f.kerning).ltr.set(master, first, second, value);
}

/// Groups: right group T (T, Tcaron), left group o (o, oacute), right group A, left group V.
/// Pairs of `m01` in stored order: @T–@o −60, T–oacute −20, A–V −80, @A–@V −50, V–A −80.
fn session() -> Session {
    let mut f = Font::new("Kern");
    f.add_glyph("Tcaron", vec![], 600.0).unwrap();
    f.add_glyph("oacute", vec![], 500.0).unwrap();
    for (glyph, right, left) in [
        ("T", Some("T"), None),
        ("Tcaron", Some("T"), None),
        ("o", None, Some("o")),
        ("oacute", None, Some("o")),
        ("A", Some("A"), None),
        ("V", None, Some("V")),
    ] {
        let mut g = f.glyph_mut(glyph).unwrap();
        g.kern_groups.right = right.map(str::to_string);
        g.kern_groups.left = left.map(str::to_string);
    }
    set(&mut f, "m01", "@MMK_L_T", "@MMK_R_o", -60.0);
    set(&mut f, "m01", "T", "oacute", -20.0);
    set(&mut f, "m01", "A", "V", -80.0);
    set(&mut f, "m01", "@MMK_L_A", "@MMK_R_V", -50.0);
    set(&mut f, "m01", "V", "A", -80.0);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn indices(out: &Value, key: &str) -> Vec<u64> {
    out[key].as_array().unwrap().iter().map(|r| r["index"].as_u64().unwrap()).collect()
}

#[test]
fn kerning_pairs_preview_lists_the_pairs_of_kerning_list_pairs_in_its_order() {
    let mut s = session();
    let listed = query(&mut s, "kerning.listPairs", json!({}));
    let stored = query(&mut s, "kerning.pairsPreview", json!({"order": "stored"}));
    assert_eq!(indices(&stored, "rows"), indices(&listed, "pairs"), "stored order is the order kerning.listPairs lists");
    for (a, b) in stored["rows"].as_array().unwrap().iter().zip(listed["pairs"].as_array().unwrap()) {
        assert_eq!((&a["left"], &a["right"], &a["value"]), (&b["left"], &b["right"], &b["value"]));
    }

    // A group side is drawn by its first member on the side facing the pair.
    let first = query(&mut s, "kerning.pairsPreview", json!({}));
    assert_eq!(first["order"], "first");
    assert_eq!(indices(&first, "rows"), [2, 3, 0, 1, 4], "by first drawn glyph, then second, then stored order");
    assert_eq!((&first["rows"][2]["left"], &first["rows"][2]["first"], &first["rows"][2]["second"]), (&json!("@T"), &json!("T"), &json!("o")));
    assert!(first["widths"]["T"].is_number() && first["widths"]["oacute"] == json!(500.0));
    assert_eq!(first["total"], 5);

    let value = query(&mut s, "kerning.pairsPreview", json!({"order": "value"}));
    assert_eq!(indices(&value, "rows"), [2, 4, 0, 3, 1], "largest value first, ties in stored order");
    let second = query(&mut s, "kerning.pairsPreview", json!({"order": "second"}));
    assert_eq!(indices(&second, "rows"), [4, 2, 3, 0, 1]);

    // A glyph lists the pairs naming it or its group; a range pages; select and jump find rows.
    let oacute = query(&mut s, "kerning.pairsPreview", json!({"glyph": "oacute"}));
    assert_eq!(indices(&oacute, "rows"), [0, 1]);
    let page =
        query(&mut s, "kerning.pairsPreview", json!({"range": {"start": 1, "count": 2}, "select": {"left": "T", "right": "oacute"}, "jump": "V"}));
    assert_eq!((indices(&page, "rows"), &page["total"], &page["count"]), (vec![3, 0], &json!(5), &json!(2)));
    assert_eq!((&page["selected"], &page["jumpTo"]), (&json!(3), &json!(4)));

    // Against the values it opened with, a different value and a new pair are changed.
    let since = json!([{"left": "@T", "right": "@o", "value": -60}, {"left": "T", "right": "oacute", "value": -10}]);
    let marked = query(&mut s, "kerning.pairsPreview", json!({"order": "stored", "since": since}));
    let rows = marked["rows"].as_array().unwrap();
    assert_eq!((&rows[0]["changed"], &rows[0]["was"]), (&json!(false), &Value::Null));
    assert_eq!((&rows[1]["changed"], &rows[1]["was"]), (&json!(true), &json!(-10.0)));
    assert_eq!((&rows[2]["changed"], &rows[2]["was"]), (&json!(true), &Value::Null), "a pair new since");

    assert!(s.query("kerning.pairsPreview", &json!({"order": "left"})).is_err());
    assert!(s.query("kerning.pairsPreview", &json!({"glyph": "nope"})).is_err());
    assert!(s.query("kerning.pairsPreview", &json!({"jump": "ab"})).is_err());
}

#[test]
fn kerning_groups_editor_lists_groups_members_and_the_combinations_of_a_group_pair() {
    let mut s = session();
    let left = query(&mut s, "kerning.groupsEditor", json!({"group": "o"}));
    assert_eq!(left["side"], "left");
    assert_eq!(left["members"], json!(["o", "oacute"]));
    assert_eq!(left["stacked"][1], json!({"name": "oacute", "offset": 0.0, "width": 500.0}), "a left group aligns on the origin");
    assert!(left["groups"].as_array().unwrap().contains(&json!({"name": "o", "count": 2})));
    assert_eq!(left["isNew"], false);

    // A group only the right side has picks that side; a right group aligns on the advance width.
    let right = query(&mut s, "kerning.groupsEditor", json!({"group": "T"}));
    assert_eq!((&right["side"], &right["members"]), (&json!("right"), &json!(["T", "Tcaron"])));
    assert_eq!(right["stacked"][1], json!({"name": "Tcaron", "offset": -600.0, "width": 600.0}));
    let new = query(&mut s, "kerning.groupsEditor", json!({"group": "round", "side": "right"}));
    assert_eq!((&new["isNew"], &new["members"]), (&json!(true), &json!([])));

    // The group pair expands to every member combination, each with the pair that applies.
    let out = query(&mut s, "kerning.groupsEditor", json!({"pair": {"left": "@T", "right": "@o"}}));
    let c = &out["combinations"];
    assert_eq!((&c["count"], &c["listed"]), (&json!(4), &json!(true)));
    let rows: Vec<(String, String, f64, Value, Value)> = c["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["first"].as_str().unwrap().into(),
                r["second"].as_str().unwrap().into(),
                r["value"].as_f64().unwrap(),
                r["pair"].clone(),
                r["step"].clone(),
            )
        })
        .collect();
    let group = json!({"left": "@T", "right": "@o"});
    assert_eq!(
        rows,
        vec![
            ("T".into(), "o".into(), -60.0, group.clone(), json!("groupGroup")),
            ("T".into(), "oacute".into(), -20.0, json!({"left": "T", "right": "oacute"}), json!("glyphGlyph")),
            ("Tcaron".into(), "o".into(), -60.0, group.clone(), json!("groupGroup")),
            ("Tcaron".into(), "oacute".into(), -60.0, group, json!("groupGroup")),
        ]
    );
    assert!(s.query("kerning.groupsEditor", &json!({"pair": {"left": "nope", "right": "@o"}})).is_err());
    assert!(s.query("kerning.groupsEditor", &json!({"side": "middle"})).is_err());
}

#[test]
fn kerning_review_rows_show_stored_values_and_the_proposal_under_review() {
    let mut s = Session::with_document();
    for (glyph, x0, x1, width) in [("n", 60.0, 440.0, 500.0), ("i", 20.0, 80.0, 100.0)] {
        s.execute("path.addPath", &json!({"glyph": glyph, "nodes": rect(x0, 0.0, x1, 500.0)})).unwrap();
        s.execute("spacing.setWidth", &json!({"glyphs": [glyph], "value": width})).unwrap();
    }
    s.execute("kerning.setPair", &json!({"left": "n", "right": "i", "value": 10})).unwrap();
    let before = s.doc().unwrap().font.clone();
    let text = "# work\nn i\nn zzz\nnnonnon\ni n\n";

    let out = query(&mut s, "kerning.reviewRows", json!({"text": text}));
    assert_eq!((&out["source"], &out["count"], &out["proposal"]), (&json!("text"), &json!(4), &Value::Null));
    let rows = out["rows"].as_array().unwrap();
    assert_eq!((&rows[0]["left"], &rows[0]["right"], &rows[0]["value"], &rows[0]["line"]), (&json!("n"), &json!("i"), &json!(10.0), &json!(2)));
    assert!(rows[1]["error"].as_str().unwrap().contains("zzz"), "{}", rows[1]);
    assert_eq!((&rows[2]["pair"], &rows[2]["value"]), (&json!(false), &Value::Null), "a phrase row");
    assert_eq!(rows[3]["value"], Value::Null, "an unkerned pair");

    // n i has less white than n n, so it is loosened, proposed over the stored 10.
    let out = query(&mut s, "kerning.reviewRows", json!({"text": text, "propose": {"keepExisting": false}}));
    let rows = out["rows"].as_array().unwrap();
    assert_eq!(rows[0]["value"], json!(10.0));
    assert_eq!(rows[0]["proposed"]["previous"], json!(10.0), "{}", rows[0]);
    let looser = s.execute("kerning.autoKern", &json!({"pairs": [["n", "i"]], "keepExisting": false, "apply": false})).unwrap();
    assert_eq!(rows[0]["proposed"]["value"], looser["pairs"][0]["value"], "the command's own value");
    assert!(rows[0]["proposed"]["value"].as_f64().unwrap() > 0.0);
    assert!(rows[3]["proposed"].is_object() && rows[2].get("proposed").is_none());
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().font), "a proposal stores nothing");

    // The proposal covers only the rows given.
    let only = query(&mut s, "kerning.reviewRows", json!({"text": text, "propose": true, "rows": [3]}));
    assert!(only["rows"][0].get("proposed").is_none() && only["rows"][3]["proposed"].is_object());

    let builtin = query(&mut s, "kerning.reviewRows", json!({"list": "phrases"}));
    assert_eq!(builtin["source"], "builtin");
    assert!(builtin["rows"].as_array().unwrap().iter().all(|r| r["pair"] == json!(false)));
    assert!(s.query("kerning.reviewRows", &json!({"text": "nnonnon", "propose": true})).is_err(), "no pair row to propose for");
    assert!(s.query("kerning.reviewRows", &json!({"text": text, "propose": {"apply": true}})).is_err());
}

#[test]
fn kerning_review_rows_show_the_spelling_of_a_pair_that_applies() {
    let mut s = session();
    // A second spelling of @T @o, stored later, never applies.
    s.edit("spelling", |f| {
        set(f, "m01", "public.kern1.T", "public.kern2.o", -10.0);
        Ok(())
    })
    .unwrap();
    let listed = query(&mut s, "kerning.listPairs", json!({}));
    assert_eq!(listed["pairs"].as_array().unwrap().iter().filter(|p| p["left"] == "@T" && p["right"] == "@o").count(), 2, "{listed}");
    let applies = query(&mut s, "kerning.getPair", json!({"left": "Tcaron", "right": "o"}));
    assert_eq!(applies["value"], json!(-60.0), "{applies}");
    let out = query(&mut s, "kerning.reviewRows", json!({"text": "@T @o\n"}));
    assert_eq!(out["rows"][0]["value"], json!(-60.0), "{out}");
}

/// `session()` with top and bottom groups and, for the groups T and o, a different value in each
/// direction. Right to left, the first side takes a left group and the second a right group.
fn directions() -> Session {
    let mut f = Font::new("Kern");
    f.add_glyph("Tcaron", vec![], 600.0).unwrap();
    f.add_glyph("oacute", vec![], 500.0).unwrap();
    for (glyph, right, left, bottom, top) in [
        ("T", Some("T"), None, Some("T"), None),
        ("Tcaron", Some("T"), None, Some("T"), None),
        ("o", Some("o"), Some("o"), None, Some("o")),
        ("oacute", Some("o"), Some("o"), None, Some("o")),
        ("V", None, Some("T"), None, None),
    ] {
        let mut g = f.glyph_mut(glyph).unwrap();
        g.kern_groups.right = right.map(str::to_string);
        g.kern_groups.left = left.map(str::to_string);
        g.kern_groups.bottom = bottom.map(str::to_string);
        g.kern_groups.top = top.map(str::to_string);
    }
    f.glyph_mut("oacute").unwrap().layers[0].info.vert_width = Some(700.0);
    f.glyph_mut("oacute").unwrap().layers[0].info.vert_origin = Some(50.0);
    let k = Arc::make_mut(&mut f.kerning);
    k.ltr.set("m01", "@MMK_L_T", "@MMK_R_o", -60.0);
    k.rtl.set("m01", "@MMK_R_T", "@MMK_L_o", -40.0);
    k.vertical.set("m01", "@MMK_T_T", "@MMK_B_o", -30.0);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

#[test]
fn the_review_queries_use_the_table_and_group_sides_of_their_direction() {
    let mut s = directions();
    for (direction, value, firsts) in [("ltr", -60.0, ["T", "Tcaron"]), ("rtl", -40.0, ["V", ""]), ("vertical", -30.0, ["T", "Tcaron"])] {
        let preview = query(&mut s, "kerning.pairsPreview", json!({"direction": direction}));
        assert_eq!((&preview["total"], &preview["rows"][0]["value"]), (&json!(1), &json!(value)), "{direction}");
        assert_eq!(preview["rows"][0]["first"], firsts[0], "{direction}: drawn by the group on the facing side");
        assert_eq!(preview.get("heights").is_some(), direction == "vertical");

        let editor = query(&mut s, "kerning.groupsEditor", json!({"direction": direction, "pair": {"left": "@T", "right": "@o"}}));
        let rows = editor["combinations"]["rows"].as_array().unwrap();
        let lefts: Vec<&str> = firsts.into_iter().filter(|g| !g.is_empty()).collect();
        assert_eq!(rows.len(), lefts.len() * 2, "{direction}");
        assert!(rows.iter().all(|r| r["value"] == json!(value)), "{direction}: {rows:?}");

        let review = query(&mut s, "kerning.reviewRows", json!({"direction": direction, "text": "@T @o"}));
        assert_eq!(review["rows"][0]["value"], json!(value), "{direction}");
        let glyph = query(&mut s, "kerning.pairsPreview", json!({"direction": direction, "glyph": firsts[0]}));
        assert_eq!(glyph["total"], 1, "{direction}");
    }
    let refused = s.query("kerning.reviewRows", &json!({"direction": "vertical", "text": "@T @o", "propose": true}));
    assert!(refused.unwrap_err().to_string().contains("side by side"));
    assert!(s.query("kerning.pairsPreview", &json!({"direction": "up"})).is_err());
}

#[test]
fn a_bottom_or_top_group_is_stacked_by_its_vertical_advance() {
    let mut s = directions();
    let top = query(&mut s, "kerning.groupsEditor", json!({"direction": "vertical", "group": "o"}));
    assert_eq!((&top["side"], &top["members"]), (&json!("top"), &json!(["o", "oacute"])));
    let ascender = top["ascender"].as_f64().unwrap();
    let descender = top["descender"].as_f64().unwrap();
    let stacked = top["stacked"].as_array().unwrap();
    assert_eq!((stacked[0]["offset"].as_f64(), stacked[0]["height"].as_f64()), (Some(-ascender), Some(ascender - descender)));
    assert_eq!((stacked[1]["offset"].as_f64(), stacked[1]["height"].as_f64()), (Some(50.0 - ascender), Some(700.0)));

    let bottom = query(&mut s, "kerning.groupsEditor", json!({"side": "bottom", "group": "T"}));
    assert_eq!(bottom["members"], json!(["T", "Tcaron"]));
    assert_eq!(bottom["stacked"][0]["offset"].as_f64(), Some(-descender), "the bottom of the advance on the line");
}

#[test]
fn a_step_goes_to_the_next_member_of_the_facing_group_and_wraps() {
    let mut s = directions();
    let step = |s: &mut Session, p: Value| query(s, "kerning.nextGroupMember", p);
    let next = step(&mut s, json!({"left": "T", "right": "oacute", "side": "right"}));
    assert_eq!((&next["left"], &next["right"], &next["index"], &next["count"]), (&json!("T"), &json!("o"), &json!(0), &json!(2)));
    let back = step(&mut s, json!({"left": "T", "right": "o", "side": "left", "step": "previous"}));
    assert_eq!((&back["left"], &back["right"]), (&json!("Tcaron"), &json!("o")));
    let alone = step(&mut s, json!({"left": "V", "right": "o", "side": "left", "direction": "rtl"}));
    assert_eq!((&alone["left"], &alone["count"]), (&json!("V"), &json!(1)), "a group of one stays");
    let top = step(&mut s, json!({"left": "T", "right": "o", "side": "right", "direction": "vertical"}));
    assert_eq!((&top["right"], &top["group"]), (&json!("oacute"), &json!("o")));
    for bad in [json!({"left": "V", "right": "o", "side": "left"}), json!({"left": "T", "right": "nope", "side": "left"})] {
        assert!(s.query("kerning.nextGroupMember", &bad).is_err(), "{bad}");
    }
}
