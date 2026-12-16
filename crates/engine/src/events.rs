//! What happened in a session, for hosts and agents: the event ring of `docs/control-protocol.md` § Events.
//!
//! [`Session::execute`](crate::Session::execute) records each top-level command that is not a read-only query,
//! whether it succeeded or not, and an interaction's commit records the command it kept. Documents opened, saved
//! and closed are found by comparing the open documents with what [`EventLog::observe`] saw last, so they are
//! caught whichever path changed them; the session compares before and after each recorded command and when the
//! ring is read. A change of the active document is found the same way, and so are changes to the user's settings,
//! the extensions and the glyph data ([`EventLog::observe_session`]), whether a command or the host made them. A
//! host records its own failures that are not command runs with
//! [`Session::record_error`](crate::Session::record_error). Form dialogs belong to the window and are not seen here.

use std::collections::VecDeque;
use std::sync::{Arc, Weak};

use glyphcraft_engine_core::settings::UserSettings;
use glyphcraft_model::Font;
use serde_json::{Map, Value, json};

use crate::{DocState, EngineError, Result};

/// Most entries the ring keeps; the oldest goes when a new one arrives.
pub const EVENT_RING: usize = 1_000;
/// Longest text an entry keeps, in bytes; longer ones are cut at a character boundary.
pub const MAX_EVENT_TEXT: usize = 2_000;

/// One entry: its sequence number (from 1, never reused), its kind and what it carries.
#[derive(Clone, Debug, PartialEq)]
struct Event {
    seq: u64,
    kind: &'static str,
    data: Map<String, Value>,
}

/// A document as [`EventLog::observe`] last saw it.
#[derive(Clone, Debug)]
struct SeenDocument {
    id: u64,
    title: String,
    path: Option<String>,
    /// The document's saved font: every save puts a new one in its place. A weak handle keeps the address from
    /// being reused without keeping the font alive.
    saved: Weak<Font>,
}

impl SeenDocument {
    fn of(doc: &DocState) -> Self {
        Self { id: doc.id, title: doc.title.clone(), path: doc.path.as_ref().map(|p| p.display().to_string()), saved: Arc::downgrade(&doc.saved) }
    }

    fn describe(&self, action: &str) -> Value {
        json!({"action": action, "document": self.id, "title": clip(&self.title), "path": self.path.as_deref().map(clip)})
    }
}

/// The session-wide state [`EventLog::observe_session`] compares.
#[derive(Clone, Debug, Default)]
pub(crate) struct SessionMarks {
    /// The user's settings: a clone shares the stored values until either side changes them.
    pub(crate) settings: UserSettings,
    /// The extensions' revision (modules and macros) and whether safe mode is on.
    pub(crate) extensions: (u64, bool),
    /// The glyph data revision ([`crate::Session::glyph_data_revision`]).
    pub(crate) glyph_data: u64,
}

/// The ring and the documents [`EventLog::observe`] saw last.
#[derive(Debug, Default)]
pub struct EventLog {
    ring: VecDeque<Event>,
    /// The sequence number of the last entry pushed; 0 before the first.
    last: u64,
    documents: Vec<SeenDocument>,
    /// The id of the active document [`EventLog::observe`] saw last.
    active: Option<u64>,
    /// What [`EventLog::observe_session`] saw last.
    marks: SessionMarks,
}

/// What [`EventLog::after`] returns: the entries, oldest first, the newest sequence number, and whether entries
/// after the asked-for one already left the ring.
#[derive(Clone, Debug, PartialEq)]
pub struct EventPage {
    pub events: Vec<Value>,
    pub last: u64,
    pub dropped: bool,
}

impl EventPage {
    /// The page as the reply of `events.list`: `{events, last, dropped}`.
    pub fn to_json(&self) -> Value {
        json!({"events": self.events, "last": self.last, "dropped": self.dropped})
    }
}

impl EventLog {
    fn push(&mut self, kind: &'static str, data: Value) {
        let Value::Object(data) = data else { return };
        self.last = self.last.saturating_add(1);
        while self.ring.len() >= EVENT_RING {
            self.ring.pop_front();
        }
        self.ring.push_back(Event { seq: self.last, kind, data });
    }

    /// A command ran: its id, whether it succeeded, the active document's revision after it, its error, and
    /// `fields` about what it changed ([`crate::changes::command_fields`]) and its label.
    pub(crate) fn command(&mut self, id: &str, result: std::result::Result<(), String>, revision: Option<u64>, fields: Map<String, Value>) {
        let mut data = fields;
        data.insert("command".into(), json!(clip(id)));
        data.insert("ok".into(), json!(result.is_ok()));
        data.insert("revision".into(), json!(revision));
        if let Err(error) = result {
            data.insert("error".into(), json!(clip(&error)));
        }
        self.push("command", Value::Object(data));
    }

    /// Something failed that was not a command run.
    pub(crate) fn error(&mut self, message: &str) {
        self.push("error", json!({"message": clip(message)}));
    }

    /// Compares `docs` with what it saw last and records each document closed, opened and saved (a new saved font
    /// or a new path), in that order, then a change of the active document (`active`, a position in `docs`).
    pub(crate) fn observe(&mut self, docs: &[DocState], active: Option<usize>) {
        let now: Vec<SeenDocument> = docs.iter().map(SeenDocument::of).collect();
        let before = std::mem::replace(&mut self.documents, now);
        let mut found = Vec::new();
        for gone in before.iter().filter(|b| !docs.iter().any(|d| d.id == b.id)) {
            found.push(gone.describe("closed"));
        }
        for seen in &self.documents {
            match before.iter().find(|b| b.id == seen.id) {
                None => found.push(seen.describe("opened")),
                Some(was) if !Weak::ptr_eq(&was.saved, &seen.saved) || was.path != seen.path => found.push(seen.describe("saved")),
                Some(_) => {}
            }
        }
        let active_id = active.and_then(|i| docs.get(i)).map(|d| d.id);
        if active_id != self.active {
            // No active document left (the last one closed) is an activation of none: `document` and `title` null.
            let now = active_id.and_then(|id| self.documents.iter().find(|d| d.id == id));
            let mut event =
                now.map_or_else(|| json!({"action": "activated", "document": null, "title": null, "path": null}), |d| d.describe("activated"));
            if let Value::Object(map) = &mut event {
                map.insert("previous".into(), json!(self.active));
            }
            found.push(event);
            self.active = active_id;
        }
        for event in found {
            self.push("document", event);
        }
    }

    /// Compares the session-wide state with what it saw last and records a `settings` entry with the ids whose
    /// stored values changed, then a `session` entry for the extensions and one for the glyph data if they changed.
    pub(crate) fn observe_session(&mut self, now: SessionMarks) {
        let before = std::mem::replace(&mut self.marks, now);
        let keys = self.marks.settings.changed_keys(&before.settings);
        if !keys.is_empty() {
            let keys: Vec<&str> = keys.iter().map(|k| clip(k)).collect();
            self.push("settings", json!({"keys": keys, "revision": self.marks.settings.revision()}));
        }
        if before.extensions != self.marks.extensions {
            self.push("session", json!({"area": "extensions"}));
        }
        if before.glyph_data != self.marks.glyph_data {
            self.push("session", json!({"area": "glyphData"}));
        }
    }

    /// Takes `docs` and the active one (a position in `docs`) as seen without recording anything.
    pub(crate) fn seen(&mut self, docs: &[DocState], active: Option<usize>) {
        self.documents = docs.iter().map(SeenDocument::of).collect();
        self.active = active.and_then(|i| docs.get(i)).map(|d| d.id);
    }

    /// The entries after sequence number `since`, oldest first.
    pub fn after(&self, since: u64) -> EventPage {
        let first = self.ring.front().map_or(self.last.saturating_add(1), |e| e.seq);
        let dropped = since.saturating_add(1) < first && self.last > since;
        let events = self
            .ring
            .iter()
            .filter(|e| e.seq > since)
            .map(|e| {
                let mut map = Map::new();
                map.insert("seq".into(), json!(e.seq));
                map.insert("kind".into(), json!(e.kind));
                map.extend(e.data.clone());
                Value::Object(map)
            })
            .collect();
        EventPage { events, last: self.last, dropped }
    }

    /// The newest sequence number; 0 before the first entry.
    pub fn last(&self) -> u64 {
        self.last
    }

    /// Empties the ring and returns how many entries it held. Sequence numbers keep counting.
    pub fn clear(&mut self) -> usize {
        let cleared = self.ring.len();
        self.ring.clear();
        cleared
    }
}

/// `text` cut to at most [`MAX_EVENT_TEXT`] bytes.
fn clip(text: &str) -> &str {
    if text.len() <= MAX_EVENT_TEXT {
        return text;
    }
    let mut end = MAX_EVENT_TEXT;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or_default()
}

/// The `since` of an `events.list` request: absent or null for 0 (everything the ring holds), else a whole number.
pub fn since_param(params: &Value) -> Result<u64> {
    let bad = |why: &str| EngineError::BadParams { command: "events.list".into(), message: why.into() };
    let since = match params {
        Value::Null => None,
        Value::Object(map) => map.get("since"),
        _ => return Err(bad("the parameters must be a JSON object")),
    };
    match since {
        None | Some(Value::Null) => Ok(0),
        Some(v) => v.as_u64().ok_or_else(|| bad("`since` is a sequence number (a whole number from 0)")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_are_cut_at_a_character_boundary() {
        assert_eq!(clip(&"é".repeat(MAX_EVENT_TEXT)).len(), MAX_EVENT_TEXT);
        assert_eq!(clip(&format!("a{}", "é".repeat(MAX_EVENT_TEXT))).len(), MAX_EVENT_TEXT - 1);
    }
}
