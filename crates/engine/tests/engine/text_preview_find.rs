//! Text Preview's find, replace and direction ranges as queries: textPreview.findMatches, replaceAll, shiftRuns,
//! setRun.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

#[test]
fn find_matches_honours_the_matching_mode_and_pattern_tokens() {
    let mut s = Session::new();
    let whole = run(&mut s, "textPreview.findMatches", json!({"text": "cat concat cat_x cat", "query": "cat", "matching": "fullWord"}));
    assert_eq!((whole["starts"].clone(), whole["length"].clone(), whole["count"].clone()), (json!([0, 17]), json!(3), json!(2)));
    let digit = run(&mut s, "textPreview.findMatches", json!({"text": "a1 b22", "query": "\\l\\d"}));
    assert_eq!(digit["starts"], json!([0, 3]));
    assert_eq!(digit["length"], 2);
    assert!(s.execute("textPreview.findMatches", &json!({"text": "a", "query": "a", "matching": "sideways"})).is_err());
}

#[test]
fn replace_all_replaces_one_or_every_match_and_moves_the_runs() {
    let mut s = Session::new();
    let runs = json!([{"start": 4, "end": 5, "direction": "rtl"}]);
    let r = run(&mut s, "textPreview.replaceAll", json!({"text": "a1b22", "query": "\\d", "replacement": "##", "runs": runs}));
    assert_eq!((r["text"].as_str(), r["replaced"].clone()), (Some("a##b####"), json!(3)));
    assert!(r["runs"].is_array());
    let r = run(&mut s, "textPreview.replaceAll", json!({"text": "a1b22", "query": "\\d", "replacement": "#", "index": 2}));
    assert_eq!(r["text"], "a1b2#");
    assert!(s.execute("textPreview.replaceAll", &json!({"text": "a1", "query": "\\d", "replacement": "#", "index": 5})).is_err());
}

#[test]
fn shift_runs_follows_an_insertion_before_the_run() {
    let mut s = Session::new();
    let r =
        run(&mut s, "textPreview.shiftRuns", json!({"old": "abcdefgh", "new": "xxabcdefgh", "runs": [{"start": 3, "end": 6, "direction": "rtl"}]}));
    assert_eq!(r["runs"], json!([{"start": 5, "end": 8, "direction": "rtl"}]));
}

#[test]
fn set_run_splits_the_range_it_cuts_into() {
    let mut s = Session::new();
    let r = run(&mut s, "textPreview.setRun", json!({"runs": [{"start": 0, "end": 10, "direction": "rtl"}], "range": [3, 5], "direction": "ltr"}));
    assert_eq!(r["runs"].as_array().unwrap().len(), 3);
    let r = run(&mut s, "textPreview.setRun", json!({"runs": r["runs"].clone(), "range": [0, 10], "direction": "default"}));
    assert_eq!(r["runs"], json!([]));
}
