//! The session's event log (`docs/control-protocol.md` § Events): commands, documents opened, saved and closed,
//! the active document, hosts' errors, the `since` window and the ring's limit.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;

use glyphcraft_engine::Session;
use glyphcraft_engine::events::{EVENT_RING, ListQuery, MAX_EVENT_TEXT, list_query, since_param};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-events-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Each event as `kind` plus its command or document action, for comparing order.
fn summary(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .map(|e| match e["kind"].as_str().unwrap() {
            "command" => format!("command {} {}", e["command"].as_str().unwrap(), e["ok"]),
            "document" => format!("document {} {}", e["action"].as_str().unwrap(), e["title"].as_str().unwrap_or("-")),
            "interaction" => format!("interaction {}", e["action"].as_str().unwrap()),
            "settings" => format!("settings {}", e["keys"]),
            other => format!("{other} {}", e["message"].as_str().unwrap_or_default()),
        })
        .collect()
}

#[test]
fn commands_and_documents_are_recorded_in_order_and_queries_are_left_out() {
    let dir = folder("order");
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"familyName": "Ev"}));
    run(&mut s, "commands.list", json!({}));
    run(&mut s, "glyph.newGlyph", json!({"name": "one"}));
    let path = dir.join("Ev.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": path.to_string_lossy()}));
    run(&mut s, "file.save", json!({}));
    run(&mut s, "file.close", json!({}));

    let page = s.events(0);
    assert_eq!(
        summary(&page.events),
        [
            "command file.new true",
            "document opened Untitled",
            "document activated Untitled",
            "command glyph.newGlyph true",
            "command file.saveAs true",
            "document saved Ev",
            r#"settings ["file.recentDocuments"]"#,
            "command file.save true",
            "document saved Ev",
            "command file.close true",
            "document closed Ev",
            "document activated -",
        ]
    );
    let seqs: Vec<u64> = page.events.iter().map(|e| e["seq"].as_u64().unwrap()).collect();
    assert_eq!(seqs, (1..=12).collect::<Vec<_>>(), "numbered from 1 without gaps");
    assert_eq!((page.last, page.dropped), (12, false));
    assert_eq!(page.events[5]["path"], json!(path.display().to_string()));
    assert_eq!(page.events[5]["document"], page.events[1]["document"], "the same document id throughout");
    assert!(page.events[9]["revision"].is_null(), "no active document after the close");
    assert!(page.events[11]["document"].is_null(), "none is active after the last one closed");
    assert_eq!(page.events[11]["previous"], page.events[1]["document"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_command_is_recorded_with_its_error_and_the_revision_it_left() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "dup"}));
    let revision = s.doc().unwrap().revision;
    assert!(s.execute("glyph.newGlyph", &json!({"name": "dup"})).is_err());
    assert!(s.execute("no.such.command", &json!({})).is_err());

    let events = s.events(1).events;
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events[0]["command"], "glyph.newGlyph");
    assert_eq!(events[0]["ok"], false);
    assert_eq!(events[0]["revision"], json!(revision), "a failed command leaves the revision as it was");
    assert!(events[0]["error"].as_str().unwrap().contains("already exists"), "{}", events[0]);
    assert_eq!((events[1]["command"].as_str(), events[1]["ok"].as_bool()), (Some("no.such.command"), Some(false)));
    assert!(events[1]["error"].as_str().unwrap().contains("unknown command"));
}

#[test]
fn since_reads_only_newer_events_and_overflow_says_events_were_dropped() {
    let mut s = Session::with_document();
    for i in 0..(EVENT_RING + 5) {
        s.record_error(&format!("e{i}"));
    }
    let all = s.events(0);
    assert_eq!(all.events.len(), EVENT_RING);
    assert!(all.dropped, "the first five left the ring");
    assert_eq!(all.events[0]["seq"], 6);
    assert_eq!(all.events[0]["message"], "e5");
    let recent = s.events(EVENT_RING as u64);
    assert_eq!((recent.events.len(), recent.dropped), (5, false));
    let none = s.events(all.last);
    assert!(none.events.is_empty() && !none.dropped);

    assert_eq!(s.clear_events(), EVENT_RING);
    run(&mut s, "glyph.newGlyph", json!({"name": "after"}));
    let page = s.events(all.last);
    assert_eq!(page.events.len(), 1);
    assert_eq!(page.events[0]["seq"], json!(all.last + 1), "numbers keep counting after a clear");
}

#[test]
fn texts_are_cut_and_since_is_checked() {
    let mut s = Session::with_document();
    s.record_error(&"x".repeat(MAX_EVENT_TEXT * 2));
    assert_eq!(s.events(0).events[0]["message"].as_str().unwrap().len(), MAX_EVENT_TEXT);

    assert_eq!(since_param(&Value::Null).unwrap(), 0);
    assert_eq!(since_param(&json!({"since": 7})).unwrap(), 7);
    assert!(since_param(&json!({"since": -1})).is_err());
    assert!(since_param(&json!({"since": "3"})).is_err());
    assert!(since_param(&json!([1])).is_err());
}

#[test]
fn documents_opened_outside_commands_and_committed_interactions_are_seen() {
    let mut s = Session::new();
    s.add_document(glyphcraft_engine::model::Font::new("Direct"), None).unwrap();
    s.begin("Add").unwrap();
    s.preview("glyph.newGlyph", &json!({"name": "p1"})).unwrap();
    assert!(s.commit().unwrap());

    let events = s.events(0).events;
    assert_eq!(
        summary(&events),
        [
            "document opened Untitled",
            "document activated Untitled",
            "interaction begun",
            "interaction previewed",
            "command glyph.newGlyph true",
            "interaction committed"
        ]
    );
    assert_eq!(events[4]["revision"], json!(s.doc().unwrap().revision));

    // Steps a command runs are its own business: a batch is one event.
    let before = s.events(0).last;
    run(
        &mut s,
        "command.batch",
        json!({"steps": [{"command": "glyph.newGlyph", "params": {"name": "b1"}}, {"command": "glyph.newGlyph", "params": {"name": "b2"}}]}),
    );
    assert_eq!(summary(&s.events(before).events), ["command command.batch true"]);
}

/// The `changes` of the newest event.
fn last_changes(s: &mut Session) -> Value {
    let events = s.events(0).events;
    events.last().unwrap()["changes"].clone()
}

#[test]
fn command_events_say_which_document_changed_and_what() {
    let mut s = Session::with_document();
    let doc = s.doc().unwrap().id;
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": [{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 100, "y": 200}]}));
    run(&mut s, "selection.move", json!({"glyph": "A", "points": [[0, 0]], "dx": 10, "dy": 0}));
    let events = s.events(0).events;
    let moved = events.last().unwrap();
    assert_eq!(moved["command"], "selection.move");
    assert_eq!(moved["document"], json!(doc));
    assert!(moved["label"].as_str().is_some_and(|l| !l.is_empty()), "{moved}");
    assert_eq!(moved["changes"], json!({"areas": ["glyphs"], "glyphs": ["A"]}));

    run(&mut s, "font.info.set", json!({"values": {"designer": "Someone"}}));
    let info = last_changes(&mut s);
    assert!(info["areas"].as_array().unwrap().contains(&json!("info")), "{info}");
    assert_eq!(info["glyphs"], json!([]));

    run(&mut s, "kerning.setPair", json!({"left": "A", "right": "V", "value": -50}));
    let kerning = last_changes(&mut s);
    assert_eq!(kerning["areas"], json!(["kerning"]), "{kerning}");

    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(last_changes(&mut s), json!({"areas": ["glyphs"], "glyphs": ["A"]}), "undoing the move names A again");

    assert!(s.execute("glyph.newGlyph", &json!({"name": "A"})).is_err());
    let failed = s.events(0).events.last().unwrap().clone();
    assert_eq!(failed["ok"], false);
    assert!(failed.get("changes").is_none(), "a failed command changed nothing: {failed}");
    assert_eq!(failed["document"], json!(doc));

    run(&mut s, "glyph.newGlyph", json!({"name": "added"}));
    assert_eq!(last_changes(&mut s), json!({"areas": ["glyphs"], "glyphs": ["added"]}), "an addition at the end does not reorder");
}

#[test]
fn a_change_to_many_glyphs_lists_the_first_thousand() {
    use glyphcraft_engine::changes::MAX_EVENT_GLYPHS;
    use glyphcraft_engine::model::Glyph;
    let mut s = Session::with_document();
    let names: Vec<String> = (0..2_000).map(|i| format!("g{i:04}")).collect();
    s.edit("setup", |font| {
        for n in &names {
            font.glyphs.push(Glyph::new(n.clone()));
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "glyph.setColorLabel", json!({"glyphs": names, "color": "red"}));
    let changes = last_changes(&mut s);
    let listed = changes["glyphs"].as_array().unwrap();
    assert_eq!(listed.len(), MAX_EVENT_GLYPHS);
    assert_eq!(listed[0], "g0000");
    assert_eq!(changes["glyphsTruncated"], true);
    assert!(changes.get("glyphOrder").is_none());
}

#[test]
fn events_list_filters_by_kind_and_document_and_pages_with_a_limit() {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"familyName": "One"}));
    let first = s.doc().unwrap().id;
    run(&mut s, "file.new", json!({"familyName": "Two"}));
    let second = s.doc().unwrap().id;
    run(&mut s, "glyph.newGlyph", json!({"name": "two"}));
    // Twice command, opened, activated; then the last command.
    assert_eq!(s.events(0).events.len(), 7);

    let documents = s.events_filtered(&list_query(&json!({"kinds": ["document"]})).unwrap());
    assert_eq!(documents.events.len(), 4);
    assert!(documents.events.iter().all(|e| e["kind"] == "document"));
    assert!(!documents.more);

    let of_first = s.events_filtered(&list_query(&json!({"document": first})).unwrap());
    assert_eq!(summary(&of_first.events), ["command file.new true", "document opened Untitled", "document activated Untitled"]);
    let of_second = s.events_filtered(&list_query(&json!({"document": second, "kinds": ["command"]})).unwrap());
    assert_eq!(summary(&of_second.events), ["command file.new true", "command glyph.newGlyph true"]);

    let mut since = 0;
    let mut pages = Vec::new();
    loop {
        let page = s.events_filtered(&list_query(&json!({"since": since, "limit": 2})).unwrap());
        pages.push(page.events.len());
        since = page.last;
        if !page.more {
            break;
        }
    }
    assert_eq!(pages, [2, 2, 2, 1], "limit 2 pages through the seven events");
    assert_eq!(since, s.events(0).last);

    for bad in [json!({"limit": 0}), json!({"limit": EVENT_RING + 1}), json!({"kinds": "command"}), json!({"kinds": [1]}), json!({"document": "x"})] {
        assert!(list_query(&bad).is_err(), "{bad}");
    }
    assert_eq!(list_query(&Value::Null).unwrap(), ListQuery::default());
}

#[test]
fn a_reply_that_reads_only_since_is_filtered_as_the_query_asks() {
    let reply = json!({"events": [
        {"seq": 4, "kind": "dialog", "action": "opened", "dialog": "x"},
        {"seq": 5, "kind": "command", "command": "a", "document": 1},
        {"seq": 6, "kind": "command", "command": "b", "documents": [{"document": 2}, {"document": 3}]},
        {"seq": 7, "kind": "command", "command": "c", "document": 3},
    ], "last": 7, "dropped": false});
    let q = list_query(&json!({"kinds": ["command"], "document": 3, "limit": 1})).unwrap();
    let page = q.filter_reply(reply.clone());
    assert_eq!(page["events"].as_array().unwrap().len(), 1);
    assert_eq!(page["events"][0]["command"], "b", "one of several documents counts");
    assert_eq!((page["last"].as_u64(), page["more"].as_bool()), (Some(6), Some(true)));
    let next = ListQuery { since: 6, ..q }.filter_reply(reply);
    assert_eq!(next["events"][0]["command"], "c");
    assert_eq!((next["last"].as_u64(), next["more"].as_bool()), (Some(7), Some(false)));
    assert_eq!(ListQuery::default().filter_reply(json!({"error": "x"})), json!({"error": "x"}));
}

#[test]
fn a_change_of_the_active_document_is_an_event() {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"familyName": "One"}));
    let first = s.doc().unwrap().id;
    run(&mut s, "file.new", json!({"familyName": "Two"}));
    let second = s.doc().unwrap().id;
    let events = s.events(0).events;
    let documents: Vec<(&str, &Value, &Value)> =
        events.iter().filter(|e| e["kind"] == "document").map(|e| (e["action"].as_str().unwrap(), &e["document"], &e["previous"])).collect();
    assert_eq!(
        documents,
        [
            ("opened", &json!(first), &Value::Null),
            ("activated", &json!(first), &Value::Null),
            ("opened", &json!(second), &Value::Null),
            ("activated", &json!(second), &json!(first)),
        ],
        "{events:?}"
    );

    let before = s.events(0).last;
    run(&mut s, "document.showPrevious", json!({}));
    let events = s.events(before).events;
    let activated: Vec<&Value> = events.iter().filter(|e| e["action"] == "activated").collect();
    assert_eq!(activated.len(), 1, "{events:?}");
    assert_eq!((&activated[0]["document"], &activated[0]["previous"]), (&json!(first), &json!(second)));
    assert_eq!(activated[0]["title"], json!(s.doc().unwrap().title));

    // Showing the document that is already active changes nothing.
    let before = s.events(0).last;
    let index = s.documents().iter().position(|d| d.id == first).unwrap();
    run(&mut s, "document.activate", json!({"index": index}));
    assert!(s.events(before).events.iter().all(|e| e["action"] != "activated"));

    // Closing the active document makes the other one active.
    run(&mut s, "file.close", json!({"discard": true}));
    let last = s.events(0).events.last().unwrap().clone();
    assert_eq!((&last["action"], &last["document"], &last["previous"]), (&json!("activated"), &json!(second), &json!(first)));
}

#[test]
fn settings_extensions_and_glyph_data_changes_are_events() {
    let dir = folder("settings");
    let mut s = Session::new();
    run(&mut s, "settings.set", json!({"id": "appearance.displayUnicodeValue", "value": true}));
    let events = s.events(0).events;
    let last = events.last().unwrap();
    assert_eq!(last["kind"], "settings", "{events:?}");
    assert_eq!(last["keys"], json!(["appearance.displayUnicodeValue"]));
    assert_eq!(last["revision"], json!(s.settings().revision()));
    assert_eq!(events[events.len() - 2]["command"], "settings.set", "the command comes first");

    // The same value again changes nothing; a host's own change is seen when the ring is read.
    let before = s.events(0).last;
    run(&mut s, "settings.set", json!({"id": "appearance.displayUnicodeValue", "value": true}));
    assert!(s.events(before).events.iter().all(|e| e["kind"] != "settings"));
    s.settings_mut().set("appearance.alwaysLightModeEditView", json!(true)).unwrap();
    let events = s.events(before).events;
    let settings: Vec<&Value> = events.iter().filter(|e| e["kind"] == "settings").collect();
    assert_eq!(settings.len(), 1, "{events:?}");
    assert_eq!(settings[0]["keys"], json!(["appearance.alwaysLightModeEditView"]));

    // Opening a file puts it first among the recent documents, a reserved setting.
    let (a, b) = (dir.join("A.glyphcraft"), dir.join("B.glyphcraft"));
    for path in [&a, &b] {
        run(&mut s, "file.new", json!({}));
        run(&mut s, "file.saveAs", json!({"path": path.to_string_lossy()}));
        run(&mut s, "file.close", json!({}));
    }
    let before = s.events(0).last;
    run(&mut s, "file.open", json!({"path": a.to_string_lossy()}));
    let events = s.events(before).events;
    let settings: Vec<&Value> = events.iter().filter(|e| e["kind"] == "settings").collect();
    assert_eq!(settings.len(), 1, "{events:?}");
    assert_eq!(settings[0]["keys"], json!(["file.recentDocuments"]));

    let before = s.events(0).last;
    let problems = s.set_user_glyph_data(&[]);
    assert!(problems.is_empty(), "{problems:?}");
    s.extensions_mut().safe_mode = true;
    let events = s.events(before).events;
    let areas: Vec<&str> = events.iter().filter(|e| e["kind"] == "session").map(|e| e["area"].as_str().unwrap()).collect();
    assert_eq!(areas, ["extensions", "glyphData"], "{events:?}");

    let before = s.events(0).last;
    run(&mut s, "app.loadExtensions", json!({}));
    let events = s.events(before).events;
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(
        (&events[0]["command"], &events[1]["kind"], &events[1]["area"]),
        (&json!("app.loadExtensions"), &json!("session"), &json!("extensions"))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// `document.inspect` gives each document the id its events carry and what a UI needs to show it (H8.ctl.3).
#[test]
fn inspect_gives_document_ids_and_what_a_ui_needs() {
    let dir = folder("inspect");
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"familyName": "Ins"}));
    let opened = s.events(0).events.into_iter().find(|e| e["kind"] == "document" && e["action"] == "opened").unwrap();
    let r = s.inspect();
    let doc = &r["documents"][0];
    assert_eq!(doc["id"], opened["document"], "{r}");
    assert_eq!((doc["viewOnly"].as_bool(), doc["format"].as_str()), (Some(false), Some("glyphcraft")), "{r}");
    assert_eq!((doc["canUndo"].as_bool(), doc["canRedo"].as_bool()), (Some(false), Some(false)), "{r}");
    assert!(doc["face"].is_null() && r["interaction"].is_null(), "{r}");
    assert_eq!(r["projects"], json!([]));
    assert!(r["activeProject"].is_null());

    run(&mut s, "glyph.newGlyph", json!({"name": "one"}));
    assert_eq!(s.inspect()["documents"][0]["canUndo"], true);
    run(&mut s, "edit.undo", json!({}));
    let r = s.inspect();
    assert_eq!((r["documents"][0]["canUndo"].as_bool(), r["documents"][0]["canRedo"].as_bool()), (Some(false), Some(true)), "{r}");

    // A running interaction names its label and document.
    s.begin("Drag").unwrap();
    let r = s.inspect();
    assert_eq!(r["interaction"], json!({"label": "Drag", "document": opened["document"]}), "{r}");
    s.cancel().unwrap();
    assert!(s.inspect()["interaction"].is_null());

    // A project is listed as project.list lists it.
    run(&mut s, "file.newProject", json!({}));
    let r = s.inspect();
    let listed = run(&mut s, "project.list", json!({}));
    assert_eq!(r["projects"], listed["projects"]);
    assert_eq!(r["activeProject"], listed["active"]);

    // A compiled font opens view-only.
    let ttf = dir.join("Ins.ttf");
    run(&mut s, "file.exportStatic", json!({"destination": ttf, "timestamp": 0}));
    run(&mut s, "file.open", json!({"path": ttf}));
    let r = s.inspect();
    let compiled = r["documents"].as_array().unwrap().iter().find(|d| d["active"] == true).unwrap();
    assert_eq!((compiled["viewOnly"].as_bool(), compiled["format"].as_str()), (Some(true), Some("binary")), "{r}");
    assert_ne!(compiled["id"], opened["document"]);
    std::fs::remove_dir_all(&dir).unwrap();
}
