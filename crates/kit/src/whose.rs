//! Whose steps Undo, Redo and History are about: an open letter has its own, Font Info those of the font's own values, and the
//! Glyphs view all of them.

use glyphcraft_engine::step_scope::TakeBack;
use glyphcraft_engine::{DocState, HistoryEntry};
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq)]
pub enum Whose {
    Letter(String),
    FontInfo,
    All,
}

impl Whose {
    /// `params` of `edit.undo`, `edit.redo` or `edit.history` for these steps.
    pub fn with(&self, mut params: Value) -> Value {
        if let Some(map) = params.as_object_mut() {
            match self {
                Whose::Letter(letter) => map.insert("glyph".to_owned(), json!(letter)),
                Whose::FontInfo => map.insert("scope".to_owned(), json!("font")),
                Whose::All => None,
            };
        }
        params
    }

    /// Whether nothing else goes along when the step is taken back for the whole font.
    pub fn alone(&self, entry: &HistoryEntry) -> bool {
        match self {
            Whose::Letter(letter) if entry.whole => entry.made_in.as_ref() == Some(letter),
            Whose::Letter(letter) => matches!(&*entry.direct, [only] if only == letter),
            Whose::FontInfo => entry.whole && entry.made_in.is_none(),
            Whose::All => true,
        }
    }

    /// The steps taken back for the whole font that Redo brings back here, the next one first. They were taken back after every
    /// step that a letter took back for itself, so they come before those.
    pub fn font_redo<'a>(&self, doc: &'a DocState) -> Vec<&'a HistoryEntry> {
        // A step of the whole font belongs to each letter it changes, wherever it was made.
        let changed = |entry: &HistoryEntry| match self {
            Whose::Letter(letter) if entry.whole => entry.made_in.is_none() || entry.font.glyph(letter) != doc.font.glyph(letter),
            _ => false,
        };
        let here = |entry: &&HistoryEntry| self.alone(entry) || changed(entry);
        let redo = &doc.history.redo;
        if !redo.is_empty() {
            return redo.iter().rev().filter(|entry| entry.takes_back.is_none()).take_while(here).collect();
        }
        let Some(newest) = newest_taking_back(doc) else { return Vec::new() };
        if *self == Whose::All {
            return vec![newest];
        }
        let taken = newest.takes_back.as_ref().filter(|taken| taken.glyph.is_none() && !taken.redo);
        let step = taken.and_then(|taken| doc.history.undo.iter().find(|entry| entry.step == taken.step));
        step.filter(here).into_iter().collect()
    }
}

/// The entry that Redo for the whole font takes away again while nothing is on the redo list: the newest one that took a step
/// back and was not itself taken back. A new change ends them.
fn newest_taking_back(doc: &DocState) -> Option<&HistoryEntry> {
    let mut open: Vec<(&HistoryEntry, &TakeBack)> = Vec::new();
    for entry in &doc.history.undo {
        let Some(taken) = &entry.takes_back else {
            open.clear();
            continue;
        };
        if let Some(cancels) = taken.cancels {
            open.retain(|(entry, _)| entry.step != cancels);
            continue;
        }
        if taken.own_redo {
            open.retain(|(_, before)| before.step != taken.step || before.glyph != taken.glyph);
        } else {
            open.push((entry, taken));
        }
    }
    open.pop().map(|(entry, _)| entry)
}
