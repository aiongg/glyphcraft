//! A serif, a cap, a segment or a brush opens over the letter it hangs on: each kind by every way in, and what it does there.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use craft::behavior::kurbo::{Affine, ParamCurve, Point, Shape as _};
use egui::{PointerButton, Pos2, Rect};
use glyphcraft_engine::Session;
use glyphcraft_engine::components::placed::{At, Opens, copy_at, opens};
use glyphcraft_model::attach::{Attachment, CapHint, SegmentHint};
use glyphcraft_model::corner::CornerHint;
use glyphcraft_model::{Anchor, Hint, Layer, Node, NodeKind, Path, Shape};
use glyphcraft_tools::attachment::AttachmentKind;
use glyphcraft_tools::{Hit, Item, Selection, hit_test_with_corners};
use serde_json::json;

use super::part_tests::{Now, itself, now, on_screen, opened_in, pale, run, select, tap, to_weight};
use super::tests::labels;
use super::texts::RECORD;
use crate::app::context_menu::scene_of;
use crate::canvas::tools::apply;
use crate::places::testing::{font, found, key, masters, steps};
use crate::testing::TestApp;

const LETTER: &str = "n";
/// The shape that is asked about, by its place among the hints of the letter. A brush on another side comes before it.
const SHAPE: usize = 1;

const UPRIGHT: [(f64, f64); 4] = [(50.0, 0.0), (450.0, 0.0), (450.0, 500.0), (50.0, 500.0)];
const LEANING: [(f64, f64); 4] = [(50.0, 0.0), (450.0, 0.0), (560.0, 500.0), (160.0, 500.0)];

fn path(closed: bool, points: &[(f64, f64)]) -> Shape {
    Shape::Path(Path::new(closed, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))
}

/// On the lower left node.
fn serif() -> Hint {
    CornerHint::new("_corner.serif", 0, 3).to_hint()
}

/// On both nodes of the upper side.
fn cap() -> Hint {
    CapHint { fit: true, ..CapHint::new("_cap.flag", 0, 1) }.to_hint()
}

/// On the lower side.
fn segment() -> Hint {
    Attachment::Segment(SegmentHint::new("_segment.wave", 0, 0)).to_hint()
}

/// On the upper side.
fn brush() -> Hint {
    Attachment::Brush(SegmentHint::new("_brush.bar", 0, 2)).to_hint()
}

/// [`font`] with a glyph of every kind of shape, and n drawn as `letter` in Light and Bold with `shape` at [`SHAPE`]. o has the serif
/// too.
fn built(letter: [&[(f64, f64)]; 2], shape: &Hint) -> Session {
    let mut s = font();
    type Drawn = (&'static str, bool, &'static [(f64, f64)], &'static [(&'static str, f64)]);
    let new: [Drawn; 5] = [
        ("_corner.serif", false, &[(0.0, 50.0), (-50.0, 50.0), (-50.0, 0.0), (25.0, 0.0)], &[]),
        ("_cap.flag", false, &[(0.0, 20.0), (-40.0, -30.0), (100.0, -30.0), (100.0, 20.0)], &[("origin", 0.0)]),
        ("_segment.wave", false, &[(0.0, 0.0), (100.0, 60.0), (200.0, 0.0)], &[("start", 0.0), ("end", 200.0)]),
        ("_brush.bar", true, &[(0.0, -20.0), (100.0, -20.0), (100.0, 20.0), (0.0, 20.0)], &[("start", 0.0), ("end", 100.0)]),
        ("_brush.thin", true, &[(0.0, -5.0), (100.0, -5.0), (100.0, 5.0), (0.0, 5.0)], &[("start", 0.0), ("end", 100.0)]),
    ];
    for (name, ..) in new {
        s.execute("glyph.newGlyph", &json!({"name": name, "unicodes": [], "width": 200})).unwrap();
    }
    s.edit("shapes", |font| {
        for (name, closed, points, anchors) in new {
            for layer in &mut font.glyph_mut(name)?.layers {
                layer.shapes = vec![path(closed, points)];
                layer.anchors = anchors.iter().map(|&(name, x)| Anchor::new(name, x, 0.0)).collect();
            }
        }
        for (layer, points) in font.glyph_mut(LETTER)?.layers.iter_mut().zip(letter) {
            layer.shapes = vec![path(true, points)];
            layer.info.hints = vec![Attachment::Brush(SegmentHint::new("_brush.thin", 0, 1)).to_hint(), shape.clone()];
        }
        for layer in &mut font.glyph_mut("o")?.layers {
            layer.shapes = vec![path(true, &UPRIGHT)];
            layer.info.hints = vec![serif()];
        }
        Ok(())
    })
    .unwrap();
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": [{"text": "hno", "size": 300}]}})).unwrap();
    s
}

/// n with the serif open in it.
fn serif_open(letter: [&[(f64, f64)]; 2]) -> TestApp {
    let mut t = opened_in(built(letter, &serif()), LETTER);
    run(&mut t, "cornerComponent.editGlyph", json!({"corner": SHAPE}));
    assert_eq!(now(&t), inside("_corner.serif"));
    t
}

fn inside(glyph: &str) -> Now {
    (LETTER.into(), glyph.into(), glyph.into(), true)
}

fn light(t: &TestApp) -> Layer {
    let font = t.app.session.font().unwrap();
    font.glyph(LETTER).unwrap().layer(&font.masters[0].id).unwrap().clone()
}

/// The place that the shape at `hint` has in Light now.
fn place(t: &TestApp, hint: usize) -> Affine {
    copy_at(t.app.session.font().unwrap(), &light(t), At::Hint(hint)).unwrap().by
}

/// A point on the line of the shape, where nothing else takes a click.
fn on_shape(t: &TestApp) -> Pos2 {
    let (scene, _) = scene_of(&t.app).unwrap();
    let view = apply::tools_view(&apply::camera(&t.app));
    let mark = scene.attachments.iter().find(|mark| mark.hint == SHAPE).unwrap();
    let hits = |at: &Point| hit_test_with_corners(&scene, &view, *at, 6.0).is_some_and(|found| found.hit == Hit::Attachment { hint: SHAPE });
    let at = mark.outline.segments().map(|segment| segment.eval(0.5)).find(hits).unwrap();
    on_screen(t, at.x, at.y)
}

fn twice(t: &mut TestApp, _: AttachmentKind) {
    let at = on_shape(t);
    t.ok("ui.click", json!({"x": at.x, "y": at.y, "count": 2}));
    t.frames(6);
}

fn menu(t: &mut TestApp, kind: AttachmentKind) {
    let at = on_shape(t);
    let menu = t.ok("ui.contextMenu.list", json!({"x": at.x, "y": at.y, "space": "screen"}));
    let items = menu["sections"].as_array().unwrap().iter().flat_map(|section| section["items"].as_array().unwrap());
    let rows: Vec<&str> = items.filter(|item| item["label"] == "Edit Shape").map(|item| item["command"].as_str().unwrap()).collect();
    assert_eq!(rows, [kind.edits().0], "{menu}");
    t.ok("ui.contextMenu.invoke", json!({"command": rows[0]}));
    t.frames(6);
}

fn sign(t: &mut TestApp, _: AttachmentKind) {
    select(t, Item::Hint(SHAPE));
    tap(t, "Edit Shape", 0);
}

fn by_index(t: &mut TestApp, kind: AttachmentKind) {
    let (command, key) = kind.edits();
    run(t, command, json!({ key: SHAPE }));
}

fn by_letter(t: &mut TestApp, kind: AttachmentKind) {
    let ((command, key), layer) = (kind.edits(), masters(&t.app.session).remove(0));
    run(t, command, json!({ "glyph": LETTER, "layer": layer, key: SHAPE }));
}

fn selected(t: &mut TestApp, kind: AttachmentKind) {
    select(t, Item::Hint(SHAPE));
    run(t, kind.edits().0, json!({}));
}

/// The kinds of shapes times the ways in. Escape leads back to the letter, with the shape selected. One that is fitted to a leaning
/// stem goes into the line.
#[test]
fn every_kind_of_shape_opens_by_every_way_in() {
    type Kind = (&'static str, AttachmentKind, Hint, &'static str, &'static [(f64, f64)], bool);
    let kinds: [Kind; 5] = [
        ("a serif", AttachmentKind::Corner, serif(), "_corner.serif", &UPRIGHT, true),
        ("a cap", AttachmentKind::Cap, cap(), "_cap.flag", &UPRIGHT, true),
        ("a segment", AttachmentKind::Segment, segment(), "_segment.wave", &UPRIGHT, true),
        ("a brush", AttachmentKind::Brush, brush(), "_brush.bar", &UPRIGHT, true),
        ("a serif on a leaning stem", AttachmentKind::Corner, serif(), "_corner.serif", &LEANING, false),
    ];
    type Way = (&'static str, fn(&mut TestApp, AttachmentKind));
    let ways: [Way; 6] = [
        ("a double click", twice),
        ("the context menu", menu),
        ("the sign in Properties", sign),
        ("the command with an index", by_index),
        ("the command with the letter", by_letter),
        ("the command with the shape selected", selected),
    ];
    for (name, kind, hint, glyph, letter, in_place) in kinds {
        for (way, go_in) in ways {
            if way == "the sign in Properties" && matches!(kind, AttachmentKind::Segment | AttachmentKind::Brush) {
                // Properties have no section for these.
                continue;
            }
            let mut t = opened_in(built([letter; 2], &hint), LETTER);
            assert_eq!((now(&t), labels(&mut t)), (itself(LETTER), 1), "{name}, before {way}");
            let before = steps(&t);
            go_in(&mut t, kind);
            assert_eq!(now(&t), if in_place { inside(glyph) } else { itself(glyph) }, "{name} by {way}");
            assert_eq!((labels(&mut t), steps(&t)), (1, before), "{name} by {way}");
            if in_place {
                let stands = t.app.view.stands().unwrap().clone();
                assert_eq!((stands.path, stands.by), (vec![At::Hint(SHAPE)], place(&t, SHAPE)), "{name} by {way}");
                key(&mut t, "Escape", json!({}));
                t.frames(4);
                let back = (itself(LETTER), Selection::from_items([Item::Hint(SHAPE)]));
                assert_eq!((now(&t), t.app.tools.selection.clone()), back, "{name} by {way}");
            }
        }
    }
}

#[test]
fn a_command_that_names_no_shape_of_its_kind_opens_nothing() {
    let mut t = opened_in(built([&UPRIGHT; 2], &serif()), LETTER);
    let wrong = [
        ("cornerComponent.editGlyph", json!({"corner": 0})),
        ("cornerComponent.editGlyph", json!({"corner": 7})),
        ("cornerComponent.editGlyph", json!({})),
        ("segmentComponent.editGlyph", json!({"segmentComponent": SHAPE})),
        ("brush.editGlyph", json!({"brush": SHAPE})),
        ("brush.editGlyph", json!({"glyph": "nothing", "brush": 0})),
    ];
    for (command, params) in wrong {
        t.error("engine.execute", json!({"command": command, "params": params}));
        t.frames(4);
        assert_eq!(now(&t), itself(LETTER), "{command} {params}");
    }
}

/// The place turns with the end node of the serif. While one drags that node it stands still, and the node stays under the pointer;
/// then the place is the new one. The serif, which doesn't lie on the stem any more, stays open until another weight asks again.
#[test]
fn the_end_node_of_a_serif_does_not_run_away_from_the_pointer() {
    let mut t = serif_open([&UPRIGHT; 2]);
    let end = |t: &TestApp| {
        let font = t.app.session.font().unwrap();
        let Shape::Path(path) = &font.glyph("_corner.serif").unwrap().layer(&font.masters[0].id).unwrap().shapes[0] else { panic!("a path") };
        path.nodes[3].point()
    };
    let (before, stood) = (place(&t, SHAPE), t.app.view.place());
    assert_eq!(stood, Some(before));
    let from = on_screen(&t, end(&t).x, end(&t).y);
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    t.frame_with(vec![egui::Event::PointerMoved(from)]);
    t.frame_with(vec![button(from, true)]);
    let mut at = from;
    for part in 1..=6u8 {
        at = from + egui::vec2(3.0, -7.0) * f32::from(part);
        t.frame_with(vec![egui::Event::PointerMoved(at)]);
        t.frame();
        assert_eq!((now(&t), t.app.view.place()), (inside("_corner.serif"), stood), "step {part}");
    }
    assert!((on_screen(&t, end(&t).x, end(&t).y) - at).length() < 12.0, "beside the pointer by no more than it snaps");
    assert!(place(&t, SHAPE) != before, "the end node turns the serif");
    t.frame_with(vec![button(at, false)]);
    t.frames(4);
    assert_eq!((now(&t), t.app.view.place()), (inside("_corner.serif"), Some(place(&t, SHAPE))));

    let data = t.app.session.glyph_data().unwrap();
    assert_ne!(opens(t.app.session.font().unwrap(), &data, &light(&t), At::Hint(SHAPE)), Opens::InPlace);
    to_weight(&mut t, 900.0);
    assert_eq!(now(&t), inside("_corner.serif"), "Bold has it as it was");
    to_weight(&mut t, 100.0);
    assert_eq!(now(&t), itself(LETTER));
}

#[test]
fn the_serif_closes_at_a_weight_whose_stem_leans() {
    let mut t = serif_open([&UPRIGHT, &LEANING]);
    to_weight(&mut t, 500.0);
    assert_eq!(now(&t).1, "_corner.serif", "nothing says no between two drawings");
    to_weight(&mut t, 900.0);
    assert_eq!(now(&t), itself(LETTER));
}

/// The hints get other numbers when one before the serif goes.
#[test]
fn the_serif_is_found_again_until_it_is_gone() {
    let mut t = serif_open([&UPRIGHT; 2]);
    let layer = masters(&t.app.session).remove(0);
    run(&mut t, "edit.delete", json!({"glyph": LETTER, "layer": layer, "hints": [0]}));
    assert_eq!((now(&t), t.app.view.stands().unwrap().path.clone()), (inside("_corner.serif"), vec![At::Hint(0)]));
    run(&mut t, "glyph.rename", json!({"glyph": "_corner.serif", "newName": "_corner.foot"}));
    t.frames(4);
    assert_eq!(now(&t), inside("_corner.foot"));
    run(&mut t, "edit.delete", json!({"glyph": LETTER, "layer": layer, "hints": [0]}));
    assert_eq!(now(&t), itself(LETTER));
}

#[test]
fn an_emptied_serif_stays_open_to_be_drawn_again() {
    let mut t = serif_open([&UPRIGHT; 2]);
    let layer = masters(&t.app.session).remove(0);
    let letter = t.app.session.font().unwrap().glyph(LETTER).unwrap().layers.clone();
    run(&mut t, "edit.delete", json!({"glyph": "_corner.serif", "layer": layer, "shapes": [0]}));
    t.frames(4);
    assert_eq!(now(&t), inside("_corner.serif"));
    assert!(t.app.view.stands().is_some(), "it stands where it stood");
    assert_eq!(t.app.session.font().unwrap().glyph(LETTER).unwrap().layers, letter);
}

/// Without the serif the bare corner of the letter would lie under it. The number in the bar counts the glyphs that a serif hangs on.
#[test]
fn the_letter_is_pale_with_the_open_serif() {
    let mut t = serif_open([&UPRIGHT; 2]);
    let font = t.app.session.font().unwrap();
    let area = font.layer_outline_of(font.glyph(LETTER).unwrap(), &light(&t)).unwrap().bounding_box();
    assert!(area.x0.abs() < 1.0, "the serif reaches 50 to the left of the stem");
    let letter = apply::camera(&t.app).letter();
    let whole = Rect::from_two_pos(letter.to_screen(Point::new(area.x0, area.y0)), letter.to_screen(Point::new(area.x1, area.y1)));
    let shown = pale(&mut t);
    let [one] = shown.as_slice() else { panic!("one letter is pale: {shown:?}") };
    assert!((one.min - whole.min).length() < 3.0 && (one.max - whole.max).length() < 3.0, "{one:?} is the n: {whole:?}");
    assert!(found(&mut t, "In 2 glyphs").is_some(), "n and o have it");
}
