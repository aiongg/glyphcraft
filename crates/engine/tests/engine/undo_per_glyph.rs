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

#[test]
fn a_renamed_glyph_keeps_its_steps_and_a_font_wide_change_stands_in_the_way() {
    let mut s = session();
    let n = width(&s, "n");
    set_width(&mut s, "n", 310.0);
    run(&mut s, "glyph.rename", json!({"glyph": "n", "newName": "n.alt"}));
    set_width(&mut s, "o", 320.0);
    run(&mut s, "edit.undo", json!({"glyph": "n.alt"}));
    assert_eq!((width(&s, "n.alt"), width(&s, "o")), (n, 320.0));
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
