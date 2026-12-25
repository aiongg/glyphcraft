//! A pressed repair lands at once or not at all, whatever happens while it is made.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::sync::Arc;
use std::time::Duration;

use glyphcraft_model::{Font, Shape};
use serde_json::{Value, json};

use super::{Anew, Chosen, Desk, Digest, Pressed, Ready, Running, Scope, found};
use crate::places::testing::{font, go, said, started};
use crate::testing::TestApp;

const LATE: &str = "The font changed meanwhile. Press Fix again.";

/// What a person does between the press and the end of the work.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Then {
    Nothing,
    Edit,
    Undo,
    OtherPlace,
    OtherFont,
    Close,
}

/// Space over a font whose n is an open line, and a step after that.
fn faulty() -> TestApp {
    let mut t = started();
    t.app
        .session
        .edit("open lines", |font| {
            for layer in &mut font.glyph_mut("n")?.layers {
                if let Some(Shape::Path(path)) = layer.shapes.first_mut() {
                    path.closed = false;
                }
            }
            Ok(())
        })
        .unwrap();
    run(&mut t, "spacing.setWidth", json!({"glyphs": ["o"], "value": 600}));
    t
}

fn run(t: &mut TestApp, command: &str, params: Value) {
    t.ok("engine.execute", json!({"command": command, "params": params}));
}

fn closed(font: &Font) -> bool {
    font.glyph("n").unwrap().layers.iter().all(|layer| matches!(layer.shapes.first(), Some(Shape::Path(path)) if path.closed))
}

fn width(font: &Font, name: &str) -> f64 {
    font.glyph(name).unwrap().layers.first().unwrap().width
}

/// The font and the number of steps of the open document `id`.
fn state(t: &TestApp, id: u64) -> Option<(Arc<Font>, usize)> {
    let doc = t.app.session.documents().iter().find(|doc| doc.id == id)?;
    Some((Arc::clone(&doc.font), doc.history.undo.len()))
}

/// What the repair does, and the font as it makes it.
fn repaired(t: &TestApp, calls: &[Value]) -> (Digest, Arc<Font>) {
    let mut away = t.app.session.detached().unwrap().session();
    let mut told = Digest::default();
    for call in calls {
        let reply = away.execute("audit.fix", call).unwrap();
        told.add(call, &reply);
    }
    (told, Arc::clone(&away.doc().unwrap().font))
}

/// A press of Fix, whose work ends when the second part is called, or with `all` one of Fix all, whose font is there.
fn press(t: &mut TestApp, all: bool) -> (Option<Desk>, Box<dyn FnOnce()>) {
    let calls = vec![json!({"checks": ["check.outlines.openPath"], "safeOnly": false, "keepOriginal": "none"})];
    let made = repaired(t, &calls);
    let ready = all.then(|| Ready { at: t.app.session.active().unwrap().revision, font: Arc::clone(&made.1), told: made.0.clone() });
    let mut places = t.app.places.take().unwrap();
    places.repairs.press(&t.app, Pressed { label: "Fix".into(), calls, anew: Anew::Calls, told: Digest::default(), ready });
    let mut out: (Option<Desk>, Box<dyn FnOnce()>) = (None, Box::new(|| {}));
    if !all {
        let (running, land) = Running::held();
        out = (Some(running.desk.clone()), Box::new(move || land(Ok(made))));
        places.repairs.queue.first_mut().unwrap().work = Some(running);
    }
    t.app.places = Some(places);
    out
}

#[test]
fn a_repair_lands_in_its_font_as_it_was_at_the_press_or_not_at_all() {
    for all in [false, true] {
        for then in [Then::Nothing, Then::Edit, Then::Undo, Then::OtherPlace, Then::OtherFont, Then::Close] {
            let case = format!("Fix all: {all}, then {then:?}");
            let mut t = faulty();
            let id = t.app.session.active().unwrap().id;
            let (before, steps) = state(&t, id).unwrap();
            let (desk, land) = press(&mut t, all);
            match then {
                Then::Nothing => {}
                Then::Edit => run(&mut t, "spacing.setWidth", json!({"glyphs": ["o"], "value": 777})),
                Then::Undo => run(&mut t, "edit.undo", json!({})),
                Then::OtherPlace => go(&mut t, json!({"place": "glyphs"})),
                Then::OtherFont => t.app.session.add_document(font().font().unwrap().clone(), None).unwrap(),
                Then::Close => {
                    t.app.session.add_document(font().font().unwrap().clone(), None).unwrap();
                    t.app.session.execute("document.activate", &json!({"index": 0})).unwrap();
                    t.app.session.execute("file.close", &json!({"discard": true})).unwrap();
                }
            }
            let other = t.app.session.documents().iter().find(|doc| doc.id != id).map(|doc| (doc.id, Arc::clone(&doc.font)));
            t.frames(2);
            let late = matches!(then, Then::Edit | Then::Undo);
            if let Some(desk) = &desk {
                assert_eq!(desk.stopped(), late || then == Then::Close, "{case}: only work that is over stops");
            }
            land();
            t.frames(4);

            let told = said(&mut t);
            assert_eq!(told.as_str() == Some(LATE), late, "{case}: {told}");
            assert_eq!(told.as_str() == Some("Fixed in 1 glyph."), !late && then != Then::Close, "{case}: {told}");
            if let Some((other, font)) = other {
                let (now, steps) = state(&t, other).unwrap();
                assert!(Arc::ptr_eq(&now, &font) && steps == 0, "{case}: the other font stays as it is");
                assert_eq!(t.app.session.active().unwrap().id, other, "{case}");
            }
            assert!(t.app.places.as_ref().unwrap().repairs.queue.is_empty(), "{case}");
            let Some((now, count)) = state(&t, id) else {
                assert_eq!(then, Then::Close, "{case}");
                continue;
            };
            assert_eq!(closed(&now), !late, "{case}");
            match then {
                Then::Edit => assert_eq!((width(&now, "o"), count), (777.0, steps + 1), "{case}"),
                Then::Undo => assert_eq!((width(&now, "o"), count), (490.0, steps - 1), "{case}"),
                _ => {
                    assert_eq!(count, steps + 1, "{case}: one step");
                    if then == Then::OtherFont {
                        t.app.session.execute("document.activate", &json!({"index": 0})).unwrap();
                    }
                    run(&mut t, "edit.undo", json!({}));
                    let (back, count) = state(&t, id).unwrap();
                    assert!(back.same_as(&before) && count == steps, "{case}: undo gives the font before the press, with its steps");
                }
            }
        }
    }
}

/// The second stands on the font the first one made, which is no edit of the person's.
#[test]
fn repairs_pressed_one_after_the_other_all_land() {
    let mut t = faulty();
    let id = t.app.session.active().unwrap().id;
    let steps = state(&t, id).unwrap().1;
    let mut places = t.app.places.take().unwrap();
    for check in ["check.outlines.openPath", "check.outlines.openPath"] {
        let calls = vec![json!({"checks": [check], "safeOnly": false, "keepOriginal": "none"})];
        places.repairs.press(&t.app, Pressed { label: "Fix".into(), calls, anew: Anew::Calls, told: Digest::default(), ready: None });
    }
    t.app.places = Some(places);
    for _ in 0..600 {
        t.frame();
        if t.app.places.as_ref().unwrap().repairs.queue.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let (font, count) = state(&t, id).unwrap();
    assert!(closed(&font));
    // The second had nothing left to do, and was not late.
    assert_eq!((count, said(&mut t).as_str()), (steps + 1, Some("Nothing could be fixed")));
}

/// Fix All behind another repair stands on a font that was not tried. It is tried then, and says what is left after its last
/// round. The o has two shapes that run the same way round.
#[test]
fn fix_all_of_a_font_that_was_not_tried_is_tried_first() {
    let mut t = started();
    t.app
        .session
        .edit("a hole", |font| {
            for layer in &mut font.glyph_mut("o")?.layers {
                let mut inner = layer.shapes[0].clone();
                if let Shape::Path(path) = &mut inner {
                    for node in &mut path.nodes {
                        (node.x, node.y) = (node.x * 0.5 + 125.0, node.y * 0.5 + 125.0);
                    }
                }
                layer.shapes.push(inner);
            }
            Ok(())
        })
        .unwrap();
    let id = t.app.session.active().unwrap().id;
    let steps = state(&t, id).unwrap().1;
    let mut places = t.app.places.take().unwrap();
    let pressed = Pressed { label: "Fix All".into(), calls: Vec::new(), anew: Anew::All(vec![Scope::Source]), told: Digest::default(), ready: None };
    places.repairs.press(&t.app, pressed);
    t.app.places = Some(places);
    for _ in 0..600 {
        t.frame();
        if t.app.places.as_ref().unwrap().repairs.queue.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(state(&t, id).unwrap().1, steps + 1);
    let told = said(&mut t);
    assert!(told.as_str().is_some_and(|told| told.starts_with("Fixed in 1 glyph.")), "{told}");
}

/// Fix behind another repair looks for its kind again: of n and o, which it was pressed for, only o is still open.
#[test]
fn fix_behind_another_repair_is_about_what_is_still_there() {
    let mut t = faulty();
    t.app
        .session
        .edit("another open line", |font| {
            for layer in &mut font.glyph_mut("o")?.layers {
                if let Some(Shape::Path(path)) = layer.shapes.first_mut() {
                    path.closed = false;
                }
            }
            Ok(())
        })
        .unwrap();
    let id = t.app.session.active().unwrap().id;
    let steps = state(&t, id).unwrap().1;
    let mut away = t.app.session.detached().unwrap().session();
    let kinds = found::look(&mut away, &Desk::alone(), &Scope::Source, None).unwrap().kinds;
    let kind = kinds.iter().find(|kind| kind.check == "check.outlines.openPath").unwrap();
    let letters: Vec<usize> = (0..kind.letters.len()).collect();
    assert_eq!(letters.len(), 2);
    let mut places = t.app.places.take().unwrap();
    let first = json!({"checks": ["check.outlines.openPath"], "glyphs": ["n"], "safeOnly": false, "keepOriginal": "none"});
    let chosen = Chosen::of(kind, Some(&letters), vec![Scope::Source]);
    // Without calls of its own the second repairs only what it finds.
    for (calls, anew) in [(vec![first], Anew::Calls), (Vec::new(), Anew::One(chosen))] {
        places.repairs.press(&t.app, Pressed { label: "Fix".into(), calls, anew, told: Digest::default(), ready: None });
    }
    t.app.places = Some(places);
    for _ in 0..600 {
        t.frame();
        if t.app.places.as_ref().unwrap().repairs.queue.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let (font, count) = state(&t, id).unwrap();
    assert_eq!((count, said(&mut t).as_str()), (steps + 2, Some("Fixed in 1 glyph.")));
    let o = font.glyph("o").unwrap();
    assert!(
        closed(&font)
            && o.layers
                .iter()
                .filter(|layer| layer.is_master_layer())
                .all(|layer| matches!(layer.shapes.first(), Some(Shape::Path(path)) if path.closed))
    );
}
