//! What happened in a session, for hosts and agents: the event ring of `docs/control-protocol.md` § Events.
//!
//! [`Session::execute`](crate::Session::execute) records each top-level command that is not a read-only query,
//! whether it succeeded or not, and an interaction's commit records the command it kept. Documents opened, saved
//! and closed are found by comparing the open documents with what [`EventLog::observe`] saw last, so they are
//! caught whichever path changed them; the session compares before and after each recorded command and when the
//! ring is read. A change of the active document is found the same way, and so are changes to the user's settings,
//! the extensions, the glyph data and the view switches ([`EventLog::observe_session`]), whether a command or the host
//! made them. A host records its own failures that are not command runs with
//! [`Session::record_error`](crate::Session::record_error). Form dialogs belong to the window and are not seen here.

use std::collections::VecDeque;
use std::sync::{Arc, Weak};

use glyphcraft_engine_core::settings::UserSettings;
use glyphcraft_model::Font;
use serde_json::{Map, Value, json};

use crate::edit_tabs::DocTabs;
use crate::view_state::{ToolState, ViewSwitches};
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
    /// Its tab strip, if it has one: every change puts a new one in its place.
    tabs: Option<Arc<DocTabs>>,
}

impl SeenDocument {
    fn of(doc: &DocState) -> Self {
        Self {
            id: doc.id,
            title: doc.title.clone(),
            path: doc.path.as_ref().map(|p| p.display().to_string()),
            saved: Arc::downgrade(&doc.saved),
            tabs: doc.ext_arc::<DocTabs>(),
        }
    }

    fn describe(&self, action: &str) -> Value {
        json!({"action": action, "document": self.id, "title": clip(&self.title), "path": self.path.as_deref().map(clip)})
    }
}

/// Whether two looks at a document found the same tab strip.
fn same_tabs(was: &Option<Arc<DocTabs>>, now: &Option<Arc<DocTabs>>) -> bool {
    match (was, now) {
        (Some(was), Some(now)) => Arc::ptr_eq(was, now) || was == now,
        (None, Some(now)) => **now == DocTabs::default(),
        (was, None) => was.is_none(),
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
    /// Edit View's on/off switches.
    pub(crate) view: ViewSwitches,
    /// The state tools read beside the switches.
    pub(crate) tools: ToolState,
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
///
/// `more` is true when a [`ListQuery`]'s `limit` cut the page; `last` is then the last returned entry's number, so
/// passing it as the next `since` reads on.
#[derive(Clone, Debug, PartialEq)]
pub struct EventPage {
    pub events: Vec<Value>,
    pub last: u64,
    pub dropped: bool,
    pub more: bool,
}

impl EventPage {
    /// The page as the reply of `events.list`: `{events, last, dropped, more}`.
    pub fn to_json(&self) -> Value {
        json!({"events": self.events, "last": self.last, "dropped": self.dropped, "more": self.more})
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

    /// An interaction (a drag, a dialog's live preview) `begun`, `previewed`, `committed` or `cancelled`, on
    /// `document`, with `fields` of its own. A `previewed` entry takes the place of the newest entry when that is a
    /// `previewed` one too (of the same interaction: every interaction starts with `begun`), so a long drag keeps
    /// one entry, with a new sequence number each time.
    pub(crate) fn interaction(&mut self, action: &'static str, label: &str, document: u64, fields: Map<String, Value>) {
        let replaces = |e: &Event| e.kind == "interaction" && e.data.get("action").and_then(Value::as_str) == Some("previewed");
        if action == "previewed" && self.ring.back().is_some_and(replaces) {
            self.ring.pop_back();
        }
        let mut data = fields;
        data.insert("action".into(), json!(action));
        data.insert("label".into(), json!(clip(label)));
        data.insert("document".into(), json!(document));
        self.push("interaction", Value::Object(data));
    }

    /// Something failed that was not a command run.
    pub(crate) fn error(&mut self, message: &str) {
        self.push("error", json!({"message": clip(message)}));
    }

    /// The saved font of `doc` was replaced without a save: the next look records none.
    pub(crate) fn same_save(&mut self, doc: &DocState) {
        if let Some(seen) = self.documents.iter_mut().find(|seen| seen.id == doc.id) {
            seen.saved = Arc::downgrade(&doc.saved);
        }
    }

    /// Compares `docs` with what it saw last and records each document closed, opened and saved (a new saved font
    /// or a new path), in that order, then a change of the active document (`active`, a position in `docs`) and the
    /// documents whose Edit View tabs changed.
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
        let strips: Vec<Value> = self
            .documents
            .iter()
            .filter(|seen| before.iter().find(|b| b.id == seen.id).map_or(seen.tabs.is_some(), |was| !same_tabs(&was.tabs, &seen.tabs)))
            .map(|seen| json!({"area": "tabs", "document": seen.id, "tab": seen.tabs.as_ref().and_then(|t| t.strip().active())}))
            .collect();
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
        for strip in strips {
            self.push("session", strip);
        }
    }

    /// Compares the session-wide state with what it saw last and records a `settings` entry with the ids whose
    /// stored values changed, then a `session` entry for the extensions, one for the glyph data and one for the view
    /// switches if they changed.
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
        let switches = self.marks.view.changed_since(before.view);
        if !switches.is_empty() {
            self.push("session", json!({"area": "view", "switches": switches}));
        }
        let active = self.active;
        if before.tools.instructor != self.marks.tools.instructor {
            self.push("session", json!({"area": "view", "instructor": self.marks.tools.instructor.to_json(active)}));
        }
        if before.tools.hoi_axis != self.marks.tools.hoi_axis {
            self.push("session", json!({"area": "view", "hoiAxis": self.marks.tools.hoi_axis}));
        }
        let (old, new) = (&before.tools.palette, &self.marks.tools.palette);
        let info_box = (old.info_box_json() != new.info_box_json()).then(|| new.info_box_json());
        let transformations = (old.transform != new.transform).then(|| new.transform.to_json());
        if let Some(info_box) = info_box {
            self.push("session", json!({"area": "view", "infoBox": info_box}));
        }
        if let Some(transformations) = transformations {
            self.push("session", json!({"area": "view", "transformations": transformations}));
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
        EventPage { events, last: self.last, dropped, more: false }
    }

    /// The entries `query` asks for: [`EventLog::after`] its `since`, filtered and cut at its `limit`.
    pub fn after_filtered(&self, query: &ListQuery) -> EventPage {
        let page = self.after(query.since);
        query.page(page.events, page.last, page.dropped)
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

/// The kinds of entry a host records itself ([`Session::record_host_event`](crate::Session::record_host_event)): what
/// the engine cannot see from its commands. A closed list, so hosts cannot invent kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostEvent {
    /// The active tool changed: `{tool, previous}`.
    Tool,
    /// The edit selection changed: `{glyph, layer, master, nodes, paths, anchors, components, guides, hints, total}`.
    Selection,
}

impl HostEvent {
    /// The entry's `kind`.
    pub fn kind(self) -> &'static str {
        match self {
            Self::Tool => "tool",
            Self::Selection => "selection",
        }
    }
}

impl EventLog {
    /// A host's own entry. `data` that is not a JSON object is dropped; its top-level texts are cut at
    /// [`MAX_EVENT_TEXT`] bytes.
    pub(crate) fn host(&mut self, kind: HostEvent, data: Value) {
        let Value::Object(mut data) = data else { return };
        for value in data.values_mut() {
            if let Value::String(text) = value
                && text.len() > MAX_EVENT_TEXT
            {
                *text = clip(text).to_string();
            }
        }
        self.push(kind.kind(), Value::Object(data));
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

/// Most kinds one `events.list` request may name.
pub const MAX_QUERY_KINDS: usize = 32;

/// What an `events.list` request asks for: the entries after `since`, of the `kinds` named (every kind when empty),
/// about `document` (every entry when `None`), at most `limit` of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListQuery {
    pub since: u64,
    pub kinds: Vec<String>,
    pub document: Option<u64>,
    pub limit: usize,
}

impl Default for ListQuery {
    fn default() -> Self {
        Self { since: 0, kinds: Vec::new(), document: None, limit: EVENT_RING }
    }
}

impl ListQuery {
    /// Every entry after `since`.
    pub fn since(since: u64) -> Self {
        Self { since, ..Self::default() }
    }

    /// Whether `event`, as `events.list` gives it, is after `since` and passes the kind and document filters. An
    /// entry is about a document when its `document` is that id, or one of its `documents` (a command that changed
    /// several) is.
    pub fn matches(&self, event: &Value) -> bool {
        let id_of = |v: &Value| v.get("document").and_then(Value::as_u64);
        let after = event.get("seq").and_then(Value::as_u64).is_some_and(|seq| seq > self.since);
        let kind = self.kinds.is_empty() || event.get("kind").and_then(Value::as_str).is_some_and(|k| self.kinds.iter().any(|w| w == k));
        let document = match self.document {
            None => true,
            Some(id) => {
                id_of(event) == Some(id)
                    || event.get("documents").and_then(Value::as_array).is_some_and(|list| list.iter().any(|d| id_of(d) == Some(id)))
            }
        };
        after && kind && document
    }

    /// The page made of the matching `events` (oldest first) up to `limit`; `last` and `dropped` are the ring's.
    pub fn page(&self, events: Vec<Value>, last: u64, dropped: bool) -> EventPage {
        let mut kept = Vec::new();
        let mut more = false;
        for event in events.into_iter().filter(|e| self.matches(e)) {
            if kept.len() >= self.limit {
                more = true;
                break;
            }
            kept.push(event);
        }
        let last = if more { kept.last().and_then(|e| e.get("seq")).and_then(Value::as_u64).unwrap_or(last) } else { last };
        EventPage { events: kept, last, dropped, more }
    }

    /// Filters a reply of an `events.list` that reads only `since` (`{events, last, dropped}`, the window's): the
    /// reply as this query would have given it. A reply of another shape is returned as it is.
    pub fn filter_reply(&self, reply: Value) -> Value {
        let Some(Value::Array(events)) = reply.get("events") else { return reply };
        let last = reply.get("last").and_then(Value::as_u64).unwrap_or(0);
        let dropped = reply.get("dropped").and_then(Value::as_bool).unwrap_or(false);
        self.page(events.clone(), last, dropped).to_json()
    }
}

/// The parameters of an `events.list` request: `{since?, kinds?: [kind], document?: id, limit?: 1..1000}`.
pub fn list_query(params: &Value) -> Result<ListQuery> {
    let bad = |why: String| EngineError::BadParams { command: "events.list".into(), message: why };
    let since = since_param(params)?;
    let Value::Object(map) = params else { return Ok(ListQuery::since(since)) };
    let kinds = match map.get("kinds") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(list)) if list.len() <= MAX_QUERY_KINDS => list
            .iter()
            .map(|k| k.as_str().map(|k| clip(k).to_string()).ok_or_else(|| bad("`kinds` is a list of event kinds (texts)".into())))
            .collect::<Result<Vec<_>>>()?,
        Some(Value::Array(_)) => return Err(bad(format!("`kinds` names at most {MAX_QUERY_KINDS} kinds"))),
        Some(_) => return Err(bad("`kinds` is a list of event kinds (texts)".into())),
    };
    let document = match map.get("document") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_u64().ok_or_else(|| bad("`document` is a document id (a whole number)".into()))?),
    };
    let limit = match map.get("limit") {
        None | Some(Value::Null) => EVENT_RING,
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| (1..=EVENT_RING).contains(n))
            .ok_or_else(|| bad(format!("`limit` is a whole number from 1 to {EVENT_RING}")))?,
    };
    Ok(ListQuery { since, kinds, document, limit })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_events_keep_their_kind_and_drop_data_that_is_not_an_object() {
        let mut log = EventLog::default();
        log.host(HostEvent::Tool, json!({"tool": "pen", "previous": "select"}));
        log.host(HostEvent::Selection, json!([1, 2]));
        let page = log.after(0);
        assert_eq!(page.events, vec![json!({"seq": 1, "kind": "tool", "tool": "pen", "previous": "select"})]);
    }

    #[test]
    fn texts_are_cut_at_a_character_boundary() {
        assert_eq!(clip(&"é".repeat(MAX_EVENT_TEXT)).len(), MAX_EVENT_TEXT);
        assert_eq!(clip(&format!("a{}", "é".repeat(MAX_EVENT_TEXT))).len(), MAX_EVENT_TEXT - 1);
    }
}
