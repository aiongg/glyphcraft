#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::rc::Rc;

use craft::behavior::kurbo::{Rect as Area, Shape as _};
use egui::Color32;
use serde_json::json;

use super::page::{Break, Of, Page, UNIT, breaks};
use super::picture::Sheet;
use crate::places::PlaceCx;
use crate::places::edit::axes_tests::pass;
use crate::places::edit::lay::{Laid, Letter, Line};
use crate::places::edit::texts::Text;
use crate::places::shared::doc::Doc;
use crate::places::shared::store::{Drawn, View};
use crate::places::testing::{chord, go, key, masters, press, window};
use crate::testing::TestApp;

/// Edit with "hoho" typed on its canvas, and the panel open.
fn open() -> TestApp {
    let mut t = window();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    key(&mut t, "t", json!({}));
    chord(&mut t, "a");
    t.ok("ui.text", json!({"text": "hoho"}));
    key(&mut t, "Escape", json!({}));
    t.ok("engine.execute", json!({"command": "window.togglePanel", "params": {"panel": "edit.preview", "show": true}}));
    t.frames(6);
    t
}

/// What the picture says it shows: the words, the weight, the size.
fn shows(t: &mut TestApp) -> String {
    t.frames(4);
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let picture = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Text preview");
    picture.unwrap_or_else(|| panic!("no picture in {all}"))["value"].as_str().unwrap().to_string()
}

/// The preview has the words and the style of the line in use and changes with them, until one chooses otherwise. None of it
/// is a change of the font or of the canvas.
#[test]
fn the_preview_follows_the_line_until_one_chooses_otherwise() {
    let mut t = open();
    let revision = t.app.session.active().unwrap().revision;
    let before = shows(&mut t);
    let words = before.split(" · ").next().unwrap().to_string();
    assert!(words.contains("hoho"), "{before}");
    chord(&mut t, "2");
    assert_eq!(shows(&mut t), format!("{words} · Bold · 48"));
    for switch in ["Turn Upside Down", "Invert", "Blur", "Show Pixels"] {
        press(&mut t, switch);
    }
    press(&mut t, "Preview instance");
    press(&mut t, "All Instances");
    // Those with drawings of their own, and Medium between them.
    let font = t.app.session.font().unwrap();
    let styles = font.masters.len() + font.instances.len();
    assert_eq!(shows(&mut t).matches("hoho").count(), styles, "the line once for each style");
    assert_eq!(t.app.session.active().unwrap().revision, revision);
}

/// A letter whose drawing is left out has the room of the style in the panel, and the next letter stands after it. The canvas
/// has the drawing.
#[test]
fn the_letter_after_a_left_out_drawing_stands_as_in_the_style() {
    let mut t = open();
    t.app.line_work.at_once = true;
    let bold = masters(&t.app.session)[1].clone();
    t.ok("engine.execute", json!({"command": "glyph.setSourceActive", "params": {"glyph": "h", "source": bold, "active": false}}));
    let (light, bold) = pass(&mut t, |cx| {
        let width = |id: &str| cx.view.doc.font.glyph("h").unwrap().layer(id).unwrap().width;
        (width(&masters(&cx.app.session)[0]), width(&bold))
    });
    let second = pass(&mut t, |cx| {
        let stand = cx.view.doc.weights.iter().find(|weight| weight.name == "Bold").unwrap().stand();
        let text = || Text::new(cx.view.doc.items("ho", 9), stand.clone(), UNIT);
        let (drawn, style) = (text(), text());
        let doc = Rc::clone(&cx.view.doc);
        let at = |text: Text, cx: &mut PlaceCx<'_>| {
            let mut page = Page::default();
            page.take(Of::default(), Some(text), &doc);
            page.lay(10_000.0, cx);
            page.laid.lines[0].letters[1].x
        };
        [at(drawn, cx), cx.finished(|cx| at(style, cx))]
    });
    assert_ne!(light, bold);
    assert_eq!(second, [bold, light]);
}

/// A long line ends at the last space that fits, a long word before the letter that does not.
#[test]
fn a_line_breaks_where_the_panel_ends() {
    let of = |text: &str, room: f64| {
        let letters: Vec<char> = text.chars().collect();
        // A mark takes no room.
        let steps: Vec<f64> = letters.iter().map(|c| if *c == '\u{301}' { 0.0 } else { 1.0 }).collect();
        breaks(&steps, |at| letters[at] == ' ', room)
    };
    let (space, letter) = (|at| Break { at, space: true }, |at| Break { at, space: false });
    assert_eq!(of("ab cd ef", 5.0), [space(5)]);
    assert_eq!(of("ab cd ef", 2.0), [space(2), space(5)]);
    assert_eq!(of("abcde", 2.0), [letter(2), letter(4)]);
    assert_eq!(of("a bcde", 3.0), [space(1), letter(5)]);
    assert_eq!(of("abe\u{301}f", 3.0), [letter(4)], "a mark stays with its letter");
    assert_eq!(of("abc", 0.5), [letter(1), letter(2)], "a letter wider than the panel has a line");
    assert!(of("", 1.0).is_empty());
}

/// A page with one letter, a square of half an em on the baseline at the left.
fn square() -> Laid {
    let view = View { doc: Doc::none().into(), weight: 0, store: Default::default() };
    let em = view.em();
    let letter = Letter {
        name: "square".into(),
        missing: None,
        drawn: Drawn::new(Area::new(0.0, 0.0, em / 2.0, em / 2.0).to_path(0.1), em).into(),
        items: 0..1,
        x: 0.0,
        y: 0.0,
        to_left: false,
        on: None,
    };
    let line = Line {
        text: 1,
        row: 0,
        items: 0..1,
        view,
        scale: 100.0 / em,
        left: 0.0,
        base: 75.0,
        top: 0.0,
        bottom: 100.0,
        width: em,
        to_left: false,
        heights: Default::default(),
        zones: Default::default(),
        letters: vec![letter],
        gaps: Vec::new(),
    };
    Laid { blocks: Vec::new(), lines: vec![line] }
}

#[test]
fn a_picture_is_turned_inverted_and_blurred() {
    let laid = square();
    let (ink, paper) = (Color32::BLACK, Color32::WHITE);
    // The square covers the columns 0 to 9 and the rows 5 to 14 of 40.
    let sheet = Sheet { laid: &laid, fit: None, size: [40, 40], em: 20.0, from: 0.0, edge: 0.0, ink, paper, turned: false, blur: 0.0 };
    let at = |sheet: &Sheet<'_>, x: usize, y: usize| sheet.draw(|_, _| None).unwrap().pixels[y * 40 + x];
    assert_eq!([at(&sheet, 9, 14), at(&sheet, 10, 14), at(&sheet, 9, 15), at(&sheet, 0, 5)], [ink, paper, paper, ink]);
    let turned = Sheet { turned: true, ..sheet };
    assert_eq!([at(&turned, 30, 25), at(&turned, 9, 14)], [ink, paper]);
    let inverted = Sheet { ink: paper, paper: ink, turned: false, ..turned };
    assert_eq!([at(&inverted, 9, 14), at(&inverted, 10, 14)], [paper, ink]);
    let blurred = Sheet { ink, paper, blur: 6.0, ..inverted };
    let edge = at(&blurred, 10, 10);
    assert!(edge != ink && edge != paper, "{edge:?}");
    let scrolled = Sheet { blur: 0.0, from: 5.0, ..blurred };
    assert_eq!([at(&scrolled, 9, 9), at(&scrolled, 9, 10)], [ink, paper]);
}
