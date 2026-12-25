//! Which pairs one has checked, by the box in the list or with Return, kept on this computer and in the font.
//!
//! A mark holds what the pair's values were, so a pair that changed since is told apart. On this computer all marks are
//! one text, a part of the window's work (`frame/work.rs`): `F` and the font, then one line per pair, newest first. The font
//! carries its own marks as such lines, sorted, so that whoever opens it sees what was checked ([`Seen::note`]). A
//! pair counts as checked when either knows it with the values it has.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_engine::{DocState, font_record};
use glyphcraft_model::{Font, FontInfo};
use serde_json::Value;

use super::values::{Pair, row};
use crate::places::frame::work::written;
use crate::places::shared::store::View;

/// Most bytes the marks take in the font, as the font's record counts them.
const MAX_NOTE: usize = 200 * 1024;
/// The name of the marks in the font's record.
pub const NOTE: &str = "kern.seen";
/// Most pairs marked in one font.
const MAX_PAIRS: usize = 20_000;

/// What stands for the values of a pair whose mark was taken away.
const GONE: u32 = 0;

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
    /// The marks the font carries, as last read.
    carried: Option<(Arc<FontInfo>, HashMap<String, u32>)>,
    /// The documents one marked a pair in since they opened.
    used: HashSet<u64>,
}

/// The marks `font` carries. What cannot be read is left out.
fn carried(font: &Font) -> HashMap<String, u32> {
    let Some((_, Value::String(text))) = font_record::get(font, NOTE) else { return HashMap::new() };
    text.lines().filter_map(mark_of).take(MAX_PAIRS).map(|(values, pair)| (pair.to_string(), values)).collect()
}

/// The values and the pair of a line.
fn mark_of(line: &str) -> Option<(u32, &str)> {
    let (values, pair) = line.split_once('\t')?;
    Some((u32::from_str_radix(values, 16).ok()?, pair)).filter(|(_, pair)| pair.contains('\t'))
}

/// The font whose marks follow the line.
fn font_of(line: &str) -> Option<&str> {
    line.strip_prefix('F').filter(|_| !line.contains('\t'))
}

/// Lines of marks, as many as fit in `room` bytes of the settings file.
struct Lines {
    text: String,
    bytes: usize,
    room: usize,
}

impl Lines {
    fn new(room: usize) -> Lines {
        Lines { text: String::new(), bytes: 2, room }
    }

    /// Adds `line`, or says that it has no room.
    fn push(&mut self, line: &str) -> bool {
        // The quotes are counted once, for the whole text.
        let bytes = self.bytes.saturating_add(written(line).saturating_sub(2));
        let fits = bytes <= self.room;
        if fits {
            self.text.push_str(line);
            self.bytes = bytes;
        }
        fits
    }
}

/// The marks of two texts of [`Seen::write`] in one: those of `now` count and stand before those of `before`. What cannot be
/// read is left out.
pub fn join(now: &Value, before: &Value) -> Value {
    let mut fonts: Vec<(&str, Vec<&str>)> = Vec::new();
    let mut known: HashSet<(usize, &str)> = HashSet::new();
    for text in [now, before].into_iter().filter_map(Value::as_str) {
        let mut at = None;
        for line in text.lines() {
            if let Some(font) = font_of(line) {
                at = fonts.iter().position(|(name, _)| *name == font).or_else(|| {
                    fonts.push((font, Vec::new()));
                    fonts.len().checked_sub(1)
                });
            } else if let (Some(at), Some((_, pair))) = (at, mark_of(line))
                && let Some((_, lines)) = fonts.get_mut(at)
                && known.insert((at, pair))
            {
                lines.push(line);
            }
        }
    }
    let mut out = String::new();
    for (font, lines) in fonts {
        out.push_str(&format!("F{font}\n"));
        for line in lines {
            out.push_str(&format!("{line}\n"));
        }
    }
    Value::String(out)
}

/// Of the marks of a text of [`Seen::write`] the newest, which stand first, as many as fit in `room` bytes, and whether those
/// are all.
pub fn cut(marks: &Value, room: usize) -> (Value, bool) {
    let mut out = Lines::new(room);
    let whole = marks.as_str().unwrap_or_default().lines().all(|line| out.push(&format!("{line}\n")));
    (Value::String(out.text), whole)
}

fn key(pair: &Pair) -> String {
    format!("{}\t{}", pair.0, pair.1)
}

/// The pair's values at the drawn weights, as one number, never [`GONE`].
fn values(view: &View, pair: &Pair) -> u32 {
    let hash = row(view, pair).iter().fold(0x811c_9dc5, |hash: u32, (_, v)| {
        (v.round() as i32).to_le_bytes().iter().fold(hash, |h, b| (h ^ u32::from(*b)).wrapping_mul(0x0100_0193))
    });
    hash.max(1)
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
        let key = key(pair);
        let mine = self.marks(&view.doc.title).and_then(|m| m.pairs.get(&key)).map(|(was, _)| *was);
        let theirs = self.carried.as_ref().and_then(|(_, marks)| marks.get(&key)).copied();
        if mine.or(theirs).is_none_or(|was| was == GONE) {
            return State::New;
        }
        let now = Some(values(view, pair));
        if mine == now || theirs == now { State::Seen } else { State::Changed }
    }

    /// Reads the marks the font carries, when it is another font or one with other facts.
    pub fn follow(&mut self, font: &Font) {
        if self.carried.as_ref().is_some_and(|(info, _)| Arc::ptr_eq(info, &font.info)) {
            return;
        }
        let marks = carried(font);
        if self.carried.as_ref().map_or(!marks.is_empty(), |(_, was)| *was != marks) {
            self.clock += 1;
        }
        self.carried = Some((Arc::clone(&font.info), marks));
    }

    /// The marks for the font to carry: the ones made here, newest first while there is room, and the ones it has.
    /// `None` when no pair of it was marked since it opened.
    pub fn note(&self, doc: &DocState) -> Option<Value> {
        if !self.used.contains(&doc.id) {
            return None;
        }
        let marks = self.marks(&doc.title)?;
        let mut mine: Vec<_> = marks.pairs.iter().collect();
        mine.sort_by(|a, b| b.1.1.cmp(&a.1.1).then_with(|| a.0.cmp(b.0)));
        let mut theirs: Vec<(String, u32)> = carried(&doc.font).into_iter().filter(|(pair, _)| !marks.pairs.contains_key(pair)).collect();
        theirs.sort();
        let all = mine.into_iter().map(|(pair, (values, _))| (pair.as_str(), *values)).chain(theirs.iter().map(|(p, v)| (p.as_str(), *v)));
        let (mut kept, mut bytes) = (Vec::new(), 0usize);
        for (pair, values) in all.take(MAX_PAIRS) {
            let line = format!("{values:x}\t{pair}\n");
            // Tabs, line ends and what else JSON escapes take more than a byte.
            bytes = bytes.saturating_add(line.len() + 3 + 5 * pair.matches(['"', '\\']).count());
            if bytes > MAX_NOTE {
                break;
            }
            kept.push((pair, line));
        }
        // By name, so that looking at the same pairs again gives the very same note.
        kept.sort();
        Some(Value::String(kept.into_iter().map(|(_, line)| line).collect()))
    }

    pub fn mark(&mut self, view: &View, pair: &Pair) {
        self.set(view, pair, values(view, pair));
    }

    fn set(&mut self, view: &View, pair: &Pair, values: u32) {
        let title = &view.doc.title;
        if title.contains(['\n', '\t']) {
            return;
        }
        self.clock += 1;
        self.used.insert(view.doc.id);
        let at = self.fonts.iter().position(|m| m.font == *title);
        let mut marks = at.map_or_else(|| Marks { font: title.clone(), ..Marks::default() }, |at| self.fonts.remove(at));
        if marks.pairs.len() < MAX_PAIRS || marks.pairs.contains_key(&key(pair)) {
            marks.pairs.insert(key(pair), (values, self.clock));
        }
        self.fonts.push(marks);
        *self.text.borrow_mut() = None;
    }

    /// Takes the mark of `pair` away: what the font carries about it does not count any more.
    pub fn unmark(&mut self, view: &View, pair: &Pair) {
        self.set(view, pair, GONE);
    }

    /// Every mark as text. Whoever keeps it cuts it to the room there is ([`cut`]), and says so.
    pub fn write(&self) -> String {
        self.text.borrow_mut().get_or_insert_with(|| self.make()).clone()
    }

    fn make(&self) -> String {
        let mut out = String::new();
        for marks in self.fonts.iter().rev() {
            out.push_str(&format!("F{}\n", marks.font));
            let mut pairs: Vec<_> = marks.pairs.iter().filter(|(k, _)| !k.contains('\n')).collect();
            pairs.sort_by(|a, b| b.1.1.cmp(&a.1.1).then_with(|| a.0.cmp(b.0)));
            for (pair, (values, _)) in pairs {
                out.push_str(&format!("{values:x}\t{pair}\n"));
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
                let Some((values, pair)) = mark_of(line) else { continue };
                if marks.pairs.len() < MAX_PAIRS {
                    *clock += 1;
                    marks.pairs.insert(pair.to_string(), (values, *clock));
                }
            }
        };
        for line in text.lines() {
            if let Some(font) = font_of(line) {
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
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;

    use super::*;

    const ROOM: usize = 48 * 1024;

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
        let (text, whole) = cut(&json!(seen.write()), ROOM);
        assert!(!whole && text.to_string().len() <= ROOM);
        let text = text.as_str().unwrap();
        let mut back = Seen::default();
        back.read(text);
        assert_eq!(back.fonts[0].font, "Frost\u{e9}");
        assert_eq!(back.fonts[0].pairs.get("glyph5999\to").map(|m| m.0), Some(5_999));
        assert!(!back.fonts[0].pairs.contains_key("glyph0\to"), "the oldest went");
        assert_eq!(back.write(), text, "the order stays");
        assert_eq!(cut(&json!(text), ROOM), (json!(text), true));
        back.read("nonsense\n\tx\nFother\nzz\ta\tb\n");
        assert_eq!(back.fonts.len(), 2);
    }

    #[test]
    fn joined_marks_count_as_the_newer_has_them_and_the_oldest_go() {
        let text = |lines: &[&str]| Value::String(lines.iter().map(|line| format!("{line}\n")).collect());
        let now = text(&["FOne", "1\ta\tb", "2\ta\tc"]);
        let before = text(&["FTwo", "7\tx\ty", "nonsense", "FOne", "9\ta\tb", "3\ta\td"]);
        let both = text(&["FOne", "1\ta\tb", "2\ta\tc", "3\ta\td", "FTwo", "7\tx\ty"]);
        assert_eq!(join(&now, &before), both);
        assert_eq!(join(&now, &Value::Null), now);
        // Tabs and line ends take two bytes each.
        assert_eq!(cut(&both, 2 + 6 + 9 + 9), (now.clone(), false));
        assert_eq!(cut(&now, 2 + 6 + 9 + 9), (now, true));
        assert_eq!(cut(&both, 2 + 6 + 9 + 8), (text(&["FOne", "1\ta\tb"]), false));
    }
}
