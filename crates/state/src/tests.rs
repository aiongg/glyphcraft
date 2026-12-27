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

/// The letter before the cursor opens when one leaves the Text tool; at the start of a line the one after; in an empty
/// line the nearest; in an empty tab none. So from a letter to the text and back it is the same one.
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
    assert_eq!(open(0, 0).as_deref(), Some("a"));
    assert_eq!(open(0, 1).as_deref(), Some("a"));
    assert_eq!(open(0, 3).as_deref(), Some("c"));
    let tab = desk.tab_mut(id).unwrap();
    for letter in 0..3 {
        tab.open_at(Place { line: 0, letter });
        tab.enter_text();
        assert_eq!(tab.caret(), Caret { line: 0, at: letter + 1 });
        tab.leave_text();
        assert_eq!(tab.open_place(), Some(Place { line: 0, letter }));
    }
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

/// The tabs come back as they were left, and nothing damaged in the file gets into them.
#[test]
fn a_desk_comes_back_as_it_was_left() {
    let (mut desk, mut stand) = (Desk::default(), Stand::default());
    desk.add(letters("abc")).unwrap();
    let second = desk.add(letters("no")).unwrap();
    let tab = desk.tab_mut(second).unwrap();
    tab.rename("Pairs");
    tab.new_line();
    tab.insert(letters("xyz"));
    tab.line_mut(1).unwrap().master = Some("bold".to_owned());
    tab.open_at(Place { line: 1, letter: 2 });
    tab.go(View::Letter);
    tab.camera = Some(Camera { x: 3.0, y: -4.0, scale: 0.5, room: [900.0, 600.0] });
    stand.front = Front::Tab(second);

    let kept = KeptDesk::of(&desk, &stand);
    let read: KeptDesk = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
    let mut shown = Stand::default();
    let again = read.again(&mut shown);
    assert_eq!(KeptDesk::of(&again, &shown), kept);
    let tab = again.front(shown.front).unwrap();
    assert_eq!((tab.own_name(), tab.open_letter(), tab.view()), (Some("Pairs"), tab.letter(Place { line: 1, letter: 2 }), View::Letter));

    let damaged = r#"{"front": 9, "tabs": [{"lines": [{"letters": ["a"], "size": -5}], "caret": [7, 7], "open": [3, 3], "view": "letter",
        "camera": {"x": 0, "y": 0, "scale": 0, "room": [1, 1]}}, {"lines": [], "view": "letter"}]}"#;
    let again = serde_json::from_str::<KeptDesk>(damaged).unwrap().again(&mut shown);
    assert_eq!(shown.front, Front::Glyphs);
    let [first, empty] = again.tabs() else { panic!("two tabs") };
    assert_eq!((first.open_letter(), first.caret(), first.camera), (Some("a"), Caret { line: 0, at: 1 }, None));
    assert!(first.lines()[0].size > 0.0);
    assert_eq!((empty.lines().len(), empty.view(), empty.open_place()), (1, View::AllLines, None));
}

/// A letter in a master of its own keeps it while others are typed and taken back; ⌘ and a number take the whole line, or go to
/// the letter in that master where it stands side by side.
#[test]
fn a_letter_keeps_its_own_master_through_typing_and_undo() {
    let (mut desk, mut stand) = (Desk { first_master: Some("light".to_owned()), ..Desk::default() }, Stand::default());
    let id = desk.add(letters("abc")).unwrap();
    stand.front = Front::Tab(id);
    let shown = |desk: &Desk| {
        let line = &desk.tabs()[0].lines()[0];
        (0..line.letters.len()).map(|at| format!("{}{}", line.letters[at], &line.master_of(at).unwrap()[..1])).collect::<String>()
    };
    desk.tab_mut(id).unwrap().open_at(Place { line: 0, letter: 1 });
    desk.show_letter_master(&mut stand, "bold");
    assert_eq!(shown(&desk), "albbcl");
    let tab = desk.tab_mut(id).unwrap();
    tab.set_caret(Caret { line: 0, at: 0 });
    tab.insert(letters("x"));
    assert_eq!(shown(&desk), "xlalbbcl");
    // Changed after the typing: Undo leaves it.
    desk.tab_mut(id).unwrap().open_at(Place { line: 0, letter: 3 });
    desk.show_letter_master(&mut stand, "bold");
    assert!(desk.tab_mut(id).unwrap().undo());
    assert_eq!(shown(&desk), "albbcb");
    let tab = desk.tab_mut(id).unwrap();
    tab.open_at(Place { line: 0, letter: 1 });
    tab.show_masters(&["light".to_owned(), "bold".to_owned(), "wide".to_owned()]);
    assert_eq!(tab.open_place(), Some(Place { line: 0, letter: 2 }));
    assert_eq!(shown(&desk), "alblbbbwcb");
    desk.show_master(&mut stand, "wide");
    assert_eq!((desk.tabs()[0].open_place(), shown(&desk).as_str()), (Some(Place { line: 0, letter: 3 }), "alblbbbwcb"));
    assert!(desk.tab_mut(id).unwrap().undo());
    assert_eq!(shown(&desk), "albbcb");
    desk.show_master(&mut stand, "wide");
    assert_eq!(shown(&desk), "awbwcw");
}

/// A sample text of two lines takes the place of one line, and one line that of both; the other lines stay.
#[test]
fn lines_take_the_place_of_others_with_their_weight_and_size() {
    let mut desk = Desk::default();
    let id = desk.add(letters("ab")).unwrap();
    let tab = desk.tab_mut(id).unwrap();
    tab.set_caret(Caret { line: 0, at: 2 });
    tab.new_line();
    tab.insert(letters("cd"));
    let first = tab.line_mut(0).unwrap();
    (first.master, first.size) = (Some("bold".to_owned()), 40.0);
    let rows = |tab: &Tab| tab.lines().iter().map(|line| line.letters.concat()).collect::<Vec<_>>();
    tab.replace_lines(0, 1, vec![Line::new(letters("no")), Line::new(letters("HO"))]);
    assert_eq!(rows(tab), ["no", "HO", "cd"]);
    assert_eq!((tab.lines()[1].master.as_deref(), tab.lines()[1].size), (Some("bold"), 40.0));
    assert_eq!((tab.caret(), tab.open_letter()), (Caret { line: 1, at: 2 }, Some("O")));
    tab.replace_lines(0, 2, Vec::new());
    assert_eq!(rows(tab), ["", "cd"]);
    tab.replace_lines(5, 1, vec![Line::new(letters("x"))]);
    assert_eq!(rows(tab), ["", "cd"]);
}

#[test]
fn what_is_selected_has_a_new_number_after_a_change_and_equals_the_same_names() {
    let names = || ["A".to_owned(), "B".to_owned()];
    let picked = Picked::from_iter(names());
    let mut copy = picked.clone();
    assert_eq!((copy.version(), &copy), (picked.version(), &picked));
    copy.insert("C".to_owned());
    assert_ne!((copy.version(), &copy), (picked.version(), &picked));
    copy.remove("C");
    assert_ne!(copy.version(), picked.version());
    // The set of a tab is made again in every frame.
    assert_eq!(Picked::from_iter(names()), picked);
    assert_eq!(serde_json::to_value(&picked).unwrap(), serde_json::json!(["A", "B"]));

    let mut stand = Stand { picked: picked.clone(), ..Stand::default() };
    stand.follow(|_| None);
    assert_eq!(stand.picked.version(), picked.version());
    stand.follow(|name| (name == "A").then_some("D"));
    assert_eq!(stand.picked, Picked::from_iter(["B".to_owned(), "D".to_owned()]));
}
