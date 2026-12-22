//! `rules.schema` lists every rule property once with comparisons that the compiler reads; `rules.apply` edits a tree.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

#[test]
fn the_schema_lists_every_property_once_with_ops_and_a_default_the_filter_reads() {
    let mut s = Session::new();
    let schema = run(&mut s, "rules.schema", json!({}));
    let props = schema["properties"].as_array().unwrap();
    assert_eq!(props.len(), glyphcraft_glyphquery::Property::ALL.len());
    let mut keys: Vec<&str> = props.iter().map(|p| p["key"].as_str().unwrap()).collect();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), props.len(), "each property once");
    for p in props {
        let op = p["ops"][0]["key"].as_str().unwrap();
        let tree = json!({"all": [{"property": p["key"], "op": op, "value": p["default"]}]});
        // The text defaults of Custom (a predicate) and Contains Component (a glyph name) are empty until typed.
        if p["key"] != "custom" && p["key"] != "containsComponent" {
            glyphcraft_glyphquery::RuleTree::from_json(&tree).unwrap_or_else(|e| panic!("{}: {e}", p["key"]));
        }
    }
    assert_eq!(schema["limits"]["depth"], 16);
    assert_eq!(schema["groupOps"].as_array().unwrap().len(), 3);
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
