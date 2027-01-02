//! Undo of a step takes back all that the step changed: every glyph it was made on, whatever their names are now, and what
//! followed in others.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::color::AssetStore as _;
use glyphcraft_engine::components::metrics::realign_glyphs;
use glyphcraft_engine::model::fc_keys::SPACED;
use glyphcraft_engine::model::glyphdata::GlyphData;
use glyphcraft_engine::model::{Anchor, Component, Font, Glyph, Layer, Shape, Transform};
use glyphcraft_engine::save_beside::SaveRun;
use glyphcraft_engine::{Session, TabsForFile, same_but_last_change};
use glyphcraft_imagery::{Rgba8, to_png};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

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

fn with_clock(s: &mut Session) {
    let seconds = AtomicI64::new(1_790_000_000);
    s.set_clock(Some(Arc::new(move || Some(seconds.fetch_add(1, Ordering::Relaxed)))));
}

/// `E`, `O`, `n` and the acute with a drawing, `Eacute`, `Oacute` and `nacute` built of them, and an empty form of the acute for
/// capitals. `O` has an anchor of its own for capitals that only the form attaches to: with the plain acute, alignment leaves
/// `Oacute` alone. Every edit has a later time.
fn session() -> Session {
    let mut s = Session::with_document();
    with_clock(&mut s);
    for name in ["E", "O", "n", "o", "o.alt", "acutecomb", "acutecomb.case", "Eacute", "Oacute", "nacute"] {
        if s.font().unwrap().glyph(name).is_none() {
            run(&mut s, "glyph.newGlyph", json!({"name": name}));
        }
    }
    s.edit("Fixture", |f| {
        for (name, anchor, y) in [
            ("E", "top", 700.0),
            ("O", "UCtop", 710.0),
            ("n", "top", 500.0),
            ("acutecomb", "_top", 500.0),
            ("acutecomb.case", "_top", 500.0),
            ("acutecomb.case", "_UCtop", 500.0),
        ] {
            for layer in &mut f.glyph_mut(name)?.layers {
                layer.anchors.push(Anchor::new(anchor, 100.0, y));
            }
        }
        for (name, parts) in [("Eacute", ["E", "acutecomb"]), ("Oacute", ["O", "acutecomb"]), ("nacute", ["n", "acutecomb"])] {
            for layer in &mut f.glyph_mut(name)?.layers {
                layer.shapes = parts.iter().map(|part| Shape::Component(Component::new(*part, 0.0, 0.0))).collect();
            }
        }
        Ok(())
    })
    .unwrap();
    for (name, y) in [("E", 0.0), ("O", 0.0), ("n", 0.0), ("o", 0.0), ("o.alt", 0.0), ("acutecomb", 540.0)] {
        draw(&mut s, name, y);
    }
    run(&mut s, "edit.clearHistory", json!({}));
    s
}

fn draw(s: &mut Session, glyph: &str, y: f64) {
    let nodes = json!([{"x": 50.0, "y": y}, {"x": 150.0, "y": y}, {"x": 150.0, "y": y + 60.0}]);
    run(s, "path.addPath", json!({"glyph": glyph, "nodes": nodes, "closed": true}));
}

/// One step that draws the same in each of `layers`.
fn draw_in(s: &mut Session, glyph: &str, y: f64, layers: &[Value]) {
    let nodes = json!([{"x": 50.0, "y": y}, {"x": 150.0, "y": y}, {"x": 150.0, "y": y + 60.0}]);
    let add = |layer| json!({"command": "path.addPath", "params": {"glyph": glyph, "layer": layer, "nodes": nodes, "closed": true}});
    run(s, "command.batch", json!({"steps": layers.iter().map(add).collect::<Vec<_>>()}));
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
    assert_eq!(parts(&s, "Eacute"), ["E", "acutecomb"]);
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

/// The History of a letter marks the step after which the font was saved, as long as the letter's own steps are those of then.
#[test]
fn the_saved_mark_of_a_letter_goes_with_its_own_steps() {
    let path = std::env::temp_dir().join(format!("undo-followers-{}.glyphcraft", std::process::id()));
    let row = |s: &mut Session, glyph: &str| {
        let steps = run(s, "edit.history", json!({"glyph": glyph}))["steps"].take();
        let step = &steps.as_array().unwrap()[0];
        (step["saved"] == json!(true), step["takenBack"] == json!(true))
    };
    let mut s = session();
    draw(&mut s, "acutecomb.case", 540.0);
    run(&mut s, "file.saveAs", json!({"path": path}));
    assert_eq!(row(&mut s, "acutecomb.case"), (true, false));
    undo(&mut s, "acutecomb.case");
    assert_eq!(row(&mut s, "acutecomb.case"), (false, true));
    assert!(s.doc().unwrap().font_modified());
    redo(&mut s, "acutecomb.case");
    assert_eq!(row(&mut s, "acutecomb.case"), (true, false));
    assert!(!s.doc().unwrap().font_modified());
    note(&mut s, None, &["Eacute"], "own");
    run(&mut s, "file.save", json!({}));
    undo(&mut s, "acutecomb.case");
    assert_eq!(row(&mut s, "Eacute"), (true, false));
    undo(&mut s, "Eacute");
    assert_eq!(row(&mut s, "Eacute"), (false, true));
    let _ = std::fs::remove_file(path);
}

const FORM: &str = "acutecomb.case";

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("undo-followers-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The fixture, opened from the file `path`.
fn opened(path: &Path) -> Session {
    if !path.exists() {
        run(&mut session(), "file.saveAs", json!({"path": path}));
    }
    let mut s = Session::new();
    with_clock(&mut s);
    run(&mut s, "file.open", json!({"path": path}));
    s
}

/// What is drawn: the shapes and the widths of all glyphs.
fn drawn(s: &Session) -> Vec<(String, Vec<(f64, Vec<Shape>)>)> {
    let layers = |g: &Glyph| g.layers.iter().map(|layer| (layer.width, layer.shapes.clone())).collect();
    s.font().unwrap().glyphs.iter().map(|g| (g.name.clone(), layers(g))).collect()
}

fn differ(s: &Session, want: &[(String, Vec<(f64, Vec<Shape>)>)]) -> Vec<String> {
    drawn(s).into_iter().zip(want).filter(|(is, want)| is != *want).map(|(is, _)| is.0).collect()
}

/// A save fits the font to its format. That belongs to no step: Undo and Redo go as without the save, whatever the formats are and
/// whether the steps stood or were taken back when the font was saved.
#[test]
fn a_save_is_no_part_of_a_step() {
    const FORMATS: [&str; 4] = ["glyphcraft", "glyphs", "ufo", "designspace"];
    let dir = temp("saves");
    let mut wrong = Vec::new();
    for from in FORMATS {
        let path = dir.join(format!("from.{from}"));
        for (of, after) in [(FORM, 1), ("", 1), (FORM, 2), ("", 2), (FORM, 3), ("", 4)] {
            let steps: [&dyn Fn(&mut Session) -> bool; 6] = [
                &|s| {
                    draw(s, "Eacute", 800.0);
                    true
                },
                &|s| {
                    draw(s, FORM, 540.0);
                    true
                },
                &|s| s.execute("edit.undo", &json!({"glyph": "Eacute"})).is_ok(),
                &|s| {
                    let can = run(s, "edit.history", json!({"glyph": FORM}))["canUndo"] == json!(true);
                    can && s.execute("edit.undo", &if of.is_empty() { json!({}) } else { json!({"glyph": of}) }).is_ok()
                },
                &|s| s.execute("edit.redo", &if of.is_empty() { json!({}) } else { json!({"glyph": of}) }).is_ok(),
                &|s| s.execute("edit.redo", &json!({"glyph": "Eacute"})).is_ok(),
            ];
            let mut s = opened(&path);
            let want: Vec<_> = steps.iter().map(|step| (step(&mut s), drawn(&s))).collect();
            assert!(want.iter().all(|(done, _)| *done), "{from} {of:?}");
            assert_eq!(parts(&s, "Eacute"), ["E", FORM], "{from}");
            for to in FORMATS {
                let mut s = opened(&path);
                for (at, step) in steps.iter().enumerate() {
                    let done = step(&mut s);
                    if at == after {
                        run(&mut s, "file.saveAs", json!({"path": dir.join(format!("{from}-{after}-{}.{to}", of.len()))}));
                    }
                    let differ = differ(&s, &want[at].1);
                    if !done || !differ.is_empty() {
                        wrong.push(format!("{from} to {to} after {after}, {of:?}: step {at} done {done}, differs in {differ:?}"));
                        break;
                    }
                    if after == 1 && at >= 1 && s.doc().unwrap().font_modified() != (at < 5 && at > 1) {
                        wrong.push(format!("{from} to {to}, {of:?}: modified or not, step {at}"));
                    }
                }
                if after == 1 {
                    for (id, modified) in [("edit.undo", true), ("edit.redo", false)] {
                        run(&mut s, id, json!({}));
                        if s.doc().unwrap().font_modified() != modified {
                            wrong.push(format!("{from} to {to}, {of:?}: modified or not, {id} in the Glyphs view"));
                        }
                    }
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
}

/// What the font shows for the image in the first layer of `glyph`.
fn image_of(s: &Session, glyph: &str) -> Option<Vec<u8>> {
    let layer = &s.font().ok()?.glyph(glyph)?.layers[0];
    let file = s.assets().on_layer(&layer.master, layer.info.image.as_ref()?.path.as_deref()?);
    s.assets().read(&file).ok().map(|bytes| bytes.to_vec())
}

/// The formats of a font and of the save that moves the files of its images.
const MOVES: [(&str, &str); 5] = [("ufo", "ufo"), ("glyphcraft", "ufo"), ("glyphs", "designspace"), ("ufo", "glyphcraft"), ("designspace", "glyphs")];

/// The images of `E` and `O`, which are files in `dir`.
fn pictures(dir: &Path) -> [(&'static str, Vec<u8>); 2] {
    [("E", 10), ("O", 20)].map(|(glyph, red)| {
        let bytes = to_png(&Rgba8 { width: 2, height: 1, pixels: vec![red, 0, 0, 255, 0, 128, 255, 64] }).unwrap();
        std::fs::write(dir.join(format!("{glyph}.png")), &bytes).unwrap();
        (glyph, bytes)
    })
}

/// Places the [`pictures`] of `dir`, in two steps.
fn place(s: &mut Session, dir: &Path) {
    for glyph in ["E", "O"] {
        run(s, "glyph.addImage", json!({"files": [dir.join(format!("{glyph}.png"))], "glyphs": [glyph]}));
    }
}

/// A save puts the files of images into a UFO, or takes them out, and names them anew in every glyph. Undo of a step past it, and Redo,
/// in one letter or in the Glyphs view, leave every glyph its image: in the open font, in the saved one, and in that opened again.
#[test]
fn every_glyph_keeps_its_image_when_a_step_goes_back_past_a_save() {
    let dir = temp("images");
    let pictures = pictures(&dir);
    let ways: [(&str, &dyn Fn(&mut Session), &[Value]); 3] = [
        ("alone", &|s| draw(s, "E", 800.0), &[json!({"glyph": "E"})]),
        ("with the open letter", &|s| note(s, Some("Eacute"), &["E", "Eacute"], "new"), &[json!({"glyph": "Eacute"})]),
        (
            "in the Glyphs view",
            &|s| {
                draw(s, "n", 800.0);
                draw(s, "E", 800.0);
            },
            &[json!({"glyph": "n"}), json!({})],
        ),
    ];
    let mut wrong = Vec::new();
    for (from, to) in MOVES {
        for (i, (way, steps, undos)) in ways.iter().enumerate() {
            for saved_before in ["never", "the step", "the save"] {
                let folder = dir.join(format!("{from}-{to}-{i}-{saved_before}"));
                std::fs::create_dir_all(&folder).unwrap();
                let mut s = opened(&folder.join(format!("from.{from}")));
                place(&mut s, &dir);
                // A UFO holds the images from here on.
                if saved_before == "the step" {
                    run(&mut s, "file.save", json!({}));
                }
                let state = |s: &Session| (drawn(s), font(s).glyphs.iter().map(|g| g.info.note.clone()).collect::<Vec<_>>());
                let first = state(&s);
                steps(&mut s);
                let last = state(&s);
                let name = format!("{from} to {to}, {way}, saved before {saved_before}");
                let path = if from == to { folder.join(format!("from.{from}")) } else { folder.join(format!("saved.{to}")) };
                let mut check = |s: &Session, when: &str| {
                    let lost: Vec<&str> = pictures.iter().filter(|(glyph, bytes)| image_of(s, glyph).as_ref() != Some(bytes)).map(|p| p.0).collect();
                    if !lost.is_empty() {
                        wrong.push(format!("{name}: {when}, no image in {lost:?}"));
                    }
                };
                if saved_before == "the save" {
                    run(&mut s, "file.save", json!({}));
                }
                run(&mut s, "file.saveAs", json!({"path": path, "force": true}));
                check(&s, "saved");
                for of in *undos {
                    run(&mut s, "edit.undo", of.clone());
                }
                assert!(state(&s) == first, "{name}: Undo");
                check(&s, "Undo");
                run(&mut s, "file.save", json!({}));
                check(&s, "Undo, saved");
                check(&opened(&path), "Undo, opened again");
                for of in undos.iter().rev() {
                    run(&mut s, "edit.redo", of.clone());
                }
                assert!(state(&s) == last, "{name}: Redo");
                check(&s, "Redo");
                run(&mut s, "file.save", json!({}));
                check(&s, "Redo, saved");
                check(&opened(&path), "Redo, opened again");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
}

/// Undo in the Glyphs view goes on down to the first font after a step was taken back out of turn in another letter with an image, and
/// Redo up to the last one, also with a save in between, and also when the letter has its step again before Redo in the Glyphs view. No
/// image is lost on the way.
#[test]
fn undo_goes_down_past_a_save_after_undo_in_another_letter_with_an_image() {
    let dir = temp("images-down");
    let pictures = pictures(&dir);
    let wrong = RefCell::new(Vec::new());
    for (from, to) in MOVES {
        for turn in 0..8 {
            let [between, wide, letter_first] = [1, 2, 4].map(|bit| turn & bit != 0);
            let name = format!("{from} to {to}, saved between {between}, font-wide {wide}, letter first {letter_first}");
            let folder = dir.join(format!("{from}-{to}-{turn}"));
            std::fs::create_dir_all(&folder).unwrap();
            let mut s = opened(&folder.join(format!("from.{from}")));
            let mut states = vec![drawn(&s)];
            place(&mut s, &dir);
            draw(&mut s, "O", 800.0);
            if wide {
                run(&mut s, "guide.addGlobal", json!({"x": 200, "angle": 90}));
            } else {
                draw(&mut s, "E", 800.0);
            }
            let last = drawn(&s);
            let path = if from == to { folder.join(format!("from.{from}")) } else { folder.join(format!("saved.{to}")) };
            run(&mut s, "file.saveAs", json!({"path": path, "force": true}));
            let check = |s: &Session, when: &str, with: &[&str]| {
                for (glyph, bytes) in &pictures {
                    let image = image_of(s, glyph);
                    if if with.contains(glyph) { image.as_ref() != Some(bytes) } else { image.is_some() } {
                        wrong.borrow_mut().push(format!("{name}: {when}, the image of {glyph}"));
                    }
                }
            };
            run(&mut s, "edit.undo", json!({"glyph": "O"}));
            check(&s, "Undo in the letter", &["E", "O"]);
            if between {
                run(&mut s, "file.save", json!({}));
                check(&opened(&path), "Undo in the letter, opened again", &["E", "O"]);
            }
            if letter_first {
                for (id, of) in [("edit.undo", json!({})), ("edit.redo", json!({"glyph": "O"})), ("edit.redo", json!({}))] {
                    let done = s.execute(id, &of);
                    check(&s, &format!("{id} {of}"), &["E", "O"]);
                    if between {
                        run(&mut s, "file.save", json!({}));
                        check(&opened(&path), &format!("{id} {of}, opened again"), &["E", "O"]);
                    }
                    if let Err(e) = done {
                        wrong.borrow_mut().push(format!("{name}: {id} {of}: {e}"));
                    }
                }
                if drawn(&s) != last || font(&s).masters[0].guides.len() != usize::from(wide) {
                    wrong.borrow_mut().push(format!("{name}: the last font"));
                }
                run(&mut s, "file.save", json!({}));
                check(&opened(&path), "opened again", &["E", "O"]);
                continue;
            }
            for (at, with) in [(1, &["E", "O"][..]), (2, &["E"]), (3, &[])] {
                if let Err(e) = s.execute("edit.undo", &json!({})) {
                    wrong.borrow_mut().push(format!("{name}: Undo {at}: {e}"));
                    break;
                }
                check(&s, &format!("Undo {at}"), with);
                states.push(drawn(&s));
            }
            if states.len() < 4 {
                continue;
            }
            let differ = differ(&s, &states[0]);
            if !differ.is_empty() || !font(&s).masters[0].guides.is_empty() {
                wrong.borrow_mut().push(format!("{name}: the first font, {differ:?}"));
            }
            for _ in 0..4 {
                run(&mut s, "edit.redo", json!({}));
            }
            check(&s, "Redo", &["E", "O"]);
            if drawn(&s) != last || font(&s).masters[0].guides.len() != usize::from(wide) {
                wrong.borrow_mut().push(format!("{name}: the last font"));
            }
            run(&mut s, "file.save", json!({}));
            check(&opened(&path), "opened again", &["E", "O"]);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    let wrong = wrong.into_inner();
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
}

/// Undo brings the file of a letter's image along where the font has another one under its name by now. Without a free name it is
/// refused, and never leaves the letter with the other image.
#[test]
fn undo_is_refused_when_the_image_of_the_letter_finds_no_place() {
    let dir = temp("images-full");
    let [_, (_, picture)] = pictures(&dir);
    for full in [false, true] {
        let mut s = opened(&dir.join(format!("{full}.ufo")));
        place(&mut s, &dir);
        run(&mut s, "file.save", json!({}));
        draw(&mut s, "O", 800.0);
        s.edit("Other files", |f| {
            let files = &mut Arc::make_mut(&mut f.files).0;
            files.insert("images/O.png".into(), Arc::from(&b"other"[..]));
            for n in (1..=1_000).filter(|_| full) {
                files.insert(format!("images/O_{n}.png"), Arc::from(format!("{n}").as_bytes()));
            }
            Ok(())
        })
        .unwrap();
        let before = font(&s);
        let done = s.execute("edit.undo", &json!({"glyph": "O"}));
        assert_eq!(done.is_ok(), !full, "{done:?}");
        if full {
            assert!(font(&s) == before);
        } else {
            assert_eq!(image_of(&s, "O"), Some(picture.clone()));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A batch that changes a letter and saves the font in another format is one step: Undo in the letter gives the font back in the format
/// it had, in all its parts.
#[test]
fn a_batch_that_saves_in_another_format_is_taken_back_with_the_format() {
    let dir = temp("batch-saves");
    for (from, to) in [("glyphcraft", "ufo"), ("glyphs", "designspace"), ("ufo", "glyphs")] {
        let mut s = opened(&dir.join(format!("from.{from}")));
        let nodes = json!([{"x": 50.0, "y": 800.0}, {"x": 150.0, "y": 800.0}, {"x": 150.0, "y": 860.0}]);
        let parts = |s: &Session| {
            let font = font(s);
            (font.source.format, font.masters.clone(), font.info.clone(), font.extra.clone(), drawn(s))
        };
        let first = parts(&s);
        let draw = json!({"command": "path.addPath", "params": {"glyph": "o", "nodes": nodes, "closed": true}});
        let save = json!({"command": "file.saveAs", "params": {"path": dir.join(format!("{from}.{to}"))}});
        run(&mut s, "command.batch", json!({"steps": [draw, save]}));
        let last = parts(&s);
        assert!(last.0 != first.0, "{from} to {to}: saved");
        run(&mut s, "edit.undo", json!({"glyph": "o"}));
        assert!(parts(&s) == first, "{from} to {to}: Undo");
        run(&mut s, "edit.redo", json!({"glyph": "o"}));
        assert!(parts(&s) == last, "{from} to {to}: Redo");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a step changed is that step's also where the save changed it too: the masters, which a UFO states more of. A save that fails
/// leaves the steps as they are.
#[test]
fn a_save_leaves_a_step_what_it_changed() {
    let dir = temp("own-values");
    for to in ["glyphs", "ufo", "designspace"] {
        let mut s = opened(&dir.join("from.glyphcraft"));
        note(&mut s, None, &["Eacute"], "own");
        let first = font(&s);
        run(&mut s, "guide.addGlobal", json!({"x": 200, "angle": 90}));
        s.edit("Name", |f| {
            f.family_name = "Another".into();
            Ok(())
        })
        .unwrap();
        let fonts = |s: &Session| s.doc().unwrap().history.undo.iter().map(|step| Arc::as_ptr(&step.font)).collect::<Vec<_>>();
        let before = fonts(&s);
        s.execute("file.saveAs", &json!({"path": dir.join("from.glyphcraft").join(format!("no.{to}"))})).unwrap_err();
        assert_eq!(fonts(&s), before, "{to}");
        run(&mut s, "file.saveAs", json!({"path": dir.join(format!("saved.{to}"))}));
        run(&mut s, "edit.undo", json!({"glyph": "Eacute"}));
        for _ in 0..2 {
            run(&mut s, "edit.undo", json!({"scope": "font"}));
        }
        let now = font(&s);
        assert_eq!((&now.family_name, now.masters[0].guides.len()), (&first.family_name, 0), "{to}");
        for _ in 0..2 {
            run(&mut s, "edit.redo", json!({"scope": "font"}));
        }
        run(&mut s, "edit.redo", json!({"glyph": "Eacute"}));
        assert!(!s.doc().unwrap().font_modified(), "{to}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Undo past a save in another format gives the font back in the format it had, in all its parts. Saved and exported then, it is the
/// font that was saved so without the step: the marks still find their letters, and no width changes.
#[test]
fn undo_past_a_save_in_another_format_mixes_no_formats() {
    let fixed = |s: &mut Session, name: &str| {
        s.edit("Font Info", |f| {
            let value = glyphcraft_model::plist::Value::Number(glyphcraft_model::plist::Number::int(1));
            Arc::make_mut(&mut f.info).params.set(name, value);
            Ok(())
        })
        .unwrap();
    };
    let guide = |s: &mut Session| drop(run(s, "guide.addGlobal", json!({"x": 200, "angle": 90})));
    let none = |_: &mut Session| ();
    let pitch = |s: &mut Session| fixed(s, "isFixedPitch");
    let other = |s: &mut Session| fixed(s, "Keep GlyphOrder");
    let cases: [(&str, &str, &dyn Fn(&mut Session), &dyn Fn(&mut Session)); 4] = [
        ("glyphcraft", "ufo", &none, &guide),
        ("glyphs", "designspace", &none, &guide),
        ("ufo", "glyphs", &pitch, &other),
        ("ufo", "glyphs", &pitch, &guide),
    ];
    for (i, (from, to, begin, step)) in cases.into_iter().enumerate() {
        for of in [json!({}), json!({"scope": "font"})] {
            let dir = temp(&format!("formats-{i}-{}", of.as_object().unwrap().len()));
            let path = dir.join(format!("from.{from}"));
            let mut s = opened(&path);
            begin(&mut s);
            run(&mut s, "file.save", json!({}));
            let result = |name: &str, steps: bool| {
                let mut s = opened(&path);
                if steps {
                    step(&mut s);
                }
                std::fs::create_dir_all(dir.join(name)).unwrap();
                let saved = dir.join(name).join(format!("saved.{to}"));
                run(&mut s, "file.saveAs", json!({"path": saved}));
                if steps {
                    run(&mut s, "edit.undo", of.clone());
                    run(&mut s, "file.save", json!({}));
                }
                let mut exported = Vec::new();
                for (at, mut s) in [s, opened(&saved)].into_iter().enumerate() {
                    let file = dir.join(name).join(format!("{at}.otf"));
                    run(&mut s, "file.exportStatic", json!({"destination": file, "timestamp": 0}));
                    exported.push((font(&s).masters.clone(), std::fs::read(file).unwrap()));
                }
                exported
            };
            let (with, without) = (result("with", true), result("without", false));
            if to != "glyphs" {
                let mut s = opened(&dir.join("without").join(format!("saved.{to}")));
                s.edit("Passes no anchors on", |f| {
                    Arc::make_mut(&mut f.masters).iter_mut().for_each(|master| master.user_data.0.retain(|key, _| !key.ends_with("filters")));
                    Ok(())
                })
                .unwrap();
                let file = dir.join("bare.otf");
                run(&mut s, "file.exportStatic", json!({"destination": file, "timestamp": 0}));
                assert!(std::fs::read(file).unwrap() != without[1].1, "{from} to {to}: the letters have marks of their own");
            }
            for (at, (with, without)) in with.iter().zip(&without).enumerate() {
                assert!(with.0 == without.0, "{from} to {to}, {of}, {at}: the masters");
                assert!(with.1 == without.1, "{from} to {to}, {of}, {at}: the exported font");
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

/// The fixture with a second master, drawn like the first.
fn with_two_masters() -> Session {
    let mut s = session();
    s.edit("Master", |f| {
        let mut second = f.masters[0].clone();
        (second.id, second.name) = (SECOND.into(), "Second".into());
        let first = f.masters[0].id.clone();
        Arc::make_mut(&mut f.masters).push(second);
        let names: Vec<String> = f.glyphs.iter().map(|g| g.name.to_string()).collect();
        for name in names {
            let mut glyph = f.glyph_mut(&name)?;
            let mut layer = glyph.layers.iter().find(|layer| layer.id == first).unwrap().clone();
            (layer.id, layer.master) = (SECOND.into(), SECOND.into());
            glyph.layers.push(layer);
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "edit.clearHistory", json!({}));
    s
}

const SECOND: &str = "second";

/// A step for all masters gives the links of a global guide the new places of their nodes, and is a step of the glyph alone. Undo
/// goes on in the glyph and in the Glyphs view, and the links go with it, also when a guide was added since.
#[test]
fn the_links_of_a_global_guide_go_with_the_step_that_moved_them() {
    for (of, added) in [("E", false), ("", false), ("E", true)] {
        let mut s = with_two_masters();
        let guide = run(&mut s, "guide.addGlobal", json!({"x": 150, "angle": 90}))["guide"].take();
        run(&mut s, "guide.makePowerGuide", json!({"glyph": "E", "guides": [guide]}));
        note(&mut s, None, &["Eacute"], "own");
        let first = font(&s);
        let insert = json!({"command": "path.insertNode", "params": {"glyph": "E", "segment": [0, 1]}});
        run(&mut s, "command.batch", json!({"steps": [insert], "everyMaster": true}));
        let all = font(&s);
        let links = |font: &Font| font.masters[0].guides[0].clone();
        assert_ne!(links(&all), links(&first), "the step moved the links");
        if added {
            run(&mut s, "guide.addGlobal", json!({"x": 20, "angle": 90}));
        }
        undo(&mut s, "Eacute");
        assert_eq!(run(&mut s, "edit.history", json!({"glyph": "E"}))["canUndo"], json!(true), "{added}");
        undo(&mut s, of);
        assert_eq!(links(&font(&s)), links(&first), "{of:?} {added}");
        assert_eq!(glyph(&font(&s), "E").layers, glyph(&first, "E").layers, "{of:?} {added}");
        redo(&mut s, of);
        redo(&mut s, "Eacute");
        if added {
            assert_eq!((links(&font(&s)), font(&s).masters[0].guides.len()), (links(&all), 2));
        } else {
            assert_eq!(apart(&font(&s), &all), "", "{of:?}");
        }
    }
}

/// A step on two letters that is taken back in one of them gives back the links to the nodes of that one only.
#[test]
fn the_links_to_a_letter_go_with_that_letter() {
    let mut s = with_two_masters();
    for glyph in ["E", "O"] {
        let layers = [json!(s.font().unwrap().masters[0].id), json!(SECOND)];
        draw_in(&mut s, glyph, 100.0, &layers);
        let guide = run(&mut s, "guide.addGlobal", json!({"x": 150, "angle": 90}))["guide"].take();
        run(&mut s, "guide.makePowerGuide", json!({"glyph": glyph, "guides": [guide]}));
    }
    let links = |s: &Session| {
        let guides = &s.font().unwrap().masters[0].guides;
        guides.iter().map(glyphcraft_engine::model::guide_data::links).collect::<Vec<_>>()
    };
    let first = links(&s);
    let insert = |glyph: &str| json!({"command": "path.insertNode", "params": {"glyph": glyph, "segment": [0, 1]}});
    run(&mut s, "command.batch", json!({"steps": [insert("E"), insert("O")], "everyMaster": true}));
    let all = links(&s);
    assert!(first[0] != all[0] && first[1] != all[1], "{first:?} {all:?}");
    for (step, want) in [
        (("edit.undo", "E"), [&first[0], &all[1]]),
        (("edit.undo", "O"), [&first[0], &first[1]]),
        (("edit.redo", "O"), [&first[0], &all[1]]),
        (("edit.redo", "E"), [&all[0], &all[1]]),
    ] {
        run(&mut s, step.0, json!({"glyph": step.1}));
        assert_eq!(links(&s).iter().collect::<Vec<_>>(), want, "{step:?}");
    }
}

/// An automatic layer makes its parts anew when a form is drawn. Undo in the form gives the other layers of the letter their plain
/// mark back all the same.
#[test]
fn a_layer_made_anew_does_not_keep_the_others_from_following() {
    let mut s = with_two_masters();
    s.edit("Recipe", |f| {
        let mut letter = f.glyph_mut("Eacute")?;
        let layer = letter.layers.iter_mut().find(|layer| layer.id == SECOND).unwrap();
        glyphcraft_engine::components::auto_layer::set_layer_recipe(layer, Some("E+acutecomb"));
        Ok(())
    })
    .unwrap();
    let marks = |s: &Session| {
        let mut font = font(s);
        let mut letter = font.glyph_mut("Eacute").unwrap();
        letter.layers.iter_mut().map(|layer| mark(layer).glyph.to_string()).collect::<Vec<_>>()
    };
    let layers: Vec<Value> = s.font().unwrap().masters.iter().map(|m| json!(m.id)).collect();
    draw_in(&mut s, FORM, 540.0, &layers);
    assert_eq!(marks(&s), [FORM, "acutecomb"]);
    for of in [FORM, ""] {
        undo(&mut s, of);
        assert_eq!(marks(&s), ["acutecomb", "acutecomb"], "{of:?}");
        redo(&mut s, of);
        assert_eq!(marks(&s), [FORM, "acutecomb"], "{of:?}");
    }
}

/// The same after a save that ran beside a change, and after the font went back to what its file or an earlier version of it has.
#[test]
fn undo_goes_on_after_a_save_beside_a_change_and_after_reverting() {
    for (i, way) in ["save", "beside", "saved", "version", "saved, taken back", "version, taken back"].into_iter().enumerate() {
        let dir = temp(&format!("ways-{i}"));
        let mut s = opened(&dir.join("font.ufo"));
        s.set_versions_dir(Some(dir.join("Versions")));
        run(&mut s, "settings.set", json!({"id": "user.useVersions", "value": true}));
        draw(&mut s, "Eacute", 800.0);
        draw(&mut s, FORM, 540.0);
        let all = drawn(&s);
        if way == "beside" {
            let save = s.begin_save("file.save", &json!({})).unwrap();
            note(&mut s, None, &["n"], "meanwhile");
            let SaveRun::Ended(saved) = save.run() else { panic!("nothing is asked") };
            s.end_save(*saved).unwrap();
        } else {
            run(&mut s, "file.save", json!({}));
            draw(&mut s, "n", 300.0);
        }
        if way.starts_with("version") {
            run(&mut s, "file.save", json!({}));
            let versions = run(&mut s, "file.listVersions", json!({}))["versions"].take();
            run(&mut s, "file.revertTo", json!({"version": versions[0]["version"]}));
            // The step is none of the letters that the version has just the same.
            assert_eq!(run(&mut s, "edit.history", json!({"glyph": "o"}))["canUndo"], json!(false), "{way}");
        } else if way.starts_with("saved") {
            run(&mut s, "file.revertToSaved", json!({}));
        }
        if way.ends_with("taken back") {
            undo(&mut s, "");
        }
        undo(&mut s, "Eacute");
        undo(&mut s, FORM);
        assert_eq!(parts(&s, "Eacute"), ["E", "acutecomb"], "{way}");
        redo(&mut s, "Eacute");
        redo(&mut s, FORM);
        let changed: &[&str] = if matches!(way, "beside" | "saved" | "version") { &[] } else { &["n"] };
        assert_eq!(differ(&s, &all), changed, "{way}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn side(s: &mut Session, glyph: &str, value: f64) {
    run(s, "spacing.setLeftSidebearing", json!({"glyphs": [glyph], "value": value}));
}

fn anchor(s: &mut Session, glyph: &str, anchor: &str, x: f64) {
    run(s, "anchor.setPosition", json!({"glyph": glyph, "anchor": anchor, "x": x, "allMasters": true}));
}

fn glyph<'a>(font: &'a Font, name: &str) -> &'a Glyph {
    font.glyph(name).unwrap()
}

/// The letter of a font made with `steps` and no Undo.
fn made_with(name: &str, steps: &[&dyn Fn(&mut Session)]) -> Glyph {
    let mut s = session();
    steps.iter().for_each(|step| step(&mut s));
    glyph(&font(&s), name).clone()
}

fn assert_letter(s: &Session, name: &str, steps: &[&dyn Fn(&mut Session)], why: &str) {
    let (is, want) = (glyph(&font(s), name).clone(), made_with(name, steps));
    assert!(same_but_last_change(&is, &want), "{why}: {name} is {:?}, not {:?}", is.layers[0], want.layers[0]);
}

/// A step that moved a letter's parts before it took the form, taken back and done again: the letter keeps the form, and stands as if
/// only the steps that stand had been made.
#[test]
fn a_letter_keeps_the_form_when_its_base_goes_back() {
    let form: &dyn Fn(&mut Session) = &|s| draw(s, FORM, 540.0);
    let moves: [&dyn Fn(&mut Session); 2] = [&|s| side(s, "E", 130.0), &|s| anchor(s, "E", "top", 170.0)];
    for (i, base) in moves.into_iter().enumerate() {
        let mut s = session();
        base(&mut s);
        form(&mut s);
        undo(&mut s, "E");
        assert_eq!(parts(&s, "Eacute"), ["E", FORM]);
        assert_letter(&s, "Eacute", &[form], &format!("{i}: E taken back"));

        let mut s = session();
        base(&mut s);
        undo(&mut s, "E");
        form(&mut s);
        redo(&mut s, "E");
        assert_eq!(parts(&s, "Eacute"), ["E", FORM]);
        assert_letter(&s, "Eacute", &[base, form], &format!("{i}: E done again"));
    }
}

/// Undo in a glyph that has nothing to do with a letter leaves the letter as it is, whatever was taken back before.
#[test]
fn undo_elsewhere_does_not_touch_a_letter() {
    let mut s = session();
    side(&mut s, "E", 130.0);
    anchor(&mut s, "acutecomb", "_top", 140.0);
    undo(&mut s, "E");
    draw(&mut s, FORM, 540.0);
    note(&mut s, None, &["o"], "o");
    let before = font(&s);
    undo(&mut s, "o");
    let now = font(&s);
    for name in ["Eacute", "Oacute", "nacute"] {
        assert!(Arc::ptr_eq(now.glyphs.get(name).unwrap(), before.glyphs.get(name).unwrap()), "{name}");
    }
    assert_eq!(parts(&s, "Eacute"), ["E", FORM]);
}

/// The step that drew the form goes while a later one on the base stands: the letter has its plain mark at once, beside the base as it
/// is now. And a letter keeps the form when its own older step goes.
#[test]
fn a_letter_goes_by_the_steps_that_stand() {
    let form: &dyn Fn(&mut Session) = &|s| draw(s, FORM, 540.0);
    let base: &dyn Fn(&mut Session) = &|s| side(s, "E", 130.0);
    let mut s = session();
    form(&mut s);
    base(&mut s);
    undo(&mut s, FORM);
    assert_letter(&s, "Eacute", &[base], "the form taken back");

    let mut s = session();
    note(&mut s, None, &["Eacute"], "own");
    form(&mut s);
    undo(&mut s, "Eacute");
    assert_letter(&s, "Eacute", &[form], "its own step taken back");
}

/// A letter that alignment holds only while it has the form: nothing but Undo puts its plain mark and its width back.
#[test]
fn a_letter_that_only_the_form_holds_goes_back_as_it_was() {
    let mut s = session();
    let first = font(&s);
    let path = std::env::temp_dir().join(format!("undo-held-{}.glyphcraft", std::process::id()));
    run(&mut s, "file.saveAs", json!({"path": path}));
    draw(&mut s, FORM, 540.0);
    let drawn = font(&s);
    let place = |font: &Font| match &glyph(font, "Oacute").layers[0].shapes[1] {
        Shape::Component(c) => c.transform,
        other => panic!("{other:?}"),
    };
    assert_eq!(parts(&s, "Oacute"), ["O", FORM]);
    assert_ne!(place(&drawn), place(&first), "the form has a place of its own");
    for of in [FORM, ""] {
        undo(&mut s, of);
        assert_eq!(apart(&font(&s), &first), "", "{of:?}");
        assert!(!s.doc().unwrap().font_modified(), "{of:?}");
        redo(&mut s, of);
        assert_eq!(apart(&font(&s), &drawn), "", "{of:?}");
    }
    side(&mut s, "O", 130.0);
    let all = font(&s);
    assert_ne!(glyph(&all, "Oacute").layers[0].width, glyph(&first, "Oacute").layers[0].width);
    for order in [[FORM, "O"], ["O", FORM]] {
        for of in order {
            undo(&mut s, of);
        }
        assert_eq!(apart(&font(&s), &first), "", "{order:?}");
        assert!(!s.doc().unwrap().font_modified(), "{order:?}");
        for of in order {
            redo(&mut s, of);
        }
        assert_eq!(apart(&font(&s), &all), "", "{order:?}");
    }
    let _ = std::fs::remove_file(path);
}

/// One step that changes the letter called `name` by hand.
fn by_hand(s: &mut Session, name: &str, change: impl Fn(&mut Layer)) {
    s.work_in(None);
    s.edit("By hand", |f| {
        f.glyph_mut(name)?.layers.iter_mut().for_each(&change);
        // As after a command.
        *f = realign_glyphs(f.clone(), &GlyphData::new().unwrap(), &[name.to_string()]).unwrap();
        Ok(())
    })
    .unwrap();
}

fn mark(layer: &mut Layer) -> &mut Component {
    match layer.shapes.last_mut() {
        Some(Shape::Component(c)) => c,
        other => panic!("{other:?}"),
    }
}

/// The width, the place and the mark that somebody gave a letter stay, whatever is taken back and done again in other glyphs.
#[test]
fn what_was_set_by_hand_in_a_letter_stays() {
    for first in [true, false] {
        let mut s = session();
        if !first {
            draw(&mut s, FORM, 540.0);
        }
        by_hand(&mut s, "Oacute", |layer| {
            // A place by hand, which alignment leaves alone.
            mark(layer).info.alignment = glyphcraft_engine::model::Alignment::Disabled;
            mark(layer).transform = Transform::Matrix([1.0, 0.0, 0.0, 1.0, 33.0, 44.0]);
            layer.width = 987.0;
        });
        if first {
            draw(&mut s, FORM, 540.0);
        }
        side(&mut s, "O", 130.0);
        for of in [FORM, "O", "O", FORM] {
            let id = if s.execute("edit.undo", &json!({"glyph": of})).is_ok() { "undo" } else { "redo" };
            if id == "redo" {
                redo(&mut s, of);
            }
            let now = font(&s);
            let layer = &glyph(&now, "Oacute").layers[0];
            let Shape::Component(c) = &layer.shapes[1] else { panic!() };
            assert_eq!((layer.width, c.transform.affine().as_coeffs()), (987.0, [1.0, 0.0, 0.0, 1.0, 33.0, 44.0]), "{first}, {id} in {of}");
        }
    }
    let mut s = session();
    draw(&mut s, FORM, 540.0);
    by_hand(&mut s, "Eacute", |layer| mark(layer).glyph = "acutecomb".into());
    for _ in 0..2 {
        undo(&mut s, FORM);
        assert_eq!(parts(&s, "Eacute"), ["E", "acutecomb"]);
        redo(&mut s, FORM);
        assert_eq!(parts(&s, "Eacute"), ["E", "acutecomb"]);
    }
    undo(&mut s, "Eacute");
    assert_eq!(parts(&s, "Eacute"), ["E", FORM]);
}

/// A step of the test below, on one glyph each.
#[derive(Clone, Debug)]
enum Step {
    Side(&'static str, f64),
    Anchor(&'static str, &'static str, f64),
    Draw(&'static str, f64),
    Note(&'static str, usize),
    /// The mark of a letter, chosen by hand.
    Mark(&'static str, &'static str),
    /// Another component as the mark.
    Replace(&'static str, &'static str),
    /// The mark as outlines, in the first master.
    Decompose(&'static str),
}

/// The mark of a letter in the first master; empty when it is outlines.
fn mark_of(s: &Session, letter: &str) -> String {
    parts(s, letter).into_iter().nth(1).unwrap_or_default()
}

/// Some steps are made in the second master, where there is one.
fn layer_for(s: &Session, value: f64) -> Value {
    let font = s.font().unwrap();
    json!(font.masters[if value as i64 % 30 == 0 { font.masters.len() - 1 } else { 0 }].id)
}

impl Step {
    fn on(&self) -> &'static str {
        match self {
            Self::Side(on, _) | Self::Anchor(on, ..) | Self::Draw(on, _) | Self::Note(on, _) | Self::Mark(on, _) => on,
            Self::Replace(on, _) | Self::Decompose(on) => on,
        }
    }

    /// Makes it. Returns how the letters took it: which marks they had before and have after it, and which of them it marked as
    /// spaced.
    fn make(&self, s: &mut Session) -> [Vec<String>; 3] {
        let marks = |s: &Session| LETTERS.map(|letter| mark_of(s, letter)).to_vec();
        let spaced = |s: &Session| {
            let font = font(s);
            LETTERS.map(|letter| glyph(&font, letter).layers[0].info.user_data.get(SPACED).is_some())
        };
        let (before, were) = (marks(s), spaced(s));
        match self {
            Self::Side(on, value) => {
                let layer = layer_for(s, *value);
                run(s, "spacing.setLeftSidebearing", json!({"glyphs": [on], "value": value, "layer": layer}));
            }
            Self::Anchor(on, name, x) => anchor(s, on, name, *x),
            Self::Draw(on, y) => {
                // Letters take a form that is drawn in every master.
                let layers = if *on == FORM { s.font().unwrap().masters.iter().map(|m| json!(m.id)).collect() } else { vec![layer_for(s, *y)] };
                draw_in(s, on, *y, &layers);
            }
            Self::Note(on, text) => note(s, None, &[on], &text.to_string()),
            Self::Mark(on, name) => by_hand(s, on, |layer| mark(layer).glyph = (*name).into()),
            Self::Replace(on, name) => by_hand(s, on, |layer| {
                layer.shapes.truncate(1);
                layer.shapes.push(Shape::Component(Component::new(*name, 0.0, 0.0)));
            }),
            Self::Decompose(on) => drop(run(s, "component.decompose", json!({"glyph": on, "components": [1]}))),
        }
        let set = LETTERS.into_iter().zip(were.into_iter().zip(spaced(s))).filter(|(_, (was, is))| is != was);
        [before, marks(s), set.map(|(letter, _)| letter.to_string()).collect()]
    }
}

const LETTERS: [&str; 2] = ["Eacute", "Oacute"];

/// What stands is told here by the test itself: each glyph has its steps in one order. After every Undo and Redo the font is the one
/// that the steps that stand make from the start, and aligning it again changes nothing. Every second font has two masters, and every
/// third is saved in another format on the way. Undo and Redo in the Glyphs view take one of these steps as well.
///
/// One difference is allowed. A step that found other marks or places in the letters than it finds from the start, because one that
/// stood then is gone, did something else to them: gave them no form, left them unaligned or marked them as spaced. The letters
/// then have only the right mark, drawing and note. So has a letter whose mark was made into outlines: they are drawn as it was then.
#[test]
fn the_font_is_the_one_that_the_standing_steps_make_from_the_start() {
    const SEEDS: u64 = 60;
    const TURNS: usize = 18;
    const ON: [&str; 7] = ["E", "O", "acutecomb", FORM, "Eacute", "Oacute", "o"];
    let data = GlyphData::new().unwrap();
    let dir = temp("replay");
    let mut wrong: Vec<String> = Vec::new();
    let (mut exact, mut looser, mut with_form) = (0, 0, 0);
    for seed in 1..=SEEDS {
        let mut random = seed;
        let mut pick = |n: usize| {
            random = random.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (random >> 33) as usize % n
        };
        let start = if seed % 2 == 0 { session } else { with_two_masters };
        let saved_at = (seed % 3 == 0).then_some(8);
        let mut s = start();
        let first = font(&s);
        let mut made: Vec<(Step, [Vec<String>; 3])> = Vec::new();
        let mut numbers: Vec<u64> = Vec::new();
        let mut lines: HashMap<&str, [Vec<usize>; 2]> = ON.iter().map(|on| (*on, [Vec::new(), Vec::new()])).collect();
        let mut told: Vec<String> = Vec::new();
        for turn in 0..TURNS {
            let on = ON[pick(ON.len())];
            if saved_at == Some(turn) {
                let to = dir.join(format!("{seed}.{}", ["glyphs", "designspace", "glyphcraft"][pick(3)]));
                run(&mut s, "file.saveAs", json!({"path": to}));
                told.push("saved".into());
            }
            let before = font(&s);
            // Some steps first, then mostly Undo and Redo.
            let what = if turn < 5 { 0 } else { pick(10) };
            if what < 2 {
                let x = 60.0 + 10.0 * pick(12) as f64;
                let step = match on {
                    "E" => [Step::Side("E", x), Step::Anchor("E", "top", x), Step::Draw("E", x)][pick(3)].clone(),
                    "O" => [Step::Side("O", x), Step::Anchor("O", "UCtop", x), Step::Draw("O", x)][pick(3)].clone(),
                    "acutecomb" => Step::Anchor("acutecomb", "_top", x),
                    FORM => [Step::Draw(FORM, 500.0 + x), Step::Draw(FORM, 400.0 + x), Step::Anchor(FORM, "_UCtop", x)][pick(3)].clone(),
                    "o" => Step::Note("o", turn),
                    letter => {
                        let name = ["acutecomb", FORM][pick(2)];
                        let (note, other) = (Step::Note(letter, turn), Step::Replace(letter, name));
                        if mark_of(&s, letter).is_empty() {
                            [note, other][pick(2)].clone()
                        } else {
                            [note, Step::Mark(letter, name), other, Step::Decompose(letter)][pick(4)].clone()
                        }
                    }
                };
                let steps = s.doc().unwrap().history.undo.len();
                let marks = step.make(&mut s);
                if s.doc().unwrap().history.undo.len() == steps {
                    continue;
                }
                let [standing, away] = lines.get_mut(on).unwrap();
                standing.push(made.len());
                away.clear();
                told.push(format!("{step:?}"));
                made.push((step, marks));
                // A new step ends the Redo of what Undo in the Glyphs view put on the redo list.
                let undo = &s.doc().unwrap().history.undo;
                numbers.push(undo.last().unwrap().step);
                lines.values_mut().for_each(|[_, away]| away.retain(|step| undo.iter().any(|e| e.step == numbers[*step])));
            } else if what > 7 {
                let id = ["edit.undo", "edit.redo"][what - 8];
                let worked = s.execute(id, &json!({}));
                told.push(format!("{id}"));
                let stood: Vec<usize> = lines.values().flat_map(|[standing, _]| standing).copied().collect();
                let stand: Vec<usize> = ON
                    .iter()
                    .flat_map(|on| run(&mut s, "edit.history", json!({"glyph": on}))["steps"].as_array().unwrap().clone())
                    .filter(|step| step["takenBack"] == json!(false))
                    .map(|step| numbers.iter().position(|number| json!(number) == step["step"]).unwrap())
                    .collect();
                let (from, to) = if what == 8 { (&stood, &stand) } else { (&stand, &stood) };
                let moved: Vec<usize> = from.iter().filter(|step| !to.contains(step)).copied().collect();
                let wanted = match what {
                    8 => stood.iter().max().into_iter().copied().collect::<Vec<_>>(),
                    _ => moved.iter().take(usize::from(worked.is_ok())).copied().collect(),
                };
                assert!(
                    moved == wanted && from.len() == to.len() + moved.len(),
                    "seed {seed}: {}; {stood:?}, {stand:?}, {worked:?}",
                    told.join("; ")
                );
                let Some(step) = moved.first() else { continue };
                let [standing, away] = lines.get_mut(made[*step].0.on()).unwrap();
                let (from, to) = if what == 8 { (standing, away) } else { (away, standing) };
                from.retain(|one| one != step);
                to.push(*step);
            } else {
                let redoing = what > 5;
                let [standing, away] = lines.get_mut(on).unwrap();
                let (from, to) = if redoing { (away, standing) } else { (standing, away) };
                let id = if redoing { "edit.redo" } else { "edit.undo" };
                let worked = s.execute(id, &json!({"glyph": on}));
                assert_eq!(worked.is_ok(), !from.is_empty(), "seed {seed}: {}; {id} in {on}: {worked:?}", told.join("; "));
                let Some(step) = from.pop() else { continue };
                to.push(step);
                told.push(format!("{id} of step {} in {on}", step + 1));
                if on == "o" {
                    let now = font(&s);
                    let same = |name: &str| Arc::ptr_eq(now.glyphs.get(name).unwrap(), before.glyphs.get(name).unwrap());
                    assert!(LETTERS.into_iter().all(same), "seed {seed}: {}", told.join("; "));
                }
            }
            let now = font(&s);
            let mut standing: Vec<usize> = lines.values().flat_map(|[standing, _]| standing).copied().collect();
            standing.sort_unstable();
            let mut fresh = start();
            let mut alike = true;
            for step in &standing {
                let (step, marks) = &made[*step];
                alike &= step.make(&mut fresh) == *marks;
            }
            let fresh = font(&fresh);
            let saved = saved_at.is_some_and(|at| turn >= at);
            // Which mark a letter has: that of its own newest choice, else the form once a step that gave it stands.
            let given = |letter: usize| {
                let chosen = |step: &Step| match step {
                    Step::Mark(on, mark) | Step::Replace(on, mark) => (*on == LETTERS[letter]).then_some(*mark),
                    Step::Decompose(on) => (*on == LETTERS[letter]).then_some(""),
                    _ => None,
                };
                standing.iter().fold("acutecomb", |mark, at| {
                    let (step, [was, is, _]) = &made[*at];
                    let took = was[letter] != is[letter] && mark == was[letter];
                    chosen(step).unwrap_or(if took { FORM } else { mark })
                })
            };
            let mut off: Vec<String> = Vec::new();
            for (letter, name) in LETTERS.into_iter().enumerate() {
                let mark = mark_of(&s, name);
                with_form += usize::from(mark == FORM);
                if mark != given(letter) {
                    off.push(format!("{name} has {mark}"));
                }
            }
            for (is, want) in now.glyphs.iter().zip(fresh.glyphs.iter()) {
                let outlines = LETTERS.contains(&is.name.as_str()) && mark_of(&s, &is.name).is_empty();
                let same = if alike && saved && !outlines {
                    // The format says more of a letter than its drawing.
                    let drawing = |glyph: &Glyph| glyph.layers.iter().map(|layer| (layer.width, layer.shapes.clone())).collect::<Vec<_>>();
                    is.info.note == want.info.note && drawing(is) == drawing(want)
                } else if alike && !outlines {
                    same_but_last_change(is, want)
                } else if LETTERS.contains(&is.name.as_str()) {
                    is.info.note == want.info.note && is.layers[0].shapes.len() == want.layers[0].shapes.len()
                } else if is.name == FORM {
                    is.layers[0].shapes == want.layers[0].shapes && is.layers[0].anchors == want.layers[0].anchors
                } else {
                    same_but_last_change(is, want)
                };
                if !same {
                    off.push(format!("{}: {:?}, from the start {:?}", is.name, is.layers[0], want.layers[0]));
                }
            }
            if alike {
                exact += 1
            } else {
                looser += 1
            }
            let names: Vec<String> = now.glyphs.iter().map(|g| g.name.clone()).collect();
            let again = realign_glyphs(now.clone(), &data, &names).unwrap();
            if again != now {
                off.push(format!("aligning again: {}", apart(&again, &now)));
            }
            if standing.is_empty() && !saved && now != first {
                off.push(format!("nothing stands: {}", apart(&now, &first)));
            }
            if !off.is_empty() {
                wrong.push(format!("seed {seed}: {}; {}", told.join("; "), off.join(", ")));
                break;
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    wrong.sort_by_key(String::len);
    let shortest = wrong.iter().take(3).cloned().collect::<Vec<_>>().join("\n\n");
    assert!(wrong.is_empty(), "{} of {SEEDS} seeds, the shortest:\n{shortest}", wrong.len());
    assert!(exact > 4 * looser && looser > 0 && with_form > 200, "{exact} exact, {looser} looser, {with_form} with the form");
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
    const NAMES: [&str; 11] = ["o", "o.alt", "p", "E", "O", "n", "acutecomb", "acutecomb.case", "Eacute", "Oacute", "nacute"];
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
            let what = if few { [[8, 9, 18, 6], [10; 4], [16; 4]][turn / 4 % 3][pick(4)] } else { pick(20) };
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
            let any = if few { vec!["acutecomb.case", "Eacute", "E", "O", "Oacute"] } else { there.clone() };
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

/// Undo (`u`) and Redo (`r`) in the Glyphs view or in a letter (`uE`), Save (`s`) and Save As in the first format (`N`), in orders in which
/// a letter goes into a font that lacks the file of its image.
#[test]
fn a_letter_brings_its_image_along_in_any_order() {
    let dir = temp("image-orders");
    let pictures = pictures(&dir);
    let orders = [
        ("ufo", "ufo", "uE s u rE"),
        ("glyphcraft", "ufo", "uE N rE"),
        ("glyphcraft", "ufo", "uO s u rO s r"),
        ("glyphcraft", "ufo", "uO u N r"),
        ("glyphs", "designspace", "uO N r"),
        ("designspace", "glyphs", "N u s rE"),
    ];
    for (at, (from, to, order)) in orders.into_iter().enumerate() {
        let folder = dir.join(at.to_string());
        std::fs::create_dir_all(&folder).unwrap();
        let mut s = opened(&folder.join(format!("from.{from}")));
        place(&mut s, &dir);
        draw(&mut s, "O", 800.0);
        draw(&mut s, "E", 800.0);
        let path = if from == to { folder.join(format!("from.{from}")) } else { folder.join(format!("saved.{to}")) };
        run(&mut s, "file.saveAs", json!({"path": path, "force": true}));
        let check = |s: &Session, when: &str| {
            for (glyph, bytes) in &pictures {
                assert!(image_of(s, glyph).as_ref() == Some(bytes), "{from} to {to}, {order}: no image in {glyph} after {when}");
            }
        };
        for (n, one) in order.split(' ').enumerate() {
            // The window leaves its open tabs for every save. They are no change that Undo or Redo would lose.
            s.doc_mut().unwrap().set_ext(TabsForFile(Some(format!("tabs {n}"))));
            let params = if one.len() > 1 { json!({"glyph": &one[1..]}) } else { json!({}) };
            match &one[..1] {
                "u" => run(&mut s, "edit.undo", params),
                "r" => run(&mut s, "edit.redo", params),
                "s" => run(&mut s, "file.save", json!({})),
                _ => run(&mut s, "file.saveAs", json!({"path": folder.join(format!("again.{from}"))})),
            };
            check(&s, one);
        }
        run(&mut s, "file.save", json!({}));
        check(&s, "the last save");
        check(&opened(&s.doc().unwrap().path.clone().unwrap()), "opening it again");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
