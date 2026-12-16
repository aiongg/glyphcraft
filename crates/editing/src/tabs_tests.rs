use crate::tabs::{MAX_CLOSED_TABS, TabError, TabSet};

fn three() -> (TabSet<&'static str>, [u64; 3]) {
    let mut t = TabSet::new();
    let a = t.open("a").unwrap();
    let b = t.open("b").unwrap();
    let c = t.open("c").unwrap();
    (t, [a, b, c])
}

#[test]
fn closing_the_showing_middle_tab_shows_its_left_neighbour() {
    let (mut t, [a, b, _]) = three();
    t.show(Some(b));
    t.close_position(3).unwrap();
    assert_eq!(t.active(), Some(a));
    assert_eq!(t.position(), 2);
}

#[test]
fn closing_the_first_tab_shows_font_view_and_font_view_cannot_close() {
    let (mut t, [a, ..]) = three();
    t.show(Some(a));
    t.close_position(2).unwrap();
    assert!(t.font_view_shows());
    assert_eq!(t.close_position(1), Err(TabError::FontViewCannotClose));
    assert!(matches!(t.close_position(9), Err(TabError::NoSuchPosition { .. })));
}

#[test]
fn reopen_restores_position_and_shows_it() {
    let (mut t, [_, b, c]) = three();
    t.close(1);
    assert_eq!(t.tabs().iter().map(|x| x.id).collect::<Vec<_>>(), vec![1, c]);
    assert_eq!(t.reopen(), Ok(b));
    assert_eq!(t.index(b), Some(1));
    assert_eq!(t.active(), Some(b));
    assert_eq!(t.reopen(), Err(TabError::NoClosedTab));
}

#[test]
fn next_and_previous_wrap_through_font_view() {
    let (mut t, [a, _, c]) = three();
    t.show(Some(c));
    t.show_next();
    assert!(t.font_view_shows());
    t.show_previous();
    assert_eq!(t.active(), Some(c));
    t.show_next();
    t.show_next();
    assert_eq!(t.active(), Some(a));
}

#[test]
fn closed_stack_drops_the_oldest() {
    let mut t = TabSet::new();
    for _ in 0..MAX_CLOSED_TABS + 3 {
        t.open(()).unwrap();
        t.close(0);
    }
    assert_eq!(t.closed_count(), MAX_CLOSED_TABS);
}

#[test]
fn close_others_keeps_one() {
    let (mut t, [_, b, _]) = three();
    assert_eq!(t.close_others(Some(b)).len(), 2);
    assert_eq!(t.active(), Some(b));
    assert_eq!(t.tabs().len(), 1);
}

#[test]
fn each_document_has_its_own_set_and_closed_documents_drop_theirs() {
    let mut t = TabSet::new();
    assert!(!t.follow_document(Some(1), &[1]));
    let a = t.open("one").unwrap();
    assert!(t.follow_document(Some(2), &[1, 2]));
    assert!(t.tabs().is_empty() && t.font_view_shows());
    let b = t.open("two").unwrap();
    assert_ne!(a, b);
    assert!(t.follow_document(Some(1), &[1, 2]));
    assert_eq!(t.active(), Some(a));
    assert!(t.follow_document(Some(2), &[1, 2]));
    // Document 1 closes while 2 shows: its set goes with it.
    assert!(!t.follow_document(Some(2), &[2]));
    assert!(t.follow_document(Some(1), &[1, 2]));
    assert!(t.tabs().is_empty());
}

#[test]
fn new_tab_glyph_choice() {
    let (mut t, [a, ..]) = three();
    let sel = vec!["x".to_string()];
    t.show(Some(a));
    assert_eq!(t.new_tab_glyphs(Some(vec!["g".into()]), None, &sel), Ok(vec!["g".to_string()]));
    assert_eq!(t.new_tab_glyphs(None, Some("e".into()), &sel), Ok(vec!["e".to_string()]));
    assert_eq!(t.new_tab_glyphs(None, None, &sel), Err(TabError::NoGlyph));
    t.show(None);
    assert_eq!(t.new_tab_glyphs(None, Some("e".into()), &sel), Ok(sel));
}
