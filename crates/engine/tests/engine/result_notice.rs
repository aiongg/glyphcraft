//! `commands.describeResult` and `export.resultRows`: what the window says, selects and lists after a command or an
//! export ran, read from the reply.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::Font;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn describe(s: &mut Session, command: &str, params: Value, reply: Value) -> Value {
    run(s, "commands.describeResult", json!({"command": command, "params": params, "reply": reply}))
}

/// New Glyph selects the glyph it made; Match Masters names what it skipped; Compile counts its warnings; a reply
/// that is not an object says nothing.
#[test]
fn command_replies_become_notices_and_selections() {
    let mut s = Session::with_document();
    let params = json!({"name": "A.alt"});
    let reply = run(&mut s, "glyph.newGlyph", params.clone());
    let out = describe(&mut s, "glyph.newGlyph", params, reply);
    assert_eq!(out["selectGlyphs"], json!(["A.alt"]), "{out}");
    assert!(out.get("notice").is_none(), "{out}");

    let reply = json!({"glyphs": ["A"], "skipped": [{"glyph": "B", "layer": "m2", "reason": "paths differ"}]});
    let out = describe(&mut s, "glyph.matchMasters", json!({}), reply);
    assert_eq!(out["notice"]["key"], "glyphcraftNotice.skipped");
    assert_eq!(out["notice"]["text"], "Match Masters: skipped B (paths differ)");
    assert_eq!(out["notice"]["args"]["items"], json!([{"name": "B", "reason": "paths differ"}]));

    let out = describe(&mut s, "font.features.compile", json!({}), json!({"errors": 0, "warnings": 2}));
    assert_eq!(out["notice"]["key"], "glyphcraftNotice.compiled");
    assert_eq!(out["notice"]["args"]["warnings"], 2);
    assert_eq!(out["notice"]["text"], "Compile: 2 warnings");

    let reply = json!({"counts": {"features": 2}, "features": ["smcp", "liga"], "replaced": ["liga"], "sharedTags": [], "tagsLeftOut": []});
    let out = describe(&mut s, "file.importFeatures", json!({}), reply);
    assert_eq!(out["notice"]["text"], "Import Features: added smcp; replaced liga");
    let mut tags: Vec<String> = (1..=30).map(|n| format!("ss{n:02}")).collect();
    let replaced = tags.clone();
    tags.push("smcp".into());
    let out = describe(&mut s, "file.importFeatures", json!({}), json!({"counts": {"features": 31}, "features": tags, "replaced": replaced}));
    let text = out["notice"]["text"].as_str().unwrap();
    assert!(text.starts_with("Import Features: added smcp; replaced ss01, ") && text.ends_with("ss20, …"), "{text}");

    assert_eq!(describe(&mut s, "glyph.newGlyph", json!({}), json!("not an object")), json!({}));
    assert!(s.execute("commands.describeResult", &json!({"command": "glyph.newGlyph"})).is_err(), "a missing reply is refused");
}

/// An export reply with two warnings (one listed twice) and a file counts two warnings and one file written, and the
/// status line says so.
#[test]
fn export_rows_count_distinct_warnings() {
    let mut s = Session::with_document();
    let reply = json!({
        "written": 1,
        "fonts": [{
            "instance": "Regular",
            "warnings": ["kern table is large", "glyph `A` has no outline", "kern table is large"],
            "files": [{"path": "/out/Test-Regular.otf"}],
        }],
    });
    let out = run(&mut s, "export.resultRows", json!({"reply": reply, "command": "file.exportStatic"}));
    assert_eq!(out["counts"], json!({"written": 1, "skipped": 0, "warnings": 2}), "{out}");
    let rows = out["rows"].as_array().unwrap();
    let groups: Vec<&str> = rows.iter().map(|r| r["group"].as_str().unwrap()).collect();
    assert_eq!(groups, ["warning", "warning", "file"]);
    assert_eq!(rows[1]["target"]["glyph"], "A", "a warning naming a glyph of the font targets it");
    assert_eq!(rows[2]["target"], json!({"file": "/out/Test-Regular.otf"}));
    assert_eq!(rows[2]["subject"], "Test-Regular.otf");
    assert_eq!(out["notice"]["text"], "Export Static Fonts: wrote 1 file, 2 warnings");
    assert_eq!(out["truncated"], false);
}

/// A feature code error in an export's error data becomes an error row that targets the entry at its line and column.
#[test]
fn export_feature_error_targets_the_entry() {
    let mut s = Session::with_document();
    let data = json!({
        "errors": [{
            "kind": "features",
            "message": "feature liga, line 3: unknown glyph name",
            "entry": {"kind": "feature", "name": "liga", "index": 0},
            "line": 3,
            "column": 5,
        }],
    });
    let out = run(&mut s, "export.resultRows", json!({"reply": data}));
    let row = &out["rows"][0];
    assert_eq!(row["group"], "error", "{out}");
    assert_eq!(row["subject"], "liga");
    assert_eq!(row["target"]["feature"], "liga");
    assert_eq!(row["target"]["kind"], "feature");
    assert_eq!(row["target"]["line"], 3);
    assert_eq!(row["target"]["column"], 5);
    assert!(out.get("notice").is_none());
}

/// A glyph named in the reply of an export of two fonts with one title is shown in the font the reply means; without
/// the document's id the row shows nothing, since the title means either.
#[test]
fn export_rows_of_two_fonts_of_one_title_show_the_glyph_in_the_right_one() {
    let mut s = Session::new();
    for folder in ["a", "b"] {
        s.add_document(Font::new(folder), Some(format!("/fonts/{folder}/Brand.glyphcraft").into())).unwrap();
    }
    run(&mut s, "document.activate", json!({"index": 0}));
    let second = s.documents()[1].id;
    let rows = |s: &mut Session, id: Value| {
        let mut document = json!({"title": "Brand", "fonts": [{"instance": "Regular", "warnings": ["glyph `A` has no outline"], "files": []}]});
        if !id.is_null() {
            document["documentId"] = id;
        }
        let out = run(s, "export.resultRows", json!({"reply": {"written": 0, "documents": [document]}, "command": "file.exportAll"}));
        assert_eq!(out["rows"].as_array().unwrap().len(), 1, "{out}");
        out["rows"][0]["target"].clone()
    };
    assert_eq!((&rows(&mut s, json!(second))["document"], &rows(&mut s, json!(second))["glyph"]), (&json!(second), &json!("A")));
    assert_eq!(rows(&mut s, Value::Null), Value::Null);
}
