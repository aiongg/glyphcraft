//! `held_texts` of `glyphcraft_engine_base`, with the commands installed.

use glyphcraft_engine::Session;
use glyphcraft_engine_base::held_texts::*;
use serde_json::Value;
use serde_json::json;

/// Runs `command` while the window holds a text of `document`.
fn request(s: &mut Session, document: u64, command: &str, params: Value) -> Result<Value, String> {
    let held = vec![HeldText { document, name: "ss01".into() }];
    s.with_held_texts(held, |s| s.execute(command, &params)).map_err(|e| e.to_string())
}

#[test]
fn a_text_the_window_holds_stops_closing_by_itself_in_a_batch_and_when_closing_would_save() {
    for versions in [false, true] {
        let mut s = Session::with_document();
        let id = s.active().unwrap().id;
        let path = std::env::temp_dir().join(format!("glyphcraft-held-text-{versions}-{}.glyphcraft", std::process::id()));
        s.execute("settings.set", &json!({"id": "user.useVersions", "value": versions})).unwrap();
        s.execute("file.saveAs", &json!({"path": path, "force": true})).unwrap();
        let step = json!({"command": "file.saveAs", "params": {"path": path, "force": true}});
        let saved = request(&mut s, id, "command.batch", json!({"steps": [step]})).unwrap();
        assert_eq!(saved["results"][0]["stillTyped"], json!(["ss01"]), "{saved}");
        let batch = |params: Value| ("command.batch", json!({"steps": [{"command": "file.close", "params": params}]}));
        for changed in [false, true] {
            if changed {
                s.execute("font.info.set", &json!({"values": {"familyName": "Harbor"}})).unwrap();
            }
            let before = std::fs::read(&path).unwrap();
            for (command, params) in [("file.close", json!({})), ("file.close", json!({"discard": [id + 1]})), batch(json!({}))] {
                let error = request(&mut s, id, command, params).unwrap_err();
                assert!(error.contains("ss01") && error.contains("unsaved changes") == changed, "{error}");
            }
            assert_eq!((s.documents().len(), std::fs::read(&path).unwrap() == before), (1, true), "versions: {versions}, changed: {changed}");
        }
        let (command, params) = batch(json!({"discard": [id]}));
        let closed = request(&mut s, id, command, params).unwrap();
        assert_eq!((&closed["results"][0]["discardedTyped"], s.documents().len()), (&json!(["ss01"]), 0), "{closed}");
        let _ = std::fs::remove_file(&path);
    }
}

#[test]
fn a_text_of_another_document_or_of_an_earlier_request_does_not_count() {
    let mut s = Session::with_document();
    let id = s.active().unwrap().id;
    request(&mut s, id, "file.close", json!({})).unwrap_err();
    s.execute("file.new", &json!({})).unwrap();
    let reply = request(&mut s, id, "file.close", json!({"discard": true})).unwrap();
    assert!(reply.get("discardedTyped").is_none(), "{reply}");
    let reply = s.execute("file.close", &json!({"discard": true})).unwrap();
    assert!(reply.get("discardedTyped").is_none() && s.documents().is_empty(), "{reply}");
}
