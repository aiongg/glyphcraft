//! Undo of a step takes back all that the step changed: every glyph it was made on, whatever their names are now, and what
//! followed in others.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Anchor, Component, Font, Shape};
use serde_json::{Value, json};
use std::collections::HashMap;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn font(s: &Session) -> Font {
    s.font().unwrap().clone()
}

/// What differs between two fonts, in short; nothing when they are equal.
fn apart(a: &Font, b: &Font) -> String {
    if a == b {
        return String::new();
    }
    let names = |font: &Font| font.glyphs.iter().map(|g| g.name.clone()).collect::<Vec<_>>();
    if names(a) != names(b) {
        return format!("glyphs {:?} and {:?}", names(a), names(b));
    }
    let glyphs: Vec<&str> = a.glyphs.iter().zip(b.glyphs.iter()).filter(|(a, b)| a != b).map(|(a, _)| a.name.as_str()).collect();
    format!("differs in {glyphs:?}")
}

/// `E`, `n` and the acute with a drawing, `Eacute` and `nacute` built of them, and an empty form of the acute for capitals.
fn session() -> Session {
    let mut s = Session::with_document();
    for name in ["E", "n", "o", "o.alt", "acutecomb", "acutecomb.case", "Eacute", "nacute"] {
        if s.font().unwrap().glyph(name).is_none() {
            run(&mut s, "glyph.newGlyph", json!({"name": name}));
        }
    }
    s.edit("Fixture", |f| {
        for (name, anchor, y) in [("E", "top", 700.0), ("n", "top", 500.0), ("acutecomb", "_top", 500.0), ("acutecomb.case", "_top", 500.0)] {
            for layer in &mut f.glyph_mut(name)?.layers {
                layer.anchors.push(Anchor::new(anchor, 100.0, y));
            }
        }
        for (name, parts) in [("Eacute", ["E", "acutecomb"]), ("nacute", ["n", "acutecomb"])] {
            for layer in &mut f.glyph_mut(name)?.layers {
                layer.shapes = parts.iter().map(|part| Shape::Component(Component::new(*part, 0.0, 0.0))).collect();
            }
        }
        Ok(())
    })
    .unwrap();
    for (name, y) in [("E", 0.0), ("n", 0.0), ("o", 0.0), ("o.alt", 0.0), ("acutecomb", 540.0)] {
        draw(&mut s, name, y);
    }
    run(&mut s, "edit.clearHistory", json!({}));
    s
}

fn draw(s: &mut Session, glyph: &str, y: f64) {
    let nodes = json!([{"x": 50.0, "y": y}, {"x": 150.0, "y": y}, {"x": 150.0, "y": y + 60.0}]);
    run(s, "path.addPath", json!({"glyph": glyph, "nodes": nodes, "closed": true}));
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

fn parts(s: &Session, glyph: &str) -> Vec<String> {
    let shapes = &s.font().unwrap().glyph(glyph).unwrap().layers[0].shapes;
    shapes.iter().filter_map(|shape| if let Shape::Component(c) = shape { Some(c.glyph.clone()) } else { None }).collect()
}

/// A glyph is removed and another one gets its name; Undo brings both back, and then takes the step before from both. The step in
/// another letter, which Undo there takes back out of turn, comes last or first.
#[test]
fn undo_reaches_a_glyph_whose_name_was_used_again() {
    for other_last in [true, false] {
        let mut s = session();
        let first = font(&s);
        if !other_last {
            note(&mut s, None, &["n"], "n");
        }
        note(&mut s, None, &["o", "o.alt"], "both");
        run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["o"]}));
        run(&mut s, "glyph.rename", json!({"glyph": "o.alt", "newName": "o"}));
        if other_last {
            note(&mut s, None, &["n"], "n");
        }
        run(&mut s, "edit.undo", json!({"glyph": "n"}));
        let last = font(&s);
        for _ in 0..3 {
            run(&mut s, "edit.undo", json!({}));
        }
        assert_eq!(apart(&font(&s), &first), "", "{other_last}");
        for _ in 0..3 {
            run(&mut s, "edit.redo", json!({}));
        }
        assert_eq!(apart(&font(&s), &last), "", "{other_last}");
    }
}

/// The first drawing of a form for capitals gives it to the letters that have the plain mark, in the same step. They go with the
/// step for the whole font and in the form's own Undo, and come again with Redo; one that was changed since keeps its change.
#[test]
fn letters_that_took_a_form_go_back_with_the_step_that_drew_it() {
    for of in [json!({}), json!({"glyph": "acutecomb.case"})] {
        let mut s = session();
        let first = font(&s);
        note(&mut s, None, &["o"], "o");
        draw(&mut s, "acutecomb.case", 540.0);
        assert_eq!(parts(&s, "Eacute"), ["E", "acutecomb.case"]);
        run(&mut s, "edit.undo", json!({"glyph": "o"}));
        let last = font(&s);
        for _ in 0..2 {
            run(&mut s, "edit.undo", of.clone());
            assert_eq!(parts(&s, "Eacute"), ["E", "acutecomb"], "{of}");
            assert_eq!(apart(&font(&s), &first), "", "{of}");
            run(&mut s, "edit.redo", of.clone());
            assert_eq!(apart(&font(&s), &last), "", "{of}");
        }
    }
    let mut s = session();
    draw(&mut s, "acutecomb.case", 540.0);
    note(&mut s, None, &["Eacute"], "later");
    run(&mut s, "edit.undo", json!({"glyph": "acutecomb.case"}));
    assert_eq!(s.font().unwrap().glyph("Eacute").unwrap().info.note, "later");
}

fn undo(s: &mut Session, of: &str) {
    run(s, "edit.undo", if of.is_empty() { json!({}) } else { json!({"glyph": of}) });
}

fn redo(s: &mut Session, of: &str) {
    run(s, "edit.redo", if of.is_empty() { json!({}) } else { json!({"glyph": of}) });
}

/// A letter that took the form has it again when all steps stand again, also when a step of its own was taken back and done again in
/// between: one from before the form was drawn or after it, and with Redo in the form or in the Glyphs view.
#[test]
fn a_letter_has_the_form_again_in_whatever_order_the_steps_come_back() {
    for last in ["acutecomb.case", ""] {
        let mut s = session();
        note(&mut s, None, &["Eacute"], "before");
        draw(&mut s, "acutecomb.case", 540.0);
        let all = font(&s);
        undo(&mut s, "Eacute");
        undo(&mut s, "acutecomb.case");
        redo(&mut s, "Eacute");
        redo(&mut s, last);
        assert_eq!(apart(&font(&s), &all), "", "{last:?}");

        let mut s = session();
        draw(&mut s, "acutecomb.case", 540.0);
        let drawn = font(&s);
        note(&mut s, None, &["Eacute"], "after");
        let all = font(&s);
        undo(&mut s, "acutecomb.case");
        undo(&mut s, "Eacute");
        assert_eq!(parts(&s, "Eacute"), ["E", "acutecomb"]);
        redo(&mut s, "acutecomb.case");
        assert_eq!(apart(&font(&s), &drawn), "");
        redo(&mut s, "Eacute");
        assert_eq!(apart(&font(&s), &all), "");
    }
}

/// Without the plain mark the letter can't go back to it: it keeps the form, and Undo in the form works. Once Undo brings the mark
/// back, the letter has it again.
#[test]
fn a_form_is_taken_back_after_its_plain_mark_was_removed() {
    let mut s = session();
    let first = font(&s);
    draw(&mut s, "acutecomb.case", 540.0);
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["acutecomb"], "components": "remove"}));
    undo(&mut s, "acutecomb.case");
    assert!(s.font().unwrap().glyph("acutecomb.case").unwrap().layers[0].shapes.is_empty());
    assert_eq!(parts(&s, "Eacute"), ["E", "acutecomb.case"]);
    undo(&mut s, "");
    assert_eq!(apart(&font(&s), &first), "");
}

/// The History of a letter marks the step that left it as it is in the file, and only while it is so.
#[test]
fn the_saved_mark_of_a_letter_holds_for_what_followed() {
    let path = std::env::temp_dir().join(format!("undo-followers-{}.glyphcraft", std::process::id()));
    let saved = |s: &mut Session| {
        let steps = run(s, "edit.history", json!({"glyph": "Eacute"}));
        steps["steps"].as_array().unwrap().iter().filter(|step| step["saved"] == json!(true)).count()
    };
    let mut s = session();
    draw(&mut s, "acutecomb.case", 540.0);
    note(&mut s, None, &["Eacute"], "own");
    run(&mut s, "file.saveAs", json!({"path": path}));
    let file = font(&s).glyph("Eacute").unwrap().clone();
    assert_eq!(saved(&mut s), 1);
    undo(&mut s, "acutecomb.case");
    assert_eq!(saved(&mut s) == 1, *font(&s).glyph("Eacute").unwrap() == file);
    let _ = std::fs::remove_file(path);
}

/// The steps that stand, glyph by glyph and for the whole font.
fn standing(s: &mut Session) -> String {
    let names: Vec<String> = s.font().unwrap().glyphs.iter().map(|g| g.name.to_string()).collect();
    let mut out = String::new();
    for of in names.iter().map(|name| json!({"glyph": name})).chain([json!({"scope": "font"}), json!({})]) {
        let steps = run(s, "edit.history", of.clone())["steps"].take();
        let steps: Vec<String> =
            steps.as_array().unwrap().iter().filter(|step| step["takenBack"] != json!(true)).map(|step| step["step"].to_string()).collect();
        out.push_str(&format!("{of} {steps:?} "));
    }
    out
}

/// Undo in the Glyphs view up to `steps` times and Redo as often: the font is as it was, and as `first` in between when nothing
/// was left to take back. Returns how many steps went, or what was wrong.
fn back_and_again(s: &mut Session, steps: usize, first: &Font) -> Result<usize, String> {
    let now = font(s);
    let mut taken = 0;
    while taken < steps && !run(s, "edit.history", json!({"limit": 1}))["next"].is_null() {
        s.execute("edit.undo", &json!({})).map_err(|e| format!("undo {}: {e}", taken + 1))?;
        taken += 1;
    }
    if run(s, "edit.history", json!({"limit": 1}))["next"].is_null() && font(s) != *first {
        return Err(format!("all {taken} taken back: {}", apart(&font(s), first)));
    }
    for at in 0..taken {
        s.execute("edit.redo", &json!({})).map_err(|e| format!("redo {} of {taken}: {e}", at + 1))?;
    }
    if font(s) == now { Ok(taken) } else { Err(format!("{taken} done again: {}", apart(&font(s), &now))) }
}

/// Steps of every kind in a mixed order, with Undo and Redo in letters and in Font Info between them: any number of steps taken back in
/// the Glyphs view and done again leave the font as it was, and all of them taken back leave the first font. Wherever the same steps
/// stand a second time, the font is the one from the first time.
#[test]
fn everything_taken_back_is_the_first_font_and_done_again_the_last() {
    const NAMES: [&str; 9] = ["o", "o.alt", "p", "E", "n", "acutecomb", "acutecomb.case", "Eacute", "nacute"];
    const SEEDS: u64 = 80;
    const TURNS: usize = 24;
    let mut wrong: Vec<String> = Vec::new();
    // Steps made, steps taken back or done again in a letter, steps taken back in the Glyphs view.
    let mut counts = [0usize; 3];
    for seed in 1..=SEEDS {
        let mut random = seed;
        let mut pick = |n: usize| {
            random = random.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (random >> 33) as usize % n
        };
        let mut s = session();
        let first = font(&s);
        let mut told: Vec<String> = Vec::new();
        let mut fonts = HashMap::from([(standing(&mut s), first.clone())]);
        for turn in 0..=TURNS {
            let now = font(&s);
            let before = fonts.entry(standing(&mut s)).or_insert_with(|| now.clone());
            if *before != now {
                wrong.push(format!("seed {seed}: {}; the same steps stand, but {}", told.join("; "), apart(&now, before)));
                break;
            }
            // Every other seed works on a few glyphs that follow each other: some steps, then Undo in letters, then Redo in letters.
            let few = seed % 2 == 0;
            let what = if few { [[8, 9, 18, 18], [10; 4], [16; 4]][turn / 4 % 3][pick(4)] } else { pick(20) };
            if what == 19 || turn == TURNS {
                let steps = if turn == TURNS { usize::MAX } else { 1 + pick(5) };
                match back_and_again(&mut s, steps, &first) {
                    Ok(taken) => counts[2] += taken,
                    Err(why) => {
                        wrong.push(format!("seed {seed}: {}; {why}", told.join("; ")));
                        break;
                    }
                }
                told.push("back and again".into());
                continue;
            }
            let (there, free): (Vec<&str>, Vec<&str>) = NAMES.into_iter().partition(|name| s.font().unwrap().glyph(name).is_some());
            let any = if few { vec!["acutecomb.case", "Eacute", "E"] } else { there.clone() };
            let (glyph, other) = (any[pick(any.len())], any[pick(any.len())]);
            // The glyphs that no letter is built of give their names to each other.
            let plain = there[pick(2)];
            let open = [None, Some(glyph), Some("Eacute"), Some("nacute")][pick(4)].filter(|open| there.contains(open));
            s.work_in(open);
            let (id, params) = match what {
                0 => {
                    s.edit("Info", |f| {
                        f.note = format!("turn {turn}").into();
                        Ok(())
                    })
                    .unwrap();
                    told.push(format!("info in {open:?}"));
                    counts[0] += 1;
                    continue;
                }
                1 => ([("edit.undo"), ("edit.redo")][pick(2)], json!({"scope": "font"})),
                2 | 3 if !free.is_empty() => ("glyph.rename", json!({"glyph": plain, "newName": free[pick(free.len())]})),
                4 => ("glyph.removeGlyph", json!({"glyphs": [plain], "components": "remove"})),
                5 if !free.is_empty() => ("glyph.newGlyph", json!({"name": free[pick(free.len())]})),
                6 => ("spacing.setLeftSidebearing", json!({"glyphs": [glyph], "value": pick(90)})),
                7 => ("spacing.setWidth", json!({"glyphs": [glyph, other], "value": 500 + 50 * pick(4)})),
                8 | 9 => {
                    let y = 300.0 + 10.0 * pick(20) as f64;
                    let nodes = json!([{"x": 50.0, "y": y}, {"x": 150.0, "y": y}, {"x": 150.0, "y": y + 60.0}]);
                    let glyph = if what == 8 && there.contains(&"acutecomb.case") { "acutecomb.case" } else { glyph };
                    ("path.addPath", json!({"glyph": glyph, "nodes": nodes, "closed": true}))
                }
                10..=15 => ("edit.undo", json!({"glyph": glyph})),
                16 | 17 => ("edit.redo", json!({"glyph": glyph})),
                _ => {
                    note(&mut s, open, &[glyph, other], &format!("turn {turn}"));
                    told.push(format!("note on {glyph}, {other} in {open:?}"));
                    counts[0] += 1;
                    continue;
                }
            };
            // Each may refuse, such as a width of a letter whose parts give it.
            if s.execute(id, &params).is_ok() {
                counts[usize::from(id.starts_with("edit."))] += 1;
                told.push(format!("{id} {params} in {open:?}"));
            }
        }
    }
    wrong.sort_by_key(String::len);
    let shortest = wrong.iter().take(4).cloned().collect::<Vec<_>>().join("\n\n");
    assert!(wrong.is_empty(), "{} of {SEEDS} seeds, the shortest:\n{shortest}", wrong.len());
    assert!(counts.iter().all(|count| *count > 100), "{counts:?}");
}
