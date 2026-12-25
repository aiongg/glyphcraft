//! The Sample Strings settings headless: the built-in groups, adding, removing and setting groups, the limits, and
//! a refused command that changes nothing.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::sample_strings::{MAX_GROUPS, MAX_NAME_CHARS, MAX_STRING_BYTES, MAX_STRINGS, default_groups};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn listed(s: &mut Session) -> Vec<Value> {
    s.query("settings.listSampleStrings", &json!({})).unwrap()["groups"].as_array().unwrap().clone()
}

fn count(s: &mut Session) -> usize {
    listed(s).iter().map(|g| g["strings"].as_array().unwrap().len()).sum()
}

#[test]
fn defaults_then_add_set_remove_and_reset() {
    let mut s = Session::with_document();
    let r = s.query("settings.listSampleStrings", &json!({})).unwrap();
    assert_eq!(r["builtIn"], json!(true));
    let n = default_groups().len();
    assert_eq!(r["groups"].as_array().unwrap().len(), n);

    let r = run(&mut s, "settings.addSampleStringGroup", json!({"name": "Mine", "strings": ["abc"]}));
    assert_eq!(r["group"], json!(n), "the new group is the one to show");
    run(&mut s, "settings.setSampleStrings", json!({"group": "Mine", "strings": ["x", "y"]}));
    assert_eq!(listed(&mut s).last().unwrap()["strings"], json!(["x", "y"]));
    assert_eq!(s.query("settings.listSampleStrings", &json!({})).unwrap()["builtIn"], json!(false));
    assert_eq!(run(&mut s, "settings.get", json!({"id": "sampleStrings.groups"}))["value"].as_array().unwrap().len(), n + 1);

    let r = run(&mut s, "settings.removeSampleStringGroup", json!({"group": n}));
    assert_eq!(r["group"], json!(n - 1), "the last group takes the removed one's place");
    assert_eq!(listed(&mut s).len(), n);

    run(&mut s, "settings.addSampleStringGroup", json!({}));
    assert_eq!(listed(&mut s).last().unwrap()["name"], json!("New Group"));
    let r = run(&mut s, "settings.resetSampleStrings", json!({}));
    assert_eq!(r["group"], json!(0));
    assert_eq!(s.query("settings.listSampleStrings", &json!({})).unwrap()["builtIn"], json!(true));
    assert_eq!(listed(&mut s).len(), n);
}

#[test]
fn a_group_is_renamed_and_keeps_its_strings() {
    let mut s = Session::with_document();
    let before = listed(&mut s);
    let r = run(&mut s, "settings.renameSampleStringGroup", json!({"group": 1, "name": "Mine"}));
    assert_eq!(r["group"], json!(1));
    assert_eq!(listed(&mut s)[1], json!({"name": "Mine", "strings": before[1]["strings"]}));
    let renamed = listed(&mut s);
    for p in [
        json!({"group": 1}),
        json!({"group": 1, "name": "  "}),
        json!({"group": 1, "name": "n".repeat(MAX_NAME_CHARS + 1)}),
        json!({"group": 99, "name": "Other"}),
    ] {
        assert!(s.execute("settings.renameSampleStringGroup", &p).is_err(), "{p}");
    }
    assert_eq!(listed(&mut s), renamed);
}

#[test]
fn no_two_groups_share_a_name() {
    let mut s = Session::with_document();
    let n = default_groups().len();
    for _ in 0..3 {
        run(&mut s, "settings.addSampleStringGroup", json!({}));
    }
    let names: Vec<Value> = listed(&mut s).iter().skip(n).map(|g| g["name"].clone()).collect();
    assert_eq!(names, [json!("New Group"), json!("New Group 2"), json!("New Group 3")]);
    let before = listed(&mut s);
    assert!(s.execute("settings.addSampleStringGroup", &json!({"name": "New Group 2"})).is_err());
    assert!(s.execute("settings.renameSampleStringGroup", &json!({"group": n, "name": "New Group 3"})).is_err());
    assert_eq!(listed(&mut s), before);
    run(&mut s, "settings.renameSampleStringGroup", json!({"group": n, "name": "New Group"}));
}

#[test]
fn limits_hold_and_a_refused_command_changes_nothing() {
    let mut s = Session::with_document();
    let before = listed(&mut s);
    let long = "a".repeat(MAX_STRING_BYTES + 1);
    for (id, p) in [
        ("settings.addSampleStringGroup", json!({"name": "  "})),
        ("settings.addSampleStringGroup", json!({"name": "n".repeat(MAX_NAME_CHARS + 1)})),
        ("settings.addSampleStringGroup", json!({"strings": [long.clone()]})),
        ("settings.addSampleStringGroup", json!({"strings": [1]})),
        ("settings.setSampleStrings", json!({"group": 0, "strings": [long]})),
        ("settings.setSampleStrings", json!({"group": 0})),
        ("settings.setSampleStrings", json!({"group": 99, "strings": []})),
        ("settings.setSampleStrings", json!({"group": "No such", "strings": []})),
        ("settings.removeSampleStringGroup", json!({"group": 99})),
        ("settings.removeSampleStringGroup", json!({})),
    ] {
        assert!(s.execute(id, &p).is_err(), "{id} {p}");
    }
    assert_eq!(listed(&mut s), before);

    // The string limit is shared by all groups.
    run(&mut s, "settings.addSampleStringGroup", json!({"name": "Big"}));
    let room = MAX_STRINGS - count(&mut s);
    let too_many: Vec<String> = (0..=room).map(|i| format!("s{i}")).collect();
    let err = s.execute("settings.setSampleStrings", &json!({"group": "Big", "strings": too_many})).unwrap_err().to_string();
    assert!(err.contains("more fit"), "{err}");
    let fits: Vec<String> = (0..room).map(|i| format!("s{i}")).collect();
    run(&mut s, "settings.setSampleStrings", json!({"group": "Big", "strings": fits}));
    assert!(s.execute("settings.addSampleStringGroup", &json!({"strings": ["one more"]})).is_err(), "no string left");
}

#[test]
fn at_most_256_groups() {
    let mut s = Session::with_document();
    run(&mut s, "settings.resetSampleStrings", json!({}));
    while listed(&mut s).len() < MAX_GROUPS {
        run(&mut s, "settings.addSampleStringGroup", json!({}));
    }
    assert!(s.execute("settings.addSampleStringGroup", &json!({})).is_err(), "no group left");
    assert_eq!(listed(&mut s).len(), MAX_GROUPS);
}
