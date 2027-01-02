//! Which row of a letter's History is the letter as it is in the file.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use glyphcraft_kit::Whose;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::engine::{DocState, HistoryEntry};

/// The steps of a letter as its History lists them.
pub struct Listed<'a> {
    pub letter: &'a str,
    /// Every step of the undo list that is the letter's, taken back or not, and the glyphs it changed when those are only ones
    /// the letter is made of.
    pub own: HashMap<u64, Vec<&'a str>>,
    /// The steps of the rows, from the oldest up to the last that Redo brings back.
    pub rows: Vec<u64>,
    /// How many of `rows` stand now.
    pub done: usize,
}

impl Listed<'_> {
    /// How many of the rows, from the oldest on, make the letter as it is in the file: 0 is the row Opened. `None` when no row
    /// does: a change was made after a saved step was taken back.
    ///
    /// The history is gone through from its first font to the last that Redo reaches. The steps that stood when the font was
    /// the saved one must be those of a row and all below it.
    pub fn saved(&self, doc: &DocState) -> Option<usize> {
        let undo = &doc.history.undo;
        // A step of which one glyph alone was taken back stands in part: no row is that.
        let several = |step: &u64| self.own.get(step).is_some_and(|within| within.len() > 1);
        if undo.iter().filter_map(|entry| entry.takes_back.as_ref()).any(|taken| taken.glyph.is_some() && several(&taken.step)) {
            return None;
        }
        // The letter's name before each entry of the undo list.
        let mut name = self.letter.to_owned();
        let mut names: Vec<String> = Vec::with_capacity(undo.len());
        for entry in undo.iter().rev() {
            if let Some(renamed) = entry.renames.iter().find(|renamed| renamed.to == name) {
                name.clone_from(&renamed.from);
            }
            names.push(name.clone());
        }
        names.reverse();

        let is_saved = |font: &Arc<Font>| Arc::ptr_eq(font, &doc.saved);
        let mut stand = BTreeSet::new();
        let mut saved = None;
        for (entry, name) in undo.iter().zip(&names) {
            if is_saved(&entry.font) {
                saved = Some(stand.clone());
            }
            self.follow(&mut stand, entry, name, self.own.contains_key(&entry.step));
        }
        let now: BTreeSet<u64> = self.rows.iter().take(self.done).copied().collect();
        if stand != now {
            return None;
        }
        if is_saved(&doc.font) {
            saved = Some(stand.clone());
        }
        let whose = Whose::Letter(self.letter.to_owned());
        for entry in doc.history.redo.iter().rev() {
            // A step that has no row because one of another letter comes before it counts too: no row is as the letter was then.
            let own = self.rows.contains(&entry.step) || entry.whole || whose.alone(entry) || entry.direct.iter().any(|glyph| glyph == self.letter);
            self.follow(&mut stand, entry, self.letter, own);
            if is_saved(&entry.font) {
                saved = Some(stand.clone());
            }
        }
        let saved = saved?;
        let mut below = BTreeSet::new();
        if saved.is_empty() {
            return Some(0);
        }
        self.rows
            .iter()
            .position(|step| {
                below.insert(*step);
                below == saved
            })
            .map(|at| at.saturating_add(1))
    }

    /// Goes one entry on: a step of the letter is made, taken back or done again.
    fn follow(&self, stand: &mut BTreeSet<u64>, entry: &HistoryEntry, name: &str, own: bool) {
        let Some(taken) = &entry.takes_back else {
            if own {
                stand.insert(entry.step);
            }
            return;
        };
        let within = self.own.get(&taken.step).map(Vec::as_slice).unwrap_or_default();
        let about = taken.glyph.as_deref().is_none_or(|glyph| if within.is_empty() { glyph == name } else { within.contains(&glyph) });
        if !about {
            return;
        }
        if !taken.redo {
            stand.remove(&taken.step);
        } else if self.own.contains_key(&taken.step) || self.rows.contains(&taken.step) {
            stand.insert(taken.step);
        }
    }
}
