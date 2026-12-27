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
    answered: Option<(Key, Answer)>,
    refused: Option<String>,
}

/// What a query answered, and what it was asked: an answer can be one frame older than the question.
#[derive(Clone)]
pub struct Answer {
    pub asked: Rc<Value>,
    pub value: Rc<Value>,
}

impl std::ops::Deref for Answer {
    type Target = Value;

    fn deref(&self) -> &Value {
        &self.value
    }
}

/// One query of a part, with its last answer.
#[derive(Default)]
pub struct Asked(Rc<RefCell<Slot>>);

impl Asked {
    /// The answer of `command` for this font. While the font or `params` are newer than it, the last answer of the same font
    /// is given and the new one asked for: go by [`Answer::asked`], not by `params`. `None` until the first is there.
    pub fn get(&self, ui: &Ui, cx: &Cx<'_>, command: &'static str, params: &Value) -> Option<Answer> {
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
                        Ok(value) => {
                            let answer = Answer { asked: Rc::new(params), value: Rc::new(value) };
                            (slot.answered, slot.refused) = (Some((key, answer)), None);
                        }
                        Err(e) => (slot.answered, slot.refused) = (None, Some(e.to_string())),
                    }
                }
                None
            });
            ui.ctx().request_repaint();
        }
        slot.answered.as_ref().filter(|(key, _)| key.font == doc.id && key.command == command).map(|(_, answer)| answer.clone())
    }

    /// Why the engine gave no answer.
    pub fn refused(&self) -> Option<String> {
        self.0.borrow().refused.clone()
    }
}
