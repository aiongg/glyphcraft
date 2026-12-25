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
pub(crate) enum Lock {
    #[default]
    Stays,
    MayOpen,
}

/// Finds what the glyphs of an edited font were before the edit.
struct Before<'a> {
    font: &'a Font,
    renames: Arc<[Renamed]>,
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
            renames: pairs,
        }
    }

    /// The new name of each renamed glyph, by its old one.
    fn new_names(&self) -> HashMap<&str, &str> {
        self.renames.iter().map(|r| (r.from.as_str(), r.to.as_str())).collect()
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
pub(crate) fn keep(next: &mut Font, before: &Font, renames: &[Renamed]) -> Option<String> {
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

#[cfg(test)]
mod tests {
    use glyphcraft_model::{Component, Shape, rename_glyphs};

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
        #[allow(clippy::type_complexity)]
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

    /// Puts another component into the locked glyph of `font`: of `base`, or of the glyph it has when `None`.
    fn place(font: &mut Font, base: Option<&str>, x: f64) {
        let name = font.glyphs.iter().find(|g| g.info.locked).unwrap().name.clone();
        let mut g = font.glyph_mut(&name).unwrap();
        let Some(Shape::Component(c)) = g.layers[0].shapes.first() else { panic!("no component") };
        let base = base.unwrap_or(&c.glyph).to_string();
        g.layers[0].shapes = vec![Shape::Component(Component::new(base, x, 0.0))];
    }

    /// `C`, locked, is `A` moved by 40 and has its left side bearing. What it draws is told apart from what `A` is called.
    #[test]
    fn a_locked_composite_follows_its_base_and_nothing_else() {
        let follow = |font: &mut Font, pairs: &[(&str, &str)]| {
            let pairs: Vec<(String, String)> = pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
            rename_glyphs(font, &pairs).unwrap();
        };
        type Pairs = &'static [(&'static str, &'static str)];
        type Row = (&'static str, Pairs, bool, fn(&mut Font), bool);
        const BASE: Pairs = &[("A", "A.new")];
        const SWAP: Pairs = &[("A", "B"), ("B", "A")];
        // What is renamed, whether the references follow, what else the edit does, and whether the lock refuses it.
        let rows: &[Row] = &[
            ("base renamed", BASE, true, |_| {}, false),
            ("both renamed", &[("A", "A.new"), ("C", "C.new")], true, |_| {}, false),
            ("only the composite renamed", &[("C", "C.new")], true, |_| {}, false),
            ("a glyph it does not use renamed", &[("B", "B.new")], true, |_| {}, false),
            ("names swapped", SWAP, true, |_| {}, false),
            ("names handed on", &[("A", "B"), ("B", "B.new")], true, |_| {}, false),
            ("base renamed and redrawn", BASE, true, |f| widen(f, "A.new"), false),
            ("names swapped, the component stays behind", SWAP, false, |_| {}, true),
            ("base renamed, the component stays behind", BASE, false, |_| {}, true),
            ("base renamed, a new glyph under its name", BASE, false, |f| f.glyphs.push(Glyph::new("A")), true),
            ("both renamed and moved", &[("A", "A.new"), ("C", "C.new")], true, |f| place(f, None, 41.0), true),
            ("base renamed and moved", BASE, true, |f| place(f, None, 41.0), true),
            ("base renamed and exchanged", BASE, true, |f| place(f, Some("B"), 40.0), true),
            ("names swapped and exchanged", SWAP, true, |f| place(f, Some("A"), 40.0), true),
            ("base renamed, composite redrawn", BASE, true, |f| widen(f, "C"), true),
            ("base renamed, key changed", BASE, true, |f| f.glyph_mut("C").unwrap().info.metrics_keys.left = Some("=B".into()), true),
        ];
        let before = {
            let mut font = Font::clone(Session::with_document().font().unwrap());
            let mut c = font.glyph_mut("C").unwrap();
            c.info.locked = true;
            c.info.metrics_keys.left = Some("=A+10".into());
            c.layers[0].shapes = vec![Shape::Component(Component::new("A", 40.0, 0.0))];
            drop(c);
            font
        };
        for (what, pairs, follows, change, refused) in rows {
            let mut next = before.clone();
            if *follows {
                follow(&mut next, pairs)
            } else {
                rename(&mut next, pairs)
            }
            change(&mut next);
            let found = broken(&next, &before, &renamed(pairs), Lock::Stays);
            assert_eq!(found.as_deref(), refused.then_some("C"), "{what}");
            // An edit that does not say what it renames has exchanged the component.
            let renames = |name: &str| pairs.iter().any(|(from, _)| *from == name);
            if *follows && renames("A") && !renames("C") {
                assert_eq!(broken(&next, &before, &[], Lock::Stays).as_deref(), Some("C"), "{what}, not said");
            }
        }
        // `A` is removed and `B` takes its name.
        let mut next = before.clone();
        next.glyphs.remove("A").unwrap();
        rename(&mut next, &[("B", "A")]);
        assert_eq!(broken(&next, &before, &renamed(&[("B", "A")]), Lock::Stays).as_deref(), Some("C"));
        // What a merge left alone follows; what it moved stays as it is, and is refused.
        for (moved, refused) in [(false, None), (true, Some("C"))] {
            let mut next = before.clone();
            rename(&mut next, SWAP);
            if moved {
                place(&mut next, None, 41.0);
            }
            assert_eq!(keep(&mut next, &before, &renamed(SWAP)), None);
            assert_eq!(broken(&next, &before, &renamed(SWAP), Lock::Stays).as_deref(), refused);
        }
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
