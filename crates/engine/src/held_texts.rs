//! What is typed in a window's fields for an open document and is not in it yet ([`Session::with_held_texts`]).
//!
//! Before a person saves, closes or quits, the window gives such a text to its document. For a request it does not: the
//! person may be in the middle of a word. So while a request runs, `file.close` counts the text as unsaved work, and the
//! replies of `file.close`, `file.save` and `file.saveAs` name what was lost or left out. The commands look here
//! themselves, since a batch, macro or script may hold them as steps.

use serde_json::{Value, json};

use crate::Session;

/// A text that only a field of the window has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldText {
    /// The id of the document it was typed for.
    pub document: u64,
    /// What it is the text of: a feature, an included file.
    pub name: String,
}

impl Session {
    /// Runs `f` while the window holds `texts`.
    pub fn with_held_texts<T>(&mut self, texts: Vec<HeldText>, f: impl FnOnce(&mut Session) -> T) -> T {
        self.held_texts = texts;
        let out = f(self);
        self.held_texts = Vec::new();
        out
    }

    /// The names of the texts the window holds for `document`.
    pub(crate) fn held_for(&self, document: u64) -> Vec<String> {
        self.held_texts.iter().filter(|text| text.document == document).map(|text| text.name.clone()).collect()
    }
}

/// `reply` with `names` under `key`, when there are any.
pub(crate) fn told(mut reply: Value, key: &str, names: Vec<String>) -> Value {
    if !names.is_empty()
        && let Some(reply) = reply.as_object_mut()
    {
        reply.insert(key.into(), json!(names));
    }
    reply
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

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
}
