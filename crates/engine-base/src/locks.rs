//! The lock of a glyph, checked where a document's font is replaced: [`crate::Session::edit_renaming`] for every command,
//! and the review of a file another program changed. A command may refuse or leave out a locked glyph earlier, to say so
//! by name; whatever it forgets is refused here.
//!
//! A locked glyph keeps its drawing (layers and metrics keys) and its lock. It may be renamed, encoded, put in another
//! kerning group and removed; kerning is font data. Its components and metrics keys follow the glyphs an edit says it
//! renames, which is the same drawing; it is another one when they stay behind or when a glyph takes over a name they use.
//! Only an edit made as [`Lock::MayOpen`] takes a lock off: Lock Glyph itself, and going back to a whole earlier font.
//! Undo and redo put fonts back without an edit. What is taken from a file keeps the document's locks ([`keep`]).
//!
//! Alignment, first anchors and hint upkeep run after the check: the first two skip locked glyphs, and hint upkeep changes
//! only layers whose nodes the edit changed.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::{Font, Glyph, Renamed, with_renamed_references};

use crate::glyph_renames::GlyphRenames;

/// Most glyphs a warning names.
const MAX_NAMED: usize = 8;
/// Stands for a glyph that is gone and whose name another one took. No glyph can have this name.
const GONE: &str = "\0";

/// Whether an edit may take the lock off a glyph.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lock {
    #[default]
    Stays,
    MayOpen,
}

/// Finds what the glyphs of an edited font were before the edit.
pub struct Before<'a> {
    font: &'a Font,
    renames: Arc<[Renamed]>,
    /// The old name of each renamed glyph, by its new one.
    old_names: HashMap<String, String>,
    /// The names the renamed glyphs had.
    given_up: HashSet<String>,
}

impl<'a> Before<'a> {
    pub fn new(font: &'a Font, renames: &[Renamed]) -> Before<'a> {
        let pairs = GlyphRenames::of(renames).pairs();
        Before {
            font,
            old_names: pairs.iter().map(|r| (r.to.clone(), r.from.clone())).collect(),
            given_up: pairs.iter().map(|r| r.from.clone()).collect(),
            renames: pairs,
        }
    }

    /// The new name of each renamed glyph, by its old one.
    fn new_names(&self) -> HashMap<&str, &str> {
        self.renames.iter().map(|r| (r.from.as_str(), r.to.as_str())).collect()
    }

    /// The glyph that is `name` now; `None` for a new one, also when it has the old name of a renamed one.
    pub fn glyph(&self, name: &str) -> Option<&'a Arc<Glyph>> {
        match self.old_names.get(name) {
            Some(old) => self.font.glyph(old),
            None if self.given_up.contains(name) => None,
            None => self.font.glyph(name),
        }
    }
}

/// The first glyph that is locked in `before` and that `next` may not have as it does, by its name in `before`.
/// `renames` are the renames between the two. Only glyphs `next` no longer shares with `before` are looked into.
pub fn broken(next: &Font, before: &Font, renames: &[Renamed], lock: Lock) -> Option<String> {
    let (new, old) = (next.glyphs.as_arcs(), before.glyphs.as_arcs());
    if std::ptr::eq(new, old) {
        return None;
    }
    let was = Before::new(before, renames);
    let mut names = was.new_names();
    names.extend(was.renames.iter().filter(|r| before.glyph(&r.to).is_some() && !was.given_up.contains(&r.to)).map(|r| (r.to.as_str(), GONE)));
    new.iter().enumerate().find_map(|(i, g)| {
        // The same glyph as before draws something else when what it uses has another name now.
        if old.get(i).is_some_and(|b| Arc::ptr_eq(b, g)) && (names.is_empty() || !g.info.locked) {
            return None;
        }
        let was = was.glyph(&g.name).filter(|was| was.info.locked)?;
        let followed = with_renamed_references(was, &names);
        let drawn = followed.as_ref().unwrap_or(was);
        let redrawn = drawn.layers != g.layers || drawn.info.metrics_keys != g.info.metrics_keys;
        (redrawn || (lock == Lock::Stays && !g.info.locked)).then(|| was.name.clone())
    })
}

/// Locks the glyphs of `next` again that are locked in `before` and whose lock a file took off, and returns the warning
/// that names them. A locked glyph that was left as it is follows the `renames`.
pub fn keep(next: &mut Font, before: &Font, renames: &[Renamed]) -> Option<String> {
    let was = Before::new(before, renames);
    let names = was.new_names();
    let mut opened: Vec<String> = Vec::new();
    let mut following = Vec::new();
    for g in next.glyphs.iter() {
        let Some(was) = was.glyph(&g.name).filter(|was| was.info.locked) else { continue };
        if !g.info.locked {
            opened.push(g.name.clone());
        }
        if let Some(followed) = with_renamed_references(was, &names)
            && was.layers == g.layers
            && was.info.metrics_keys == g.info.metrics_keys
        {
            following.push((g.name.clone(), followed));
        }
    }
    for (name, followed) in following {
        if let Ok(mut g) = next.glyph_mut(&name) {
            g.layers = followed.layers;
            g.info.metrics_keys = followed.info.metrics_keys.clone();
        }
    }
    for name in &opened {
        if let Ok(mut g) = next.glyph_mut(name) {
            g.info.locked = true;
        }
    }
    let named = opened.iter().take(MAX_NAMED).map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ");
    match opened.len() {
        0 => None,
        1 => Some(format!("glyph {named} stays locked, though the file has it unlocked")),
        n if n > MAX_NAMED => Some(format!("{n} glyphs stay locked, though the file has them unlocked: {named} and others")),
        _ => Some(format!("glyphs {named} stay locked, though the file has them unlocked")),
    }
}
