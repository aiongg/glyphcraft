//! Which pairs one has looked at, kept on this computer.
//!
//! A mark holds what the pair's values were, so a pair that changed since is told apart. All marks are one text, which
//! goes with the state of the place: `F` and the font, then one line per pair, newest first.

use std::cell::RefCell;
use std::collections::HashMap;

use super::values::{Pair, row};
use crate::places::shared::store::View;

/// Most bytes the marks take on disk; the oldest go first. The state of a place has room for 64 KB.
const MAX_TEXT: usize = 48 * 1024;
/// Most pairs marked in one font.
const MAX_PAIRS: usize = 20_000;

/// How a pair stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    New,
    Seen,
    Changed,
}

/// The marks of one font: the pair, the values it was seen with, and when.
#[derive(Default)]
struct Marks {
    font: String,
    pairs: HashMap<String, (u32, u64)>,
}

#[derive(Default)]
pub struct Seen {
    /// The fonts, the one used last at the end.
    fonts: Vec<Marks>,
    clock: u64,
    text: RefCell<Option<String>>,
}

fn key(pair: &Pair) -> String {
    format!("{}\t{}", pair.0, pair.1)
}

/// The pair's values at the drawn weights, as one number.
fn values(view: &View, pair: &Pair) -> u32 {
    row(view, pair).iter().fold(0x811c_9dc5, |hash: u32, (_, v)| {
        (v.round() as i32).to_le_bytes().iter().fold(hash, |h, b| (h ^ u32::from(*b)).wrapping_mul(0x0100_0193))
    })
}

impl Seen {
    /// Goes up with every mark.
    pub fn version(&self) -> u64 {
        self.clock
    }

    fn marks(&self, font: &str) -> Option<&Marks> {
        self.fonts.iter().rev().find(|m| m.font == font)
    }

    pub fn state(&self, view: &View, pair: &Pair) -> State {
        match self.marks(&view.doc.title).and_then(|m| m.pairs.get(&key(pair))) {
            None => State::New,
            Some((was, _)) if *was == values(view, pair) => State::Seen,
            Some(_) => State::Changed,
        }
    }

    pub fn mark(&mut self, view: &View, pair: &Pair) {
        let title = &view.doc.title;
        if title.contains(['\n', '\t']) {
            return;
        }
        self.clock += 1;
        let at = self.fonts.iter().position(|m| m.font == *title);
        let mut marks = at.map_or_else(|| Marks { font: title.clone(), ..Marks::default() }, |at| self.fonts.remove(at));
        if marks.pairs.len() < MAX_PAIRS || marks.pairs.contains_key(&key(pair)) {
            marks.pairs.insert(key(pair), (values(view, pair), self.clock));
        }
        self.fonts.push(marks);
        *self.text.borrow_mut() = None;
    }

    /// Every mark as text.
    pub fn write(&self) -> String {
        self.text.borrow_mut().get_or_insert_with(|| self.make()).clone()
    }

    fn make(&self) -> String {
        let mut out = String::new();
        for marks in self.fonts.iter().rev() {
            let head = format!("F{}\n", marks.font);
            if out.len() + head.len() > MAX_TEXT {
                break;
            }
            out.push_str(&head);
            let mut pairs: Vec<_> = marks.pairs.iter().filter(|(k, _)| !k.contains('\n')).collect();
            pairs.sort_by(|a, b| b.1.1.cmp(&a.1.1).then_with(|| a.0.cmp(b.0)));
            for (pair, (values, _)) in pairs {
                let line = format!("{values:x}\t{pair}\n");
                if out.len() + line.len() > MAX_TEXT {
                    break;
                }
                out.push_str(&line);
            }
        }
        out
    }

    /// Takes the marks of `text` in, beside the ones there are. What cannot be read is left out.
    pub fn read(&mut self, text: &str) {
        let mut fonts: Vec<Marks> = Vec::new();
        let mut lines: Vec<&str> = Vec::new();
        let close = |lines: &mut Vec<&str>, fonts: &mut Vec<Marks>, clock: &mut u64| {
            let Some(marks) = fonts.last_mut() else {
                lines.clear();
                return;
            };
            // The newest stands first in the text.
            for line in lines.drain(..).rev() {
                let Some((values, pair)) = line.split_once('\t') else { continue };
                let Ok(values) = u32::from_str_radix(values, 16) else { continue };
                if pair.contains('\t') && marks.pairs.len() < MAX_PAIRS {
                    *clock += 1;
                    marks.pairs.insert(pair.to_string(), (values, *clock));
                }
            }
        };
        for line in text.lines() {
            if let Some(font) = line.strip_prefix('F').filter(|_| !line.contains('\t')) {
                close(&mut lines, &mut fonts, &mut self.clock);
                fonts.push(Marks { font: font.to_string(), ..Marks::default() });
            } else {
                lines.push(line);
            }
        }
        close(&mut lines, &mut fonts, &mut self.clock);
        for marks in fonts.into_iter().rev() {
            let at = self.fonts.iter().position(|m| m.font == marks.font);
            match at.and_then(|at| self.fonts.get_mut(at)) {
                Some(now) => {
                    for (pair, mark) in marks.pairs {
                        now.pairs.entry(pair).or_insert(mark);
                    }
                }
                None => self.fonts.push(marks),
            }
        }
        *self.text.borrow_mut() = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_survive_being_written_and_the_newest_are_kept() {
        let mut seen = Seen::default();
        for i in 0..6_000u32 {
            seen.clock += 1;
            if seen.fonts.is_empty() {
                seen.fonts.push(Marks { font: "Frost\u{e9}".into(), ..Marks::default() });
            }
            let clock = seen.clock;
            seen.fonts[0].pairs.insert(format!("glyph{i}\to"), (i, clock));
        }
        let text = seen.write();
        assert!(text.len() <= MAX_TEXT);
        let mut back = Seen::default();
        back.read(&text);
        assert_eq!(back.fonts[0].font, "Frost\u{e9}");
        assert_eq!(back.fonts[0].pairs.get("glyph5999\to").map(|m| m.0), Some(5_999));
        assert!(!back.fonts[0].pairs.contains_key("glyph0\to"), "the oldest went");
        assert_eq!(back.write(), text, "the order stays");
        back.read("nonsense\n\tx\nFother\nzz\ta\tb\n");
        assert_eq!(back.fonts.len(), 2);
    }
}
