//! Which combinations one has looked at, kept on this computer as a part of the window's work (`frame/work.rs`).
//!
//! Each is kept with the sum of where its marks stood in every drawing, so that one that moved since is told apart.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use glyphcraft_engine::cmd::text_preview_lines::LineText;
use serde_json::{Value, json};

use super::known::Known;
use super::shaped::Shape;
use crate::places::frame::work::written;
use crate::places::shared::weights::Weight;

/// Most combinations kept, and the most bytes they take when they are written; the oldest go first.
const MAX_KEPT: usize = 20_000;
const MAX_TEXT: usize = 40 * 1024;
/// Longest title and combination kept.
const LONGEST: usize = 120;

/// The font's title, and the combination as text.
type Key = (String, String);

#[derive(Default)]
pub struct Looked {
    /// The sum it was seen with, and when.
    at: HashMap<Key, (u32, u64)>,
    clock: u64,
    /// As it is written, while nothing is added: the work of a place is asked for often.
    written: RefCell<Option<Value>>,
}

/// A combination as text; glyphs by name are told from typed characters by a stroke.
fn text(line: &LineText) -> String {
    match line {
        LineText::Text(text) => text.clone(),
        LineText::Glyphs(names) => format!("/{}", names.join("/")),
    }
}

/// Where the glyphs of `shape` stand in every drawing, as one number.
pub fn sum(shape: &Shape, known: &Known, weights: &[Weight]) -> u32 {
    let mut hash = 0x811c_9dc5_u32;
    for weight in weights.iter().filter(|w| w.drawn.is_some()) {
        for put in shape.lay(known, weight).puts.iter().filter(|p| p.on.is_some()) {
            for value in [put.dx, put.dy] {
                for byte in (value.round() as i32).to_le_bytes() {
                    hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
                }
            }
        }
    }
    hash
}

/// The bytes one combination takes: the two texts, the number, the brackets and the commas.
fn bytes(title: &str, text: &str) -> usize {
    written(title) + written(text) + 20
}

/// What two calls of [`Looked::write`] gave in one, in `room` bytes: the combinations of `now` count and stand before
/// those of `before`, so the oldest go when there are too many. What cannot be read is left out.
pub fn join(now: &Value, before: &Value, room: usize) -> Value {
    let (mut known, mut size) = (HashSet::new(), 2_usize);
    let mut out = Vec::new();
    for one in [now, before].into_iter().filter_map(Value::as_array).flatten() {
        let part = |i: usize| one.get(i);
        let texts = part(0).and_then(Value::as_str).zip(part(1).and_then(Value::as_str));
        let sum = part(2).and_then(Value::as_u64).filter(|sum| u32::try_from(*sum).is_ok());
        let (Some((title, text)), Some(sum)) = (texts, sum) else { continue };
        if !known.insert((title, text)) {
            continue;
        }
        size = size.saturating_add(bytes(title, text));
        if size > room || out.len() >= MAX_KEPT {
            break;
        }
        out.push(json!([title, text, sum]));
    }
    Value::Array(out)
}

impl Looked {
    /// Goes up with every combination looked at.
    pub fn version(&self) -> u64 {
        self.clock
    }

    /// The sum `line` was seen with.
    pub fn seen(&self, title: &str, line: &LineText) -> Option<u32> {
        self.at.get(&(title.to_string(), text(line))).map(|(sum, _)| *sum)
    }

    pub fn mark(&mut self, title: &str, line: &LineText, sum: u32) {
        let key = (title.to_string(), text(line));
        if key.0.len() > LONGEST || key.1.len() > LONGEST || (self.at.len() >= MAX_KEPT && !self.at.contains_key(&key)) {
            return;
        }
        self.clock += 1;
        self.at.insert(key, (sum, self.clock));
        *self.written.borrow_mut() = None;
    }

    /// The combinations as a saved window keeps them, the newest first.
    pub fn write(&self) -> Value {
        self.written.borrow_mut().get_or_insert_with(|| self.make()).clone()
    }

    fn make(&self) -> Value {
        let mut all: Vec<(&Key, &(u32, u64))> = self.at.iter().collect();
        all.sort_by_key(|a| std::cmp::Reverse(a.1.1));
        let mut size = 2;
        let room = |((title, text), _): &(&Key, &(u32, u64))| {
            size += bytes(title, text);
            size <= MAX_TEXT
        };
        Value::Array(all.into_iter().take_while(room).map(|((title, text), (sum, _))| json!([title, text, sum])).collect())
    }

    /// Takes in what [`Looked::write`] gave; what cannot be read is left out.
    pub fn read(&mut self, state: &Value) {
        for one in state.as_array().into_iter().flatten().rev().take(MAX_KEPT) {
            let part = |i: usize| one.get(i);
            let (Some(title), Some(text), Some(sum)) =
                (part(0).and_then(Value::as_str), part(1).and_then(Value::as_str), part(2).and_then(Value::as_u64))
            else {
                continue;
            };
            let Ok(sum) = u32::try_from(sum) else { continue };
            if title.len() <= LONGEST && text.len() <= LONGEST && self.at.len() < MAX_KEPT {
                self.clock += 1;
                let now = (sum, self.clock);
                self.at.entry((title.to_string(), text.to_string())).or_insert(now);
            }
        }
        *self.written.borrow_mut() = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_looked_at_survives_being_written_the_newest_first() {
        let mut looked = Looked::default();
        for i in 0..3_000 {
            looked.mark("Frost\u{e9}", &LineText::Text(format!("a{i}\u{301}")), i);
        }
        let kept = looked.write();
        assert!(kept.to_string().len() <= MAX_TEXT);
        let mut back = Looked::default();
        back.read(&kept);
        assert_eq!(back.seen("Frost\u{e9}", &LineText::Text("a2999\u{301}".into())), Some(2_999));
        assert_eq!(back.seen("Frost\u{e9}", &LineText::Text("a0\u{301}".into())), None, "the oldest went");
        assert_eq!(back.write(), kept, "the order stays");
    }

    #[test]
    fn joined_combinations_count_as_the_newer_has_them() {
        let now = json!([["One", "a", 1], ["One", "b", 2]]);
        let before = json!([["One", "a", 9], 7, ["Two", "a", 3], ["Two", "b"]]);
        assert_eq!(join(&now, &before, MAX_TEXT), json!([["One", "a", 1], ["One", "b", 2], ["Two", "a", 3]]));
        assert_eq!(join(&now, &before, 2 + 2 * bytes("One", "a")), now);
    }
}
