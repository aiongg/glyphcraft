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
