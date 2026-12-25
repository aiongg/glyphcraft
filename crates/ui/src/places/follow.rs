//! What follows a command: a place asks for both at once ([`PlaceCx::run_then`](super::PlaceCx::run_then)), and the window
//! carries the second out with the command's reply ([`Place::follow`](super::Place::follow)).
//!
//! What was made is what the reply names, so nobody looks for it by its value or its name. What follows ends with the reply:
//! it is not carried out, then or later, when
//!
//! - the command was refused, or its dialog was cancelled;
//! - the command left another font in front than the one it was asked for, or that font was closed meanwhile. While another
//!   font shows, the reply waits, and what follows with it;
//! - the font changed once more since, as with Undo;
//! - the place that asked no longer shows.

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_model::Font;
use serde_json::Value;

use super::Question;
use crate::shell::font_info_tabs::{EntryKey, EntryKind};

/// The command that runs others as one undo step, and the one that adds a style.
const BATCH: &str = "command.batch";
const ADD_STYLE: &str = "font.instance.add";

/// What follows a command. The numbers are places among the steps of a batch; any other command is its own step 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    /// One goes to where the style lies that this step adds, or the master.
    Hold(usize),
    /// The master, the style or the axis this step adds is selected in its list.
    Master(usize),
    Style(usize),
    Axis(usize),
    /// The rule the command wrote is chosen.
    Rule,
    /// The feature the command added is chosen.
    Feature,
    /// The first glyph the command made opens in Edit.
    Glyph,
    /// Of the glyphs that were to be added the first mark is chosen: a new one, else one the font had.
    Mark,
}

/// What a command made, by its name in the font as the command left it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Made {
    /// By its id.
    Master(String),
    /// By their places among the styles and the axes of the font.
    Style(usize),
    Axis(usize),
    /// By its id among the rules, which counts as long as the features stay as they are.
    Rule(String),
    /// By its place among the features of the font.
    Feature(usize),
    Glyph(Arc<str>),
    /// The new glyphs, then those the font had already.
    Glyphs(Vec<Arc<str>>),
}

/// A reply on its way to the place that asked.
#[derive(Debug)]
pub(crate) struct Answer {
    pub question: Question,
    pub out: Result<Value, String>,
    /// The document in front once the command had run, and its font right after. `None` when the command did not run.
    pub ran: Option<(u64, Arc<Font>)>,
}

impl Answer {
    /// The document it is about.
    pub fn doc(&self) -> Option<u64> {
        self.ran.as_ref().map(|(id, _)| *id)
    }
}

impl Then {
    /// What the reply of `command` says was made. `None` when it says nothing of the kind.
    pub(crate) fn made(self, command: &CommandRef, reply: &Value) -> Option<Made> {
        let id = |reply: &Value, at: &str| reply.pointer(at).and_then(Value::as_str).map(str::to_string);
        match self {
            Then::Hold(n) => style(command, reply, n).map(Made::Style).or_else(|| Then::Master(n).made(command, reply)),
            Then::Style(n) => style(command, reply, n).map(Made::Style),
            Then::Master(n) => {
                let reply = step(command, reply, n)?;
                id(reply, "/master/id").or_else(|| id(reply, "/masters/0/id")).map(Made::Master)
            }
            Then::Axis(n) => index(step(command, reply, n)?, "/axis/index").map(Made::Axis),
            Then::Rule => id(reply, "/id").map(Made::Rule),
            Then::Feature => EntryKey::from_json(reply).filter(|key| key.kind == EntryKind::Feature).map(|key| Made::Feature(key.index)),
            Then::Glyph => id(reply, "/glyphs/0").map(|name| Made::Glyph(name.into())),
            Then::Mark => {
                let names = ["added", "existing"].into_iter().filter_map(|key| reply.get(key)?.as_array()).flatten();
                let names: Vec<Arc<str>> = names.filter_map(Value::as_str).map(Arc::from).collect();
                (!names.is_empty()).then_some(Made::Glyphs(names))
            }
        }
    }
}

/// The reply of the step `n` of `command`.
fn step<'a>(command: &CommandRef, reply: &'a Value, n: usize) -> Option<&'a Value> {
    if command.id == BATCH { reply.get("results")?.get(n) } else { Some(reply).filter(|_| n == 0) }
}

fn index(reply: &Value, at: &str) -> Option<usize> {
    reply.pointer(at).and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok())
}

/// The place of the style that the step `n` added, once all steps ran: one that a later step puts before it moves it on.
fn style(command: &CommandRef, reply: &Value, n: usize) -> Option<usize> {
    let mut at = index(step(command, reply, n)?, "/index")?;
    let steps = command.params.get("steps").and_then(Value::as_array).into_iter().flatten();
    for (later, one) in steps.enumerate().skip(n.saturating_add(1)) {
        if one.get("command").and_then(Value::as_str) == Some(ADD_STYLE) && index(step(command, reply, later)?, "/index")? <= at {
            at = at.saturating_add(1);
        }
    }
    Some(at)
}

#[cfg(test)]
mod tests;
