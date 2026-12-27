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
