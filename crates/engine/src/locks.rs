//! The lock of a glyph, checked where a document's font is replaced: [`crate::Session::edit_renaming`] for every command,
//! and the review of a file another program changed. A command may refuse or leave out a locked glyph earlier, to say so
//! by name; whatever it forgets is refused here.
//!
//! A locked glyph keeps its drawing (layers and metrics keys) and its lock. It may be renamed, encoded, put in another
//! kerning group and removed; kerning is font data. Only an edit made as [`Lock::MayOpen`] takes a lock off: Lock Glyph
//! itself, and going back to a whole earlier font. Undo and redo put fonts back without an edit. What is taken from a
//! file keeps the document's locks ([`keep`]).
//!
//! Alignment, first anchors and hint upkeep run after the check: the first two skip locked glyphs, and hint upkeep changes
//! only layers whose nodes the edit changed.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::{Font, Glyph, Renamed};

use crate::glyph_renames::GlyphRenames;

/// Most glyphs a warning names.
const MAX_NAMED: usize = 8;

/// Whether an edit may take the lock off a glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lock {
    Stays,
    MayOpen,
}

/// Finds what the glyphs of an edited font were before the edit.
struct Before<'a> {
    font: &'a Font,
    /// The old name of each renamed glyph, by its new one.
    old_names: HashMap<String, String>,
    /// The names the renamed glyphs had.
    given_up: HashSet<String>,
}

impl<'a> Before<'a> {
    fn new(font: &'a Font, renames: &[Renamed]) -> Before<'a> {
        let pairs = GlyphRenames::of(renames).pairs();
        Before {
            font,
            old_names: pairs.iter().map(|r| (r.to.clone(), r.from.clone())).collect(),
            given_up: pairs.iter().map(|r| r.from.clone()).collect(),
        }
    }

    /// The glyph that is `name` now; `None` for a new one, also when it has the old name of a renamed one.
    fn glyph(&self, name: &str) -> Option<&'a Arc<Glyph>> {
        match self.old_names.get(name) {
            Some(old) => self.font.glyph(old),
            None if self.given_up.contains(name) => None,
            None => self.font.glyph(name),
        }
    }
}

/// The first glyph that is locked in `before` and that `next` may not have as it does, by its name in `before`.
/// `renames` are the renames between the two. Only glyphs `next` no longer shares with `before` are looked into.
pub(crate) fn broken(next: &Font, before: &Font, renames: &[Renamed], lock: Lock) -> Option<String> {
    let (new, old) = (next.glyphs.as_arcs(), before.glyphs.as_arcs());
    if std::ptr::eq(new, old) {
        return None;
    }
    let was = Before::new(before, renames);
    new.iter().enumerate().find_map(|(i, g)| {
        if old.get(i).is_some_and(|b| Arc::ptr_eq(b, g)) {
            return None;
        }
        let was = was.glyph(&g.name).filter(|was| was.info.locked)?;
        let redrawn = was.layers != g.layers || was.info.metrics_keys != g.info.metrics_keys;
        (redrawn || (lock == Lock::Stays && !g.info.locked)).then(|| was.name.clone())
    })
}

/// Locks the glyphs of `next` again that are locked in `before` and whose lock a file took off, and returns the warning
/// that names them.
pub(crate) fn keep(next: &mut Font, before: &Font, renames: &[Renamed]) -> Option<String> {
    let was = Before::new(before, renames);
    let opened: Vec<String> =
        next.glyphs.iter().filter(|g| !g.info.locked && was.glyph(&g.name).is_some_and(|was| was.info.locked)).map(|g| g.name.clone()).collect();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;

    /// `A` locked, `B` not.
    fn font() -> Font {
        let mut font = Font::clone(Session::with_document().font().unwrap());
        font.glyph_mut("A").unwrap().info.locked = true;
        font
    }

    fn renamed(pairs: &[(&str, &str)]) -> Vec<Renamed> {
        pairs.iter().map(|(from, to)| Renamed { from: (*from).into(), to: (*to).into() }).collect()
    }

    /// Gives the glyphs their new names, all at once.
    fn rename(font: &mut Font, pairs: &[(&str, &str)]) {
        for (from, _) in pairs {
            font.glyph_mut(from).unwrap().name = format!("{from}.moving");
        }
        for (from, to) in pairs {
            font.glyph_mut(&format!("{from}.moving")).unwrap().name = (*to).into();
        }
    }

    fn widen(font: &mut Font, name: &str) {
        font.glyph_mut(name).unwrap().layers[0].width += 10.0;
    }

    /// The names that are changed, each with the renames made in the same edit, and whether the lock of `A` refuses it.
    #[test]
    fn a_locked_glyph_is_followed_through_renames() {
        let cases: &[(&[(&str, &str)], &str, bool)] = &[
            (&[], "A", true),
            (&[], "B", false),
            (&[("A", "A.new")], "A.new", true),
            (&[("B", "B.new")], "A", true),
            (&[("B", "B.new")], "B.new", false),
            // The two change names: the locked one is called `B` now.
            (&[("A", "B"), ("B", "A")], "B", true),
            (&[("A", "B"), ("B", "A")], "A", false),
        ];
        for (pairs, changed, refused) in cases {
            let before = font();
            let mut next = before.clone();
            rename(&mut next, pairs);
            assert_eq!(broken(&next, &before, &renamed(pairs), Lock::Stays), None, "renaming alone: {pairs:?}");
            widen(&mut next, changed);
            let found = broken(&next, &before, &renamed(pairs), Lock::Stays);
            assert_eq!(found.as_deref(), refused.then_some("A"), "{changed} after {pairs:?}");
            assert_eq!(broken(&next, &before, &renamed(pairs), Lock::MayOpen), found, "the right to unlock is none to redraw");
        }
    }

    /// A glyph made under the name the locked one gave up is another glyph.
    #[test]
    fn a_new_glyph_under_the_old_name_is_not_locked() {
        let before = font();
        let mut next = before.clone();
        rename(&mut next, &[("A", "A.new")]);
        let mut other = Glyph::clone(next.glyph("B").unwrap());
        other.name = "A".into();
        next.glyphs.push(other);
        widen(&mut next, "A");
        assert_eq!(broken(&next, &before, &renamed(&[("A", "A.new")]), Lock::Stays), None);
    }

    #[test]
    fn a_lock_comes_off_only_where_it_may() {
        let before = font();
        let mut next = before.clone();
        rename(&mut next, &[("A", "A.new")]);
        next.glyph_mut("A.new").unwrap().info.locked = false;
        let renames = renamed(&[("A", "A.new")]);
        assert_eq!(broken(&next, &before, &renames, Lock::Stays).as_deref(), Some("A"));
        assert_eq!(broken(&next, &before, &renames, Lock::MayOpen), None);
        let warning = keep(&mut next, &before, &renames).unwrap();
        assert!(warning.contains("`A.new` stays locked"), "{warning}");
        assert_eq!(broken(&next, &before, &renames, Lock::Stays), None);
        assert_eq!(keep(&mut next, &before, &renames), None, "nothing is left to lock");
    }
}
