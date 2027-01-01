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
    assert_eq!(desk.reopen(|_| true), Some(ids[1]));
    assert_eq!(order(&desk), ids);
    desk.close_others(ids[2]);
    assert_eq!(order(&desk), [ids[2]]);
    while desk.reopen(|_| true).is_some() {}
    assert_eq!(order(&desk), ids);
}

/// One step at a time: out of a component's background, the component, and the background it was opened in.
#[test]
fn going_out_ends_at_the_front_of_the_letter() {
    let mut desk = Desk::default();
    let id = desk.add(letters("abc")).unwrap();
    let tab = desk.tab_mut(id).unwrap();
    let behind = Drawing { background: true, ..Drawing::default() };
    tab.open_drawing(behind.clone());
    tab.go_inside(1, "dot".to_owned());
    tab.open_drawing(behind.clone());
    assert!(tab.go_out());
    assert_eq!((tab.open_letter(), tab.drawing()), (Some("dot"), None));
    assert!(tab.go_out());
    assert_eq!((tab.open_letter(), tab.drawing()), (Some("a"), Some(&behind)));
    assert!(tab.go_out());
    assert_eq!((tab.open_letter(), tab.drawing()), (Some("a"), None));
    assert!(!tab.go_out());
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
    tab.camera = Some(Camera { x: 3.0, y: -4.0, scale: 0.5, room: [900.0, 600.0], covered: [0.0; 2], under: 0.0 });
    stand.front = Front::Tab(second);

    let kept = KeptDesk::of(&desk, &stand, |_| true);
    let read: KeptDesk = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
    let mut shown = Stand::default();
    let again = read.again(&mut shown, |_| true);
    assert_eq!(KeptDesk::of(&again, &shown, |_| true), kept);
    let tab = again.front(shown.front).unwrap();
    assert_eq!((tab.own_name(), tab.open_letter()), (Some("Pairs"), tab.letter(Place { line: 1, letter: 2 })));
    assert!(tab.camera.is_some());

    // A camera from a page that showed one line alone is let go.
    let seen = |view: &str| {
        let kept = format!(
            r#"{{"tabs": [{{"lines": [{{"letters": ["a"]}}], "view": "{view}", "camera": {{"x": 0, "y": 0, "scale": 2, "room": [9, 9]}}}}]}}"#
        );
        let desk = serde_json::from_str::<KeptDesk>(&kept).unwrap().again(&mut Stand::default(), |_| true);
        desk.tabs()[0].camera.is_some()
    };
    assert_eq!(["allLines", "line", "letter"].map(seen), [true, false, false]);

    let damaged = r#"{"front": 9, "tabs": [{"lines": [{"letters": ["a"], "size": -5}], "caret": [7, 7], "open": [3, 3],
        "camera": {"x": 0, "y": 0, "scale": 0, "room": [1, 1]}}, {"lines": []}]}"#;
    let again = serde_json::from_str::<KeptDesk>(damaged).unwrap().again(&mut shown, |_| true);
    assert_eq!(shown.front, Front::Glyphs);
    let [first, empty] = again.tabs() else { panic!("two tabs") };
    assert_eq!((first.open_letter(), first.caret(), first.camera), (Some("a"), Caret { line: 0, at: 1 }, None));
    assert!(first.lines()[0].size > 0.0);
    assert_eq!((empty.lines().len(), empty.open_place()), (1, None));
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

/// With lines selected, the master and the size go to all of them: a line selected whole as a line, of the others the
/// selected letters.
#[test]
fn the_master_and_the_size_go_to_every_selected_line() {
    let mut desk = Desk::default();
    let mut stand = Stand { tool: Tool::Text, ..Stand::default() };
    let id = desk.add(letters("ab")).unwrap();
    stand.front = Front::Tab(id);
    let tab = desk.tab_mut(id).unwrap();
    tab.set_caret(Caret { line: 0, at: 2 });
    tab.new_line();
    tab.insert(letters("cd"));
    tab.new_line();
    tab.insert(letters("ef"));
    tab.select_text(Caret { line: 0, at: 1 }, Caret { line: 2, at: 0 });
    desk.show_master(&mut stand, "bold");
    let tab = desk.tab_mut(id).unwrap();
    let masters: Vec<_> = tab.lines().iter().map(|line| (line.master.as_deref() == Some("bold"), line.own.len())).collect();
    assert_eq!(masters, [(false, 1), (true, 0), (false, 0)]);
    tab.set_size(2, 40.0);
    assert!(tab.lines().iter().all(|line| line.size == 40.0));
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
    let before = tab.clone();
    tab.replace_lines(&before, 0, 1, vec![Line::new(letters("no")), Line::new(letters("HO"))]);
    assert_eq!(rows(tab), ["no", "HO", "cd"]);
    assert_eq!((tab.lines()[1].master.as_deref(), tab.lines()[1].size), (Some("bold"), 40.0));
    assert_eq!((tab.caret(), tab.open_letter()), (Caret { line: 1, at: 2 }, Some("O")));
    tab.replace_lines(&before, 0, 2, Vec::new());
    assert_eq!(rows(tab), ["", "cd"]);
    tab.replace_lines(&before, 5, 1, vec![Line::new(letters("x"))]);
    assert_eq!(rows(tab), ["", "cd"]);
    // All tries are one step, and what was typed before them stays a step of its own.
    assert!(tab.undo());
    assert_eq!(rows(tab), ["ab", "cd"]);
    assert!(tab.redo());
    assert_eq!(rows(tab), ["", "cd"]);
    assert!(tab.undo() && tab.undo());
    assert_eq!(rows(tab), ["ab", ""]);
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
