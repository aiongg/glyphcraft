//! What an engine query answers. A part reads the font while it is drawn and may not run anything then, so a query is
//! asked for and its answer is there in the next frame.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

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

/// A query that took this long in a large font is asked again only when the font has rested for [`REST`]: otherwise each step
/// of a letter moved with the arrow keys waits for it.
const SLOW: Duration = Duration::from_millis(25);
const REST: f64 = 0.4;

/// The font and the state of it an answer is about, the state of the settings, and what was asked.
#[derive(Clone, PartialEq)]
struct Key {
    font: u64,
    revision: u64,
    settings: u64,
    command: &'static str,
    /// The parameters, or a text that stands for them.
    about: String,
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
    /// How long the last answer took, and the names the font had.
    took: Duration,
    names: Option<Arc<HashMap<String, usize>>>,
    /// The state of the font that is waited with, and since when.
    resting: Option<(u64, f64)>,
    /// What [`compared::go_on`] said when it was asked again last.
    compared: u64,
}

/// What a query answered, and what it was asked: an answer can be one frame older than the question.
#[derive(Clone)]
pub struct Answer {
    pub asked: Rc<Value>,
    pub value: Rc<Value>,
}

impl Slot {
    /// Whether to go on with the last answer for now: only the font changed since, none of its names did, and the answer takes
    /// long.
    fn rests(&mut self, ui: &Ui, key: &Key, names: Option<&Arc<HashMap<String, usize>>>) -> bool {
        let same_names = names.zip(self.names.as_ref()).is_some_and(|(now, then)| Arc::ptr_eq(now, then));
        let only_changed = self.answered.as_ref().is_some_and(|(known, _)| Key { revision: key.revision, ..known.clone() } == *key);
        if self.again || self.took < SLOW || !same_names || !only_changed {
            self.resting = None;
            return false;
        }
        let now = ui.input(|input| input.time);
        let since = match self.resting {
            Some((revision, since)) if revision == key.revision => since,
            _ => now,
        };
        let left = REST - (now - since);
        self.resting = (left > 0.0).then_some((key.revision, since));
        if left > 0.0 {
            ui.ctx().request_repaint_after(Duration::from_secs_f64(left));
        }
        left > 0.0
    }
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

/// Comparing the masters of a whole font for the glyphs that don't match.
mod compared {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::time::{Duration, Instant};

    use glyphcraft_kit::engine::prelude::SessionInterpExt as _;
    use glyphcraft_kit::times::timed;
    use glyphcraft_kit::{Cx, Ui};

    /// How many nodes one piece compares.
    const PIECE: usize = 20_000;
    /// How long a frame compares.
    const TIME: Duration = Duration::from_millis(6);
    /// After how many seconds the parts ask again while it goes on.
    const PAUSE: f64 = 3.0;

    /// How far a font is.
    #[derive(Default)]
    struct State {
        /// The state of the font that is compared.
        revision: u64,
        ended: bool,
        /// The frame that was given a piece last: several parts ask in one.
        frame: u64,
        /// Goes up when the parts are to ask again, and when it did.
        round: u64,
        since: f64,
    }

    thread_local! {
        /// By the font.
        static STATES: RefCell<BTreeMap<u64, State>> = const { RefCell::new(BTreeMap::new()) };
    }

    /// Compares on, and gives a number that changes when more is known.
    pub fn go_on(ui: &Ui, cx: &Cx<'_>) -> u64 {
        let Some((font, revision)) = cx.doc().map(|doc| (doc.id, doc.revision)) else { return 0 };
        let (frame, now) = (ui.ctx().cumulative_frame_nr(), ui.input(|input| input.time));
        STATES.with_borrow_mut(|states| {
            let state = states.entry(font).or_insert_with(|| State { revision, since: now, ..State::default() });
            if state.revision != revision {
                *state = State { revision, round: state.round, since: now, ..State::default() };
            }
            if state.ended || state.frame == frame {
                return state.round;
            }
            state.frame = frame;
            if now - state.since > PAUSE {
                state.since = now;
                state.round = state.round.wrapping_add(1);
            }
            cx.work(move |session, _, _| {
                let begun = Instant::now();
                let more = timed("comparing masters", || {
                    loop {
                        let more = session.check_some_compat(&[], true, PIECE);
                        if !more || begun.elapsed() > TIME {
                            break more;
                        }
                    }
                });
                STATES.with_borrow_mut(|states| {
                    if let Some(state) = states.get_mut(&font).filter(|state| !more && state.revision == revision) {
                        state.ended = true;
                        state.round = state.round.wrapping_add(1);
                    }
                });
                None
            });
            ui.ctx().request_repaint();
            state.round
        })
    }
}

/// One query of a part, with its last answer.
#[derive(Clone, Default)]
pub struct Asked(Rc<RefCell<Slot>>);

impl Asked {
    /// The answer of `command` for this font. While the font or `params` are newer than it, the last answer of the same font
    /// is given and the new one asked for: go by [`Answer::asked`], not by `params`. `None` until the first is there.
    pub fn get(&self, ui: &Ui, cx: &Cx<'_>, command: &'static str, params: &Value) -> Option<Answer> {
        self.get_about(ui, cx, command, params.to_string(), || params.clone())
    }

    /// Like [`Asked::get`], for long parameters that are not to be made in every frame, such as the names of all the glyphs
    /// selected: `about` stands for them, and is another text whenever they are others.
    pub fn get_about(&self, ui: &Ui, cx: &Cx<'_>, command: &'static str, about: String, params: impl FnOnce() -> Value) -> Option<Answer> {
        let doc = cx.doc()?;
        self.ask(ui, cx, (doc.id, doc.revision), command, about, params)
    }

    /// Like [`Asked::get`], for a query about the app and not about a font, such as its settings: it is answered without an
    /// open font too.
    pub fn get_of_app(&self, ui: &Ui, cx: &Cx<'_>, command: &'static str, params: &Value) -> Option<Answer> {
        self.ask(ui, cx, (0, 0), command, params.to_string(), || params.clone())
    }

    fn ask(&self, ui: &Ui, cx: &Cx<'_>, of: (u64, u64), command: &'static str, about: String, params: impl FnOnce() -> Value) -> Option<Answer> {
        let (font, revision) = of;
        let key = Key { font, revision, settings: SETTINGS.get(), command, about };
        let mut slot = self.0.borrow_mut();
        let names = cx.font().map(|font| Arc::clone(font.glyphs.names()));
        if (slot.again || slot.asked.as_ref() != Some(&key)) && !slot.rests(ui, &key, names.as_ref()) {
            slot.again = false;
            slot.asked = Some(key.clone());
            let (cell, params) = (Rc::clone(&self.0), params());
            cx.work(move |session, _, _| {
                let begun = Instant::now();
                let answer = timed(command, || session.query(command, &params));
                let mut slot = cell.borrow_mut();
                (slot.took, slot.names) = (begun.elapsed(), names);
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
        slot.answered.as_ref().filter(|(key, _)| key.font == font && key.command == command).map(|(_, answer)| answer.clone())
    }

    /// Whether the answer given last is to what was asked last, and not to an older question.
    pub fn is_current(&self) -> bool {
        let slot = self.0.borrow();
        slot.resting.is_none() && slot.asked.is_some() && slot.asked.as_ref() == slot.answered.as_ref().map(|(key, _)| key)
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

    /// Asks again once the engine has compared the masters of the whole font, and every few seconds until then, for as long
    /// as it is called. The comparing goes on beside it, a piece in each frame.
    pub fn ask_when_compared(&self, ui: &Ui, cx: &Cx<'_>) {
        let now = compared::go_on(ui, cx);
        let mut slot = self.0.borrow_mut();
        if slot.compared != now {
            slot.compared = now;
            slot.again = true;
        }
    }

    /// Why the engine gave no answer.
    pub fn refused(&self) -> Option<String> {
        self.0.borrow().refused.clone()
    }
}
