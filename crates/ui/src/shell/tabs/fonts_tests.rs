//! What is picked or open in the window once another font comes to the front, by the person or a script, and once its font is
//! closed.

use std::sync::Arc;

use craft::host::Host;
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Font, LayerSide};
use serde_json::{Value, json};

use crate::app::font_view::{CellDraft, Column};
use crate::app::{APP, GlyphCraftApp, Msg, ViewMsg, ViewState};
use crate::canvas::annotation_editor::NoteEdit;

/// The window over three fonts with the same glyphs, layer ids and title, the first in front with `A` in an Edit View tab.
fn app() -> GlyphCraftApp {
    let mut session = Session::with_document();
    for _ in 0..2 {
        session.execute("file.new", &json!({})).unwrap();
    }
    session.execute("document.activate", &json!({"index": 0})).unwrap();
    let mut app = GlyphCraftApp::with_edit_tab(session, Arc::new(Host::builder(APP).build()));
    app.sent.push(Msg::View(ViewMsg::SelectGlyph("A".into())));
    app.drain();
    app
}

fn person(app: &mut GlyphCraftApp, msg: Msg) {
    app.sent.push(msg);
    app.drain();
    // What the switch left to do runs in the pass after it.
    app.drain();
}

fn script(app: &mut GlyphCraftApp, msg: Msg) {
    app.run_request(msg).unwrap();
}

/// Who brings a font to the front, or closes one.
#[allow(clippy::type_complexity)]
const WAYS: [(&str, fn(&mut GlyphCraftApp, Msg)); 2] = [("the person", person), ("a script", script)];

fn activate(index: usize) -> Msg {
    Msg::run("document.activate", json!({"index": index}))
}

fn close() -> Msg {
    Msg::run("file.close", json!({"discard": true}))
}

/// What is picked: how a row picks it, and whether it is picked.
struct Pick {
    name: &'static str,
    set: fn(&mut ViewState),
    is: fn(&ViewState) -> bool,
}

/// One row for each field of `Picks`.
const PICKS: &[Pick] = &[
    Pick {
        name: "unchecked masters",
        set: |v| v.unchecked_masters = ("A".into(), ["m01".to_string()].into()),
        is: |v| !v.unchecked_masters.1.is_empty(),
    },
    Pick {
        name: "instructions",
        set: |v| _ = v.hinting.instructor.selected.instructions.insert(0),
        is: |v| !v.hinting.instructor.selected.instructions.is_empty(),
    },
    Pick { name: "the range of Fit Curve", set: |v| v.palette.fit_curve_range = Some([0.5, 0.6]), is: |v| v.palette.fit_curve_range.is_some() },
    Pick { name: "pairs", set: |v| v.kerning.selected = Arc::new(vec!["A\tV".into()]), is: |v| !v.kerning.selected.is_empty() },
    Pick { name: "all pairs", set: |v| v.kerning.all = Some(Default::default()), is: |v| v.kerning.all.is_some() },
    Pick { name: "the pair", set: |v| v.kerning.current = Some("A\tV".into()), is: |v| v.kerning.current.is_some() },
    Pick {
        name: "the previewed pair",
        set: |v| v.kerning_tools.preview.selected = Some(("A".into(), "V".into())),
        is: |v| v.kerning_tools.preview.selected.is_some(),
    },
    Pick { name: "the kerning group", set: |v| v.kerning_tools.groups.group = Some("A".into()), is: |v| v.kerning_tools.groups.group.is_some() },
    Pick { name: "the glyph of Shape Order", set: |v| v.shape_order.glyph = Some("A".into()), is: |v| v.shape_order.glyph.is_some() },
    Pick { name: "the bitmap glyph", set: |v| v.bitmap_editor.glyph = Some("A".into()), is: |v| v.bitmap_editor.glyph.is_some() },
    Pick { name: "the strike", set: |v| v.bitmap_editor.strike = Some((12, 1)), is: |v| v.bitmap_editor.strike.is_some() },
    Pick { name: "the glyph of the Space Center", set: |v| v.space_center.selected = Some(1), is: |v| v.space_center.selected.is_some() },
];

#[test]
fn a_pick_stays_with_its_font() {
    for (way, run) in WAYS {
        for Pick { name, set, is } in PICKS {
            let mut app = app();
            set(&mut app.view);
            assert!(is(&app.view), "{name}: the row picks nothing");
            run(&mut app, activate(1));
            assert!(!is(&app.view), "{name}, {way}: picked in the font that came");
            run(&mut app, activate(2));
            assert!(!is(&app.view), "{name}, {way}: picked in the third font");
            run(&mut app, activate(0));
            assert!(is(&app.view), "{name}, {way}: lost with its own font back");

            run(&mut app, close());
            assert!(!is(&app.view), "{name}, {way}: picked in the font that came after its own was closed");
        }
    }
}

fn anchors(font: &Font) -> Vec<String> {
    let layer = font.glyph("A").and_then(|glyph| glyph.layers.first()).unwrap();
    layer.parts(LayerSide::Foreground).anchors.iter().map(|anchor| anchor.name.clone()).collect()
}

fn notes(font: &Font) -> Vec<String> {
    let layer = font.glyph("A").and_then(|glyph| glyph.layers.first()).unwrap();
    layer.parts(LayerSide::Foreground).annotations.iter().filter_map(|note| note.text.clone()).collect()
}

/// Opens both fields over the canvas and types in them.
fn typed() -> GlyphCraftApp {
    let mut app = app();
    let layer = app.session.font().unwrap().glyph("A").unwrap().layers[0].id.clone();
    let on = |mut params: Value| {
        params["glyph"] = json!("A");
        params["layer"] = json!(layer);
        params
    };
    script(&mut app, Msg::run("anchor.add", on(json!({"name": "top", "x": 300, "y": 700}))));
    script(&mut app, Msg::run("annotation.add", on(json!({"type": "text", "position": [0, 0], "width": 200, "text": "old"}))));
    app.sent.push(Msg::Shell(CommandRef::with_params("anchor.editName", json!({"anchor": "top"}))));
    app.drain();
    app.overlays.anchor.as_mut().unwrap_or_else(|| panic!("the field is open: {}", app.status)).text = "over".into();
    app.overlays.note = Some(NoteEdit {
        doc: app.session.active().map(|doc| doc.id),
        count: 1,
        glyph: "A".into(),
        layer,
        side: LayerSide::Foreground,
        index: 0,
        text: "new".into(),
        original: "old".into(),
        new: false,
        added_at: None,
        position: [0.0, 0.0],
        width: 200.0,
        open: true,
        done: false,
    });
    app
}

#[test]
fn what_is_typed_over_the_canvas_is_entered_into_its_font() {
    for (way, run) in WAYS {
        let mut app = typed();
        let others: Vec<Arc<Font>> = app.session.documents().iter().skip(1).map(|doc| Arc::clone(&doc.font)).collect();
        let second = app.session.documents()[1].id;
        run(&mut app, activate(1));
        assert!(app.overlays.anchor.is_none() && app.overlays.note.is_none(), "{way}: a field is open over the font that came");
        let docs = app.session.documents();
        assert_eq!((anchors(&docs[0].font), notes(&docs[0].font)), (vec!["over".to_string()], vec!["new".to_string()]), "{way}: {}", app.status);
        assert!(docs.iter().skip(1).zip(&others).all(|(doc, font)| Arc::ptr_eq(&doc.font, font)), "{way}: another font changed");
        assert_eq!(app.session.active().map(|doc| doc.id), Some(second), "{way}");

        // With its font closed there is nothing to enter it into.
        let mut app = typed();
        run(&mut app, close());
        assert!(app.overlays.anchor.is_none() && app.overlays.note.is_none(), "{way}");
        assert!(app.session.documents().iter().zip(&others).all(|(doc, _)| anchors(&doc.font).is_empty() && notes(&doc.font).is_empty()), "{way}");
        assert!(app.sent.is_empty() && app.posted.is_empty(), "{way}");
    }
}

/// An undo in the font that came is of that one, and leaves the field's font alone.
#[test]
fn undo_after_the_switch_is_of_the_font_in_front() {
    let mut app = typed();
    person(&mut app, activate(1));
    script(&mut app, Msg::run("spacing.setWidth", json!({"glyphs": ["A"], "value": 640})));
    let before = Arc::clone(&app.session.documents()[0].font);
    script(&mut app, Msg::run("edit.undo", json!({})));
    assert!(Arc::ptr_eq(&before, &app.session.documents()[0].font));
    script(&mut app, activate(0));
    script(&mut app, Msg::run("edit.undo", json!({})));
    let font = Arc::clone(&app.session.documents()[0].font);
    assert!(anchors(&font) == ["top"] || notes(&font) == ["old"], "one of the two steps is undone");
}

#[test]
fn a_menu_or_a_draft_over_a_font_closes_with_it() {
    for (way, run) in WAYS {
        let mut app = app();
        app.sent.push(Msg::Shell(CommandRef::with_params("fontView.openGlyphMenu", json!({"glyphs": ["A"], "x": 10, "y": 20}))));
        app.drain();
        assert!(app.context_menus.glyph.is_some(), "{}", app.status);
        let draft = CellDraft { glyph: "A".into(), column: Column::ProductionName, text: "x".into(), error: Some("why".into()) };
        app.view.font_view.draft = Some(draft);
        app.view.layers.menu_row = Some("l1".into());
        run(&mut app, activate(1));
        assert!(app.context_menus.glyph.is_none() && app.view.font_view.draft.is_none() && app.view.layers.menu_row.is_none(), "{way}");
    }
}

/// The nodes selected in a tab are selected again when its font comes back to the front. Its image is not.
#[test]
fn the_nodes_of_a_tab_wait_for_their_font() {
    let mut app = app();
    let first = app.session.active().unwrap().id;
    app.run_now(Msg::run("path.addRectangle", json!({"glyph": "A", "x": 0, "y": 0, "width": 100, "height": 100})), false).unwrap();
    app.edit_selected(|selected| {
        selected.selection = glyphcraft_tools::Selection::from_items([glyphcraft_tools::Item::Point(0, 2)]);
        selected.image = true;
    });
    person(&mut app, activate(1));
    let nodes = |app: &GlyphCraftApp| {
        let selected = &app.view.state.doc(first).unwrap().tabs().live().selected;
        (selected.selection.points.iter().copied().collect::<Vec<_>>(), selected.image)
    };
    assert!(app.view.selected().selection.is_empty(), "a font has its own");
    assert_eq!(nodes(&app), (vec![(0, 2)], false));
    person(&mut app, activate(0));
    assert_eq!(nodes(&app), (vec![(0, 2)], false));
    assert_eq!(app.view.selected().selection.points.len(), 1);
}
