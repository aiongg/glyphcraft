//! What an engine query answers. A part reads the font while it is drawn and may not run anything then, so a query is
//! asked for and its answer is there in the next frame.

use std::cell::RefCell;
use std::rc::Rc;

use glyphcraft_kit::{Cx, Ui, Value};

/// The font and the state of it an answer is about, and what was asked.
#[derive(Clone, PartialEq)]
struct Key {
    font: u64,
    revision: u64,
    command: &'static str,
    params: String,
}

#[derive(Default)]
struct Slot {
    asked: Option<Key>,
    answered: Option<(Key, Rc<Value>)>,
    refused: Option<String>,
}

/// One query of a part, with its last answer.
#[derive(Default)]
pub struct Asked(Rc<RefCell<Slot>>);

impl Asked {
    /// The answer of `command` for this font. While the font or `params` are newer than it, the last answer of the same font
    /// is given and the new one asked for, so an answer has to say itself what it is about. `None` until the first is there.
    pub fn get(&self, ui: &Ui, cx: &Cx<'_>, command: &'static str, params: &Value) -> Option<Rc<Value>> {
        let doc = cx.doc()?;
        let key = Key { font: doc.id, revision: doc.revision, command, params: params.to_string() };
        let mut slot = self.0.borrow_mut();
        if slot.asked.as_ref() != Some(&key) {
            slot.asked = Some(key.clone());
            let (cell, params) = (Rc::clone(&self.0), params.clone());
            cx.work(move |session, _, _| {
                let answer = session.query(command, &params);
                let mut slot = cell.borrow_mut();
                // A second question may have been asked in the same frame.
                if slot.asked.as_ref() == Some(&key) {
                    match answer {
                        Ok(value) => (slot.answered, slot.refused) = (Some((key, Rc::new(value))), None),
                        Err(e) => (slot.answered, slot.refused) = (None, Some(e.to_string())),
                    }
                }
                None
            });
            ui.ctx().request_repaint();
        }
        slot.answered.as_ref().filter(|(key, _)| key.font == doc.id && key.command == command).map(|(_, value)| Rc::clone(value))
    }

    /// Why the engine gave no answer.
    pub fn refused(&self) -> Option<String> {
        self.0.borrow().refused.clone()
    }
}
