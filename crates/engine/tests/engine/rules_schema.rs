//! `rules.schema` lists every rule property once with comparisons that the compiler reads; `rules.apply` edits a tree.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

#[test]
fn an_edit_gives_a_new_tree_and_a_bad_one_is_refused() {
    let mut s = Session::new();
    let tree = json!({"all": [{"property": "glyphName", "op": "contains", "value": "a"}]});
    let r = run(&mut s, "rules.apply", json!({"tree": tree, "edit": {"op": "setProperty", "path": [0], "property": "countOfPaths"}}));
    assert_eq!(r["tree"]["all"][0], json!({"property": "countOfPaths", "op": "==", "value": 0}));
    assert!(r.get("problem").is_none());
    let r = run(&mut s, "rules.apply", json!({"tree": tree, "edit": {"op": "setOp", "path": [0], "comparison": "matches"}}));
    assert_eq!(r["tree"]["all"][0]["op"], "matches");
    let r = run(&mut s, "rules.apply", json!({"tree": r["tree"], "edit": {"op": "setValue", "path": [0], "value": "("}}));
    assert!(r["problem"].is_string(), "a half-typed expression is kept, with the problem named: {r}");
    let err = s.execute("rules.apply", &json!({"tree": tree, "edit": {"op": "remove", "path": [4]}})).unwrap_err().to_string();
    assert!(err.contains("no node"), "{err}");
}
