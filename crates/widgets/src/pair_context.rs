//! 6.2.10 The kerning of a pair that counts only beside certain letters: what the mode *Context Kerning* shows and writes.

use glyphcraft_kit::engine::model::{KernPattern, side_group};
use glyphcraft_kit::{Value, json};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Side, locked_pair, locks};
use unicode_normalization::char::is_combining_mark;

/// The most letters a new context names on one side.
const MOST: usize = 64;

/// The context of a pair in a line, and the value that counts in it.
pub struct PairContext {
    /// The context is in the font; otherwise a value that is typed makes it.
    pub stored: bool,
    /// Without a context of its own that of the ordinary pair.
    pub value: Option<f64>,
    first: String,
    second: String,
    before: Vec<String>,
    after: Vec<String>,
    master: String,
    direction: Direction,
    /// The two letters themselves.
    letters: [String; 2],
}

impl PairContext {
    /// The pair before and after the place `at` of `letters`, a line in reading order; marks count as part of the letter
    /// before them. The context that counts there, or a new one that reaches to the end of the line, or of the stretch that
    /// reads this way; where the pair ends it, back to its start. `None` where there is no pair, or no letter beside it.
    pub fn at(index: &KernIndex, direction: Direction, master: &str, letters: &[String], at: usize) -> Option<PairContext> {
        let (letters, at) = without_marks(index, direction, letters, at);
        let letters = letters.as_slice();
        let left = at.checked_sub(1)?;
        let (first, second) = (letters.get(left)?, letters.get(at)?);
        let id = |place: Option<usize>| letters.get(place?).and_then(|name| index.glyph_id(name));
        let table = index.table(direction, master).ok()?;
        let found =
            table.contextual(index.glyph_id(first)?, index.glyph_id(second)?, &|away| id(left.checked_sub(away.saturating_add(1))), &|away| {
                id(at.checked_add(away.saturating_add(1)))
            });
        if let Some((found, pattern)) = found.and_then(|found| Some((found, KernPattern::parse(found.context)?))) {
            let side = |side: &str| side_group(side).map_or_else(|| side.to_owned(), |group| format!("@{group}"));
            let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
            return Some(PairContext {
                stored: true,
                value: Some(found.value),
                first: side(pattern.first),
                second: side(pattern.second),
                before: names(&pattern.before),
                after: names(&pattern.after),
                master: master.to_owned(),
                direction,
                letters: [first.clone(), second.clone()],
            });
        }
        let after: Vec<String> = letters.iter().skip(at.saturating_add(1)).take(MOST).cloned().collect();
        let before: Vec<String> =
            if after.is_empty() { letters.iter().take(left).skip(left.saturating_sub(MOST)).cloned().collect() } else { Vec::new() };
        if before.is_empty() && after.is_empty() {
            return None;
        }
        let now = locks(index, direction, master, first, second).ok()?;
        let (one, two) = locked_pair(index, direction, first, second, now);
        let word = |side: Side| match side {
            Side::Glyph(name) => name,
            Side::Group(name) => format!("@{name}"),
        };
        let value = index.lookup(direction, master, first, second).ok().flatten().map(|pair| pair.value);
        Some(PairContext {
            stored: false,
            value,
            first: word(one),
            second: word(two),
            before,
            after,
            master: master.to_owned(),
            direction,
            letters: [first.clone(), second.clone()],
        })
    }

    /// The two letters of the pair, without the marks between them.
    pub fn letters(&self) -> &[String; 2] {
        &self.letters
    }

    /// The parameters of `kerning.setContext`; without a value the context is deleted.
    pub fn set(&self, value: Option<f64>) -> Value {
        json!({
            "first": self.first, "second": self.second, "before": self.before, "after": self.after, "value": value,
            "master": self.master, "direction": self.direction.name(),
        })
    }
}

/// The letters around the place `at` that are shaped in one run with it, without marks, and the place among them. The font
/// skips marks where it kerns, and shapes letters of the other direction, and numbers in a line from the right, apart.
fn without_marks(index: &KernIndex, direction: Direction, letters: &[String], at: usize) -> (Vec<String>, usize) {
    let of = |name: &String| character(index, name);
    let apart = |name: &&String| {
        of(name).is_some_and(|c| match direction {
            Direction::Rtl => c.is_numeric() || (c.is_alphabetic() && !from_right(c)),
            _ => from_right(c),
        })
    };
    let is_letter = |name: &&String| !of(name).is_some_and(is_combining_mark);
    let (before, after) = letters.split_at(at.min(letters.len()));
    let mut before: Vec<String> = before.iter().rev().take_while(|name| !apart(name)).filter(is_letter).cloned().collect();
    before.reverse();
    let at = before.len();
    before.extend(after.iter().take_while(|name| !apart(name)).filter(is_letter).cloned());
    (before, at)
}

/// The character of a glyph, or that of the glyph its name comes from: `qamats-hb.alt` is a mark as `qamats-hb` is one.
fn character(index: &KernIndex, name: &str) -> Option<char> {
    let of = |name: &str| index.glyph(name)?.unicodes.first().copied().and_then(char::from_u32);
    of(name).or_else(|| of(name.split_once('.')?.0))
}

/// Whether a letter belongs to a script written from right to left.
fn from_right(c: char) -> bool {
    matches!(u32::from(c), 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x1_0800..=0x1_0FFF | 0x1_E800..=0x1_EFFF) && !c.is_numeric()
}
