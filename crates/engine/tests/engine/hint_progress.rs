//! The hint commands on many glyphs (M10.50): `hint.tt.autohintGlyph`, `hint.tt.removeHints`,
//! `hint.ps.autohintGlyph` and `hint.ps.clearGlyphHints` report their progress glyph by glyph, and a
//! cancel leaves the font as it was; uncancelled, each is one undo step.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_engine::model::plist::openstep::parse_value;
use glyphcraft_engine::model::{AlignmentZone, Font, Node, NodeKind, Param, Path, Shape};
use glyphcraft_engine::{EngineError, Result, Session, work};
use serde_json::{Value, json};

const GLYPHS: usize = 60;

fn names() -> Vec<String> {
    (0..GLYPHS).map(|i| format!("uni{:04X}", 0x100 + i)).collect()
}

/// Sixty Latin glyphs, each a stem from x 100 to 180 and 0 to 700 high on master `m01`, which has
/// zones at the baseline and at 700 and standard stems of 80.
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let n = |x, y| Node::new(x, y, NodeKind::Line);
        for (i, name) in names().iter().enumerate() {
            font.add_glyph(name, vec![0x100 + i as u32], 300.0)?;
            let stem = Shape::Path(Path::new(true, vec![n(100.0, 0.0), n(180.0, 0.0), n(180.0, 700.0), n(100.0, 700.0)]));
            font.glyph_mut(name)?.layer_mut("m01").unwrap().shapes = vec![stem];
        }
        let master = &mut Arc::make_mut(&mut font.masters)[0];
        master.zones = vec![AlignmentZone { pos: 0.0, size: -10.0 }, AlignmentZone { pos: 700.0, size: 10.0 }];
        for key in ["postscriptStemSnapH", "postscriptStemSnapV"] {
            master.params.0.push(Param::new(key, parse_value("(80)").unwrap()));
        }
        Ok(())
    })
    .unwrap();
    s
}

fn hinted_layers(font: &Font) -> usize {
    names().iter().filter(|g| !font.glyph(g).unwrap().layer("m01").unwrap().info.hints.is_empty()).count()
}

/// Runs `id` and cancels it at progress report `at`; the reports (done, total) and the result.
fn run_cancelled_at(s: &mut Session, id: &str, p: &Value, at: Option<usize>) -> (Vec<(u64, u64)>, Result<Value>) {
    let token = work::Token::new();
    let seen: Rc<RefCell<Vec<(u64, u64)>>> = Rc::default();
    let (to, stop) = (Rc::clone(&seen), Arc::clone(&token));
    let report: work::Report = Rc::new(move |done, total, _: &str| {
        to.borrow_mut().push((done, total));
        if Some(to.borrow().len()) == at {
            stop.cancel();
        }
    });
    let result = work::with(token, Some(report), || s.execute(id, p));
    let reports = seen.borrow().clone();
    (reports, result)
}

/// Cancelled early and at its last report, `id` changes nothing; run to its end it reports every
/// glyph and is one undo step.
fn progress_and_cancel(s: &mut Session, id: &str, p: &Value) -> Value {
    for at in [10, GLYPHS] {
        let before = s.font().unwrap().clone();
        let undo = s.doc().unwrap().history.undo.len();
        let (reports, result) = run_cancelled_at(s, id, p, Some(at));
        assert!(matches!(result, Err(EngineError::Cancelled)), "{id} at {at}: {result:?}");
        assert_eq!(reports.len(), at, "{id}: no report after the cancel");
        assert_eq!(*s.font().unwrap(), before, "{id} cancelled at {at} changes nothing");
        assert_eq!(s.doc().unwrap().history.undo.len(), undo);
    }
    let undo = s.doc().unwrap().history.undo.len();
    let (reports, result) = run_cancelled_at(s, id, p, None);
    let result = result.unwrap_or_else(|e| panic!("{id}: {e}"));
    assert_eq!(reports.len(), GLYPHS, "{id}: one report per glyph");
    assert_eq!(reports.last(), Some(&(GLYPHS as u64, GLYPHS as u64)), "{id}");
    assert!(reports.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 == w[1].1), "{id}: {reports:?}");
    assert_eq!(s.doc().unwrap().history.undo.len(), undo + 1, "{id}: one undo step");
    result
}

#[test]
fn truetype_hint_commands_on_many_glyphs_report_progress_and_cancel_whole() {
    let mut s = session();
    let glyphs = json!(names());
    let r = progress_and_cancel(&mut s, "hint.tt.autohintGlyph", &json!({"glyphs": glyphs}));
    assert!(!r["hinted"].as_array().unwrap().is_empty(), "{r}");
    let hinted = hinted_layers(s.font().unwrap());
    assert!(hinted > 0, "{r}");

    let r = progress_and_cancel(&mut s, "hint.tt.removeHints", &json!({"glyphs": glyphs}));
    assert_eq!(r["glyphs"].as_array().unwrap().len(), hinted, "{r}");
    assert_eq!(hinted_layers(s.font().unwrap()), 0);
}

#[test]
fn postscript_hint_commands_on_many_glyphs_report_progress_and_cancel_whole() {
    let mut s = session();
    let glyphs = json!(names());
    let r = progress_and_cancel(&mut s, "hint.ps.autohintGlyph", &json!({"glyphs": glyphs}));
    assert_eq!(r["hinted"].as_array().unwrap().len(), GLYPHS, "{r}");
    assert_eq!(hinted_layers(s.font().unwrap()), GLYPHS);

    let r = progress_and_cancel(&mut s, "hint.ps.clearGlyphHints", &json!({"glyphs": glyphs}));
    assert_eq!(r["cleared"].as_array().unwrap().len(), GLYPHS, "{r}");
    assert_eq!(hinted_layers(s.font().unwrap()), 0);
}
