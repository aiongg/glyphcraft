//! What is selected in the tabs, as the font changes and other tabs and drawings show.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::sync::Arc;

use glyphcraft_model::{Font, Glyph, LayerSide, Shape};
use glyphcraft_tools::{Item, Selection};

use crate::Action;
use crate::tabs::{Selected, TabAct};
use crate::testing::{DOC, Window, each_layer, font, letters, paths, with_glyphs};

/// The letters A and B in two masters, each drawing with two paths of four nodes.
fn base() -> Font {
    let paths = paths();
    let font = with_glyphs(&font(&["wght"], &[&[100.0], &[900.0]]), &[("A", &[]), ("B", &[])]);
    each_layer(&font, |layer| layer.shapes = paths.to_vec())
}

/// `font` with other nodes in the first path of each drawing: the first is gone, and one is new before the last.
fn edited(font: &Font) -> Arc<Font> {
    let new = Shape::Path(glyphcraft_model::Path::rect(0.0, 0.0, 9.0, 9.0));
    Arc::new(each_layer(font, |layer| {
        // A path that is new stands before the others.
        layer.shapes.insert(0, new.clone());
        let Shape::Path(path) = &mut layer.shapes[1] else { return };
        let mut node = path.nodes.remove(0);
        node.id = Default::default();
        path.nodes.insert(2, node);
    }))
}

fn window(font: &Font) -> Window {
    let mut window = Window::new(&Arc::new(font.clone()));
    let mut text = glyphcraft_textlayout::Text::new();
    text.replace(0..0, letters("AB")).unwrap();
    text.set_cursor(0);
    window.tab(TabAct::New { text, shows: true });
    window
}

fn points(nodes: &[(usize, usize)]) -> Selection {
    Selection::from_items(nodes.iter().map(|&(shape, node)| Item::Point(shape, node)))
}

fn select(tab: Option<u64>, nodes: &[(usize, usize)], ahead: bool) -> TabAct {
    TabAct::Select { tab, selection: points(nodes), focus: Some(vec![0]), image: true, ahead }
}

fn live(window: &Window) -> &Selected {
    &window.state.doc(DOC).unwrap().tabs().live().selected
}

fn read(window: &Window) -> (Vec<(usize, usize)>, Option<Vec<usize>>) {
    let selected = live(window);
    (selected.selection.points.iter().copied().collect(), selected.focus.clone())
}

#[test]
fn the_same_things_are_selected_after_a_change() {
    let base = Arc::new(base());
    let after = edited(&base);
    let start = (vec![(0, 0), (0, 3), (1, 1)], Some(vec![0]));
    let moved = (vec![(1, 3), (2, 1)], Some(vec![1]));
    let mut window = window(&base);
    window.tab(select(None, &start.0, false));
    // Shown first and withdrawn, then kept, then undone.
    for (font, open, expected) in [(&after, true, &moved), (&base, false, &start), (&after, false, &moved), (&base, false, &start)] {
        let before = Arc::clone(&window.font);
        window.tell(if open { &base } else { &before }, font, &[], open);
        assert_eq!(read(&window), *expected);
        assert!(live(&window).image && live(&window).is_from_before());
    }
    // Selected anew, what is gone meanwhile is no part of it.
    window.tell(&base, &after, &[], false);
    window.tab(select(None, &moved.0, false));
    assert!(!live(&window).is_from_before());
    window.tell(&after, &base, &[], false);
    assert_eq!(read(&window).0, [(0, 3), (1, 1)]);
}

#[test]
fn what_is_selected_for_the_next_command_waits_for_it() {
    let base = Arc::new(base());
    let (after, first) = (edited(&base), vec![(0, 0), (1, 3)]);
    let mut window = window(&base);
    window.tab(select(None, &first, true));
    // A change that is only shown, and one of something else.
    window.tell(&base, &after, &[], true);
    window.tell(&base, &base.clone(), &[], false);
    let mut renamed = Font::clone(&base);
    renamed.family_name = "Other".into();
    window.tell(&base, &Arc::new(renamed), &[], false);
    assert!(live(&window).is_ahead());
    assert_eq!(read(&window).0, first);
    window.tell(&base, &after, &[], false);
    assert!(!live(&window).is_ahead());
    assert_eq!(read(&window).0, first, "the numbers were of this drawing");
    window.tell(&after, &base, &[], false);
    assert_eq!(read(&window).0, [(0, 3)], "the first path is gone");
    // Without a command it ends when something else is selected.
    window.tab(select(None, &first, true));
    window.tab(select(None, &first, false));
    assert!(!live(&window).is_ahead());
}

#[test]
fn another_drawing_has_nothing_selected() {
    let base = base();
    for act in [TabAct::Glyph("B".into()), TabAct::Master("m1".into()), TabAct::Side(LayerSide::Background)] {
        let mut window = window(&base);
        window.tab(select(None, &[(0, 0)], false));
        let of = live(&window).target().cloned();
        window.tab(act.clone());
        assert!(live(&window).same_as(&Selected::default()) && live(&window).target().cloned() != of, "{act:?}");
        // The drawing comes back without it.
        for back in [TabAct::Side(LayerSide::Foreground), TabAct::Master("m0".into()), TabAct::Glyph("A".into())] {
            window.tab(back);
        }
        assert!(live(&window).same_as(&Selected::default()) && live(&window).target().cloned() == of, "{act:?}");
    }
}

/// A tab that goes behind keeps its nodes. Its image is selected again with a click.
#[test]
fn a_tab_that_goes_behind_lets_go_of_its_image() {
    let base = Arc::new(base());
    let mut window = window(&base);
    let ids = |window: &Window| window.state.doc(DOC).unwrap().tabs().tabs().iter().map(|tab| tab.id()).collect::<Vec<u64>>();
    let first = ids(&window)[0];
    window.tab(select(None, &[(0, 1)], false));
    // Font View shows, and the tab is still the one that is edited.
    window.tab(TabAct::Show(None));
    assert!(live(&window).image);
    window.tab(TabAct::New { text: glyphcraft_textlayout::Text::new(), shows: true });
    let second = ids(&window)[1];
    // What is behind follows the font, and can be selected in.
    window.tell(&base, &edited(&base), &[], false);
    window.tab(TabAct::Show(Some(first)));
    assert_eq!((read(&window).0, live(&window).image), (vec![(1, 0)], false));
    window.tab(select(Some(second), &[(0, 2)], false));
    assert_eq!(read(&window).0, [(1, 0)]);
    window.tab(TabAct::Show(Some(second)));
    assert_eq!((read(&window).0, live(&window).image), (vec![(0, 2)], true));
    window.tab(TabAct::Close(second));
    window.tab(TabAct::Reopen);
    assert_eq!((read(&window).0, live(&window).image), (vec![(0, 2)], false));
}

/// What is selected while a change is shown has the numbers of what is shown, also where the change comes back to the drawing it began
/// with, as it does when it is withdrawn.
#[test]
fn what_is_selected_while_a_change_is_shown_follows_it_back() {
    let base = Arc::new(base());
    let after = edited(&base);
    for (open, ends) in [(true, false), (false, false), (true, true)] {
        let mut window = window(&base);
        window.tell(&base, &after, &[], true);
        window.tab(select(None, &[(1, 3), (2, 1)], false));
        if ends {
            // Another drawing changed last.
            window.tell(&base, &base.clone(), &[], true);
        }
        window.tell(&base, &base.clone(), &[], open);
        assert_eq!(read(&window).0, [(0, 3), (1, 1)], "shown: {open}");
    }
}

/// A glyph that only a change under way has can be selected in Font View. It is let go of when the change is withdrawn, and stays
/// selected when the change is kept.
#[test]
fn a_glyph_of_a_change_that_is_withdrawn_is_not_selected() {
    let base = Arc::new(base());
    let more = Arc::new(with_glyphs(&base, &[("A", &[]), ("B", &[]), ("C", &[])]));
    for (ends, selected) in [(&base, vec!["B"]), (&more, vec!["B", "C"])] {
        let mut window = window(&base);
        window.tell(&base, &more, &[], true);
        window.tab(TabAct::Cells { selected: vec!["B".into(), "C".into()], anchor: Some("C".into()) });
        window.tell(&base, ends, &[], false);
        let tabs = window.state.doc(DOC).unwrap().tabs();
        assert_eq!(tabs.selected(), selected);
        assert_eq!(tabs.anchor(), selected.get(1).copied());
    }
}

/// Edits of other letters leave what is selected as it is, and it still follows the next edit of its own.
#[test]
fn an_edit_elsewhere_leaves_the_selection_alone() {
    let base = Arc::new(base());
    let mut other = Font::clone(&edited(&base));
    other.glyphs.remove("A");
    other.glyphs.insert(0, Glyph::clone(base.glyph("A").unwrap()));
    let other = Arc::new(other);
    let mut window = window(&base);
    window.tab(select(None, &[(0, 0), (1, 1)], false));
    let before = live(&window).clone();
    for open in [true, false] {
        window.tell(&base, &other, &[], open);
        assert_eq!(*live(&window), before, "shown: {open}");
    }
    window.tell(&other, &edited(&base), &[], false);
    assert_eq!(read(&window).0, [(2, 1)]);
}

/// A drawing that looks as it did can have other things in it, as a file has that is read again, or the same ones in another order.
/// What is selected are the things.
#[test]
fn things_that_look_the_same_are_told_apart() {
    let [Shape::Path(one), Shape::Path(mut other)] = paths() else { panic!("two paths") };
    for (node, like) in other.nodes.iter_mut().zip(&one.nodes) {
        (node.x, node.y) = (like.x, like.y);
    }
    let shapes = [one, other].map(Shape::Path);
    assert_eq!(shapes[0], shapes[1]);
    let of = |shapes: Vec<Shape>| Arc::new(each_layer(&base(), |layer| layer.shapes = shapes.clone()));
    let font = of(shapes.to_vec());
    let swapped = of(shapes.iter().rev().cloned().collect());
    let unknown = shapes.clone().map(|shape| {
        let Shape::Path(mut path) = shape else { panic!("a path") };
        path.id = Default::default();
        path.nodes.iter_mut().for_each(|node| node.id = Default::default());
        Shape::Path(path)
    });
    let read_again = of(unknown.to_vec());
    let cases = [
        ("the same ones", of(shapes.to_vec()), (vec![(0, 0), (0, 2)], Some(vec![0]))),
        ("in another order", swapped, (vec![(1, 0), (1, 2)], Some(vec![1]))),
        ("other ones", read_again, (Vec::new(), None)),
    ];
    for (what, after, expected) in cases {
        for open in [true, false] {
            let mut window = window(&font);
            window.tab(select(None, &[(0, 0), (0, 2)], false));
            assert_eq!(*font, *after, "{what}");
            window.tell(&font, &after, &[], open);
            assert_eq!(read(&window), expected, "{what}, shown: {open}");
        }
        // What is selected for the next command waits until the drawing looks different.
        let mut window = window(&font);
        window.tab(select(None, &[(0, 0), (0, 2)], true));
        window.tell(&font, &after, &[], false);
        assert!(live(&window).is_ahead(), "{what}");
    }
}

/// A letter shows the drawing of the master again, also one that has none there.
#[test]
fn a_picked_layer_is_let_go_of_whatever_the_glyph_has() {
    let font = Arc::new(with_glyphs(&base(), &[("A", &[("a2", "m0")]), ("B", &[])]));
    let mut bare = Font::clone(&font);
    bare.glyphs.get_mut("A").unwrap().layers.retain(|layer| layer.id != "m0");
    let bare = Arc::new(bare);
    let mut window = window(&font);
    window.tab(TabAct::Layers(vec![("A".into(), Some("a2".into()))]));
    window.tell(&font, &bare, &[], false);
    let picks = |window: &Window| window.state.doc(DOC).unwrap().tabs().live().layers.len();
    assert_eq!(picks(&window), 1);
    window.tab(TabAct::Layers(vec![("A".into(), None)]));
    assert_eq!(picks(&window), 0);
}

#[test]
fn several_acts_in_one_do_what_each_does() {
    let base = base();
    let (mut one, mut all) = (window(&base), window(&base));
    let text = || {
        let mut text = glyphcraft_textlayout::Text::new();
        text.replace(0..0, letters("B")).unwrap();
        text
    };
    let first = one.state.doc(DOC).unwrap().tabs().live().id();
    let acts = vec![TabAct::New { text: text(), shows: false }, TabAct::New { text: text(), shows: true }, TabAct::Close(first), TabAct::Reopen];
    for act in &acts {
        one.tab(act.clone());
    }
    assert!(all.tab(TabAct::All(acts)));
    assert_eq!(one.state, all.state);
    assert_eq!(one.state.doc(DOC).unwrap().tabs().tabs().len(), 3);
}

/// Nothing is another where the same is selected again.
#[test]
fn selecting_the_same_again_changes_nothing() {
    let mut window = window(&base());
    let act = select(None, &[(0, 1)], false);
    assert!(window.tab(act.clone()) && !window.tab(act));
    assert!(!window.act(&Action::Tabs { doc: DOC + 1, act: select(None, &[], false) }));
}
