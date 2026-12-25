//! The glyph renames an undo step made. A font holds glyphs by name only, so a renamed glyph cannot be told from a
//! removed one and a new one by comparing two fonts; an edit that renames says so
//! ([`crate::Session::edit_renaming`]), and undo, redo and the text sessions follow the glyphs by what it said.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::{Font, Renamed};

/// The renames of several edits in a row, as one list from the names before the first to the names after the last.
#[derive(Clone, Debug, Default)]
pub(crate) struct GlyphRenames {
    /// Each renamed glyph's name at the start, by the name it has now.
    start_of: HashMap<String, String>,
    /// The names at the start of all glyphs renamed so far, and of those whose name a renamed one took.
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
        self.add_known(renamed, |_| true);
    }

    /// [`GlyphRenames::add`] for renames of which only those of the glyphs with a name at the start that `known` takes
    /// count. Returns the glyphs whose names others took: the name, and the glyph's name at the start.
    fn add_known(&mut self, renamed: &[Renamed], known: impl Fn(&str) -> bool) -> Vec<(String, String)> {
        let mut moved = Vec::with_capacity(renamed.len());
        for r in renamed.iter().filter(|r| r.from != r.to) {
            // A glyph made under the old name of one renamed earlier did not exist at the start.
            let start = self.start_now(&r.from, &known);
            moved.push((r.to.clone(), start));
        }
        let mut covered = Vec::new();
        for (now, start) in moved {
            // Whatever had this name was removed, or the rename would have been refused.
            if let Some(gone) = self.start_now(&now, &known) {
                covered.push((now.clone(), gone));
            }
            if let Some(start) = start {
                self.start_of.insert(now, start);
            }
        }
        covered
    }

    /// Takes the name at the start of the glyph called `now` out; `None` when it did not exist then or does not count.
    fn start_now(&mut self, now: &str, known: &impl Fn(&str) -> bool) -> Option<String> {
        self.start_of.remove(now).or_else(|| (known(now) && self.starts.insert(now.to_string())).then(|| now.to_string()))
    }

    /// The glyphs whose names at the start and now differ, sorted by the name at the start.
    pub(crate) fn pairs(&self) -> Arc<[Renamed]> {
        let mut out: Vec<Renamed> =
            self.start_of.iter().filter(|(now, start)| now != start).map(|(now, start)| Renamed { from: start.clone(), to: now.clone() }).collect();
        out.sort_by(|a, b| a.from.cmp(&b.from));
        out.into()
    }
}

/// The renames from a document's saved font to its font now, through every edit, undo and redo since, whether the undo
/// history still holds those steps or not. It names only glyphs of the saved font, each once, so it never holds more
/// than that font has glyphs, however many renames there were.
#[derive(Clone, Debug, Default)]
pub(crate) struct SinceSaved {
    renames: GlyphRenames,
    /// The names at the start of the removed glyphs whose names others took, by that name, the last one taken last: an
    /// undo brings the glyphs back.
    covered: HashMap<String, Vec<String>>,
    /// The renames of the running batch since it began or the document was saved in it.
    in_batch: GlyphRenames,
}

impl SinceSaved {
    /// Adds the renames of an edit or of a step done again. `saved` is the font as saved.
    pub(crate) fn add(&mut self, renamed: &[Renamed], saved: &Font) {
        for (name, start) in self.renames.add_known(renamed, |name| saved.glyph(name).is_some()) {
            self.covered.entry(name).or_default().push(start);
        }
    }

    /// Keeps the renames of an edit of a running batch for [`SinceSaved::end_batch`].
    pub(crate) fn add_to_batch(&mut self, renamed: &[Renamed]) {
        self.in_batch.add(renamed);
    }

    /// Adds the renames of the batch that ends as those of one edit, which its undo takes back.
    pub(crate) fn end_batch(&mut self, saved: &Font) {
        let renamed = std::mem::take(&mut self.in_batch).pairs();
        self.add(&renamed, saved);
    }

    /// Takes back the renames of an undone step.
    pub(crate) fn undo(&mut self, renamed: &[Renamed], saved: &Font) {
        self.add(&reversed(renamed), saved);
        for r in renamed.iter().filter(|r| r.from != r.to) {
            if self.renames.start_of.contains_key(&r.to) {
                continue;
            }
            let Some(covered) = self.covered.get_mut(&r.to) else { continue };
            let start = covered.pop();
            if covered.is_empty() {
                self.covered.remove(&r.to);
            }
            if let Some(start) = start {
                self.renames.start_of.insert(r.to.clone(), start);
            }
        }
    }

    /// The glyphs whose saved and present names differ, the saved name first.
    pub(crate) fn pairs(&self) -> Arc<[Renamed]> {
        self.renames.pairs()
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

    #[test]
    fn the_renames_since_the_save_follow_undo_and_count_saved_glyphs_only() {
        let saved = Font::new("Saved");
        let (a_x, b_x) = (list(&[("A", "x")]), list(&[("B", "x")]));
        let mut since = SinceSaved::default();
        // `x`, the saved `A`, is removed before `B` takes its name.
        since.add(&a_x, &saved);
        since.add(&b_x, &saved);
        assert_eq!(since.pairs().to_vec(), b_x);
        since.undo(&b_x, &saved);
        assert_eq!(since.pairs().to_vec(), a_x, "the undo brings the saved `A` back as `x`");
        since.undo(&a_x, &saved);
        assert_eq!(since.pairs().to_vec(), list(&[]));

        // One batch: `x`, the saved `A`, is removed, `B` takes its name and then another.
        since.add(&a_x, &saved);
        since.add_to_batch(&b_x);
        since.add_to_batch(&list(&[("x", "y")]));
        since.end_batch(&saved);
        since.undo(&list(&[("B", "y")]), &saved);
        assert_eq!(since.pairs().to_vec(), a_x, "the undo of the batch brings the saved `A` back as `x`");
        since.undo(&a_x, &saved);
        assert_eq!(since.pairs().to_vec(), list(&[]));

        // A new glyph that took the name of the removed `C` is not the saved `C`.
        since.add(&list(&[("new", "C")]), &saved);
        since.add(&list(&[("C", "D.alt")]), &saved);
        assert_eq!(since.pairs().to_vec(), list(&[]));

        let held = |s: &SinceSaved| s.renames.start_of.len() + s.renames.starts.len() + s.covered.len();
        let before = held(&since);
        for i in 0..100 {
            let (from, to) = (format!("new{i}"), format!("late{i}"));
            since.add(&[Renamed { from, to }], &saved);
        }
        assert_eq!(held(&since), before, "glyphs the saved font does not have take no room");
    }
}
