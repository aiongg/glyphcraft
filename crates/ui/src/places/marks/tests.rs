//! Marks, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use egui::{Modifiers, PointerButton, vec2};
use serde_json::{Value, json};

use crate::places::testing::{chord, drag, drag_with_space, element, enter, found, go, key, masters, pinch, rect, steps, swipe, wheel, window};
use crate::testing::TestApp;

fn run(t: &mut TestApp, command: &str, params: Value) {
    t.ok("engine.execute", json!({"command": command, "params": params}));
    t.frames(2);
}

fn press(t: &mut TestApp, name: &str) {
    let id = element(t, name);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

/// Gives `glyph` the place `name` at the same spot in every drawing.
fn give(t: &mut TestApp, glyph: &str, name: &str, x: f64, y: f64) {
    for layer in masters(&t.app.session) {
        run(t, "anchor.add", json!({"glyph": glyph, "layer": layer, "name": name, "x": x, "y": y}));
    }
}

/// Where the glyph's own place stands in a drawing.
fn at(t: &TestApp, glyph: &str, name: &str, master: usize) -> Option<(f64, f64)> {
    let font = t.app.session.font().unwrap();
    let id = font.masters[master].id.clone();
    font.glyph(glyph)?.layer(&id)?.anchors.iter().find(|a| a.name == name).map(|a| (a.x, a.y))
}

/// A mark drawn in both weights, with the place it sits by.
fn mark(t: &mut TestApp, name: &str, by: &str, x: f64, y: f64) {
    run(t, "glyph.addGlyphs", json!({"text": name}));
    for layer in masters(&t.app.session) {
        run(t, "path.addRectangle", json!({"glyph": name, "layer": layer, "x": x - 40.0, "y": y + 40.0, "width": 80, "height": 80}));
    }
    give(t, name, by, x, y);
}

/// The window in Marks at n, which has a place above; the font has an acute.
fn started() -> TestApp {
    let mut t = window();
    mark(&mut t, "acutecomb", "_top", 100.0, 500.0);
    give(&mut t, "n", "top", 250.0, 500.0);
    go(&mut t, json!({"place": "marks", "glyph": "n"}));
    t
}

#[test]
fn a_run_of_arrows_moves_the_place_in_this_weight_as_one_step() {
    let mut t = started();
    let before = steps(&t);
    key(&mut t, "ArrowUp", json!({}));
    key(&mut t, "ArrowUp", json!({"shift": true}));
    key(&mut t, "ArrowLeft", json!({"alt": true}));
    key(&mut t, "Tab", json!({}));
    assert_eq!((at(&t, "n", "top", 0), at(&t, "n", "top", 1)), (Some((249.0, 525.0)), Some((250.0, 500.0))));
    assert_eq!(steps(&t), before + 1);
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    assert_eq!(at(&t, "n", "top", 0), Some((250.0, 500.0)));
}

#[test]
fn a_typed_height_moves_every_weight_by_as_much() {
    let mut t = started();
    let bold = masters(&t.app.session)[1].clone();
    run(&mut t, "anchor.setPosition", json!({"glyph": "n", "layer": bold, "anchor": "top", "y": 520}));
    key(&mut t, "E", json!({}));
    let before = steps(&t);
    enter(&mut t, "Height 500", "530");
    assert_eq!((at(&t, "n", "top", 0), at(&t, "n", "top", 1)), (Some((250.0, 530.0)), Some((250.0, 550.0))));
    assert_eq!(steps(&t), before + 1);
}

#[test]
fn the_letters_without_the_place_get_it_in_every_weight() {
    let mut t = started();
    let before = steps(&t);
    press(&mut t, "Give it to all");
    for master in 0..2 {
        for letter in ["o", "h", "H"] {
            assert!(at(&t, letter, "top", master).is_some(), "{letter} in drawing {master}");
        }
    }
    assert_eq!(steps(&t), before + 1);
    assert_eq!(at(&t, "n", "top", 0), Some((250.0, 500.0)), "the one that had it stays");
}

#[test]
fn a_place_is_added_and_taken_out_in_every_weight() {
    let mut t = started();
    press(&mut t, "Add a place");
    press(&mut t, "Below");
    assert!((0..2).all(|m| at(&t, "n", "bottom", m).is_some()));
    press(&mut t, "Take it out");
    assert!((0..2).all(|m| at(&t, "n", "bottom", m).is_none()));
    assert!(at(&t, "n", "top", 0).is_some());
}

#[test]
fn a_letter_the_font_has_the_parts_of_is_built_and_follows_the_place() {
    let mut t = started();
    press(&mut t, "\u{144} nacute");
    let shift = |t: &TestApp| {
        let font = t.app.session.font().unwrap();
        let id = font.masters[0].id.clone();
        let outline = font.outline_of(font.glyph("nacute").unwrap(), &id).unwrap();
        craft::behavior::kurbo::Shape::bounding_box(&outline).y1
    };
    let before = shift(&t);
    key(&mut t, "ArrowUp", json!({}));
    key(&mut t, "Q", json!({}));
    assert_eq!(shift(&t), before + 5.0);
}

/// The same rule for scripts that place marks above, below and on each other: letters, vowel signs, points and tones.
#[test]
fn marks_of_every_script_sit_by_their_anchors_and_on_each_other() {
    // Greek, Thai (a vowel sign and a tone over it), Hebrew, Arabic, Devanagari, and two accents on one letter.
    let cases: [(&str, &[(&str, &str)]); 6] = [
        ("alpha", &[("acutecomb", "top")]),
        ("koKai-thai", &[("saraI-thai", "top"), ("maiEk-thai", "top")]),
        ("bet-hb", &[("dagesh-hb", "center")]),
        ("beh-ar", &[("fatha-ar", "top"), ("shadda-ar", "bottom")]),
        ("ka-deva", &[("uMatra-deva", "bottom")]),
        ("a", &[("circumflexcomb", "top"), ("acutecomb", "top")]),
    ];
    for (letter, marks) in cases {
        let mut t = window();
        run(&mut t, "glyph.addGlyphs", json!({"text": letter}));
        run(&mut t, "path.addRectangle", json!({"glyph": letter, "x": 0, "y": 0, "width": 400, "height": 500}));
        for (name, spot) in marks {
            if at(&t, letter, spot, 0).is_none() {
                give(&mut t, letter, spot, 200.0, 600.0);
            }
            mark(&mut t, name, &format!("_{spot}"), 50.0, 600.0);
            give(&mut t, name, spot, 50.0, 700.0);
        }
        go(&mut t, json!({"place": "marks", "glyph": letter}));
        let doc = std::rc::Rc::clone(t.app.places.as_ref().unwrap().doc.as_ref().unwrap());
        let known = super::known::Known::read(&doc, t.app.session.glyph_data().unwrap());
        let names: Vec<std::sync::Arc<str>> = std::iter::once(letter).chain(marks.iter().map(|(n, _)| *n)).map(Into::into).collect();
        let puts = known.compose(&doc.weights[0], &names).unwrap_or_else(|| panic!("{letter} does not hold its marks"));
        assert_eq!((puts[1].dx, puts[1].dy), (150.0, 0.0), "{letter}");
        if let Some(second) = puts.get(2) {
            let stacked = marks[0].1 == marks[1].1;
            assert_eq!((second.dx, second.dy), (150.0, if stacked { 100.0 } else { 0.0 }), "the second mark on {letter}");
        }
    }
}

#[test]
fn the_table_holds_each_mark_with_its_forms_and_starts_one_that_is_missing() {
    let mut t = started();
    give(&mut t, "H", "top", 300.0, 700.0);
    go(&mut t, json!({"place": "marks", "glyph": "acutecomb", "page": "marks"}));
    press(&mut t, "Acute accent For capitals");
    press(&mut t, "Start from the normal one");
    assert_eq!(at(&t, "acutecomb.case", "_top", 1), Some((100.0, 500.0)));
}

#[test]
fn a_font_without_marks_says_so() {
    let mut t = window();
    go(&mut t, json!({"place": "marks", "page": "marks"}));
    element(&mut t, "Go to Glyphs");
    go(&mut t, json!({"place": "marks", "page": "places"}));
    element(&mut t, "Add a place");
}

/// A letter with an outline and a place at the same spot in every drawing.
fn letter(t: &mut TestApp, name: &str, spot: &str) {
    if t.app.session.font().unwrap().glyph(name).is_none_or(|g| g.layers.iter().all(|l| l.shapes.is_empty())) {
        run(t, "glyph.addGlyphs", json!({"text": name}));
        for layer in masters(&t.app.session) {
            run(t, "path.addRectangle", json!({"glyph": name, "layer": layer, "x": 0, "y": 0, "width": 400, "height": 500}));
        }
    }
    if at(t, name, spot, 0).is_none() {
        give(t, name, spot, 200.0, 600.0);
    }
}

/// What the places know of the font now.
fn known(t: &TestApp) -> (std::rc::Rc<crate::places::shared::doc::Doc>, super::known::Known) {
    let doc = std::rc::Rc::clone(t.app.places.as_ref().unwrap().doc.as_ref().unwrap());
    let known = super::known::Known::read(&doc, t.app.session.glyph_data().unwrap());
    (doc, known)
}

/// The sheet of a font has its own letters and marks, whatever the script, and a mark that is there already.
#[test]
fn the_sheet_has_the_letters_and_marks_of_each_script() {
    use super::grid::{Ask, Grid};
    let mut t = window();
    let scripts = [
        ("cyrillic", "ie-cy", "brevecomb", "top"),
        ("greek", "alpha", "acutecomb", "top"),
        ("thai", "koKai-thai", "saraI-thai", "top"),
        ("hebrew", "bet-hb", "dagesh-hb", "center"),
        ("arabic", "beh-ar", "fatha-ar", "top"),
        ("devanagari", "ka-deva", "uMatra-deva", "bottom"),
    ];
    for (_, name, sign, spot) in scripts {
        letter(&mut t, name, spot);
        mark(&mut t, sign, &format!("_{spot}"), 50.0, 600.0);
    }
    go(&mut t, json!({"place": "marks", "page": "combinations"}));
    let (doc, known) = known(&t);
    for (script, name, sign, _) in scripts {
        let mut ask = Ask { script: Some(script.into()), ..Ask::default() };
        let grid = Grid::of(&known, &doc, &ask, None);
        assert_eq!(grid.script.as_deref(), Some(script));
        let row = grid.rows.iter().position(|r| r[0].glyph.as_deref() == Some(name)).unwrap_or_else(|| panic!("no {name}"));
        let column = grid.columns.iter().position(|s| s.glyph.as_deref() == Some(sign)).unwrap_or_else(|| panic!("no {sign} for {script}"));
        assert!(grid.wants((row, column + 1)));
        assert_eq!(grid.find(&grid.signs((row, column + 1))), Some((row, column + 1)));
        ask.first = Some(grid.columns[column].clone());
        assert!(Grid::of(&known, &doc, &ask, None).rows.iter().all(|r| r.len() == 2), "every letter of {script} carries the first mark");
    }
}

/// A language narrows the sheet to what it writes: only its own combinations, and rows for a second mark.
#[test]
fn a_language_shows_the_combinations_it_writes() {
    use super::grid::{Ask, Grid};
    use glyphcraft_model::glyphdata::sets::Language;
    let t = window();
    let (doc, known) = known(&t);
    let language = |characters: &str, sequences: &[&str], free: &str| Language {
        id: "x".into(),
        name: "X".into(),
        script: "latin".into(),
        characters: characters.chars().map(u32::from).collect(),
        sequences: sequences.iter().map(|s| s.to_string()).collect(),
        free_marks: free.chars().map(u32::from).collect(),
        ..Language::default()
    };
    let shown = |l: &Language| {
        let grid = Grid::of(&known, &doc, &Ask::default(), Some(l));
        let mut cells: Vec<String> =
            grid.used.iter().flatten().map(|(r, c)| grid.signs((*r, c + 1)).iter().filter_map(|s| s.char()).collect()).collect();
        cells.sort();
        cells
    };
    assert_eq!(shown(&language("no\u{10d}\u{17e}", &[], "")), ["c\u{30c}", "z\u{30c}"], "nothing a language does not write");
    assert_eq!(shown(&language("a\u{1ea5}", &[], "")), ["a\u{302}\u{301}"], "two marks on one letter");
    // The mark of a sequence belongs to that letter; one listed by itself goes on every letter.
    assert_eq!(shown(&language("en\u{1eb9}\u{301}\u{323}", &["\u{1eb9}\u{301}"], "")), ["e\u{323}", "e\u{323}\u{301}"]);
    assert_eq!(shown(&language("no", &[], "\u{301}")), ["n\u{301}", "o\u{301}"]);
    // A mark below comes before one above, also where the one above is part of the character.
    assert_eq!(shown(&language("o\u{f3}\u{324}", &["\u{f3}\u{324}"], "")), ["o\u{301}", "o\u{324}\u{301}"]);
}

/// Words are written with the characters that hold a mark; both orders of the marks find them.
#[test]
fn a_combination_is_sought_as_words_are_written() {
    use super::ready::spelled;
    let t = window();
    let (_, known) = known(&t);
    let all = |codes: &[char]| spelled(&known.data, &codes.iter().map(|c| u32::from(*c)).collect::<Vec<_>>(), |_| true);
    for marks in [['\u{301}', '\u{358}'], ['\u{358}', '\u{301}']] {
        assert_eq!(all(&['o', marks[0], marks[1]]), "\u{f3}\u{358}");
    }
    assert_eq!(all(&['u', '\u{324}', '\u{301}']), "\u{1e73}\u{301}");
    assert_eq!(spelled(&known.data, &[0x6F, 0x301], |c| c != '\u{f3}'), "o\u{301}", "a font without the character");
}

#[test]
fn a_press_on_a_cell_holds_the_combination_and_leads_to_the_place_that_holds_it() {
    let mut t = started();
    go(&mut t, json!({"place": "marks", "page": "combinations"}));
    press(&mut t, "n\u{301}");
    press(&mut t, "All marks on n");
    let before = steps(&t);
    key(&mut t, "ArrowUp", json!({}));
    key(&mut t, "Q", json!({}));
    key(&mut t, "Escape", json!({}));
    t.frames(4);
    assert_eq!(at(&t, "n", "top", 0), Some((250.0, 505.0)));
    assert_eq!(steps(&t), before + 1, "going back keeps the move");
    element(&mut t, "What holds it");
}

#[test]
fn a_cell_without_a_place_gets_one_in_every_weight() {
    let mut t = started();
    go(&mut t, json!({"place": "marks", "page": "combinations"}));
    press(&mut t, "o\u{301}, no place");
    press(&mut t, "Give it one");
    assert!((0..2).all(|m| at(&t, "o", "top", m).is_some()));
    t.frames(4);
    element(&mut t, "What holds it");
}

/// A shaped line is laid out again from the places: at another weight, and after a move, the mark is where they meet.
#[test]
fn the_combination_stands_right_in_every_weight() {
    let mut t = started();
    let bold = masters(&t.app.session)[1].clone();
    run(&mut t, "anchor.setPosition", json!({"glyph": "n", "layer": bold, "anchor": "top", "x": 300, "y": 520}));
    go(&mut t, json!({"place": "marks", "page": "combinations"}));
    press(&mut t, "n\u{301}");
    let (doc, known) = known(&t);
    let signs: Vec<super::grid::Sign> = ['n', '\u{301}'].into_iter().map(|c| super::grid::Sign::typed(&doc, u32::from(c))).collect();
    let line = super::grid::text(&signs, super::grid::Joint::Alone);
    let mut places = t.app.places.take().unwrap();
    let laid = places.with(&mut t.app, false, |_, cx| {
        let mut shapes = super::shaped::Shapes::default();
        shapes.ask([line.clone()], &known, cx);
        let shape = shapes.get(&line).unwrap();
        doc.weights.iter().map(|w| shape.lay(&known, w)).collect::<Vec<_>>()
    });
    t.app.places = Some(places);
    let laid = laid.unwrap();
    let mark = |i: usize| laid[i].puts.iter().find(|p| &*p.name == "acutecomb").map(|p| (p.dx, p.dy)).unwrap();
    assert_eq!((mark(0), mark(laid.len() - 1)), ((150.0, 0.0), (200.0, 20.0)));
    let middle = mark(1);
    assert!((middle.0 - 175.0).abs() < 0.01 && (middle.1 - 10.0).abs() < 0.01, "between two drawings: {middle:?}");
}

/// A font opens on letters that take marks, and a mark of one script is not offered on the letters of another.
#[test]
fn the_sheet_opens_on_a_script_that_has_marks() {
    use super::grid::{Ask, Grid};
    let mut t = window();
    letter(&mut t, "bet-hb", "center");
    mark(&mut t, "dagesh-hb", "_center", 50.0, 600.0);
    give(&mut t, "n", "center", 200.0, 250.0);
    go(&mut t, json!({"place": "marks", "page": "combinations"}));
    let (doc, known) = known(&t);
    let mut ask = Ask { script: Some("latin".into()), ..Ask::default() };
    assert_eq!(Grid::of(&known, &doc, &ask, None).script.as_deref(), Some("hebrew"));
    ask.chosen = true;
    let latin = Grid::of(&known, &doc, &ask, None);
    assert_eq!((latin.script.as_deref(), latin.columns.len()), (Some("latin"), 0), "a script one chooses is shown");
    let on = |glyph: &str| known.sitting(&doc.weights[0], glyph, "center").len();
    assert_eq!((on("bet-hb"), on("n")), (1, 0));
}

/// Shapers put a dotted circle where a letter does not take a mark: no picture of the combination, and no missing place.
#[test]
fn a_dotted_circle_that_was_not_typed_says_that_nobody_writes_this() {
    use super::shaped::{Shape, State};
    use glyphcraft_textlayout::strings::{Shown, StringGlyph, StringLine};
    let mut t = started();
    run(&mut t, "glyph.addGlyphs", json!({"text": "dottedCircle"}));
    let (doc, known) = known(&t);
    let circle: std::sync::Arc<str> = "dottedCircle".into();
    let glyph = |name: &str, item: usize| StringGlyph { shown: Shown::Glyph(name.into()), item, x: 0.0, y: 0.0, advance: 500.0, on: None };
    let line = StringLine { glyphs: vec![glyph("n", 0), glyph("dottedCircle", 1)], ..StringLine::default() };
    let state = |circle: Option<&std::sync::Arc<str>>| Shape::of(&line, &known, &doc.weights[0], circle).state;
    assert_eq!((state(Some(&circle)), state(None)), (State::Unwritten, State::Sits));
}

#[test]
fn the_letter_moves_and_zooms_by_hand_and_its_places_go_along() {
    let mut t = started();
    give(&mut t, "n", "bottom", 250.0, 0.0);
    t.frames(2);
    let before = steps(&t);
    // The number stands at the height of the held place, which is 10 units right of the middle of the letter.
    let usual = rect(&mut t, "Height 500");
    let top = egui::pos2(rect(&mut t, "Paper").center().x + 4.4, usual.center().y);
    let near = |a: egui::Rect, b: egui::Rect| (a.min - b.min).length() < 1.0;

    let by = vec2(40.0, -30.0);
    swipe(&mut t, top, by);
    let now = rect(&mut t, "Height 500");
    assert!(near(now, usual.translate(by)), "{usual:?} {now:?}");
    // A click takes the place that is under the pointer now.
    let bottom = top + by + vec2(0.0, 220.0);
    t.ok("ui.click", json!({"x": bottom.x, "y": bottom.y}));
    t.frames(3);
    let held = rect(&mut t, "Height 0");
    pinch(&mut t, bottom, 1.25);
    let still = rect(&mut t, "Height 0");
    assert!((still.center().y - held.center().y).abs() < 1.0, "{held:?} {still:?}");
    key(&mut t, "Q", json!({}));
    let far = still.center().y - rect(&mut t, "Height 500").center().y;
    assert!((far - 275.0).abs() < 1.0, "500 units at 1.25 times the size: {far}");

    chord(&mut t, "0");
    let back = rect(&mut t, "Height 500");
    assert!(near(back, usual), "{usual:?} {back:?}");
    // A drag that begins on the place moves the paper while Space is held, and so does the middle button.
    drag_with_space(&mut t, top, top + vec2(-50.0, 20.0));
    drag(&mut t, PointerButton::Middle, top + vec2(-50.0, 20.0), top + vec2(-50.0, 40.0));
    let now = rect(&mut t, "Height 500");
    assert!(near(now, usual.translate(vec2(-50.0, 40.0))), "{usual:?} {now:?}");
    wheel(&mut t, top, 1.0, Modifiers::SHIFT);
    let aside = rect(&mut t, "Height 500");
    assert!(aside.min.x > now.min.x + 5.0 && (aside.min.y - now.min.y).abs() < 1.0, "{now:?} {aside:?}");
    assert_eq!((steps(&t), at(&t, "n", "top", 0)), (before, Some((250.0, 500.0))));
}

#[test]
fn a_letter_moved_as_far_as_it_goes_keeps_a_part_on_the_paper() {
    let mut t = started();
    let paper = rect(&mut t, "Paper");
    let usual = rect(&mut t, "Height 500");
    for _ in 0..3 {
        swipe(&mut t, paper.center(), vec2(-900.0, 0.0));
    }
    let gone = found(&mut t, "Height 500").map(|r| r.min.x);
    // The number stands beside the right side of the letter.
    assert!(gone.is_some_and(|x| x > paper.left() && x < usual.min.x - 200.0), "{gone:?} on {paper:?}");
}

/// A mark newer than the glyph data belongs to the script Unicode gives it: a low Arabic word is not offered on n.
#[test]
fn a_mark_the_glyph_data_does_not_list_keeps_to_its_script() {
    let mut t = window();
    run(&mut t, "glyph.newGlyph", json!({"name": "u10EFD", "unicodes": ["10EFD"]}));
    letter(&mut t, "beh-ar", "bottom");
    give(&mut t, "n", "bottom", 200.0, 0.0);
    mark(&mut t, "u10EFD", "_bottom", 50.0, 0.0);
    mark(&mut t, "dotbelowcomb", "_bottom", 50.0, 0.0);
    go(&mut t, json!({"place": "marks"}));
    let (doc, known) = known(&t);
    let on = |glyph: &str| known.sitting(&doc.weights[0], glyph, "bottom").iter().map(|p| p.name.to_string()).collect::<Vec<_>>();
    assert_eq!(known.bound("u10EFD").map(String::as_str), Some("arabic"));
    assert_eq!(on("n"), ["dotbelowcomb"]);
    assert!(on("beh-ar").contains(&"u10EFD".to_string()));
}

/// Capitals whose accents sit at a place of the font's own name do not lack the usual one.
#[test]
fn letters_with_a_place_of_another_name_lack_nothing() {
    use crate::places::shared::order::Kind;
    let mut t = started();
    let (doc, before) = known(&t);
    let lacking = |known: &super::known::Known| known.lacking("top", None).iter().map(|n| n.to_string()).collect::<Vec<_>>();
    let upper = |name: &String| doc.order.entry(name).is_some_and(|e| e.kind == Kind::Upper);
    let capitals: Vec<String> = lacking(&before).into_iter().filter(upper).collect();
    assert!(capitals.contains(&"H".to_string()), "they have no place at all");
    for name in &capitals {
        give(&mut t, name, "UCtop", 250.0, 700.0);
    }
    mark(&mut t, "acutecomb.case", "_UCtop", 100.0, 700.0);
    let (_, after) = known(&t);
    let lack = lacking(&after);
    assert!(!capitals.iter().any(|c| lack.contains(c)) && lack.contains(&"o".to_string()), "{lack:?}");
}

/// The sheet and the table begin with what one looks for: the alphabet in its order, and marks that go on a letter.
#[test]
fn letters_without_case_follow_the_alphabet_and_an_apostrophe_comes_after_the_marks() {
    use super::grid::{Ask, Grid};
    let mut t = window();
    for name in ["vavvav-hb", "bet-hb", "alef-hb"] {
        letter(&mut t, name, "center");
    }
    mark(&mut t, "apostrophemod", "_top", 100.0, 500.0);
    mark(&mut t, "dagesh-hb", "_center", 50.0, 600.0);
    go(&mut t, json!({"place": "marks", "page": "combinations"}));
    let (doc, known) = known(&t);
    let grid = Grid::of(&known, &doc, &Ask { script: Some("hebrew".into()), ..Ask::default() }, None);
    let rows: Vec<&str> = grid.rows.iter().filter_map(|r| r[0].glyph.as_deref()).collect();
    assert_eq!(rows, ["alef-hb", "bet-hb", "vavvav-hb"]);
    let table = super::table::Rows::of(&known);
    assert_eq!(table.rows.iter().map(|r| &*r.mark).collect::<Vec<_>>(), ["dagesh-hb", "apostrophemod"]);
}
