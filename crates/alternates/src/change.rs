//! What the window asks of the engine. Every change is one step of Undo.

use std::cell::RefCell;
use std::rc::Rc;

use glyphcraft_kit::{Cx, Value, json, plain};

use crate::model::Rule;
use crate::past::newest;

pub const FEATURE: &str = "calt";

/// Tells one row of the list from the others while its rule changes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// A rule of the font, by its id.
    Font(String),
    /// A rule that is only in the window yet.
    Draft(u64),
}

/// A rule that doesn't say enough to stand in the font.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub at: u64,
    pub rule: Rule,
    /// It stands above the rule with this id; at the end without one.
    pub above: Option<String>,
    /// The rule of the font it was until a column of it was emptied. Undo brings that one back.
    pub from: Option<String>,
}

/// What came of a change.
pub enum Came {
    /// The row has this rule now.
    Rule(Key, String),
    /// The change was refused: a rule that was only in the window stays there.
    Refused(Option<Draft>),
    /// It is over: the number of the font's step it made, `None` when the font is as it was.
    Over(Option<u64>),
}

pub type Coming = Rc<RefCell<Vec<Came>>>;

/// Runs one command, or several as one step, for the row `key`.
pub fn run(cx: &Cx<'_>, coming: &Coming, key: Key, label: &'static str, mut steps: Vec<Value>, restore: Option<Draft>) {
    let coming = Rc::clone(coming);
    cx.work(move |session, _, stand| {
        let several = steps.len() > 1;
        let (command, params) = if several {
            ("command.batch".to_owned(), json!({"label": label, "steps": steps}))
        } else {
            let step = steps.pop()?;
            (step.get("command")?.as_str()?.to_owned(), step.get("params")?.clone())
        };
        let before = session.active().map(newest);
        let refused = (session.refused_away(), session.refused_held());
        let done = session.execute(&command, &params);
        // Nothing came of it yet.
        if stand.comes_again && (session.refused_away(), session.refused_held()) != refused {
            return None;
        }
        let made = session.active().map(newest).filter(|made| before != Some(*made));
        let said = match done {
            Ok(reply) => {
                let own = if several { reply.get("results").and_then(Value::as_array).and_then(|all| all.last()).cloned() } else { Some(reply) };
                let own = own.unwrap_or_default();
                if let Some(id) = own.get("id").and_then(Value::as_str) {
                    coming.borrow_mut().push(Came::Rule(key, id.to_owned()));
                }
                let warnings: Vec<&str> = own.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
                warnings.first().map(|first| glyphcraft_kit::sentence(first))
            }
            Err(e) => {
                coming.borrow_mut().push(Came::Refused(restore));
                Some(plain(&e))
            }
        };
        coming.borrow_mut().push(Came::Over(made));
        said
    });
}

pub fn step(command: &str, params: Value) -> Value {
    json!({"command": command, "params": params})
}
