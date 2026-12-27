//! 6.2.10 The kerning of a pair that counts only beside certain letters: what the mode *Context Kerning* shows and writes.

use glyphcraft_kit::engine::model::{KernPattern, side_group};
use glyphcraft_kit::{Value, json};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Side, locked_pair, locks};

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
}

impl PairContext {
    /// The pair before and after the place `at` of `letters`, a line read from the left. The context that counts there, or a
    /// new one that reaches to the end of the line; where the pair ends the line, back to its start. `None` where there is no
    /// pair, or no letter beside it.
    pub fn at(index: &KernIndex, master: &str, letters: &[String], at: usize) -> Option<PairContext> {
        let left = at.checked_sub(1)?;
        let (first, second) = (letters.get(left)?, letters.get(at)?);
        let id = |place: Option<usize>| letters.get(place?).and_then(|name| index.glyph_id(name));
        let table = index.table(Direction::Ltr, master).ok()?;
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
            });
        }
        let after: Vec<String> = letters.iter().skip(at.saturating_add(1)).take(MOST).cloned().collect();
        let before: Vec<String> =
            if after.is_empty() { letters.iter().take(left).skip(left.saturating_sub(MOST)).cloned().collect() } else { Vec::new() };
        if before.is_empty() && after.is_empty() {
            return None;
        }
        let now = locks(index, Direction::Ltr, master, first, second).ok()?;
        let (one, two) = locked_pair(index, Direction::Ltr, first, second, now);
        let word = |side: Side| match side {
            Side::Glyph(name) => name,
            Side::Group(name) => format!("@{name}"),
        };
        let value = index.lookup(Direction::Ltr, master, first, second).ok().flatten().map(|pair| pair.value);
        Some(PairContext { stored: false, value, first: word(one), second: word(two), before, after, master: master.to_owned() })
    }

    /// The parameters of `kerning.setContext`; without a value the context is deleted.
    pub fn set(&self, value: Option<f64>) -> Value {
        json!({ "first": self.first, "second": self.second, "before": self.before, "after": self.after, "value": value, "master": self.master })
    }
}
