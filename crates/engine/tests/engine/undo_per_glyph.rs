//! Undo per glyph and for Font Info: taking one back leaves the other work as it is.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn font(s: &Session) -> Value {
    serde_json::to_value(s.doc().unwrap().font.as_ref()).unwrap()
}

fn width(s: &Session, glyph: &str) -> f64 {
    s.font().unwrap().glyph(glyph).unwrap().layers[0].width
}

fn set_width(s: &mut Session, glyph: &str, value: f64) {
    run(s, "spacing.setWidth", json!({"glyphs": [glyph], "value": value}));
}

/// Glyphs `n` and `o` with an outline, and `nacute`, built of `n`.
fn session() -> Session {
    let mut s = Session::with_document();
    for name in ["n", "o", "nacute"] {
        if s.font().unwrap().glyph(name).is_none() {
            run(&mut s, "glyph.newGlyph", json!({"name": name}));
        }
    }
    for name in ["n", "o"] {
        let nodes = json!([{"x": 50.0, "y": 0.0}, {"x": 450.0, "y": 0.0}, {"x": 450.0, "y": 500.0}]);
        run(&mut s, "path.addPath", json!({"glyph": name, "nodes": nodes}));
    }
    run(&mut s, "glyph.addComponent", json!({"glyph": "nacute", "component": "n"}));
    s
}

/// Edits, Undos and Redos of two glyphs in a mixed order: each goes its own way, as if the other were not there.
#[test]
fn each_glyph_has_its_own_undo_and_redo() {
    let mut s = session();
    let start = font(&s);
    let names = ["n", "o"];
    let mut undo: [Vec<f64>; 2] = Default::default();
    let mut redo: [Vec<f64>; 2] = Default::default();
    let mut seed = 7u64;
    for turn in 0..300 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let (g, what) = (((seed >> 33) % 2) as usize, (seed >> 40) % 4);
        let name = names[g];
        let now = width(&s, name);
        match what {
            0 | 1 => {
                let value = 300.0 + f64::from(turn);
                set_width(&mut s, name, value);
                undo[g].push(now);
                redo[g].clear();
            }
            2 => match undo[g].pop() {
                Some(was) => {
                    run(&mut s, "edit.undo", json!({"glyph": name}));
                    assert_eq!(width(&s, name), was, "turn {turn}");
                    redo[g].push(now);
                }
                None => assert_eq!(width(&s, name), now),
            },
            _ => match redo[g].pop() {
                Some(was) => {
                    run(&mut s, "edit.redo", json!({"glyph": name}));
                    assert_eq!(width(&s, name), was, "turn {turn}");
                    undo[g].push(now);
                }
                None => assert!(s.execute("edit.redo", &json!({"glyph": name})).is_err(), "turn {turn}"),
            },
        }
    }
    // Every width step taken back leaves the font, the composite included, as it was before them.
    for (g, name) in names.iter().enumerate() {
        for _ in 0..undo[g].len() {
            run(&mut s, "edit.undo", json!({"glyph": name}));
        }
    }
    assert_eq!(font(&s), start);
}

#[test]
fn undo_of_all_after_undo_of_one_glyph_takes_the_newest_step_not_taken_back() {
    let mut s = session();
    let (n, o) = (width(&s, "n"), width(&s, "o"));
    set_width(&mut s, "n", 310.0);
    set_width(&mut s, "o", 320.0);
    run(&mut s, "edit.undo", json!({"glyph": "n"}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!((width(&s, "n"), width(&s, "o")), (n, o));
    run(&mut s, "edit.redo", json!({}));
    assert_eq!((width(&s, "n"), width(&s, "o")), (n, 320.0));
    run(&mut s, "edit.redo", json!({"glyph": "n"}));
    assert_eq!((width(&s, "n"), width(&s, "o")), (310.0, 320.0));
}

fn family(s: &Session) -> String {
    s.font().unwrap().family_name.clone()
}

#[test]
fn font_info_and_a_glyph_do_not_take_each_others_work() {
    let mut s = session();
    let (was, n) = (family(&s), width(&s, "n"));
    run(&mut s, "font.info.set", json!({"values": {"familyName": "Other"}}));
    set_width(&mut s, "n", 310.0);
    run(&mut s, "edit.undo", json!({"scope": "font"}));
    assert_eq!((family(&s), width(&s, "n")), (was.clone(), 310.0));
    run(&mut s, "edit.redo", json!({"scope": "font"}));
    assert_eq!((family(&s), width(&s, "n")), ("Other".to_string(), 310.0));
    run(&mut s, "edit.undo", json!({"glyph": "n"}));
    assert_eq!((family(&s), width(&s, "n")), ("Other".to_string(), n));
}

#[test]
fn kerning_changed_in_an_open_glyph_is_its_step() {
    let mut s = session();
    let n = width(&s, "n");
    let none = font(&s)["kerning"].clone();
    s.work_in(Some("n"));
    run(&mut s, "kerning.pastePairs", json!({"pairs": [{"left": "n", "right": "o", "value": -10}]}));
    let kerned = font(&s)["kerning"].clone();
    s.work_in(Some("o"));
    set_width(&mut s, "o", 320.0);
    run(&mut s, "edit.undo", json!({"glyph": "n"}));
    assert_eq!((font(&s)["kerning"].clone(), width(&s, "o"), width(&s, "n")), (none, 320.0, n));
    run(&mut s, "edit.redo", json!({"glyph": "n"}));
    assert_eq!((font(&s)["kerning"].clone(), width(&s, "o")), (kerned, 320.0));
}

/// A kerning value taken back in its letter is taken back for the font: the Glyphs view comes to the step before it, and Redo
/// brings it back from both places.
#[test]
fn kerning_taken_back_in_its_letter_is_no_step_of_the_font_any_more() {
    let mut s = session();
    let o = width(&s, "o");
    let none = font(&s)["kerning"].clone();
    s.work_in(Some("o"));
    set_width(&mut s, "o", 320.0);
    s.work_in(Some("n"));
    run(&mut s, "kerning.pastePairs", json!({"pairs": [{"left": "n", "right": "o", "value": -10}]}));
    let kerned = font(&s)["kerning"].clone();
    let now = |s: &Session| (font(s)["kerning"].clone(), width(s, "o"));
    for again in [json!({"glyph": "n"}), json!({})] {
        run(&mut s, "edit.undo", json!({"glyph": "n"}));
        assert_eq!(now(&s), (none.clone(), 320.0));
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(now(&s), (none.clone(), o));
        run(&mut s, "edit.redo", json!({}));
        assert_eq!(now(&s), (none.clone(), 320.0));
        run(&mut s, "edit.redo", again);
        assert_eq!(now(&s), (kerned.clone(), 320.0));
    }
}

#[test]
fn a_renamed_glyph_keeps_its_steps_and_a_font_wide_change_stands_in_the_way() {
    let mut s = session();
    let n = width(&s, "n");
    set_width(&mut s, "n", 310.0);
    run(&mut s, "glyph.rename", json!({"glyph": "n", "newName": "n.alt"}));
    set_width(&mut s, "o", 320.0);
    run(&mut s, "edit.undo", json!({"glyph": "n.alt"}));
    assert_eq!((width(&s, "n.alt"), width(&s, "o")), (n, 320.0));
    assert!(s.font().unwrap().glyph("n.alt").unwrap().unicodes.is_empty(), "the rename took the code point");
    set_width(&mut s, "n.alt", 330.0);
    run(&mut s, "font.info.scaleToUnitsPerEm", json!({"unitsPerEm": 2000}));
    let history = run(&mut s, "edit.history", json!({"glyph": "n.alt"}));
    assert!(!history["blocked"].is_null(), "{history}");
    assert!(s.execute("edit.undo", &json!({"glyph": "n.alt"})).is_err());
}

#[test]
fn undo_of_all_after_undo_and_redo_in_a_glyph_takes_one_step() {
    let mut s = session();
    set_width(&mut s, "n", 310.0);
    set_width(&mut s, "n", 320.0);
    for id in ["edit.undo", "edit.undo", "edit.redo", "edit.redo"] {
        run(&mut s, id, json!({"glyph": "n"}));
    }
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(width(&s, "n"), 310.0);
}

#[test]
fn undo_in_a_glyph_keeps_what_the_redo_list_holds() {
    let mut s = session();
    let (n, o) = (width(&s, "n"), width(&s, "o"));
    set_width(&mut s, "n", 310.0);
    set_width(&mut s, "o", 320.0);
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({"glyph": "n"}));
    assert_eq!((width(&s, "n"), width(&s, "o")), (n, o));
    run(&mut s, "edit.redo", json!({}));
    assert_eq!((width(&s, "n"), width(&s, "o")), (310.0, o));
    run(&mut s, "edit.redo", json!({}));
    assert_eq!((width(&s, "n"), width(&s, "o")), (310.0, 320.0));
}

#[test]
fn redo_in_a_glyph_leaves_redo_of_all_nothing() {
    let mut s = session();
    set_width(&mut s, "n", 310.0);
    run(&mut s, "edit.undo", json!({"glyph": "n"}));
    run(&mut s, "edit.redo", json!({"glyph": "n"}));
    assert!(s.execute("edit.redo", &json!({})).is_err());
    assert_eq!(width(&s, "n"), 310.0);
}

fn codes_once(s: &Session, turn: usize) {
    let mut seen = std::collections::HashMap::new();
    for glyph in s.font().unwrap().glyphs.iter() {
        for code in &glyph.unicodes {
            if let Some(other) = seen.insert(*code, glyph.name.clone()) {
                panic!("turn {turn}: U+{code:04X} on `{other}` and `{}`", glyph.name);
            }
        }
    }
}

fn has(s: &Session, glyph: &str) -> bool {
    s.font().unwrap().glyph(glyph).is_some()
}

/// A side that another glyph is linked to, a code point that moves and glyphs that are added, in a mixed order with Undo and Redo
/// in one glyph: whatever a step taken back restores, code points stay single and Redo brings back what Undo took.
#[test]
fn random_order_keeps_codes_keys_and_glyphs() {
    let mut s = session();
    run(&mut s, "glyph.newGlyph", json!({"name": "key.test"}));
    let nodes = json!([{"x": 60.0, "y": 0.0}, {"x": 400.0, "y": 0.0}, {"x": 400.0, "y": 500.0}]);
    run(&mut s, "path.addPath", json!({"glyph": "key.test", "nodes": nodes}));
    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["key.test"], "value": "=n"}));
    let mut seed = 11u64;
    let mut pick = |n: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) % n
    };
    for turn in 0..400 {
        let name = ["n", "o", "key.test"][pick(3) as usize];
        s.work_in(Some(name));
        match pick(6) {
            // The glyph linked to `n` stays as it is.
            0 => {
                let value = 20 + pick(80);
                run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["n"], "value": value}));
            }
            // A change of the linked glyph that leaves its sides alone.
            1 => {
                let x = pick(400);
                run(&mut s, "anchor.add", json!({"glyph": "key.test", "name": format!("a{turn}"), "x": x, "y": 500}));
            }
            // The code point goes to another glyph.
            2 => {
                let holder = s.font().unwrap().glyphs.iter().find(|g| g.unicodes.contains(&0xE000)).map(|g| g.name.clone());
                if let Some(holder) = holder {
                    run(&mut s, "glyph.setUnicodes", json!({"glyphs": [holder], "unicodes": []}));
                }
                run(&mut s, "glyph.setUnicodes", json!({"glyphs": [name], "unicodes": ["E000"]}));
            }
            // A step that adds a glyph: what Undo takes, Redo brings back, as the window asks for both.
            3 => {
                let count = s.font().unwrap().glyphs.len();
                run(&mut s, "glyph.duplicateGlyph", json!({"glyphs": [name]}));
                let own = s.execute("edit.undo", &json!({"glyph": name})).is_ok();
                let of = if own { json!({"glyph": name}) } else { json!({}) };
                if !own {
                    run(&mut s, "edit.undo", json!({}));
                }
                run(&mut s, "edit.redo", of);
                assert_eq!(s.font().unwrap().glyphs.len(), count + 1, "turn {turn}");
            }
            // Undo and Redo may refuse; what they do must hold.
            // What Undo takes back in a glyph, Redo brings back to the letter.
            4 => {
                let before = font(&s);
                if s.execute("edit.undo", &json!({"glyph": name})).is_ok() {
                    codes_once(&mut s, turn);
                    run(&mut s, "edit.redo", json!({"glyph": name}));
                    assert_eq!(font(&s), before, "turn {turn}");
                    if pick(2) == 0 {
                        run(&mut s, "edit.undo", json!({"glyph": name}));
                    }
                }
            }
            _ => {
                let _ = s.execute("edit.redo", &json!({"glyph": name}));
            }
        }
        assert!(has(&s, "key.test") && has(&s, "n") && has(&s, "o"), "turn {turn}");
        codes_once(&mut s, turn);
    }
}

/// Undo of all at the history's limit, where keeping the Redo list drops the oldest steps.
#[test]
fn undo_of_all_takes_the_right_step_when_the_history_is_full() {
    let mut s = session();
    for i in 0..10_000 {
        s.edit("fill", |f| {
            f.note = i.to_string();
            Ok(())
        })
        .unwrap();
    }
    let o = width(&s, "o");
    set_width(&mut s, "n", 310.0);
    set_width(&mut s, "o", 320.0);
    run(&mut s, "edit.undo", json!({"glyph": "n"}));
    set_width(&mut s, "o", 330.0);
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(width(&s, "o"), o);
}

/// `n` changed in the component of `nacute`: Undo in `nacute` takes both letters' steps back in the order they were made, and
/// leaves a change made in `n` alone to `n`.
#[test]
fn undo_in_a_composite_takes_back_what_was_changed_in_its_component_from_there() {
    let mut s = session();
    let note = |s: &mut Session, glyph: &str, name: &str| run(s, "anchor.add", json!({"glyph": glyph, "name": name, "x": 10.0, "y": 0.0}));
    let anchors = |s: &Session| {
        let of = |glyph: &str| s.font().unwrap().glyph(glyph).unwrap().layers[0].anchors.len();
        (of("n"), of("nacute"))
    };
    let (n, nacute) = anchors(&s);
    let undo = |s: &mut Session| run(s, "edit.undo", json!({"glyph": "nacute"}));
    let next_in = |s: &mut Session| run(s, "edit.history", json!({"glyph": "nacute"}))["next"]["in"].clone();

    s.work_in(Some("nacute"));
    note(&mut s, "nacute", "one");
    s.work_in(Some("n"));
    s.work_through(&["nacute".to_string()]);
    note(&mut s, "n", "two");
    s.work_in(Some("nacute"));
    note(&mut s, "nacute", "three");

    assert!(next_in(&mut s).is_null());
    undo(&mut s);
    assert_eq!(next_in(&mut s), json!("n"));
    undo(&mut s);
    assert_eq!(anchors(&s), (n, nacute + 1));
    undo(&mut s);
    assert_eq!(anchors(&s), (n, nacute));
    for _ in 0..3 {
        run(&mut s, "edit.redo", json!({"glyph": "nacute"}));
    }
    assert_eq!(anchors(&s), (n + 1, nacute + 2));

    // A later change made in `n` alone is not taken along.
    s.work_in(Some("n"));
    note(&mut s, "n", "four");
    undo(&mut s);
    assert!(s.execute("edit.undo", &json!({"glyph": "nacute"})).is_err());
    assert_eq!(anchors(&s).0, n + 2);
}

/// A step on two letters, taken back in the Glyphs view and brought back in one of them: that letter has it again, the other
/// can still bring back its own part, and History shows what can be brought back in both places.
#[test]
fn a_step_on_two_letters_taken_back_for_all_comes_back_letter_by_letter() {
    let mut s = session();
    let (n, o) = (width(&s, "n"), width(&s, "o"));
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["n", "o"], "value": 700}));
    set_width(&mut s, "n", 710.0);
    run(&mut s, "edit.undo", json!({"steps": 2}));
    assert_eq!((width(&s, "n"), width(&s, "o")), (n, o));
    let listed = |s: &mut Session, p: Value| run(s, "edit.history", p)["redo"].as_array().unwrap().len();
    assert_eq!(listed(&mut s, json!({"glyph": "n"})), 2);
    assert_eq!(listed(&mut s, json!({"glyph": "o"})), 1);

    run(&mut s, "edit.redo", json!({"glyph": "n"}));
    assert_eq!((width(&s, "n"), width(&s, "o")), (700.0, o));
    run(&mut s, "edit.redo", json!({"glyph": "n"}));
    assert_eq!((width(&s, "n"), width(&s, "o")), (710.0, o));
    // The Glyphs view still has the other letter's part.
    assert_eq!(listed(&mut s, json!({})), 1);
    run(&mut s, "edit.redo", json!({}));
    assert_eq!((width(&s, "n"), width(&s, "o")), (710.0, 700.0));
    assert!(s.execute("edit.redo", &json!({"glyph": "o"})).is_err());
    run(&mut s, "edit.undo", json!({"steps": 2}));
    assert_eq!((width(&s, "n"), width(&s, "o")), (n, o));
}

/// A letter drawn with two glyphs, and one with that letter in it.
fn composites() -> Session {
    let mut s = session();
    for name in ["mark", "nested"] {
        run(&mut s, "glyph.newGlyph", json!({"name": name}));
    }
    let nodes = json!([{"x": 0.0, "y": 600.0}, {"x": 90.0, "y": 600.0}, {"x": 90.0, "y": 700.0}]);
    run(&mut s, "path.addPath", json!({"glyph": "mark", "nodes": nodes}));
    run(&mut s, "glyph.addComponent", json!({"glyph": "nacute", "component": "mark"}));
    run(&mut s, "glyph.addComponent", json!({"glyph": "nested", "component": "nacute"}));
    s
}

/// One step that gives each of `glyphs` the note `text`, made with `open` open.
fn note(s: &mut Session, open: Option<&str>, glyphs: &[&str], text: &str) {
    s.work_in(open);
    s.edit("Note", |f| {
        for glyph in glyphs {
            f.glyph_mut(glyph)?.info.note = text.into();
        }
        Ok(())
    })
    .unwrap();
}

/// The glyphs with a note, and their notes.
fn notes(s: &Session) -> Vec<(String, String)> {
    let all = s.font().unwrap().glyphs.iter().map(|g| (g.name.clone(), g.info.note.clone()));
    let mut noted: Vec<(String, String)> = all.filter(|(_, note)| !note.is_empty()).collect();
    noted.sort();
    noted
}

/// A step made while a letter was open is the letter's with all it changed when that is only the letter and glyphs it is made of.
#[test]
fn a_step_on_the_glyphs_a_letter_is_made_of_is_a_step_of_the_letter_it_was_made_in() {
    const OPEN: Option<&str> = Some("nacute");
    const N: Option<&str> = Some("n");
    type Step<'a> = (Option<&'a str>, &'a [&'a str], &'a str);
    struct Case<'a> {
        steps: &'a [Step<'a>],
        /// The letter Undo is asked in.
        letter: &'a str,
        /// The step comes next in the letter.
        next: bool,
        /// What `edit.history` says the step changed, where that is not the letter.
        within: Value,
        /// The notes after Undo; `None` when Undo refuses.
        left: Option<&'a [(&'a str, &'a str)]>,
    }
    let case = |steps, letter, within, left| Case { steps, letter, next: true, within, left };
    let none = |steps, letter| Case { steps, letter, next: false, within: Value::Null, left: None };
    let cases = [
        case(&[(OPEN, &["n"], "1")], "nacute", json!("n"), Some(&[])),
        // A component in a component.
        case(&[(Some("nested"), &["n"], "1")], "nested", json!("n"), Some(&[])),
        // It is no step of a letter that was not open.
        none(&[(Some("nested"), &["n"], "1")], "nacute"),
        none(&[(None, &["n"], "1")], "nacute"),
        case(&[(OPEN, &["n", "mark"], "1")], "nacute", json!(["mark", "n"]), Some(&[])),
        case(&[(OPEN, &["nacute", "n"], "1")], "nacute", Value::Null, Some(&[])),
        // With a glyph the letter is not made of it is a step on many letters.
        none(&[(OPEN, &["n", "o"], "1")], "nacute"),
        case(&[(OPEN, &["nacute", "n", "o"], "1")], "nacute", Value::Null, Some(&[("n", "1"), ("o", "1")])),
        // Later work on the component stays.
        case(&[(OPEN, &["n"], "1"), (N, &["n"], "2")], "nacute", json!("n"), None),
        case(&[(OPEN, &["n"], "1"), (Some("nested"), &["n"], "2")], "nacute", json!("n"), None),
        case(&[(OPEN, &["nacute", "n"], "1"), (N, &["n"], "2")], "nacute", Value::Null, Some(&[("n", "2")])),
        // Seen from the component it is a step like any other.
        case(&[(OPEN, &["n", "mark"], "1")], "n", Value::Null, Some(&[("mark", "1")])),
    ];
    for (i, case) in cases.iter().enumerate() {
        let mut s = composites();
        for (open, glyphs, text) in case.steps {
            note(&mut s, *open, glyphs, text);
        }
        let of = json!({"glyph": case.letter});
        let before = font(&s);
        let asked = run(&mut s, "edit.history", of.clone());
        let label = asked["next"]["label"].as_str().unwrap_or_default();
        assert_eq!(label.starts_with("Note"), case.next, "case {i}: {label}");
        if !case.next {
            continue;
        }
        assert_eq!(asked["next"]["in"], case.within, "case {i}");
        assert_eq!(asked["canUndo"], json!(case.left.is_some()), "case {i}");
        let Some(left) = case.left else {
            assert!(s.execute("edit.undo", &of).is_err(), "case {i}");
            assert_eq!(font(&s), before, "case {i}");
            continue;
        };
        run(&mut s, "edit.undo", of.clone());
        let left: Vec<(String, String)> = left.iter().map(|(glyph, note)| ((*glyph).to_string(), (*note).to_string())).collect();
        assert_eq!(notes(&s), left, "case {i}");
        run(&mut s, "edit.redo", of.clone());
        assert_eq!(font(&s), before, "case {i}");
        // For the whole font it is one step.
        run(&mut s, "edit.undo", of);
        run(&mut s, "edit.redo", json!({}));
        assert_eq!(font(&s), before, "case {i}");
    }
}

/// A step of a letter on its component that is taken back in the component, or whose component the letter has lost since.
#[test]
fn a_step_on_a_component_taken_back_there_is_not_offered_in_the_letter_again() {
    let mut s = composites();
    let of = json!({"glyph": "nacute"});
    let offered = |s: &mut Session| run(s, "edit.history", json!({"glyph": "nacute"}))["next"]["label"] == "Note in n";
    note(&mut s, Some("nacute"), &["n"], "1");
    assert!(offered(&mut s));
    run(&mut s, "edit.undo", json!({"glyph": "n"}));
    assert!(!offered(&mut s));
    run(&mut s, "edit.redo", of.clone());
    assert_eq!(notes(&s), [("n".to_string(), "1".to_string())]);
    // A new change of the component ends the letter's Redo.
    run(&mut s, "edit.undo", of.clone());
    note(&mut s, Some("n"), &["n"], "2");
    assert_eq!(run(&mut s, "edit.history", of.clone())["canRedo"], false);
    assert!(s.execute("edit.redo", &of).is_err());

    // The name says what goes: the part that is taken back already is not in it.
    let mut s = composites();
    note(&mut s, Some("nacute"), &["n", "mark"], "1");
    run(&mut s, "edit.undo", json!({"glyph": "mark"}));
    assert!(offered(&mut s));

    let mut s = composites();
    note(&mut s, Some("nacute"), &["n"], "1");
    s.edit("Empty", |f| {
        f.glyph_mut("nacute")?.layers[0].shapes.clear();
        Ok(())
    })
    .unwrap();
    run(&mut s, "edit.undo", of.clone());
    assert_eq!((s.font().unwrap().glyph("nacute").unwrap().layers[0].shapes.len(), notes(&s).len()), (2, 1));
    run(&mut s, "edit.undo", of);
    assert!(notes(&s).is_empty());
}

/// Each glyph with a note, and the note.
fn left(s: &Session) -> Vec<String> {
    notes(s).into_iter().map(|(glyph, note)| format!("{glyph} {note}")).collect()
}

/// What is left of a step for some of its glyphs is taken back and done again there, and nothing else goes with it.
#[test]
fn undo_for_all_after_a_letter_brought_back_its_part_takes_the_newest_step_alone() {
    let mut s = composites();
    note(&mut s, Some("nacute"), &["nacute", "n"], "filter");
    run(&mut s, "edit.undo", json!({"glyph": "nacute"}));
    note(&mut s, Some("n"), &["n"], "later");
    run(&mut s, "edit.redo", json!({"glyph": "nacute"}));
    assert_eq!(left(&s), ["n later", "nacute filter"]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(left(&s), ["nacute filter"]);
}

/// The same with the step of another letter: what the component brought back stays.
#[test]
fn undo_for_all_of_another_letter_leaves_what_a_component_brought_back() {
    let mut s = composites();
    note(&mut s, Some("nacute"), &["nacute", "n"], "filter");
    note(&mut s, Some("o"), &["o"], "later");
    run(&mut s, "edit.undo", json!({"glyph": "nacute"}));
    run(&mut s, "edit.redo", json!({"glyph": "n"}));
    assert_eq!(left(&s), ["n filter", "o later"]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(left(&s), ["n filter"]);
}

/// Older work on a component that was taken back since stays away when the letter does its own step again.
#[test]
fn redo_in_a_letter_waits_for_older_work_on_its_component() {
    let mut s = composites();
    let (letter, part) = (json!({"glyph": "nacute"}), json!({"glyph": "n"}));
    note(&mut s, Some("n"), &["n"], "older");
    note(&mut s, Some("nacute"), &["n"], "filter");
    run(&mut s, "edit.undo", letter.clone());
    run(&mut s, "edit.undo", part.clone());
    assert!(s.execute("edit.redo", &letter).is_err());
    assert_eq!(notes(&s), []);
    let asked = run(&mut s, "edit.history", letter.clone());
    assert_eq!((&asked["canRedo"], &asked["redo"]), (&json!(false), &json!([])));
    run(&mut s, "edit.redo", part);
    assert_eq!(notes(&s), [("n".to_string(), "older".to_string())]);
    run(&mut s, "edit.redo", letter);
    assert_eq!(notes(&s), [("n".to_string(), "filter".to_string())]);
}

/// The letters of the mixed test, and the font's own note as one more place a step can change.
const LETTERS: [&str; 5] = ["n", "mark", "o", "nacute", "ngrave"];
const FONT: usize = LETTERS.len();

/// A step: where it changed a note, the letter it was made in, and for the font's note the step that stood there before.
#[derive(Clone)]
struct Made {
    places: Vec<usize>,
    open: Option<usize>,
    over: Option<usize>,
}

/// What Undo and Redo should do, told without the engine's history: each place has its steps in one order.
#[derive(Clone, Default)]
struct Model {
    made: Vec<Made>,
    standing: [Vec<usize>; FONT + 1],
    away: [Vec<usize>; FONT + 1],
    /// For each letter and for Font Info what its Redo brings back, and last the same for the Glyphs view.
    redo: [Vec<(usize, Vec<usize>)>; FONT + 2],
}

const ALL: usize = FONT + 1;

impl Model {
    /// What of the step `view` has, and whether it changed the letter itself.
    fn parts(&self, view: usize, step: usize) -> (Vec<usize>, bool) {
        let Made { places, open, .. } = &self.made[step];
        let here = if view == FONT { open.is_none() } else { *open == Some(view) };
        if places.as_slice() == [FONT] {
            return (if here { vec![FONT] } else { Vec::new() }, false);
        }
        if view == FONT {
            return (Vec::new(), false);
        }
        let made_of = |place: &usize| *place == view || (view >= 3 && *place < 2);
        let itself = places.contains(&view);
        match itself {
            _ if here && places.iter().all(made_of) => (places.clone(), itself),
            true => (vec![view], true),
            false => (Vec::new(), false),
        }
    }

    fn make(&mut self, places: &[usize], open: Option<usize>) {
        let step = self.made.len();
        let over = self.standing[FONT].last().copied();
        self.made.push(Made { places: places.to_vec(), open, over });
        for place in places {
            self.standing[*place].push(step);
            self.away[*place].clear();
        }
        self.redo[ALL].clear();
        for view in 0..=FONT {
            let mut redo = std::mem::take(&mut self.redo[view]);
            if !self.parts(view, step).0.is_empty() {
                redo.clear();
            }
            redo.retain_mut(|(other, parts)| {
                if parts.iter().any(|part| *part != view && *part != FONT && places.contains(part)) {
                    let itself = self.parts(view, *other).1;
                    parts.retain(|part| itself && *part == view);
                }
                !parts.is_empty()
            });
            self.redo[view] = redo;
        }
    }

    /// The step that comes next in `view`, where it would change something, and whether it can.
    fn next(&self, view: usize, redoing: bool) -> Option<(usize, Vec<usize>, bool)> {
        let (step, mut parts) = if redoing {
            self.redo[view].last().cloned()?
        } else {
            (0..self.made.len()).rev().find_map(|step| {
                let (mut parts, itself) = if view == ALL { (self.made[step].places.clone(), false) } else { self.parts(view, step) };
                if itself && !self.standing[view].contains(&step) {
                    return None;
                }
                parts.retain(|part| self.standing[*part].contains(&step));
                (!parts.is_empty()).then_some((step, parts))
            })?
        };
        let free = |place: &usize| match (*place == FONT, redoing) {
            (true, true) => self.standing[FONT].last().copied() == self.made[step].over,
            (_, false) => self.standing[*place].last() == Some(&step),
            (false, true) => self.away[*place].last() == Some(&step),
        };
        let mut can = parts.iter().all(free);
        if !can && parts.contains(&view) && view < FONT {
            parts = vec![view];
            can = free(&view);
        }
        Some((step, parts, can))
    }

    fn apply(&mut self, step: usize, parts: &[usize], redoing: bool) {
        for place in parts {
            let (from, to) = if redoing { (&mut self.away, &mut self.standing) } else { (&mut self.standing, &mut self.away) };
            from[*place].retain(|one| *one != step);
            to[*place].push(step);
        }
        for view in 0..=ALL {
            let (has, itself) = if view == ALL { (self.made[step].places.clone(), false) } else { self.parts(view, step) };
            let counts = |parts: &[usize]| if itself { parts.contains(&view) } else { !parts.is_empty() };
            if redoing {
                self.redo[view].retain_mut(|(other, left)| {
                    if *other == step {
                        left.retain(|part| !parts.contains(part));
                    }
                    *other != step || counts(left)
                });
            } else {
                let taken: Vec<usize> = has.iter().filter(|part| parts.contains(part)).copied().collect();
                if counts(&taken) {
                    self.redo[view].push((step, taken));
                }
            }
        }
    }

    /// How many steps of `view` stand.
    fn stand(&self, view: usize) -> usize {
        let stands = |step: &usize| {
            let (parts, itself) = self.parts(view, *step);
            let stands = |part: &usize| self.standing[*part].contains(step);
            if itself { stands(&view) } else { parts.iter().any(stands) }
        };
        (0..self.made.len()).filter(stands).count()
    }

    fn notes(&self) -> Vec<String> {
        self.standing.iter().map(|steps| steps.last().map_or_else(String::new, |step| format!("step {step}"))).collect()
    }
}

/// Steps on one or several letters and on the font, made in any letter or in none, with Undo and Redo in every letter, in Font
/// Info and in the Glyphs view in a mixed order: every glyph is always as the steps that should stand leave it, and what
/// `edit.history` says can be done is what is done.
#[test]
fn undo_and_redo_from_everywhere_keep_one_order_of_steps_per_glyph() {
    const STEPS: [&[usize]; 9] = [&[0], &[0], &[0, 3], &[0, 1], &[0, 1, 4], &[1], &[2, 0], &[3], &[FONT]];
    const TURNS: usize = 80;
    let start = || {
        let mut s = composites();
        run(&mut s, "glyph.newGlyph", json!({"name": "ngrave"}));
        for part in ["n", "mark"] {
            run(&mut s, "glyph.addComponent", json!({"glyph": "ngrave", "component": part}));
        }
        run(&mut s, "edit.clearHistory", json!({}));
        s
    };
    let ask = |view: usize| match view {
        ALL => json!({}),
        FONT => json!({"scope": "font"}),
        letter => json!({"glyph": LETTERS[letter]}),
    };
    let has = |s: &Session| {
        let font = s.font().unwrap();
        let mut notes: Vec<String> = LETTERS.iter().map(|name| font.glyph(name).unwrap().info.note.clone()).collect();
        notes.push(font.note.clone());
        notes
    };
    let (mut done, mut refused) = ([0; 2], [0; 2]);
    for seed in 1..=16u64 {
        let mut random = seed;
        let mut pick = |n: usize| {
            random = random.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (random >> 33) as usize % n
        };
        let mut s = start();
        let mut model = Model::default();
        // The model before each step, by the number the history has for it.
        let mut before: std::collections::HashMap<u64, Model> = std::collections::HashMap::new();
        let mut told = Vec::new();
        for _ in 0..TURNS {
            let what = pick(8);
            let at = |told: &[String]| format!("seed {seed}: {}", told.join("; "));
            if what < 3 {
                let open = [None, Some(0), Some(1), Some(3), Some(3), Some(4)][pick(6)];
                let places = STEPS[pick(STEPS.len())];
                // A new step drops what is on the redo list, which begins with a step of its own.
                if let Some(next) = s.doc().unwrap().history.redo.last() {
                    let made = model.made.len();
                    model = before[&next.step].clone();
                    assert!(model.made.len() < made, "{}", at(&told));
                }
                let was = model.clone();
                let text = format!("step {}", model.made.len());
                s.work_in(open.map(|open| LETTERS[open]));
                s.edit("Note", |f| {
                    for place in places {
                        match LETTERS.get(*place) {
                            Some(name) => f.glyph_mut(name)?.info.note = text.as_str().into(),
                            None => f.note = text.as_str().into(),
                        }
                    }
                    Ok(())
                })
                .unwrap();
                before.insert(s.doc().unwrap().history.undo.last().unwrap().step, was);
                model.make(places, open);
                told.push(format!("step {} on {places:?} in {open:?}", model.made.len() - 1));
            } else {
                let redoing = what > 5;
                let view = pick(ALL + 2).min(ALL);
                let next = model.next(view, redoing);
                let can = next.as_ref().is_some_and(|next| next.2);
                let worked = s.execute(if redoing { "edit.redo" } else { "edit.undo" }, &ask(view));
                told.push(format!("{} in {view}: {next:?}", if redoing { "redo" } else { "undo" }));
                assert_eq!(worked.is_ok(), can, "{}, {worked:?}", at(&told));
                if let Some((step, parts, true)) = next {
                    model.apply(step, &parts, redoing);
                }
                if can { done[usize::from(redoing)] += 1 } else { refused[usize::from(redoing)] += 1 }
            }
            assert_eq!(has(&s), model.notes(), "{}", at(&told));
            for view in 0..=FONT {
                let asked = run(&mut s, "edit.history", ask(view));
                let can = |redoing| model.next(view, redoing).is_some_and(|next| next.2);
                assert_eq!((&asked["canUndo"], &asked["canRedo"]), (&json!(can(false)), &json!(can(true))), "{}, asked in {view}", at(&told));
                // One row for what one Undo took, and none while the next one is blocked.
                let rows = if can(true) { model.redo[view].len() } else { 0 };
                assert_eq!(asked["redo"].as_array().unwrap().len(), rows, "{}, asked in {view}", at(&told));
                let stand = asked["steps"].as_array().unwrap().iter().filter(|step| step["takenBack"] == false).count();
                assert_eq!(stand, model.stand(view), "{}, asked in {view}", at(&told));
            }
        }
    }
    // The order is mixed enough to come by all four.
    assert!(done.iter().chain(&refused).all(|count| *count > 20), "{done:?} {refused:?}");
}
