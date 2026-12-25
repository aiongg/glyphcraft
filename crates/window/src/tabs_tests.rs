//! What is selected in the tabs, as the font changes and other tabs and drawings show.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_model::{Font, LayerSide, Shape};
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

/// Nothing is another where the same is selected again.
#[test]
fn selecting_the_same_again_changes_nothing() {
    let mut window = window(&base());
    let act = select(None, &[(0, 1)], false);
    assert!(window.tab(act.clone()) && !window.tab(act));
    assert!(!window.act(&Action::Tabs { doc: DOC + 1, act: select(None, &[], false) }));
}
