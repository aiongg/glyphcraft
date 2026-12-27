//! `audit.listResults`, `audit.revealPlan` and `audit.profileDraft` (H11.audit.1): fixtures are
//! built in code.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

const COINCIDENT: &str = "check.outlines.coincidentPoints";
const SLANTED: &str = "check.outlines.almostOrthogonalLine";
/// A square whose nodes 1 and 2 lie on one another at (100, 0).
const DOUBLED: &[(f64, f64)] = &[(0.0, 0.0), (100.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)];
/// A box whose bottom edge is 0.23° off horizontal.
const TILTED: &[(f64, f64)] = &[(0.0, 0.0), (500.0, 2.0), (500.0, 700.0), (0.0, 700.0)];

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn add(s: &mut Session, glyph: &str, points: &[(f64, f64)]) {
    let nodes: Vec<Value> = points.iter().map(|&(x, y)| json!({"x": x, "y": y})).collect();
    run(s, "path.addPath", json!({"glyph": glyph, "nodes": nodes, "closed": true}));
}

/// The ids of the report's results that `keep` accepts, in report order.
fn ids_where(report: &Value, keep: impl Fn(&Value) -> bool) -> Vec<Value> {
    report["results"].as_array().unwrap().iter().filter(|r| keep(r)).map(|r| r["id"].clone()).collect()
}

/// Every listed id, in list order.
fn listed(listing: &Value) -> Vec<Value> {
    listing["groups"].as_array().unwrap().iter().flat_map(|g| g["items"].as_array().unwrap().clone()).collect()
}

#[test]
fn listing_groups_the_kept_run_by_glyph() {
    let mut s = Session::with_document();
    add(&mut s, "A", DOUBLED);
    add(&mut s, "B", &[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);
    add(&mut s, "C", DOUBLED);
    let report = run(&mut s, "audit.run", json!({"checks": [COINCIDENT]}));
    let a = ids_where(&report, |r| r["location"]["glyph"] == "A");
    let c = ids_where(&report, |r| r["location"]["glyph"] == "C");
    assert_eq!((a.len(), c.len()), (1, 1));

    let l = run(&mut s, "audit.listResults", json!({"groupBy": "glyph"}));
    assert_eq!(l["runId"], report["runId"]);
    assert_eq!(l["groupBy"], "glyph");
    assert_eq!(l["groups"], json!([{"key": "glyph:A", "name": "A", "items": a}, {"key": "glyph:C", "name": "C", "items": c}]));
    assert_eq!(l["counts"]["listed"], 2);
    assert_eq!(l["counts"]["groups"], 2);
    assert_eq!(l["counts"]["warn"], 2);

    // A report passed in lists the same way; grouped by check, the group is named by the check.
    let by_check = run(&mut s, "audit.listResults", json!({"report": report, "groupBy": "check"}));
    assert_eq!(by_check["groups"].as_array().unwrap().len(), 1);
    assert_eq!(by_check["groups"][0]["key"], format!("check:{COINCIDENT}"));
    assert!(!by_check["groups"][0]["name"].as_str().unwrap().is_empty());
    assert_eq!(listed(&by_check).len(), 2);

    // The glyph and search filters.
    assert_eq!(listed(&run(&mut s, "audit.listResults", json!({"filter": {"glyph": "C"}}))), c);
    assert_eq!(run(&mut s, "audit.listResults", json!({"filter": {"text": "COINCIDENT"}}))["counts"]["listed"], 2);
    assert_eq!(run(&mut s, "audit.listResults", json!({"filter": {"text": "no such words"}}))["counts"]["listed"], 0);
    assert_eq!(run(&mut s, "audit.listResults", json!({"filter": {"severity": "fail"}}))["counts"]["listed"], 0);
    assert_eq!(run(&mut s, "audit.listResults", json!({"filter": {"groups": ["kerning"]}}))["counts"]["listed"], 0);

    for bad in [
        json!({"groupBy": "layer"}),
        json!({"filter": {"groups": ["nope"]}}),
        json!({"filter": {"severity": "bad"}}),
        json!({"filter": 3}),
        json!({"report": {"results": []}, "runId": "run1"}),
        json!({"report": {}}),
        json!({"runId": "not-this-run"}),
    ] {
        assert!(s.execute("audit.listResults", &bad).is_err(), "{bad}");
    }
}

#[test]
fn listing_filters_fixable_and_ignored_results() {
    let mut s = Session::with_document();
    add(&mut s, "A", DOUBLED);
    add(&mut s, "D", TILTED);
    let report = run(&mut s, "audit.run", json!({"checks": [COINCIDENT, SLANTED]}));
    let fixable = ids_where(&report, |r| r["fix"]["available"] == true);
    let other = ids_where(&report, |r| r["fix"]["available"] != true);
    assert!(!fixable.is_empty() && !other.is_empty(), "{report}");

    let l = run(&mut s, "audit.listResults", json!({"filter": {"fixable": true}, "groupBy": "severity"}));
    assert_eq!(l["groups"], json!([{"key": "severity:warn", "name": "warn", "items": fixable}]));
    assert_eq!(l["counts"]["fixable"], fixable.len());
    assert_eq!(l["counts"]["results"], fixable.len() + other.len());
    assert_eq!(listed(&run(&mut s, "audit.listResults", json!({"filter": {"fixable": false}}))), other);

    // A result on the ignore list is listed only when the filter asks for ignored results.
    let ignored = other[0].clone();
    run(&mut s, "audit.ignoreIssue", json!({"result": ignored}));
    let l = run(&mut s, "audit.listResults", json!({}));
    assert!(!listed(&l).contains(&ignored));
    let l = run(&mut s, "audit.listResults", json!({"filter": {"ignored": true}}));
    assert!(listed(&l).contains(&ignored));
    assert_eq!(l["counts"]["ignored"], 1);
}

#[test]
fn reveal_plan_selects_the_nodes_of_an_outline_issue_with_room_around_them() {
    let mut s = Session::with_document();
    add(&mut s, "B", DOUBLED);
    let report = run(&mut s, "audit.run", json!({"checks": [COINCIDENT]}));
    let id = report["results"][0]["id"].clone();
    let master = s.font().unwrap().default_master().unwrap().id.clone();
    let doc = s.doc().unwrap().id;

    let plan = run(&mut s, "audit.revealPlan", json!({"result": id}));
    assert_eq!(plan["kind"], "glyph");
    assert_eq!(plan["glyph"], "B");
    assert_eq!(plan["layer"], json!(master));
    assert_eq!(plan["document"], json!(doc));
    assert_eq!(plan["documentIndex"], 0);
    assert_eq!(plan["runId"], report["runId"]);
    assert_eq!(plan["stale"], false);
    assert_eq!(plan["selection"], json!({"nodes": [[0, 1], [0, 2]], "shapes": []}));
    // The result is a point: the rect is the smallest one, 200 units each way, centred on it.
    assert_eq!(plan["rect"], json!([0.0, -100.0, 200.0, 200.0]));

    // Once the glyph changes, the result is stale: the plan opens the layer but selects nothing.
    add(&mut s, "B", &[(300.0, 0.0), (400.0, 0.0), (400.0, 100.0), (300.0, 100.0)]);
    let plan = run(&mut s, "audit.revealPlan", json!({"result": id}));
    assert_eq!(plan["stale"], true);
    assert_eq!(plan["layer"], json!(master));
    assert_eq!(plan["selection"], Value::Null);
    assert_eq!(plan["rect"], Value::Null);

    assert!(s.execute("audit.revealPlan", &json!({"result": "r9999"})).is_err());
    assert!(s.execute("audit.revealPlan", &json!({"result": id, "runId": "not-this-run"})).is_err());
    assert!(s.execute("audit.revealPlan", &json!({})).is_err());
}

#[test]
fn profile_draft_opens_built_ins_read_only_and_duplicates_under_a_free_id() {
    let mut s = Session::with_document();
    let d = run(&mut s, "audit.profileDraft", json!({}));
    assert_eq!(d["profile"], "universal");
    assert_eq!(d["readOnly"], true);
    assert_eq!(d["original"], Value::Null);
    assert_eq!(d["saveParams"]["include"], json!(["universal"]));
    assert_eq!(d["saveParams"]["store"], "user");

    let copy = run(&mut s, "audit.profileDraft", json!({"profile": "universal", "duplicate": true}));
    assert_eq!(copy["profile"], "universal-copy");
    assert_eq!(copy["readOnly"], false);
    assert_eq!(copy["saveParams"]["profile"], "universal-copy");
    assert_eq!(copy["saveParams"]["label"], "universal Copy");
    // The draft's parameters store it as they are.
    run(&mut s, "audit.profile.save", copy["saveParams"].clone());

    let saved = run(&mut s, "audit.profileDraft", json!({"profile": "universal-copy"}));
    assert_eq!(saved["readOnly"], false);
    assert_eq!(saved["original"], json!({"id": "universal-copy", "store": "user"}));
    assert_eq!(saved["saveParams"]["include"], json!(["universal"]));
    let again = run(&mut s, "audit.profileDraft", json!({"profile": "universal", "duplicate": true}));
    assert_eq!(again["profile"], "universal-copy-2");

    assert!(s.execute("audit.profileDraft", &json!({"profile": "no-such-profile"})).is_err());
}

/// 13.1.2: the letter that is open is checked by naming its layer, also in a font with several masters.
#[test]
fn a_slightly_slanted_line_is_reported_on_a_named_layer_of_several_masters() {
    let mut s = Session::with_document();
    add(&mut s, "A", TILTED);
    let mut font = (*s.font().unwrap()).clone();
    let mut masters = (*font.masters).clone();
    let mut bold = masters[0].clone();
    bold.id = "m02".into();
    masters.push(bold);
    font.masters = Arc::new(masters);
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    let layer = s.font().unwrap().glyph("A").unwrap().layers[0].id.clone();
    let of = |s: &mut Session, params: Value| run(s, "audit.run", params)["results"].as_array().unwrap().len();
    assert_eq!(of(&mut s, json!({"checks": [SLANTED], "layers": [layer]})), 1);
    assert_eq!(of(&mut s, json!({"checks": [SLANTED]})), 0, "a run over the whole font leaves it out");

    let id = run(&mut s, "audit.start", json!({"checks": [SLANTED], "layers": [layer]}))["runId"].clone();
    let steps = (0..9).map(|_| run(&mut s, "audit.step", json!({"runId": id, "budget": 1000})));
    let staged = steps.into_iter().find(|out| out["finished"] == true).unwrap();
    assert_eq!(staged["report"]["results"].as_array().unwrap().len(), 1);
}
