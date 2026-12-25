//! The canvas overlays: what the switches and the engine's answers paint, Lock Outline, and typing a text note.

use std::sync::Arc;

use craft::behavior::CanvasView;
use craft::behavior::kurbo::{Affine, Point as KPoint};
use craft::host::Host;
use craft::ui::runtime::commands::CommandRef;
use egui::{LayerId, Painter, Pos2, Rect, vec2};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::Annotation;
use glyphcraft_geom::Point;
use glyphcraft_model::guide_follow::{Holder, Reference, set_reference};
use glyphcraft_tools::{Key, KeyEvent, Modifiers, PointerEvent, PointerKind};
use serde_json::{Value, json};

use super::tokens::OverlayTokens;
use super::{Drawn, OverlayWords, Painted};
use crate::app::{APP, GlyphCraftApp, Msg, ViewMsg};
use crate::canvas::camera::{Camera, Placed};
use crate::canvas::layers::PaintCx;
use crate::canvas::paint::CanvasWords;
use crate::canvas::tools::ToolInput;

fn run(app: &mut GlyphCraftApp, id: &str, params: Value) -> Value {
    let r = app.run_now(Msg::run(id, params), false);
    assert!(r.is_ok(), "{id}: {r:?}");
    r.unwrap()
}

fn shell(app: &mut GlyphCraftApp, id: &str, params: Value) {
    app.sent.push(Msg::Shell(CommandRef::with_params(id, params)));
    app.drain();
    assert!(app.status.is_empty(), "{id}: {}", app.status);
}

/// Glyph A with a 200-unit square from (100, 100), shown at one point per unit.
fn edit_app() -> GlyphCraftApp {
    let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
    app.sent.push(Msg::View(ViewMsg::SelectGlyph("A".into())));
    app.drain();
    run(&mut app, "path.addRectangle", json!({"glyph": "A", "x": 100, "y": 100, "width": 200, "height": 200}));
    app.view.canvas = CanvasView::new(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 800.0)), KPoint::new(400.0, 400.0), 1.0);
    app.drain();
    app
}

const RECT: Rect = Rect { min: Pos2::ZERO, max: Pos2 { x: 1000.0, y: 800.0 } };

fn drawn(app: &GlyphCraftApp, layer: fn(&PaintCx<'_>) -> Drawn) -> Drawn {
    let painter = Painter::new(egui::Context::default(), LayerId::background(), RECT);
    let mut view = app.view.canvas;
    view.rect = RECT;
    let top = app.models.canvas.glyph.as_ref().map_or(0.0, |g| g.ascender);
    let (words, overlay_words) = (CanvasWords::default(), OverlayWords::default());
    let cx = PaintCx {
        painter: &painter,
        rect: RECT,
        camera: Camera::new(view, top).placed(app.view.place()),
        model: &app.models.canvas,
        tokens: &app.models.canvas_tokens,
        display: app.view.display,
        edit_background: app.view.edits_background(),
        words: &words,
        tools: &app.tools.view,
        text: &app.models.text,
        overlays: Painted { data: &app.overlays.data, words: &overlay_words },
        hinting: crate::canvas::hinting::HintPaint { model: &app.models.hint_canvas, view: &app.view.hinting, tokens: &app.models.hint_tokens },
        compatibility: &app.models.compatibility,
    };
    layer(&cx)
}

fn texts(d: &Drawn) -> Vec<String> {
    d.labels.iter().map(|l| l.text.clone()).collect()
}

fn annotations(app: &GlyphCraftApp) -> Vec<Annotation> {
    let font = app.session.font().unwrap();
    font.glyph("A").unwrap().layer(&font.masters[0].id).unwrap().info.annotations.clone()
}

fn pointer(app: &mut GlyphCraftApp, kind: PointerKind, x: f64, y: f64) {
    app.sent.push(Msg::Tool(ToolInput::Pointer(PointerEvent { kind, pos: Point::new(x, y), mods: Modifiers::NONE })));
    app.drain();
}

/// What is typed into a note outlasts the note being moved, and is entered into the font it was typed in when another one
/// comes to the front, whether the field is open still or closes as the other font is chosen.
#[test]
fn a_text_note_keeps_its_text_for_its_own_font() {
    for closes in [false, true] {
        let mut app = edit_app();
        run(&mut app, "file.new", json!({}));
        run(&mut app, "document.activate", json!({"index": 0}));
        super::refresh(&mut app);
        shell(&mut app, "annotation.setTool", json!({"tool": "text"}));
        pointer(&mut app, PointerKind::Down, 500.0, 500.0);
        pointer(&mut app, PointerKind::Up, 500.0, 500.0);
        let note = app.overlays.note.as_mut().expect("the field of the new note");
        note.text = "typed".into();
        let address = json!({"glyph": note.glyph.clone(), "layer": note.layer.clone(), "annotation": 0, "position": [600, 400]});
        run(&mut app, "annotation.update", address);
        super::refresh(&mut app);
        assert_eq!(app.overlays.note.as_ref().map(|n| (n.position, n.text.as_str())), Some(([600.0, 400.0], "typed")));

        app.overlays.note.as_mut().unwrap().done = closes;
        app.sent.push(Msg::run("document.activate", json!({"index": 1})));
        // What the switch left to do runs in the pass after it.
        app.drain();
        app.drain();
        assert!(app.overlays.note.is_none(), "not on the other font");
        run(&mut app, "document.activate", json!({"index": 0}));
        let entered = annotations(&app).first().map(|a| (a.x, a.y, a.text.clone().unwrap_or_default()));
        assert_eq!(entered, Some((600.0, 400.0, "typed".to_string())), "the field closes: {closes}");
    }
}

/// The open field stays on its note when a script removes an earlier one, and ends when its note goes.
#[test]
fn a_text_note_that_is_gone_ends_its_field() {
    let mut app = edit_app();
    shell(&mut app, "annotation.setTool", json!({"tool": "text"}));
    for (x, y) in [(500.0, 500.0), (900.0, 300.0)] {
        pointer(&mut app, PointerKind::Down, x, y);
        pointer(&mut app, PointerKind::Up, x, y);
        if let Some(note) = app.overlays.note.as_mut()
            && x < 600.0
        {
            note.text = "first".into();
            note.done = true;
            app.drain();
        }
    }
    let note = app.overlays.note.clone().expect("the field of the second note");
    assert_eq!(note.index, 1);
    let delete = json!({"glyph": note.glyph, "layer": note.layer, "annotations": [0]});
    run(&mut app, "annotation.delete", delete.clone());
    super::refresh(&mut app);
    assert_eq!(app.overlays.note.as_ref().map(|n| n.index), Some(0));
    run(&mut app, "annotation.delete", delete);
    super::refresh(&mut app);
    assert!(app.overlays.note.is_none());
}

/// A guide referenced to the right sidebearing is drawn at the width plus its offset, and moves with the width.
#[test]
fn a_right_referenced_guide_is_drawn_from_the_right_edge() {
    let mut app = edit_app();
    run(&mut app, "spacing.setWidth", json!({"glyphs": ["A"], "value": 600}));
    run(&mut app, "guide.add", json!({"glyph": "A", "x": 500, "y": 0, "angle": 90}));
    run(&mut app, "guide.addGlobal", json!({"glyph": "A", "x": 550, "y": 0, "angle": 90}));
    for scope in ["local", "global"] {
        run(&mut app, "guide.setProperties", json!({"glyph": "A", "guide": {"scope": scope, "index": 0}, "relativeTo": "right"}));
    }
    let t = OverlayTokens::standard();
    let at = |app: &GlyphCraftApp, color: egui::Color32| -> Vec<f32> {
        let d = drawn(app, super::guides::guide_shapes);
        let lines = d.shapes.iter().filter_map(|s| match s {
            egui::Shape::LineSegment { points, stroke } if stroke.color == color => Some(points[0].x.round()),
            _ => None,
        });
        lines.collect()
    };
    // One point per unit, the canvas centred at x 400.
    assert_eq!((at(&app, t.guide_local), at(&app, t.guide_global)), (vec![600.0], vec![650.0]));
    run(&mut app, "spacing.setWidth", json!({"glyphs": ["A"], "value": 500}));
    assert_eq!((at(&app, t.guide_local), at(&app, t.guide_global)), (vec![500.0], vec![550.0]));
}

/// A local guide with its measurement on draws its line and knob and the distances between its crossings with the
/// outline; the guide's name shows at its left end.
#[test]
fn guides_draw_with_their_measurement_crossings() {
    let mut app = edit_app();
    run(&mut app, "guide.add", json!({"glyph": "A", "x": 0, "y": 200, "angle": 0}));
    run(&mut app, "guide.setProperties", json!({"glyph": "A", "guide": {"scope": "local", "index": 0}, "measurement": true, "name": "mid"}));
    let d = drawn(&app, super::guides::guide_shapes);
    let t = OverlayTokens::standard();
    let colored = |c: egui::Color32| d.shapes.iter().filter(|s| matches!(s, egui::Shape::LineSegment { stroke, .. } if stroke.color == c)).count();
    assert_eq!(colored(t.guide_local), 1, "one guide line");
    assert_eq!(app.overlays.data.guide_rulers.len(), 1);
    let labels = texts(&d);
    assert!(labels.contains(&"mid".to_string()), "{labels:?}");
    assert!(labels.contains(&"200".to_string()), "the square is 200 wide at the guide: {labels:?}");
    run(&mut app, "settings.set", json!({"id": "appearance.guideOpacity", "value": 50}));
    let d = drawn(&app, super::guides::guide_shapes);
    let faded =
        d.shapes.iter().filter(|s| matches!(s, egui::Shape::LineSegment { stroke, .. } if stroke.color == t.guide_local.gamma_multiply(0.5))).count();
    assert_eq!(faded, 1, "the guide opacity fades the line");
    shell(&mut app, "view.showGuides", json!({"on": false}));
    assert!(drawn(&app, super::guides::guide_shapes).shapes.is_empty(), "Show Guides off hides them");
}

/// The guides of the master are the letter's and stay with it, while the glyph's own go where it stands.
#[test]
fn the_global_guides_stay_with_the_letter_a_glyph_is_open_inside() {
    let mut app = edit_app();
    run(&mut app, "guide.addGlobal", json!({"y": 300}));
    run(&mut app, "guide.add", json!({"glyph": "A", "x": 0, "y": 200, "angle": 0}));
    let t = OverlayTokens::standard();
    let height = |app: &GlyphCraftApp, color: egui::Color32| {
        let shapes = drawn(app, super::guides::guide_shapes).shapes;
        let at = |shape: &egui::Shape| match shape {
            egui::Shape::LineSegment { points, stroke } if stroke.color == color => Some(points[0].y),
            _ => None,
        };
        shapes.iter().find_map(at).unwrap()
    };
    let (global, local) = (height(&app, t.guide_global), height(&app, t.guide_local));
    let by = Affine::translate((0.0, 100.0));
    app.view.placed = Some(Placed { root: "Aacute".into(), path: Vec::new(), glyph: "A".into(), by, hangs: Vec::new() });
    assert_eq!((height(&app, t.guide_global), height(&app, t.guide_local)), (global, local - 100.0));
}

/// A guide that counts from the middle or from the right edge does so in the letter, whose width is another one.
#[test]
fn a_global_guide_counts_in_the_width_of_the_letter() {
    let mut app = edit_app();
    let master = app.session.font().unwrap().masters[0].id.clone();
    run(&mut app, "glyph.newGlyph", json!({"name": "Aacute", "width": 900}));
    app.sent.push(Msg::View(ViewMsg::SelectGlyph("A".into())));
    run(&mut app, "guide.addGlobal", json!({"x": 0, "y": 0, "angle": 90}));
    app.session
        .edit("a guide from the right", |font| {
            font.glyph_mut("A")?.layers.iter_mut().for_each(|layer| layer.width = 500.0);
            for own in Arc::make_mut(&mut font.masters).iter_mut().filter(|own| own.id == master) {
                let guide = own.guides.first_mut().unwrap();
                set_reference(guide, Reference::Right, Holder::Master, 500.0);
            }
            Ok(())
        })
        .unwrap();
    app.drain();
    let t = OverlayTokens::standard();
    let across = |app: &GlyphCraftApp| {
        let shapes = drawn(app, super::guides::guide_shapes).shapes;
        let at = |shape: &egui::Shape| match shape {
            egui::Shape::LineSegment { points, stroke } if stroke.color == t.guide_global => Some(points[0].x),
            _ => None,
        };
        shapes.iter().find_map(at).unwrap()
    };
    let own = across(&app);
    app.view.placed = Some(Placed { root: "Aacute".into(), path: Vec::new(), glyph: "A".into(), by: Affine::IDENTITY, hangs: Vec::new() });
    super::refresh(&mut app);
    assert_eq!(across(&app), own + 400.0);
}

/// The guides of the master show on a layer that is no master layer, as they can be hit there.
#[test]
fn the_guides_of_the_master_show_on_its_other_layers() {
    let mut app = edit_app();
    app.session
        .edit("guide", |font| {
            for master in Arc::make_mut(&mut font.masters) {
                master.guides.push(glyphcraft_engine::model::Guide { y: 300.0, ..Default::default() });
            }
            Ok(())
        })
        .unwrap();
    let made = run(&mut app, "layers.addBackupLayer", json!({"glyphs": ["A"]}));
    let backup = made["layer"].as_str().unwrap().to_string();
    shell(&mut app, "layers.select", json!({"layer": backup}));
    assert_eq!(crate::canvas::tools::target(&app.session, &app.view).unwrap().layer, backup);
    assert_eq!(app.overlays.data.global_guides.len(), 1);
    let color = OverlayTokens::standard().guide_global;
    let lines = |app: &GlyphCraftApp| {
        let shapes = drawn(app, super::guides::guide_shapes).shapes;
        shapes.iter().filter(|s| matches!(s, egui::Shape::LineSegment { stroke, .. } if stroke.color == color)).count()
    };
    assert_eq!(lines(&app), 1);
}

/// The display aids follow their switches: indexes label every node, curve length is off for straight segments,
/// the beam measures the sidebearings and Lock Outline shows its badge.
#[test]
fn display_aids_follow_their_switches() {
    let mut app = edit_app();
    assert!(texts(&drawn(&app, super::aids::aid_shapes)).is_empty());
    shell(&mut app, "view.showIndexes", json!({"points": true}));
    let labels = texts(&drawn(&app, super::aids::aid_shapes));
    assert_eq!(labels, vec!["0", "1", "2", "3"]);
    shell(&mut app, "view.showIndexes", json!({}));
    assert!(texts(&drawn(&app, super::aids::aid_shapes)).is_empty(), "with none given, all turn off");
    shell(&mut app, "view.showMetricsBeam", json!({"y": 150}));
    let labels = texts(&drawn(&app, super::aids::aid_shapes));
    let width = app.models.canvas.glyph.as_ref().unwrap().width;
    assert_eq!(labels, vec!["100".to_string(), super::num(width - 300.0)], "the sidebearings on the beam");
    shell(&mut app, "view.lockOutline", json!({}));
    assert!(texts(&drawn(&app, super::aids::aid_shapes)).contains(&"Outline locked".to_string()));
}

/// Lock Outline drops the tools' outline edits and says why; guide edits and commands run by name still work.
#[test]
fn lock_outline_refuses_pointer_and_key_edits() {
    let mut app = edit_app();
    shell(&mut app, "view.lockOutline", json!({"on": true}));
    shell(&mut app, "selection.set", json!({"points": [[0, 2]]}));
    app.sent.push(Msg::Tool(ToolInput::Key(KeyEvent::press(Key::Right, Modifiers::NONE))));
    app.drain();
    assert_eq!(app.status, super::LOCKED);
    assert!(super::edits_outline("selection.move", &json!({"points": [[0, 1]]}), 0));
    assert!(!super::edits_outline("selection.move", &json!({"anchors": ["top"]}), 0));
    let batch = json!({"steps": [{"command": "guide.add", "params": {}}]});
    assert!(!super::edits_outline("command.batch", &batch, 0));
    app.status.clear();
    run(&mut app, "path.addRectangle", json!({"glyph": "A", "x": 400, "y": 100, "width": 50, "height": 50}));
}

/// An arrow move of a component that cannot move reaches the status line with the engine's reason.
#[test]
fn a_refused_component_move_says_why_in_the_status_line() {
    let mut app = edit_app();
    run(&mut app, "glyph.newGlyph", json!({"name": "Acomp"}));
    app.sent.push(Msg::View(ViewMsg::SelectGlyph("Acomp".into())));
    app.drain();
    run(&mut app, "glyph.addComponent", json!({"glyph": "Acomp", "component": "A"}));
    // Locks it unless it is aligned, which holds it as well.
    app.sent.push(Msg::run("component.lock", json!({"glyph": "Acomp"})));
    app.drain();
    app.status.clear();
    shell(&mut app, "selection.set", json!({"shapes": [0]}));
    app.sent.push(Msg::Tool(ToolInput::Key(KeyEvent::press(Key::Right, Modifiers::NONE))));
    app.drain();
    assert!(app.status.starts_with("selection.move"), "{}", app.status);
}

/// The Text Annotation tool adds a note and opens its field; typed text is kept in one undo step, a note left without text
/// goes, and a double-click edits an existing note's text.
#[test]
fn text_notes_are_typed_on_the_canvas() {
    let mut app = edit_app();
    shell(&mut app, "annotation.setTool", json!({"tool": "text"}));
    let undo = |app: &GlyphCraftApp| app.session.inspect()["documents"][0]["undo"].as_array().map_or(0, Vec::len);
    let before = undo(&app);
    pointer(&mut app, PointerKind::Down, 500.0, 500.0);
    pointer(&mut app, PointerKind::Up, 500.0, 500.0);
    assert_eq!(annotations(&app).len(), 1);
    let note = app.overlays.note.as_mut().expect("the field opens on the new note");
    assert!(note.new);
    note.text = "Kern this\nand that".into();
    note.done = true;
    app.drain();
    let list = annotations(&app);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].text.as_deref(), Some("Kern this\nand that"));
    assert_eq!(undo(&app), before + 1, "adding and typing are one undo step");
    assert!(app.overlays.note.is_none());

    pointer(&mut app, PointerKind::Down, 900.0, 300.0);
    pointer(&mut app, PointerKind::Up, 900.0, 300.0);
    assert_eq!(annotations(&app).len(), 2);
    let note = app.overlays.note.as_mut().unwrap();
    note.text = " ".into();
    note.done = true;
    app.drain();
    assert_eq!(annotations(&app).len(), 1, "a new note left empty is removed");

    pointer(&mut app, PointerKind::DoubleClick, 505.0, 495.0);
    let note = app.overlays.note.as_mut().expect("a double-click opens the note's field");
    assert!(!note.new);
    assert_eq!(note.index, 0);
    note.text = "Kern".into();
    note.done = true;
    app.drain();
    assert_eq!(annotations(&app)[0].text.as_deref(), Some("Kern"));
}

/// A click makes a note with room for words at every zoom and size of the em, and it is drawn so at the other zooms too.
#[test]
fn a_note_made_by_a_click_is_wide_enough_for_words() {
    for em in [1000_u16, 2048] {
        for letter in [20.0, 152.0, 4000.0] {
            let mut app = edit_app();
            app.session
                .edit("setup", |font| {
                    font.units_per_em = em;
                    Ok(())
                })
                .unwrap();
            shell(&mut app, "annotation.setTool", json!({"tool": "text"}));
            let zoom = |app: &mut GlyphCraftApp, letter: f64| {
                let rect = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 800.0));
                app.view.canvas = CanvasView::new(rect, KPoint::new(400.0, 400.0), letter / f64::from(em));
                app.drain();
            };
            zoom(&mut app, letter);
            let undo = |app: &GlyphCraftApp| app.session.active().map_or(0, |d| d.history.undo.len());
            let before = undo(&app);
            pointer(&mut app, PointerKind::Down, 420.0, 420.0);
            pointer(&mut app, PointerKind::Up, 420.0, 420.0);
            let note = app.overlays.note.as_mut().expect("the field opens on the new note");
            note.text = "hello there".into();
            note.done = true;
            app.drain();
            let list = annotations(&app);
            let [note] = list.as_slice() else { panic!("{list:?}") };
            assert_eq!((note.x, note.y, note.text.as_deref()), (420.0, 420.0, Some("hello there")));
            assert!(note.width >= Annotation::default_text_width(em) && note.width <= f64::from(em), "{em}, {letter}: {}", note.width);
            assert_eq!(undo(&app), before + 1, "one undo step");
            for other in [20.0, 152.0, 4000.0] {
                zoom(&mut app, other);
                let drawn = super::annotations::note_rect(note, &crate::canvas::tools::apply::camera(&app)).width();
                assert!(drawn >= 95.9, "{em}, made at {letter}, seen at {other}: {drawn}");
            }
        }
    }
}

/// A text note is typed and reopened on a backup layer too, and the guide and stem overlays read that layer.
#[test]
fn notes_and_overlays_work_on_a_backup_layer() {
    let mut app = edit_app();
    app.session
        .edit("setup", |font| {
            let first = font.masters[0].id.clone();
            let mut backup = font.glyph("A").unwrap().layer(&first).unwrap().clone();
            backup.id = "bk".into();
            font.glyph_mut("A")?.layers.push(backup);
            Ok(())
        })
        .unwrap();
    shell(&mut app, "layers.select", json!({"layer": "bk"}));
    shell(&mut app, "annotation.setTool", json!({"tool": "text"}));
    let texts = |app: &GlyphCraftApp| -> Vec<Option<String>> {
        let glyph = app.session.font().unwrap().glyph("A").unwrap();
        glyph.layers.iter().find(|l| l.id == "bk").unwrap().info.annotations.iter().map(|a| a.text.clone()).collect()
    };
    pointer(&mut app, PointerKind::Down, 500.0, 500.0);
    pointer(&mut app, PointerKind::Up, 500.0, 500.0);
    let note = app.overlays.note.as_mut().expect("the field opens on the backup layer's note");
    note.text = "old".into();
    note.done = true;
    app.drain();
    pointer(&mut app, PointerKind::DoubleClick, 505.0, 495.0);
    let note = app.overlays.note.as_mut().expect("a double-click reopens it");
    note.text = "older".into();
    note.done = true;
    app.drain();
    assert_eq!(texts(&app), [Some("older".to_string())]);
    assert!(annotations(&app).is_empty(), "the master layer takes none");

    let target = crate::canvas::tools::target(&app.session, &app.view).unwrap();
    let font = app.session.font().unwrap();
    assert!(super::autometer::measure(font, &target, [true; 3]).is_some(), "stems of the backup layer");
}

/// Stems, the quick measurement and audit switches reach the layers.
#[test]
fn autometer_and_audit_switches_reach_the_layers() {
    let mut app = edit_app();
    shell(&mut app, "view.showQuickMeasurement", json!({"on": true}));
    pointer(&mut app, PointerKind::Move, 200.0, 150.0);
    let quick = app.overlays.data.quick.expect("a quick measurement under the pointer");
    assert!((quick.2 - 200.0).abs() < 1e-6, "{quick:?}");
    assert!(texts(&drawn(&app, super::autometer::meter_shapes)).contains(&"200".to_string()));
    shell(&mut app, "audit.toggleLiveAudit", json!({"on": true}));
    assert!(app.overlays.audit_runs >= 1);
}

/// The click that ends a note keeps its text and begins no other one, also while the button moves; the next one does. A
/// note whose text was taken out goes.
#[test]
fn a_click_that_ends_a_note_begins_none() {
    let mut app = edit_app();
    shell(&mut app, "annotation.setTool", json!({"tool": "text"}));
    let click = |app: &mut GlyphCraftApp, x: f64| {
        pointer(app, PointerKind::Down, x, 500.0);
        pointer(app, PointerKind::Up, x, 500.0);
    };
    click(&mut app, 500.0);
    let note = app.overlays.note.as_mut().unwrap();
    note.text = "Kern".into();
    // The press beside the field closes it in the pass that brings the press.
    note.done = true;
    pointer(&mut app, PointerKind::Down, 900.0, 500.0);
    pointer(&mut app, PointerKind::Drag, 960.0, 540.0);
    pointer(&mut app, PointerKind::Up, 960.0, 540.0);
    assert_eq!(annotations(&app).iter().map(|a| a.text.as_deref()).collect::<Vec<_>>(), [Some("Kern")]);
    click(&mut app, 900.0);
    assert!(app.overlays.note.as_ref().is_some_and(|note| note.new), "the next click begins one");
    app.overlays.note.as_mut().unwrap().done = true;
    app.drain();

    let revision = |app: &GlyphCraftApp| app.session.active().map(|d| d.revision);
    let before = revision(&app);
    for (text, left) in [("Kern", 1), ("", 0)] {
        pointer(&mut app, PointerKind::DoubleClick, 505.0, 495.0);
        let note = app.overlays.note.as_mut().expect("a double-click opens the note's field");
        note.text = text.into();
        note.done = true;
        app.drain();
        assert_eq!((annotations(&app).len(), revision(&app) == before), (left, left == 1), "{text:?}");
    }
}

/// Finishing a note: a new note undoes its bare add only while the document is still at the add's revision; after
/// another edit it is deleted or updated by its index instead.
#[test]
fn finishing_a_note_plans_its_commands() {
    use crate::canvas::annotation_editor::{NoteEdit, plan};
    use glyphcraft_engine::model::LayerSide;
    let note = NoteEdit {
        doc: None,
        count: 3,
        glyph: "A".into(),
        layer: "m01".into(),
        side: LayerSide::Background,
        index: 2,
        text: "Note".into(),
        original: String::new(),
        new: true,
        added_at: Some((1, 7)),
        position: [10.0, 20.0],
        width: 200.0,
        open: false,
        done: true,
    };
    let at_add = Some((1, 7));
    let address = json!({"glyph": "A", "layer": "m01", "side": "background"});
    let with = |extra: Value| {
        let mut p = address.clone();
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        p
    };
    assert_eq!(
        plan(&note, at_add),
        vec![
            Msg::run("edit.undo", json!({})),
            Msg::run("annotation.add", with(json!({"type": "text", "position": [10.0, 20.0], "width": 200.0, "text": "Note"}))),
        ]
    );
    let moved = Some((1, 8));
    assert_eq!(plan(&note, moved), vec![Msg::run("annotation.update", with(json!({"annotation": 2, "text": "Note"})))]);
    let empty = NoteEdit { text: " \n".into(), ..note.clone() };
    assert_eq!(plan(&empty, at_add), vec![Msg::run("edit.undo", json!({}))]);
    assert_eq!(plan(&empty, moved), vec![Msg::run("annotation.delete", with(json!({"annotations": [2]})))]);
    let existing = NoteEdit { new: false, added_at: None, original: "Old".into(), ..note };
    assert_eq!(plan(&existing, at_add), vec![Msg::run("annotation.update", with(json!({"annotation": 2, "text": "Note"})))]);
}

/// Escape in the field of a note ends the typing and keeps the text.
#[test]
fn escape_keeps_a_note_as_typed() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use craft::ui::runtime::access::Role;
    use craft::ui::testing::Fixture;

    use crate::canvas::annotation_editor::{EditorProps, NoteEdit, show};
    use glyphcraft_engine::model::LayerSide;

    let note = Rc::new(RefCell::new(NoteEdit {
        doc: None,
        count: 1,
        glyph: "A".into(),
        layer: "m01".into(),
        side: LayerSide::Foreground,
        index: 0,
        text: String::new(),
        original: String::new(),
        new: true,
        added_at: None,
        position: [10.0, 20.0],
        width: 200.0,
        open: true,
        done: false,
    }));
    let shown = Rc::clone(&note);
    let mut fixture =
        Fixture::new(move |ui| show(ui, EditorProps { note: &mut shown.borrow_mut(), at: Pos2::new(100.0, 100.0), width: 300.0, room: 500.0 }));
    fixture.settle();
    let field = fixture.by_role(Role::MULTILINE_TEXT_INPUT).remove(0);
    assert!((270.0..=302.0).contains(&field.rect.width()), "the field is as wide as the note: {:?}", field.rect);
    fixture.click(&field).type_text("Kern this").settle();
    fixture.key(egui::Key::Escape, egui::Modifiers::NONE).settle();
    let note = note.borrow();
    assert_eq!((note.text.as_str(), note.done), ("Kern this", true));
}

/// A level line is at 0 degrees whichever end it was drawn from.
#[test]
fn the_angle_of_a_line_does_not_say_where_it_began() {
    assert_eq!([0.0, 180.0, -180.0, 179.99, 90.0, -90.0, 210.0].map(super::guides::slope), [0.0, 0.0, 0.0, 0.0, 90.0, 90.0, 30.0]);
}

/// A tight corner gives a tooth no longer than the comb allows, in its own direction; a short one is as it is.
#[test]
fn a_tooth_of_the_comb_has_a_longest_length() {
    use super::aids::tooth_end;
    let on = Point::new(10.0, 10.0);
    assert_eq!(tooth_end(on, Point::new(10.0, 4010.0), 120.0), Point::new(10.0, 130.0));
    assert_eq!(tooth_end(on, Point::new(10.0, 60.0), 120.0), Point::new(10.0, 60.0));
}
