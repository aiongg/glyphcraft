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

    /// What the window holds, until it is set again; [`Session::with_held_texts`] for one call.
    pub fn hold_texts(&mut self, texts: Vec<HeldText>) {
        self.held_texts = texts;
    }

    /// Whether the commands that run are requests of an agent in the open window.
    pub fn set_for_agent(&mut self, for_agent: bool) {
        self.for_agent = for_agent;
    }

    /// The names of the texts the window holds for `document`.
    pub fn held_for(&self, document: u64) -> Vec<String> {
        self.held_texts.iter().filter(|text| text.document == document).map(|text| text.name.clone()).collect()
    }
}

/// `reply` with `names` under `key`, when there are any.
pub fn told(mut reply: Value, key: &str, names: Vec<String>) -> Value {
    if !names.is_empty()
        && let Some(reply) = reply.as_object_mut()
    {
        reply.insert(key.into(), json!(names));
    }
    reply
}
