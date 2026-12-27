//! `locks` of `glyphcraft_engine_base`, with the commands installed.

use glyphcraft_engine_base::locks::*;
use glyphcraft_model::Font;
use glyphcraft_model::Glyph;
use glyphcraft_model::Renamed;

use glyphcraft_engine::Session;
use glyphcraft_model::{Component, Shape, rename_glyphs};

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
