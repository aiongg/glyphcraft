//! What an engine query answers. A part reads the font while it is drawn and may not run anything then, so a query is
//! asked for and its answer is there in the next frame.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use glyphcraft_kit::times::timed;
use glyphcraft_kit::{Cx, Ui, Value};

thread_local! {
    /// How often a part of the window changed the settings the queries read.
    static SETTINGS: Cell<u64> = const { Cell::new(0) };
}

/// Every query is asked again: the settings changed, such as the scripts or the filters of the Glyphs view, and that is no
/// new state of the font. For a part that changes them for another; a part that asks itself has [`Asked::forget`].
pub fn settings_changed() {
    SETTINGS.set(SETTINGS.get().wrapping_add(1));
}

/// The font and the state of it an answer is about, the state of the settings, and what was asked.
#[derive(Clone, PartialEq)]
struct Key {
    font: u64,
    revision: u64,
    settings: u64,
    command: &'static str,
    params: String,
}

#[derive(Default)]
struct Slot {
    asked: Option<Key>,
    /// The same is to be asked once more.
    again: bool,
    answered: Option<(Key, Answer)>,
    /// When it was asked again last, by [`Asked::ask_on`].
    since: f64,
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

impl Answer {
    /// Whether an answer of `fontView.queryGlyphs` with [`COMPARED`] leaves out glyphs whose masters were not compared yet.
    pub fn compares_on(&self) -> bool {
        self.value.get("compatibilityPending").and_then(Value::as_u64).is_some_and(|left| left > 0)
    }
}

/// `work` of `fontView.queryGlyphs`: how many nodes one answer compares to find masters that don't match.
pub const COMPARED: u64 = 100_000;

/// One query of a part, with its last answer.
#[derive(Default)]
pub struct Asked(Rc<RefCell<Slot>>);

impl Asked {
    /// The answer of `command` for this font. While the font or `params` are newer than it, the last answer of the same font
    /// is given and the new one asked for: go by [`Answer::asked`], not by `params`. `None` until the first is there.
    pub fn get(&self, ui: &Ui, cx: &Cx<'_>, command: &'static str, params: &Value) -> Option<Answer> {
        let doc = cx.doc()?;
        let key = Key { font: doc.id, revision: doc.revision, settings: SETTINGS.get(), command, params: params.to_string() };
        let mut slot = self.0.borrow_mut();
        if slot.again || slot.asked.as_ref() != Some(&key) {
            slot.again = false;
            slot.asked = Some(key.clone());
            let (cell, params) = (Rc::clone(&self.0), params.clone());
            cx.work(move |session, _, _| {
                let answer = timed(command, || session.query(command, &params));
                let mut slot = cell.borrow_mut();
                // A second question may have been asked in the same frame.
                if slot.asked.as_ref() == Some(&key) {
                    match answer {
                        Ok(value) => {
                            let answer = Answer { asked: Rc::new(params), value: Rc::new(value) };
                            (slot.answered, slot.refused) = (Some((key, answer)), None);
                        }
                        Err(e) => (slot.answered, slot.refused) = (None, Some(glyphcraft_kit::plain(&e))),
                    }
                }
                None
            });
            ui.ctx().request_repaint();
        }
        slot.answered.as_ref().filter(|(key, _)| key.font == doc.id && key.command == command).map(|(_, answer)| answer.clone())
    }

    /// Asks again the next time, for an answer that depends on more than the font: on settings, or on work the engine
    /// does a piece at a time. The last answer is given until the new one is there.
    pub fn forget(&self) {
        self.0.borrow_mut().again = true;
    }

    /// Asks again every half second, for as long as it is called: for an answer that isn't complete, as the engine does the
    /// work a piece at a time.
    pub fn ask_on(&self, ui: &Ui) {
        const PAUSE: f64 = 0.5;
        let now = ui.input(|input| input.time);
        let mut slot = self.0.borrow_mut();
        if now - slot.since >= PAUSE {
            slot.since = now;
            slot.again = true;
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(PAUSE));
    }

    /// Why the engine gave no answer.
    pub fn refused(&self) -> Option<String> {
        self.0.borrow().refused.clone()
    }
}
