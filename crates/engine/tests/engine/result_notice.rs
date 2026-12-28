//! `commands.describeResult` and `export.resultRows`: what the window says, selects and lists after a command or an
//! export ran, read from the reply.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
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

/// Two documents with one title and one style name: each skipped font gets the file of its own document.
#[test]
fn a_skipped_font_is_the_one_of_its_document() {
    let mut s = Session::with_document();
    let entry = |id: u64, more: Value| {
        let mut entry = json!({"instance": "Regular", "source": "instance", "document": "Test", "documentId": id});
        entry.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        entry
    };
    let planned: Vec<Value> =
        [1, 2].map(|id| entry(id, json!({"files": [{"name": format!("{id}.ttf")}], "destination": format!("/out/{id}")}))).to_vec();
    let skipped: Vec<Value> = [2, 1].map(|id| entry(id, json!({"reason": format!("reason {id}")}))).to_vec();
    let out = run(&mut s, "export.resultRows", json!({"reply": {"errors": [], "planned": planned, "skipped": skipped}}));
    let files: Vec<(&str, &str)> =
        out["files"].as_array().unwrap().iter().map(|f| (f["name"].as_str().unwrap(), f["warnings"][0]["text"].as_str().unwrap())).collect();
    assert_eq!(files, [("2.ttf", "reason 2"), ("1.ttf", "reason 1")], "{out}");
}

/// A file whose errors no longer fit into the answer is still one with an error, not one held back by another's.
#[test]
fn a_file_with_errors_left_out_is_not_held_back() {
    let mut s = Session::with_document();
    let error = |style: &str, text: String| json!({"kind": "font", "message": text, "instances": [style]});
    let mut errors: Vec<Value> = (0..20_000).map(|n| error("Regular", format!("error {n}"))).collect();
    errors.push(error("Bold", "one more".into()));
    let planned = ["Regular", "Bold", "Light"].map(|style| json!({"instance": style, "source": "instance", "files": [{"name": style}]}));
    let out = run(&mut s, "export.resultRows", json!({"reply": {"errors": errors, "planned": planned}}));
    let held: Vec<bool> = out["files"].as_array().unwrap().iter().map(|f| f["heldBack"].as_bool().unwrap()).collect();
    assert_eq!((held, &out["truncated"]), (vec![false, false, true], &json!(true)));
}
