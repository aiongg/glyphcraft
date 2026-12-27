use super::*;

fn letters(text: &str) -> Vec<String> {
    text.chars().map(String::from).collect()
}

/// A tab is named by its first line that has letters until it gets a name, and again when the name is cleared.
#[test]
fn a_tab_is_named_by_its_first_line_until_it_gets_a_name() {
    let mut desk = Desk::default();
    let id = desk.add(Vec::new()).unwrap();
    let title = |desk: &Desk| desk.tab(id).unwrap().title(str::to_owned);
    assert_eq!(title(&desk), None);
    let tab = desk.tab_mut(id).unwrap();
    tab.new_line();
    tab.insert(letters("ho"));
    assert_eq!(title(&desk).as_deref(), Some("ho"));
    desk.tab_mut(id).unwrap().rename("Symbols");
    desk.tab_mut(id).unwrap().insert(letters("x"));
    assert_eq!(title(&desk).as_deref(), Some("Symbols"));
    desk.tab_mut(id).unwrap().rename("  ");
    assert_eq!(title(&desk).as_deref(), Some("hox"));
}

/// The letter after the cursor opens when one leaves the Text tool; at the end of a line the one before; in an empty
/// line the nearest; in an empty tab none.
#[test]
fn leaving_the_text_opens_the_letter_at_the_cursor() {
    let mut desk = Desk::default();
    let id = desk.add(letters("abc")).unwrap();
    let tab = desk.tab_mut(id).unwrap();
    let mut open = |line, at| {
        tab.set_caret(Caret { line, at });
        tab.leave_text();
        tab.open_letter().map(str::to_owned)
    };
    assert_eq!(open(0, 1).as_deref(), Some("b"));
    assert_eq!(open(0, 3).as_deref(), Some("c"));
    let tab = desk.tab_mut(id).unwrap();
    tab.set_caret(Caret { line: 0, at: 3 });
    tab.new_line();
    tab.leave_text();
    assert_eq!(tab.open_place(), Some(Place { line: 0, letter: 2 }));
    for _ in 0..5 {
        tab.delete_back();
    }
    assert_eq!((tab.is_empty(), tab.open_place()), (true, None));
}

/// A letter that has a tab of its own gets no second one; a tab that holds more doesn't count.
#[test]
fn a_letter_opens_in_the_tab_that_holds_only_it() {
    let mut desk = Desk::default();
    let word = desk.open(&letters("nn")).unwrap();
    let alone = desk.open(&letters("n")).unwrap();
    assert_ne!(word, alone);
    assert_eq!(desk.open(&letters("n")), Some(alone));
    desk.tab_mut(alone).unwrap().insert(letters("o"));
    assert_ne!(desk.open(&letters("n")), Some(alone));
}

/// Closed tabs come back at their old places, also after Close Others.
#[test]
fn closed_tabs_come_back_where_they_stood() {
    let mut desk = Desk::default();
    let ids: Vec<TabId> = ["a", "b", "c", "d"].iter().map(|t| desk.add(letters(t)).unwrap()).collect();
    let order = |desk: &Desk| desk.tabs().iter().map(|tab| tab.id).collect::<Vec<_>>();
    assert_eq!(desk.close(ids[1]), Front::Tab(ids[2]));
    assert_eq!(desk.reopen(), Some(ids[1]));
    assert_eq!(order(&desk), ids);
    desk.close_others(ids[2]);
    assert_eq!(order(&desk), [ids[2]]);
    while desk.reopen().is_some() {}
    assert_eq!(order(&desk), ids);
}

/// Esc goes back the way one came, to the same place and size.
#[test]
fn the_way_back_ends_at_the_same_place_and_size() {
    let mut desk = Desk::default();
    let id = desk.add(letters("abc")).unwrap();
    let tab = desk.tab_mut(id).unwrap();
    let (far, near) = (Camera { x: 1.0, y: 2.0, scale: 0.5, room: [900.0, 700.0] }, Camera { x: 7.0, y: 8.0, scale: 3.0, room: [900.0, 700.0] });
    tab.camera = Some(far);
    tab.go(View::Line);
    tab.camera = Some(near);
    tab.go(View::Letter);
    assert_eq!(tab.camera, None);
    assert!(tab.go_back());
    assert_eq!((tab.view(), tab.camera), (View::Line, Some(near)));
    tab.go(View::Letter);
    tab.go(View::AllLines);
    assert_eq!((tab.view(), tab.camera), (View::AllLines, Some(far)));
    assert!(!tab.go_back());
}
