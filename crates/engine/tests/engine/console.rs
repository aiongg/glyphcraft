//! `console.parse` and `console.complete`: the Command Console's input line as queries.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::Font;
use serde_json::{Value, json};

fn session() -> Session {
    let mut s = Session::new();
    s.add_document(Font::new("Console"), None).unwrap();
    s
}

fn parse(s: &mut Session, line: &str) -> Value {
    s.query("console.parse", &json!({ "line": line })).unwrap()
}

fn complete(s: &mut Session, params: Value) -> Value {
    s.query("console.complete", &params).unwrap()
}

fn texts(out: &Value, kind: &str) -> Vec<String> {
    out["items"].as_array().unwrap().iter().filter(|i| i["kind"] == kind).map(|i| i["text"].as_str().unwrap().to_string()).collect()
}

#[test]
fn lines_parse_into_commands_in_every_form() {
    let mut s = session();
    assert_eq!(parse(&mut s, "glyph.newGlyph name=A.alt"), json!([{"command": "glyph.newGlyph", "params": {"name": "A.alt"}}]));
    assert_eq!(parse(&mut s, "glyph.newGlyph {\"name\": \"a\"}"), json!([{"command": "glyph.newGlyph", "params": {"name": "a"}}]));
    assert_eq!(
        parse(&mut s, "glyph.newGlyph name='B alt' width=500 unicodes=[66]"),
        json!([{"command": "glyph.newGlyph", "params": {"name": "B alt", "width": 500, "unicodes": [66]}}])
    );
    let run = parse(&mut s, "glyphcraft-cli run --cmd glyph.newGlyph --params '{\"name\": \"b c\"}' --cmd edit.undo");
    assert_eq!(run, json!([{"command": "glyph.newGlyph", "params": {"name": "b c"}}, {"command": "edit.undo", "params": {}}]));
    assert_eq!(parse(&mut s, "   "), json!([]));
}

#[test]
fn a_line_that_cannot_be_read_gives_the_reason_and_where() {
    let mut s = session();
    let out = parse(&mut s, "glyph.newGlyph name=\"A.alt");
    assert!(out["error"].as_str().unwrap().contains("quote"), "{out}");
    assert_eq!(out["at"], 20, "the opening quote: {out}");
    let out = parse(&mut s, "run --cmd 'a");
    assert!(out["error"].as_str().unwrap().contains("quote"), "{out}");
    assert_eq!(out["at"], 10, "{out}");
    let out = parse(&mut s, "glyph.newGlyph [1]");
    assert!(out["error"].as_str().unwrap().contains("JSON object"), "{out}");
    assert_eq!(out["at"], 15, "{out}");
    let out = parse(&mut s, "glyph.newGlyph name=a name=b");
    assert_eq!(out["at"], 22, "the second `name`: {out}");
}

#[test]
fn the_first_word_completes_to_command_ids() {
    let mut s = session();
    let out = complete(&mut s, json!({"line": "glyph.new"}));
    assert_eq!(out["start"], 0);
    assert!(texts(&out, "command").contains(&"glyph.newGlyph".to_string()), "{out}");
    let item = out["items"].as_array().unwrap().iter().find(|i| i["text"] == "glyph.newGlyph").unwrap();
    assert_eq!(item["insert"], "glyph.newGlyph ");
    assert!(out["doc"]["command"].as_str().unwrap().starts_with("glyph.new"), "{out}");
    // The caret decides which word is completed.
    let out = complete(&mut s, json!({"line": "glyph.new name=a", "caret": 9}));
    assert!(texts(&out, "command").contains(&"glyph.newGlyph".to_string()), "{out}");
}

#[test]
fn words_after_the_id_complete_to_parameters_and_glyph_names() {
    let mut s = session();
    let out = complete(&mut s, json!({"line": "glyph.newGlyph "}));
    assert_eq!(out["start"], 15);
    assert!(texts(&out, "param").contains(&"name".to_string()), "{out}");
    assert_eq!(out["doc"]["command"], "glyph.newGlyph");
    let out = complete(&mut s, json!({"line": "glyph.newGlyph na"}));
    let item = out["items"].as_array().unwrap().iter().find(|i| i["text"] == "name").unwrap();
    assert_eq!((item["kind"].clone(), item["insert"].clone()), (json!("param"), json!("name=")));
    // A parameter already given is not offered again.
    let out = complete(&mut s, json!({"line": "glyph.newGlyph name=a "}));
    assert!(!texts(&out, "param").contains(&"name".to_string()), "{out}");
    // Glyph names come from the list given, else from the document.
    let out = complete(&mut s, json!({"line": "glyph.newGlyph name=A.", "glyphs": ["A.alt", "B"]}));
    assert_eq!(texts(&out, "glyph"), ["A.alt"]);
    assert_eq!(out["start"], 20);
    let out = complete(&mut s, json!({"line": "glyph.newGlyph {\"name\": \"Q"}));
    let item = out["items"].as_array().unwrap().iter().find(|i| i["text"] == "Q").unwrap();
    assert_eq!(item["insert"], "Q\"");
}

#[test]
fn completion_refuses_a_caret_outside_the_line() {
    let mut s = session();
    assert!(s.query("console.complete", &json!({"line": "ab", "caret": 3})).is_err());
    assert!(s.query("console.complete", &json!({"line": "é", "caret": 1})).is_err());
}

/// A completed `true` is the boolean, not the text "true", so the line runs as it stands.
#[test]
fn a_completed_bool_reads_back_as_a_bool() {
    let mut s = session();
    let line = "glyph.addComponent glyph=B component=A allMasters=";
    let out = complete(&mut s, json!({ "line": format!("{line}t") }));
    let item = out["items"].as_array().unwrap().iter().find(|i| i["text"] == "true").unwrap();
    let parsed = parse(&mut s, &format!("{line}{}", item["insert"].as_str().unwrap()));
    assert_eq!(parsed[0]["params"]["allMasters"], json!(true), "{parsed}");
}
