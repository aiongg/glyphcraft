//! The glyph renames an undo step made. A font holds glyphs by name only, so a renamed glyph cannot be told from a
//! removed one and a new one by comparing two fonts; an edit that renames says so
//! ([`crate::Session::edit_renaming`]), and undo, redo and the text sessions follow the glyphs by what it said.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::Renamed;

/// The renames of several edits in a row, as one list from the names before the first to the names after the last.
#[derive(Clone, Debug, Default)]
pub(crate) struct GlyphRenames {
    /// Each renamed glyph's name at the start, by the name it has now.
    start_of: HashMap<String, String>,
    /// The names at the start of all glyphs renamed so far.
    starts: HashSet<String>,
}

impl GlyphRenames {
    /// The renames of one edit.
    pub(crate) fn of(renamed: &[Renamed]) -> GlyphRenames {
        let mut out = GlyphRenames::default();
        out.add(renamed);
        out
    }

    /// Adds the renames of the next edit, which all happen at once (`a` → `b` while `b` → `a`).
    pub(crate) fn add(&mut self, renamed: &[Renamed]) {
        let mut moved = Vec::with_capacity(renamed.len());
        for r in renamed.iter().filter(|r| r.from != r.to) {
            // A glyph made under the old name of one renamed earlier did not exist at the start.
            let start = self.start_of.remove(&r.from).or_else(|| self.starts.insert(r.from.clone()).then(|| r.from.clone()));
            moved.push((r.to.clone(), start));
        }
        for (now, start) in moved {
            // Whatever had this name was removed, or the rename would have been refused.
            self.start_of.remove(&now);
            if let Some(start) = start {
                self.start_of.insert(now, start);
            }
        }
    }

    /// The glyphs whose names at the start and now differ, sorted by the name at the start.
    pub(crate) fn pairs(&self) -> Arc<[Renamed]> {
        let mut out: Vec<Renamed> =
            self.start_of.iter().filter(|(now, start)| now != start).map(|(now, start)| Renamed { from: start.clone(), to: now.clone() }).collect();
        out.sort_by(|a, b| a.from.cmp(&b.from));
        out.into()
    }
}

/// `renames` the other way round, for undo.
pub(crate) fn reversed(renames: &[Renamed]) -> Vec<Renamed> {
    renames.iter().map(|r| Renamed { from: r.to.clone(), to: r.from.clone() }).collect()
}

/// About how many bytes `renames` holds, for the undo memory budget.
pub(crate) fn approx_bytes(renames: &[Renamed]) -> usize {
    renames.iter().fold(0usize, |sum, r| sum.saturating_add(size_of::<Renamed>()).saturating_add(r.from.len()).saturating_add(r.to.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(pairs: &[(&str, &str)]) -> Vec<Renamed> {
        pairs.iter().map(|(a, b)| Renamed { from: a.to_string(), to: b.to_string() }).collect()
    }

    #[test]
    fn renames_in_a_row_become_one_list() {
        for (steps, want) in [
            (vec![list(&[("a", "b")]), list(&[("b", "c")])], list(&[("a", "c")])),
            (vec![list(&[("a", "b"), ("b", "a")]), list(&[("a", "x")])], list(&[("a", "b"), ("b", "x")])),
            // There and back again, then on from there.
            (vec![list(&[("a", "b")]), list(&[("b", "a")])], list(&[])),
            (vec![list(&[("a", "b")]), list(&[("b", "a")]), list(&[("a", "c")])], list(&[("a", "c")])),
            // `b` was removed before `x` took its name.
            (vec![list(&[("a", "b")]), list(&[("x", "b")])], list(&[("x", "b")])),
            // A new `a` was made after the first became `b`.
            (vec![list(&[("a", "b")]), list(&[("a", "c")])], list(&[("a", "b")])),
            (vec![list(&[("a", "a")])], list(&[])),
        ] {
            let mut all = GlyphRenames::default();
            steps.iter().for_each(|s| all.add(s));
            assert_eq!(all.pairs().to_vec(), want, "{steps:?}");
        }
    }
}
