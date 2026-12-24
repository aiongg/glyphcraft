//! Marks, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use egui::{Modifiers, PointerButton, vec2};
use serde_json::{Value, json};

use crate::places::testing::{
    chord, drag, drag_with_space, element, enter, found, go, key, masters, pinch, rect, steps, swipe, wheel, window, written,
};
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

/// A font with an acute and an n it sits on, 40 units over the letter and on its middle.
fn accented() -> TestApp {
    let mut t = window();
    mark(&mut t, "acutecomb", "_top", 100.0, 500.0);
    give(&mut t, "n", "top", 250.0, 500.0);
    t
}

/// The window in Marks with n and the acute open, large.
fn started() -> TestApp {
    let mut t = accented();
    one(&mut t);
    t
}

fn one(t: &mut TestApp) {
    go(t, json!({"place": "marks", "glyph": "n", "spot": "top"}));
}

/// The same with the ready-made letter in the font.
fn built() -> TestApp {
    let mut t = accented();
    go(&mut t, json!({"place": "marks", "page": "missing"}));
    press(&mut t, "\u{144} nacute");
    one(&mut t);
    t
}

/// How high a glyph reaches in the first drawing.
fn top(t: &TestApp, glyph: &str) -> f64 {
    let font = t.app.session.font().unwrap();
    let outline = font.outline_of(font.glyph(glyph).unwrap(), &font.masters[0].id).unwrap();
    craft::behavior::kurbo::Shape::bounding_box(&outline).y1
}

/// The middle of the open acute on n, on the paper: 44 points are 100 units.
fn accent(t: &mut TestApp) -> egui::Pos2 {
    egui::pos2(rect(t, "Paper").center().x + 4.4, rect(t, "Height 540").center().y - 17.6)
}

#[test]
fn a_run_of_arrows_moves_the_mark_in_this_weight_as_one_step() {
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
    enter(&mut t, "Height 540", "570");
    assert_eq!((at(&t, "n", "top", 0), at(&t, "n", "top", 1)), (Some((250.0, 530.0)), Some((250.0, 550.0))));
    assert_eq!(steps(&t), before + 1);
}

/// One takes the mark itself. What moves is the anchor of the letter, or that of the mark, which goes the other way.
#[test]
fn a_drag_of_the_mark_moves_the_chosen_anchor_as_one_step() {
    let mut t = started();
    let before = steps(&t);
    let from = accent(&mut t);
    drag(&mut t, PointerButton::Primary, from, from + vec2(44.0, -22.0));
    assert_eq!((at(&t, "n", "top", 0), at(&t, "acutecomb", "_top", 0)), (Some((350.0, 550.0)), Some((100.0, 500.0))));
    assert_eq!(steps(&t), before + 1);
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(4);
    press(&mut t, "Acute accent on every letter");
    drag(&mut t, PointerButton::Primary, from, from + vec2(44.0, -22.0));
    assert_eq!((at(&t, "n", "top", 0), at(&t, "acutecomb", "_top", 0)), (Some((250.0, 500.0)), Some((0.0, 450.0))));
}

#[test]
fn the_letters_without_the_anchor_get_it_in_every_weight() {
    let mut t = accented();
    go(&mut t, json!({"place": "marks", "page": "missing"}));
    let before = steps(&t);
    press(&mut t, "Add to all");
    for master in 0..2 {
        for letter in ["o", "h", "H"] {
            assert!(at(&t, letter, "top", master).is_some(), "{letter} in drawing {master}");
        }
    }
    assert_eq!(steps(&t), before + 1);
    assert_eq!(at(&t, "n", "top", 0), Some((250.0, 500.0)), "the one that had it stays");
}

#[test]
fn an_anchor_is_taken_out_in_every_weight_and_given_back() {
    let mut t = started();
    press(&mut t, "Remove mark place");
    assert!((0..2).all(|m| at(&t, "n", "top", m).is_none()));
    press(&mut t, "Add mark place");
    assert!((0..2).all(|m| at(&t, "n", "top", m).is_some()));
}

#[test]
fn a_letter_the_font_has_the_parts_of_is_built_and_listed_as_one_that_changes() {
    let mut t = built();
    element(&mut t, "nacute");
    let before = top(&t, "nacute");
    key(&mut t, "ArrowUp", json!({}));
    key(&mut t, "Q", json!({}));
    assert_eq!(top(&t, "nacute"), before + 5.0);
    assert_eq!(at(&t, "n", "top", 0), Some((250.0, 505.0)));
}

/// The mark moves in one ready-made letter alone; the anchors stay, and it can follow them again.
#[test]
fn only_this_letter_leaves_the_anchors_alone() {
    let mut t = built();
    let (before, usual) = (steps(&t), top(&t, "nacute"));
    press(&mut t, "Only \u{144}");
    key(&mut t, "ArrowUp", json!({}));
    key(&mut t, "ArrowUp", json!({}));
    key(&mut t, "E", json!({}));
    assert_eq!((top(&t, "nacute"), at(&t, "n", "top", 0)), (usual + 10.0, Some((250.0, 500.0))));
    assert_eq!(steps(&t), before + 1);
    press(&mut t, "All marks above n");
    assert_eq!(top(&t, "nacute"), usual);
}

/// Two presses on a cell open that combination; Escape and the button lead back to it, and the ones beside it are a
/// press away.
#[test]
fn a_combination_opens_from_its_cell_and_leads_back_and_on() {
    let mut t = accented();
    give(&mut t, "o", "top", 250.0, 500.0);
    go(&mut t, json!({"place": "marks", "page": "combinations"}));
    let cell = rect(&mut t, "n\u{301}");
    t.ok("ui.click", json!({"x": cell.center().x, "y": cell.center().y, "count": 2}));
    t.frames(4);
    element(&mut t, "All marks above n");
    press(&mut t, "Next");
    key(&mut t, "ArrowUp", json!({}));
    press(&mut t, "Previous");
    assert_eq!((at(&t, "o", "top", 0), at(&t, "n", "top", 0)), (Some((250.0, 505.0)), Some((250.0, 500.0))));
    t.frames(4);
    element(&mut t, "All marks above n");
    key(&mut t, "Escape", json!({}));
    t.frames(4);
    assert_eq!(rect(&mut t, "n\u{301}"), cell, "the sheet stands where it did");
    key(&mut t, "Enter", json!({}));
    press(&mut t, "All combinations");
    element(&mut t, "n\u{301}");
}

/// A language that writes no marks is not offered.
#[test]
fn languages_without_marks_are_left_out() {
    use glyphcraft_engine::language_list::Entry;
    use glyphcraft_model::glyphdata::sets::Language;
    let t = window();
    let entry = |characters: &str, free: &str| Entry {
        language: Language {
            characters: characters.chars().map(u32::from).collect(),
            free_marks: free.chars().map(u32::from).collect(),
            ..Language::default()
        },
        built_in: true,
        changed: false,
    };
    let all = [entry("abc", ""), entry("ab\u{10d}", ""), entry("abc", "\u{301}")];
    let without = super::grid::without(&all, &t.app.session.glyph_data().unwrap());
    assert_eq!(without, std::collections::HashSet::from([0]));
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
    let mut t = accented();
    give(&mut t, "H", "top", 300.0, 700.0);
    go(&mut t, json!({"place": "marks", "glyph": "acutecomb", "page": "marks"}));
    press(&mut t, "Acute accent For capitals");
    press(&mut t, "Copy the normal one");
    assert_eq!(at(&t, "acutecomb.case", "_top", 1), Some((100.0, 500.0)));
}

#[test]
fn a_font_without_marks_says_so() {
    let mut t = window();
    for page in ["marks", "missing", "combinations"] {
        go(&mut t, json!({"place": "marks", "page": page}));
        element(&mut t, "Draw an acute accent");
    }
    press(&mut t, "Draw an acute accent");
    let first = &t.app.places.as_ref().unwrap().first;
    assert_eq!((first.place, &*first.focus.glyph), ("edit", "acutecomb"));
}

/// The marks of a new font one after the other: not drawn, drawn without a place, and sitting on the letters.
#[test]
fn a_font_whose_marks_sit_nowhere_offers_the_next_step() {
    let mut t = window();
    run(&mut t, "glyph.addGlyphs", json!({"text": "acutecomb"}));
    go(&mut t, json!({"place": "marks"}));
    element(&mut t, "Draw: Acute accent");
    for layer in masters(&t.app.session) {
        run(&mut t, "path.addRectangle", json!({"glyph": "acutecomb", "layer": layer, "x": 0, "y": 560, "width": 80, "height": 80}));
    }
    let before = steps(&t);
    press(&mut t, "Add usual places");
    assert_eq!(steps(&t), before + 1);
    assert!((0..2).all(|m| at(&t, "acutecomb", "_top", m).is_some() && at(&t, "n", "top", m).is_some()));
    assert_eq!(found(&mut t, "Add usual places"), None);
}

/// The dot of o͘ made of the dot above asks for the place of its own kind, not for that of its part. A UFO passes on
/// no places, so that every letter with a tone needs its own: they are found for one press and get it beside the letter.
#[test]
fn a_dot_above_right_goes_to_the_side_of_every_letter_at_once() {
    use super::grid::Sign;
    use super::sheet::Sheet;
    use crate::places::shared::language_list::key_of;
    use glyphcraft_model::SourceFormat;
    let lack = |t: &TestApp, letter: &str| known(t).1.lack(&letter.into(), &"dotaboverightcomb".into()).map(|(g, s)| format!("{g} {s}"));
    for (format, passes) in [(SourceFormat::Native, true), (SourceFormat::Designspace, false)] {
        let mut session = crate::places::testing::font();
        let set = |font: &mut glyphcraft_model::Font| {
            font.source.format = format;
            Ok(())
        };
        session.edit("the kind of source", set).unwrap();
        let mut t = TestApp::with(session);
        run(&mut t, "window.newWindow", json!({"on": true}));
        for name in ["dotaccentcomb", "acutecomb", "gravecomb"] {
            mark(&mut t, name, "_top", 100.0, 500.0);
        }
        give(&mut t, "o", "top", 250.0, 500.0);
        give(&mut t, "n", "top", 250.0, 500.0);
        run(&mut t, "glyph.addGlyphs", json!({"text": "dotaccentcomb=dotaboverightcomb"}));
        run(&mut t, "glyph.setUnicodes", json!({"glyphs": ["dotaboverightcomb"], "unicodes": ["0358"]}));
        run(&mut t, "glyph.addGlyphs", json!({"text": "\u{F3} \u{F2} \u{144}"}));
        assert_eq!(lack(&t, "o").as_deref(), Some("dotaboverightcomb _topright"), "{passes}");
        run(&mut t, "glyph.setAnchorsForAllMasters", json!({"glyphs": ["dotaboverightcomb"]}));
        assert_eq!(lack(&t, "o").as_deref(), Some("o topright"));

        // The right edge of o is at 460, that of n at 450; an accent on it changes nothing.
        let (_, all) = known(&t);
        let master = masters(&t.app.session)[0].clone();
        let there = |letter: &str| all.proposal(&mut super::known::Rules::default(), &master, letter, "topright");
        let (o, n) = ((460.0, 500.0), (450.0, 500.0));
        assert_eq!(["o", "oacute", "ograve", "n", "nacute"].map(there), [o, o, o, n, n], "{passes}");

        go(&mut t, json!({"place": "marks"}));
        let mut sheet = Sheet::default();
        let mut alike = |t: &mut TestApp| {
            let (doc, all) = known(t);
            let all = std::rc::Rc::new(all);
            let mut places = t.app.places.take().unwrap();
            let found = places.with(&mut t.app, false, |_, cx| {
                let languages = cx.app.session.languages().unwrap();
                sheet.ask.language = languages.iter().find(|l| l.name.starts_with("Taiwanese")).map(|l| key_of(l));
                sheet.grid(&all, cx);
                sheet.held = [0x6F, 0x358].map(|c| Sign::typed(&doc, c)).to_vec();
                sheet.alike(&"topright".into(), &all, cx)
            });
            t.app.places = Some(places);
            (all, found.unwrap())
        };
        let (all, letters) = alike(&mut t);
        assert_eq!(letters.iter().map(|l| l.to_string()).collect::<Vec<_>>(), ["o", "ograve", "oacute"], "{passes}");
        let command = super::edit::give(&all, &letters, "topright", "all").unwrap();
        run(&mut t, &command.id, command.params.clone());
        assert_eq!(["o", "ograve", "oacute"].map(|l| lack(&t, l)), [None, None, None]);
        assert!(alike(&mut t).1.is_empty());
    }
}

/// Tab writes the typed number and goes on to the other one. Escape puts back what stood there, and a second one leaves the
/// field; neither leaves the combination.
#[test]
fn tab_goes_from_one_number_of_a_mark_to_the_other() {
    let mut t = started();
    key(&mut t, "E", json!({}));
    let before = steps(&t);
    press(&mut t, "Height 540");
    t.ok("ui.text", json!({"text": "570"}));
    key(&mut t, "Tab", json!({}));
    t.frames(4);
    t.ok("ui.text", json!({"text": "10"}));
    key(&mut t, "Return", json!({}));
    t.frames(4);
    let (_, y) = at(&t, "n", "top", 0).unwrap();
    assert_eq!((y, steps(&t)), (530.0, before + 2));
    assert!(found(&mut t, "Off the middle 10").is_some());
    press(&mut t, "Off the middle 10");
    t.ok("ui.text", json!({"text": "99"}));
    for _ in 0..2 {
        key(&mut t, "Escape", json!({}));
        t.frames(4);
    }
    assert_eq!((at(&t, "n", "top", 0).unwrap().1, steps(&t)), (530.0, before + 2));
    assert!(found(&mut t, "Off the middle 10").is_some());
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
fn a_press_on_a_cell_holds_the_combination_and_leads_to_the_anchor_that_holds_it() {
    let mut t = accented();
    go(&mut t, json!({"place": "marks", "page": "combinations"}));
    press(&mut t, "n\u{301}");
    press(&mut t, "All marks above n");
    let before = steps(&t);
    key(&mut t, "ArrowUp", json!({}));
    key(&mut t, "Q", json!({}));
    key(&mut t, "Escape", json!({}));
    t.frames(4);
    assert_eq!(at(&t, "n", "top", 0), Some((250.0, 505.0)));
    assert_eq!(steps(&t), before + 1, "going back keeps the move");
    element(&mut t, "All marks above");
}

#[test]
fn a_cell_without_an_anchor_gets_one_in_every_weight() {
    let mut t = accented();
    go(&mut t, json!({"place": "marks", "page": "combinations"}));
    press(&mut t, "o\u{301}, no mark place");
    press(&mut t, "Add mark place");
    assert!((0..2).all(|m| at(&t, "o", "top", m).is_some()));
    t.frames(4);
    element(&mut t, "All marks above");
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
    let state = |circle: Option<&std::sync::Arc<str>>| Shape::of(&line, &known, &doc.weights[0], circle, Vec::new()).state;
    assert_eq!((state(Some(&circle)), state(None)), (State::Unwritten, State::Sits));
}

#[test]
fn the_letter_moves_and_zooms_by_hand_and_its_mark_goes_along() {
    let mut t = started();
    let before = steps(&t);
    let usual = rect(&mut t, "Height 540");
    let mark = accent(&mut t);
    let near = |a: egui::Rect, b: egui::Rect| (a.min - b.min).length() < 1.0;

    let by = vec2(40.0, -30.0);
    swipe(&mut t, mark, by);
    let now = rect(&mut t, "Height 540");
    assert!(near(now, usual.translate(by)), "{usual:?} {now:?}");
    // The point under the pointer stays, and what is 100 points over it goes to 125.
    let point = egui::pos2(mark.x, now.center().y + 100.0);
    pinch(&mut t, point, 1.25);
    let far = point.y - rect(&mut t, "Height 540").center().y;
    assert!((far - 125.0).abs() < 1.0, "{far}");

    chord(&mut t, "0");
    let back = rect(&mut t, "Height 540");
    assert!(near(back, usual), "{usual:?} {back:?}");
    // A drag that begins on the mark moves the paper while Space is held, and so does the middle button.
    drag_with_space(&mut t, mark, mark + vec2(-50.0, 20.0));
    drag(&mut t, PointerButton::Middle, mark + vec2(-50.0, 20.0), mark + vec2(-50.0, 40.0));
    let now = rect(&mut t, "Height 540");
    assert!(near(now, usual.translate(vec2(-50.0, 40.0))), "{usual:?} {now:?}");
    wheel(&mut t, mark, 1.0, Modifiers::SHIFT);
    let aside = rect(&mut t, "Height 540");
    assert!(aside.min.x > now.min.x + 5.0 && (aside.min.y - now.min.y).abs() < 1.0, "{now:?} {aside:?}");
    assert_eq!((steps(&t), at(&t, "n", "top", 0)), (before, Some((250.0, 500.0))));
}

#[test]
fn a_letter_moved_as_far_as_it_goes_keeps_a_part_on_the_paper() {
    let mut t = started();
    let paper = rect(&mut t, "Paper");
    let usual = rect(&mut t, "Height 540");
    for _ in 0..3 {
        swipe(&mut t, paper.center(), vec2(-900.0, 0.0));
    }
    let gone = found(&mut t, "Height 540").map(|r| r.min.x);
    // The numbers stand beside the right side of the letter.
    assert!(gone.is_some_and(|x| x > paper.left() && x < usual.min.x - 200.0), "{gone:?} on {paper:?}");
}

/// The spacing grave has the anchor of the mark one types, and stands before it in the font. It is never put on a letter:
/// not from the anchor of the letter, from what is missing, or from its own anchor.
#[test]
fn an_accent_that_stands_alone_is_not_opened_on_a_letter() {
    let mut t = window();
    mark(&mut t, "grave", "_top", 100.0, 500.0);
    give(&mut t, "grave", "top", 100.0, 700.0);
    mark(&mut t, "acutecomb", "_top", 100.0, 500.0);
    mark(&mut t, "tildecomb", "_top", 100.0, 500.0);
    give(&mut t, "n", "top", 250.0, 500.0);
    one(&mut t);
    let (_, known) = known(&t);
    assert_eq!(known.marks.iter().map(|m| &**m).collect::<Vec<_>>(), ["grave", "acutecomb", "tildecomb"]);
    element(&mut t, "All marks above n");
    element(&mut t, "Height 540");
    go(&mut t, json!({"place": "marks", "page": "missing"}));
    press(&mut t, "o");
    element(&mut t, "Add mark place");
    go(&mut t, json!({"place": "marks", "glyph": "grave", "spot": "_top"}));
    assert!(found(&mut t, "All combinations").is_none() && found(&mut t, "Where it sits").is_none());
    assert!(found(&mut t, "Stack it with").is_none(), "no accent like it is in the font");
    press(&mut t, "acutecomb");
    element(&mut t, "Where it sits");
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

fn glyph(name: &str, item: usize, on: Option<(usize, &str, &str)>) -> glyphcraft_textlayout::strings::StringGlyph {
    use glyphcraft_textlayout::strings::{Held, Shown, StringGlyph};
    let on =
        on.map(|(glyph, at, by)| Held { glyph, anchor: at.into(), anchor_at: (0.0, 0.0), mark: by.into(), mark_at: (0.0, 0.0), offset: (0.0, 0.0) });
    StringGlyph { shown: Shown::Glyph(name.into()), item, x: 0.0, y: 0.0, advance: 0.0, on }
}

/// A font may take a letter apart: a mark it is drawn with stands where the font puts it and lacks no place, one that is
/// typed does. From right to left the marks come before the letter.
#[test]
fn a_mark_a_letter_is_drawn_with_lacks_no_place() {
    use super::shaped::{Shape, State};
    use glyphcraft_textlayout::strings::StringLine;
    let mut t = window();
    letter(&mut t, "reh-ar", "bottom");
    for (name, by) in [("kasra-ar", "_bottom"), ("shadda-ar", "_top"), ("fatha-ar", "_top")] {
        mark(&mut t, name, by, 50.0, 0.0);
    }
    go(&mut t, json!({"place": "marks"}));
    let (doc, known) = known(&t);
    let shape = |first: (&str, Option<(usize, &str, &str)>)| {
        let glyphs = vec![glyph(first.0, 0, first.1), glyph("shadda-ar", 0, None), glyph("reh-ar", 0, None)];
        Shape::of(&StringLine { glyphs, ..StringLine::default() }, &known, &doc.weights[0], None, vec!["shadda-ar".into()])
    };
    let held = shape(("kasra-ar", Some((2, "bottom", "_bottom"))));
    assert_eq!((held.state, held.letter(&known).map(|n| &**n)), (State::Sits, Some("reh-ar")));
    assert_eq!(held.wearer(&known, "kasra-ar").flatten().map(|n| &**n), Some("reh-ar"));
    let loose = shape(("fatha-ar", None));
    assert_eq!(loose.loose(&known).map(|(l, m)| (l.to_string(), m.to_string())), Some(("reh-ar".into(), "fatha-ar".into())));
}

/// Missing agrees with the sheet: a letter the font sets as another glyph that has the place lacks none, and neither
/// figures nor characters that show a mark by itself are listed.
#[test]
fn missing_lists_no_letter_whose_mark_sits_and_no_picture_of_a_mark() {
    let mut t = window();
    letter(&mut t, "reh-ar", "bottom");
    mark(&mut t, "kasra-ar", "_bottom", 50.0, 0.0);
    // Without the place: one the font sets as reh, one it leaves alone, and the spacing form of a mark.
    for (name, code) in [("rehLike", "0692"), ("waw-ar", "0648"), ("kasraShown", "FE7A")] {
        run(&mut t, "glyph.newGlyph", json!({"name": name, "unicodes": [code]}));
        for layer in masters(&t.app.session) {
            run(&mut t, "path.addRectangle", json!({"glyph": name, "layer": layer, "x": 0, "y": 0, "width": 300, "height": 400}));
        }
    }
    run(&mut t, "font.features.addFeature", json!({"tag": "ccmp", "automatic": false, "code": "sub rehLike by reh-ar;"}));
    go(&mut t, json!({"place": "marks", "page": "missing"}));
    t.frames(4);
    element(&mut t, "waw-ar");
    assert!(found(&mut t, "rehLike").is_none(), "its mark sits on reh");
    assert!(found(&mut t, "kasraShown").is_none(), "it is a mark");
}

/// A combination with a mark that would hang out of the paper moves up, and one higher than the paper gets smaller; one
/// that has room stands where every letter does.
#[test]
fn the_large_picture_shows_all_its_marks() {
    use super::one::stands;
    let room = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(800.0, 600.0));
    let at = |low: f64, high: f64, size: f32, moved: bool| stands(room, 1000.0, 330.0, (low, high), size, moved);
    let reach = |(size, base): (f32, f32), low: f64, high: f64| (base - high as f32 * size / 1000.0, base - low as f32 * size / 1000.0);
    assert_eq!(at(0.0, 700.0, 440.0, false), (440.0, 445.0));
    let below = at(-700.0, 300.0, 440.0, false);
    assert!(below.0 == 440.0 && reach(below, -700.0, 300.0).1 <= 600.0, "{below:?}");
    let tall = at(-700.0, 1000.0, 440.0, false);
    let (top, bottom) = reach(tall, -700.0, 1000.0);
    assert!(tall.0 < 440.0 && top >= 0.0 && bottom <= 600.0, "{tall:?}");
    assert_eq!(at(-700.0, 1000.0, 900.0, false).0, 900.0, "a size the person chose");
    assert_eq!(at(-700.0, 1000.0, 440.0, true).0, 440.0, "a view the person moved");
}

/// Edit opens at the combination in a word, not at the letter alone.
#[test]
fn from_a_combination_edit_opens_the_same_form_in_a_word() {
    let mut t = accented();
    go(&mut t, json!({"place": "marks", "page": "combinations"}));
    press(&mut t, "n\u{301}");
    let lead = {
        let mut places = t.app.places.take().unwrap();
        let lead = places.with(&mut t.app, false, |place, _| place.leads());
        t.app.places = Some(places);
        lead.unwrap()
    };
    assert_eq!(lead["glyph"], "n");
    let word: Vec<char> = lead["word"].as_str().unwrap().chars().collect();
    let item = usize::try_from(lead["item"].as_u64().unwrap()).unwrap();
    assert!(matches!(word[item], 'n' | '\u{144}'), "{lead}");
    press(&mut t, "Edit");
    t.frames(4);
    assert_eq!(t.ok("ui.inspect", json!({}))["places"]["first"]["place"], "edit");
    let places = t.app.places.as_ref().unwrap();
    assert_eq!(&*places.active().focus.glyph, "n");
}

#[test]
fn a_mark_that_is_not_drawn_stands_pale_in_the_table() {
    let mut t = window();
    run(&mut t, "glyph.addGlyphs", json!({"text": "gravecomb"}));
    go(&mut t, json!({"place": "marks", "page": "marks"}));
    let cell = rect(&mut t, "gravecomb");
    let words = written(&t, cell);
    assert!(words.iter().any(|w| w.contains('\u{300}') || w == "gravecomb"), "{words:?}");
}

/// The window with e, a dot below, an acute, and ẹ put together from them; only e has places for marks.
fn dotted(format: glyphcraft_model::SourceFormat) -> TestApp {
    let mut session = crate::places::testing::font();
    let set = |font: &mut glyphcraft_model::Font| {
        font.source.format = format;
        Ok(())
    };
    session.edit("the kind of source", set).unwrap();
    let mut t = TestApp::with(session);
    run(&mut t, "window.newWindow", json!({"on": true}));
    letter(&mut t, "e", "top");
    give(&mut t, "e", "bottom", 200.0, 0.0);
    mark(&mut t, "dotbelowcomb", "_bottom", 100.0, 0.0);
    mark(&mut t, "acutecomb", "_top", 100.0, 500.0);
    run(&mut t, "glyph.addGlyphs", json!({"text": "\u{1EB9}"}));
    t
}

/// A UFO passes the anchors of e on to ẹ neither in a text nor in the font that is built, so that ẹ with an acute lacks
/// one, which the button gives where e has it, in the drawings that lack it. In a font of our own nothing is missing.
#[test]
fn a_letter_of_parts_gets_the_anchor_a_ufo_does_not_pass_on() {
    use glyphcraft_model::SourceFormat;
    let lack = |t: &TestApp| known(t).1.lack(&"edotbelow".into(), &"acutecomb".into()).map(|(g, s)| format!("{g} {s}"));
    let one = json!({"place": "marks", "glyph": "edotbelow", "spot": "top"});
    let mut t = dotted(SourceFormat::Native);
    go(&mut t, one.clone());
    assert_eq!((lack(&t), found(&mut t, "Add mark place")), (None, None));

    let mut t = dotted(SourceFormat::Designspace);
    // At one weight only, not the one lines are shaped at.
    let (doc, _) = known(&t);
    let start = doc.weights[doc.start].nearest().unwrap().to_string();
    let all = masters(&t.app.session);
    let (there, lacks) = if all[0] == start { (1, 0) } else { (0, 1) };
    run(&mut t, "anchor.add", json!({"glyph": "edotbelow", "layer": all[there], "name": "top", "x": 210, "y": 610}));
    go(&mut t, one);
    assert_eq!(lack(&t).as_deref(), Some("edotbelow top"));
    let before = steps(&t);
    press(&mut t, "Add mark place");
    assert_eq!((at(&t, "edotbelow", "top", lacks), at(&t, "edotbelow", "top", there)), (Some((200.0, 600.0)), Some((210.0, 610.0))));
    assert_eq!((lack(&t), steps(&t), found(&mut t, "Add mark place")), (None, before + 1, None));
}

/// What was looked at before a letter got its anchors in another place is not kept.
#[test]
fn a_combination_follows_anchors_given_elsewhere() {
    let mut t = dotted(glyphcraft_model::SourceFormat::Designspace);
    let page = json!({"place": "marks", "page": "one"});
    go(&mut t, json!({"place": "marks", "glyph": "edotbelow", "spot": "top"}));
    element(&mut t, "Add mark place");
    go(&mut t, json!({"place": "edit", "glyph": "edotbelow"}));
    give(&mut t, "edotbelow", "top", 200.0, 600.0);
    go(&mut t, page);
    assert_eq!(found(&mut t, "Add mark place"), None);
    element(&mut t, "All marks above");
}

/// H has its place for the marks of capitals: the acute that does not sit there does not ask for another one, its form for
/// capitals is named. A letter without any place is asked for the usual one, not for the first by name.
#[test]
fn a_capital_with_a_place_for_capital_marks_is_asked_for_no_other() {
    let mut t = window();
    give(&mut t, "H", "UCtop", 300.0, 700.0);
    mark(&mut t, "acutecomb", "_top", 100.0, 500.0);
    give(&mut t, "acutecomb", "_mid", 100.0, 300.0);
    mark(&mut t, "acutecomb.case", "_UCtop", 100.0, 700.0);
    go(&mut t, json!({"place": "marks"}));
    let (_, known) = known(&t);
    let lack = |letter: &str| known.lack(&letter.into(), &"acutecomb".into()).map(|(g, s)| format!("{g} {s}"));
    assert_eq!((lack("H"), lack("o").as_deref()), (None, Some("o top")));
    assert_eq!((known.form_for("H", "acutecomb").as_deref(), known.form_for("o", "acutecomb")), (Some("acutecomb.case"), None));
}

/// Of what a language writes the table counts the combinations whose mark has no place, apart from missing letters.
#[test]
fn a_table_counts_the_combinations_without_a_mark_place() {
    use super::grid::{Ask, Grid};
    use super::sheet::Sheet;
    use glyphcraft_model::glyphdata::sets::Language;
    use std::rc::Rc;
    let mut t = accented();
    let (doc, known) = known(&t);
    let known = Rc::new(known);
    let free = Language {
        id: "x".into(),
        name: "X".into(),
        script: "latin".into(),
        characters: "noh\u{14b}".chars().map(u32::from).collect(),
        free_marks: vec![0x301],
        ..Language::default()
    };
    let grid = Rc::new(Grid::of(&known, &doc, &Ask::default(), Some(&free)));
    let mut sheet = Sheet::default();
    let mut places = t.app.places.take().unwrap();
    let count = places.with(&mut t.app, false, |_, cx| sheet.lacking(&grid, &known, cx)).flatten();
    t.app.places = Some(places);
    assert_eq!(count, Some((2, 0)), "o and h; n has the place and ŋ is not in the font");
}

/// The features of a font by hand: the dot goes under the marks `marks`.
fn takes_dots(marks: &str) -> String {
    format!("lookup ccmp_DFLT_1 {{\n\t@CombiningTopAccents = [{marks}];\n\tsub i' @CombiningTopAccents by idotless;\n}} ccmp_DFLT_1; # mine\n")
}

/// The window with an i, drawn with its dot, and two marks above that sit on it, one of them with a name of the font's own.
fn with_i() -> TestApp {
    let mut t = window();
    letter(&mut t, "i", "top");
    for layer in masters(&t.app.session) {
        run(&mut t, "path.addRectangle", json!({"glyph": "i", "layer": layer, "x": 150, "y": 560, "width": 100, "height": 90}));
    }
    mark(&mut t, "acutecomb", "_top", 100.0, 600.0);
    run(&mut t, "glyph.newGlyph", json!({"name": "tick", "unicodes": ["030D"]}));
    for layer in masters(&t.app.session) {
        run(&mut t, "path.addRectangle", json!({"glyph": "tick", "layer": layer, "x": 60, "y": 640, "width": 80, "height": 80}));
    }
    give(&mut t, "tick", "_top", 100.0, 600.0);
    t
}

/// Whatever the font's code does, a dot that stays under a mark is shown and one press takes it off, as one undo step that
/// leaves the code written by hand as it is. Where the letter has nothing to become, the next step is another one.
#[test]
fn a_dot_that_stays_under_a_mark_is_shown_and_taken_off() {
    const TAKE: &str = "Take the dots off";
    type Code = fn(&mut TestApp);
    let none: Code = |_| {};
    let listed: Code = |t| run(t, "font.features.addFeature", json!({"tag": "ccmp", "code": takes_dots("acutecomb")}));
    let shared: Code = |t| {
        let code = format!("feature ccmp {{\n{}}} ccmp;", takes_dots("acutecomb"));
        run(t, "font.features.addPrefix", json!({"name": "Mine", "code": code}));
    };
    let complete: Code = |t| run(t, "font.features.addFeature", json!({"tag": "ccmp", "code": takes_dots("acutecomb tick")}));
    let generated: Code = |t| run(t, "font.features.addFeature", json!({"tag": "ccmp", "automatic": true}));
    let older: Code = |t| {
        run(t, "font.features.addFeature", json!({"tag": "ccmp", "automatic": true}));
        let older = |font: &mut glyphcraft_model::Font| {
            for entry in &mut std::sync::Arc::make_mut(&mut font.features).features {
                entry.code = entry.code.replace(" tick", "");
            }
            Ok(())
        };
        t.app.session.edit("an older state", older).unwrap();
    };
    let drawn: Code = |t| letter(t, "idotless", "top");
    let empty: Code = |t| run(t, "glyph.addGlyphs", json!({"text": "idotless"}));
    // The case, the letter without the dot, the code, whether the dot of i stays under the acute, and the button for the tick.
    for (case, dotless, code, acute, button) in [
        ("no code", drawn, none, true, Some(TAKE)),
        ("a list that lacks the mark", drawn, listed, false, Some(TAKE)),
        ("the same as shared code", drawn, shared, false, Some(TAKE)),
        ("a list with every mark", drawn, complete, false, None),
        ("the generated feature", drawn, generated, false, None),
        ("an older one", drawn, older, false, Some(TAKE)),
        ("no letter without a dot", none, none, true, Some("Go to Glyphs")),
        ("one that is empty", empty, none, true, Some("Draw it")),
    ] {
        let mut t = with_i();
        dotless(&mut t);
        code(&mut t);
        go(&mut t, json!({"place": "marks", "page": "combinations", "glyph": "i"}));
        t.frames(4);
        assert_eq!(found(&mut t, "i\u{301}, keeps its dot").is_some(), acute, "{case}");
        assert_eq!(found(&mut t, "i\u{30D}, keeps its dot").is_some(), button.is_some(), "{case}");
        press(&mut t, "i\u{30D}");
        for name in [TAKE, "Go to Glyphs", "Go to Features", "Add mark place"] {
            assert_eq!(found(&mut t, name).is_some(), button == Some(name), "{case}: {name}");
        }
        let Some(button) = button else { continue };
        element(&mut t, button);
        if button != TAKE {
            continue;
        }
        let by_hand = |t: &TestApp| {
            let features = std::sync::Arc::clone(&t.app.session.font().unwrap().features);
            features.prefixes.iter().chain(&features.features).filter(|e| !e.automatic).cloned().collect::<Vec<_>>()
        };
        let (own, before) = (by_hand(&t), steps(&t));
        press(&mut t, TAKE);
        t.frames(4);
        assert_eq!((steps(&t), by_hand(&t)), (before + 1, own), "{case}");
        for name in ["keeps its dot", "i\u{30D}, keeps its dot", TAKE] {
            assert!(found(&mut t, name).is_none(), "{case}: {name}");
        }
        let mut places = t.app.places.take().unwrap();
        let lead = places.with(&mut t.app, false, |place, _| place.leads()).unwrap();
        t.app.places = Some(places);
        assert_eq!(lead["glyph"], "idotless", "{case}");
    }
}

/// In the sheet of a language the letters that keep their dot are counted apart from the marks without a place, and an i
/// drawn without a dot is none.
#[test]
fn a_table_counts_the_letters_that_keep_their_dot() {
    use super::grid::{Ask, Grid};
    use super::sheet::Sheet;
    use glyphcraft_model::glyphdata::sets::Language;
    use std::rc::Rc;
    for (dot, expected) in [(true, (1, 1)), (false, (1, 0))] {
        let mut t = if dot {
            with_i()
        } else {
            let mut t = window();
            letter(&mut t, "i", "top");
            mark(&mut t, "acutecomb", "_top", 100.0, 600.0);
            t
        };
        let (doc, known) = known(&t);
        let known = Rc::new(known);
        let free = Language {
            id: "x".into(),
            name: "X".into(),
            script: "latin".into(),
            characters: "in".chars().map(u32::from).collect(),
            free_marks: vec![0x301],
            ..Language::default()
        };
        let grid = Rc::new(Grid::of(&known, &doc, &Ask::default(), Some(&free)));
        let mut sheet = Sheet::default();
        let mut places = t.app.places.take().unwrap();
        let count = places.with(&mut t.app, false, |_, cx| sheet.lacking(&grid, &known, cx)).flatten();
        t.app.places = Some(places);
        assert_eq!(count, Some(expected));
    }
}
