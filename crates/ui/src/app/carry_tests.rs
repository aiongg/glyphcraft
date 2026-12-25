//! What is picked goes along with a change of the font, whoever made it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::sync::Arc;

use craft::host::Host;
use glyphcraft_engine::Session;
use glyphcraft_engine::fontinfo::Scope;
use glyphcraft_engine::fontinfo::rows::RowKind;
use glyphcraft_engine::hinting::tt_instructions;
use glyphcraft_engine::model::{Font, Instance};
use glyphcraft_window::tabs::TabAct;
use serde_json::{Value, json};

use crate::app::models::font_exports::shown_exports;
use crate::app::models::font_info::{RowModel, rows};
use crate::app::{APP, GlyphCraftApp, Msg};
use crate::panels::font_info::param_value;
use crate::shell::font_info::{RowKey, RowsView, Target};
use crate::shell::font_info_rows;
use crate::shell::kerning_window::row_id;
use crate::shell::picked::Picked;

fn run(app: &mut GlyphCraftApp, id: &str, params: Value) {
    app.run_now(Msg::run(id, params), false).unwrap();
}

/// A glyph keeps its place in Font View's selection and in the tabs under each name it gets, also by Undo and Redo, and by a change
/// the window did not run.
#[test]
fn a_renamed_glyph_stays_picked_whichever_way_its_name_changes() {
    let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
    run(&mut app, "glyph.newGlyph", json!({"name": "x.one"}));
    crate::shell::tabs::open_glyphs(&mut app, &["x.one".into()]).unwrap();
    app.tab(TabAct::Cells { selected: vec!["x.one".into()], anchor: None });
    let names = |app: &GlyphCraftApp| {
        let text = app.view.tab().text.current_glyph().map(str::to_string);
        (app.view.tabs().selected().to_vec(), text)
    };
    let picked = |name: &str| (vec![name.to_string()], Some(name.to_string()));
    run(&mut app, "glyph.rename", json!({"glyph": "x.one", "newName": "x.two"}));
    assert_eq!(names(&app), picked("x.two"));
    run(&mut app, "edit.undo", json!({}));
    assert_eq!(names(&app), picked("x.one"), "after undo");
    run(&mut app, "edit.redo", json!({}));
    assert_eq!(names(&app), picked("x.two"), "after redo");
    app.session.execute("glyph.rename", &json!({"glyph": "x.two", "newName": "x.three"})).unwrap();
    app.drain();
    assert_eq!(names(&app), picked("x.three"), "by another host of the session");
}

type Command = (&'static str, Value);

/// One kind of thing that can be picked, the second of three in [`font`], and what can happen to it.
struct Thing {
    what: &'static str,
    pick: fn(&mut GlyphCraftApp, u64),
    /// What the pick is now, told by its own value and not by its number.
    seen: fn(&GlyphCraftApp) -> Option<String>,
    one_before_goes: Command,
    /// For a thing whose order a person sets.
    order: Option<Command>,
    /// It gets another value, and what it is then.
    changes: Option<(Command, &'static str)>,
    goes: Command,
    /// The name of a glyph stays picked when the glyph goes, for Undo. A row that goes is let go of.
    waits: bool,
    /// Two more changes that leave it there.
    two: [Command; 2],
}

fn font() -> Font {
    let mut s = Session::with_document();
    s.edit("three styles", |font| {
        let styles = ["Thin", "Book", "Black"].map(|name| Instance { name: name.into(), ..Instance::default() });
        *Arc::make_mut(&mut font.instances) = styles.into();
        Ok(())
    })
    .unwrap();
    for name in ["x.one", "x.two", "x.three"] {
        s.execute("glyph.newGlyph", &json!({"name": name})).unwrap();
    }
    for value in ["RemoveOverlap", "AddExtremes", "Transformations;OffsetX:10"] {
        s.execute("font.customParameters.add", &json!({"scope": "instance", "targets": [1], "name": "Filter", "value": value})).unwrap();
    }
    s.execute("path.addRectangle", &json!({"glyph": "A", "x": 0, "y": 0, "width": 400, "height": 500})).unwrap();
    for node in 0..3 {
        s.execute("hint.tt.addDelta", &json!({"glyph": "A", "nodes": [[0, node]], "direction": "vertical"})).unwrap();
    }
    s.font().unwrap().clone()
}

/// The rows Filter of each style of the font `doc`, with the place of the style.
fn filters(font: &Font, doc: u64) -> Vec<(usize, RowModel)> {
    let of = |at: usize| rows(font, &Target { scope: Scope::Instance, indices: vec![at] }, RowKind::Param);
    let all = (0..font.instances.len()).flat_map(|at| of(at).into_iter().map(move |row| (at, row)));
    let mut all: Vec<_> = all.filter(|(_, row)| row.key == "Filter").collect();
    all.iter_mut().for_each(|(_, row)| row.of.doc = doc);
    all
}

fn things() -> [Thing; 6] {
    let rename = || ("glyph.rename", json!({"glyph": "x.two", "newName": "x.new"}));
    let remove = |name: &str| ("glyph.removeGlyph", json!({"glyphs": [name]}));
    let filter_goes =
        |index: usize| ("font.customParameters.remove", json!({"scope": "instance", "targets": ["Book"], "name": "Filter", "index": index}));
    let filter_is = |index: usize, value: &str| {
        let params = json!({"scope": "instance", "targets": ["Book"], "name": "Filter", "index": index, "value": value});
        ("font.customParameters.set", params)
    };
    let filter_order = || ("font.customParameters.move", json!({"scope": "instance", "target": "Book", "row": 1, "toIndex": 0}));
    let style_goes = || ("font.instance.remove", json!({"instances": ["Thin"]}));
    let style_order = || ("font.instance.reorder", json!({"instances": ["Black"], "toIndex": 0}));
    let instruction_goes = |index: usize| ("hint.tt.deleteInstructions", json!({"glyph": "A", "instructions": [index]}));
    let pick_row: fn(&mut GlyphCraftApp, u64) = |app, doc| {
        let book = app.session.font().unwrap().instances[1].style_id;
        app.view.font_info.exports.selected = Picked::new(doc, vec![book]);
        let row = RowKey { param: true, key: "Filter".into(), index: 1 };
        app.view.font_info.rows = RowsView { doc: Some(doc), scope: Some(Scope::Instance), rows: vec![row] };
    };
    let seen_row: fn(&GlyphCraftApp) -> Option<String> = |app| {
        let doc = app.session.doc().unwrap();
        let shown = shown_exports(&app.view.font_info.exports.selected, doc.id, &doc.font);
        let row = app.view.font_info.rows.rows.first()?;
        let params = &doc.font.instances[shown[0]].params;
        let param = params.0.iter().filter(|param| param.name == row.key).nth(row.index)?;
        param.value.as_str().map(str::to_string)
    };
    [
        Thing {
            what: "a glyph in Font View",
            pick: |app, _| {
                app.tab(TabAct::Cells { selected: vec!["x.two".into()], anchor: None });
            },
            seen: |app| app.view.tabs().selected().first().cloned(),
            one_before_goes: remove("x.one"),
            order: None,
            changes: Some((rename(), "x.new")),
            goes: remove("x.two"),
            waits: false,
            two: [remove("x.one"), rename()],
        },
        Thing {
            what: "a pair of the Kerning window",
            pick: |app, _| app.view.kerning.current = Some(row_id("x.two", "x.three")),
            seen: |app| app.view.kerning.current.as_deref().map(|pair| pair.replace('\t', " ")),
            one_before_goes: remove("x.one"),
            order: None,
            changes: Some((rename(), "x.new x.three")),
            goes: remove("x.two"),
            waits: true,
            two: [remove("x.one"), rename()],
        },
        Thing {
            what: "a row of Font Info",
            pick: pick_row,
            seen: seen_row,
            one_before_goes: filter_goes(0),
            order: Some(filter_order()),
            changes: Some((filter_is(1, "Transformations;OffsetX:20"), "Transformations;OffsetX:20")),
            goes: filter_goes(1),
            waits: false,
            two: [filter_goes(0), filter_order()],
        },
        Thing {
            what: "a row of Font Info whose style moves",
            pick: pick_row,
            seen: seen_row,
            one_before_goes: style_goes(),
            order: Some(style_order()),
            changes: None,
            goes: filter_goes(1),
            waits: false,
            two: [style_goes(), style_order()],
        },
        Thing {
            what: "a text that a row of Font Info did not take",
            pick: |app, doc| {
                let ctx = app.window.insert(egui::Context::default()).clone();
                let row = filters(app.session.font().unwrap(), doc).into_iter().find(|(at, row)| *at == 1 && row.occurrence == 1);
                param_value::refuse(&ctx, &row.unwrap().1, "typed");
            },
            seen: |app| {
                let (ctx, doc) = (app.window.as_ref()?, app.session.doc().unwrap());
                let all = filters(&doc.font, doc.id);
                let (at, row) = all.into_iter().find(|(_, row)| param_value::refused_in(ctx, row).is_some())?;
                let style = &doc.font.instances[at];
                let value = style.params.0.iter().filter(|param| param.name == "Filter").nth(row.occurrence)?.value.as_str()?;
                Some(format!("{}: {value}", style.name))
            },
            one_before_goes: filter_goes(0),
            order: Some(style_order()),
            changes: None,
            goes: filter_goes(1),
            waits: false,
            two: [style_goes(), filter_order()],
        },
        Thing {
            what: "an instruction of the TrueType Instructor",
            pick: |app, _| {
                let layer = app.session.font().unwrap().default_master().unwrap().id.clone();
                let selected = &mut app.view.hinting.instructor.selected;
                selected.glyph = "A".into();
                selected.layer = layer;
                selected.instructions = [1].into();
            },
            seen: |app| {
                let selected = &app.view.hinting.instructor.selected;
                let glyph = app.session.font().unwrap().glyph(&selected.glyph).unwrap();
                let layer = glyph.layers.iter().find(|layer| layer.id == selected.layer).unwrap();
                let at = *selected.instructions.first()?;
                tt_instructions(layer).unwrap().get(at).map(|(_, instruction)| format!("{instruction:?}"))
            },
            one_before_goes: instruction_goes(0),
            order: None,
            changes: None,
            goes: instruction_goes(1),
            waits: false,
            two: [instruction_goes(2), instruction_goes(0)],
        },
    ]
}

/// The font as it was read from its file, with one thing picked.
struct Case {
    app: GlyphCraftApp,
    seen: fn(&GlyphCraftApp) -> Option<String>,
    doc: u64,
    what: &'static str,
}

impl Case {
    fn new(thing: &Thing) -> (Case, String) {
        let mut session = Session::new();
        session.add_document(font(), None).unwrap();
        let mut app = GlyphCraftApp::with_edit_tab(session, Arc::new(Host::builder(APP).build()));
        app.drain();
        let doc = app.session.doc().unwrap().id;
        (thing.pick)(&mut app, doc);
        let case = Case { app, seen: thing.seen, doc, what: thing.what };
        let it = case.seen().unwrap_or_else(|| panic!("{}: nothing is picked", case.what));
        (case, it)
    }

    fn seen(&self) -> Option<String> {
        (self.seen)(&self.app)
    }

    /// By another host of the session, so that nothing the window does after a command of its own can help.
    fn run(&mut self, (id, params): &Command) {
        self.app.session.execute(id, params).unwrap_or_else(|e| panic!("{}: {id}: {e}", self.what));
        self.app.drain();
    }

    #[track_caller]
    fn is(&self, want: Option<&str>, when: &str) {
        assert_eq!(self.seen().as_deref(), want, "{}, {when}", self.what);
    }
}

/// Whatever happens to the font, a pick stays with its thing, or is let go of when that is gone. It never comes to stand on
/// another one.
#[test]
fn a_pick_stays_with_its_thing_through_every_kind_of_change() {
    let undo = |steps: usize| ("edit.undo", json!({"steps": steps}));
    let redo = |steps: usize| ("edit.redo", json!({"steps": steps}));
    for thing in things() {
        for (when, change) in [("one before it goes", Some(&thing.one_before_goes)), ("another order", thing.order.as_ref())] {
            let Some(change) = change else { continue };
            let (mut case, it) = Case::new(&thing);
            for command in [change, &undo(1), &redo(1)] {
                case.run(command);
                case.is(Some(&it), &format!("{when}: {}", command.0));
            }
        }

        if let Some((change, new)) = &thing.changes {
            let (mut case, it) = Case::new(&thing);
            for (command, want) in [(change, *new), (&undo(1), it.as_str()), (&redo(1), *new)] {
                case.run(command);
                case.is(Some(want), &format!("another value: {}", command.0));
            }
        }

        let (mut case, it) = Case::new(&thing);
        let left = thing.waits.then_some(it.as_str());
        for command in [&thing.goes, &undo(1), &redo(1)] {
            case.run(command);
            case.is(left, &format!("it goes: {}", command.0));
        }

        let (mut case, it) = Case::new(&thing);
        thing.two.iter().for_each(|command| case.run(command));
        let then = case.seen();
        assert!(then.is_some(), "{}: two changes leave it there", thing.what);
        case.run(&undo(2));
        case.is(Some(&it), "two steps undone at once");
        case.run(&redo(2));
        assert_eq!(case.seen(), then, "{}, two steps redone at once", thing.what);

        for keeps in [true, false] {
            let (mut case, it) = Case::new(&thing);
            case.app.session.begin("a drag").unwrap();
            for _ in 0..2 {
                let (id, params) = &thing.one_before_goes;
                case.app.session.preview(id, params).unwrap();
                case.app.drain();
            }
            if keeps {
                case.app.session.commit().unwrap();
            } else {
                case.app.session.cancel().unwrap();
            }
            case.app.drain();
            case.is(Some(&it), &format!("previewed twice, then kept: {keeps}"));
        }

        let (mut case, it) = Case::new(&thing);
        case.run(&thing.one_before_goes);
        case.app.session.add_document(font(), None).unwrap();
        case.app.drain();
        case.run(&thing.goes);
        let doc = case.doc;
        case.run(&("edit.undo", json!({"document": doc})));
        crate::app::close::activate(&mut case.app, doc).unwrap();
        case.app.drain();
        case.is(Some(&it), "undone behind another font, in which the same one went");

        let (mut case, it) = Case::new(&thing);
        case.run(&thing.one_before_goes);
        case.run(&("file.revertToSaved", json!({})));
        case.is(Some(&it), "taken back to its file");
    }
}

/// The last row Filter of Book is picked. When it goes and something else comes into its place in one change, that is not picked:
/// Delete would take it.
#[test]
fn what_takes_the_place_of_a_picked_row_is_not_picked() {
    let filter = |id: &str, more: Value| {
        let mut params = json!({"scope": "instance", "targets": ["Book"], "name": "Filter"});
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({"command": id, "params": params})
    };
    let goes = filter("font.customParameters.remove", json!({"index": 2}));
    let comes = filter("font.customParameters.add", json!({"value": "RoundCorner;10"}));
    let one = |step: &Value| (step["command"].as_str().unwrap().to_string(), step["params"].clone());
    let both = || ("command.batch".to_string(), json!({"label": "Both", "steps": [goes.clone(), comes.clone()]}));
    let of = |id: &str, params: Value| (id.to_string(), params);
    for (what, before, change) in [
        ("two edits in one step", vec![], both()),
        ("their undo", vec![both()], of("edit.undo", json!({}))),
        ("their redo", vec![both(), of("edit.undo", json!({}))], of("edit.redo", json!({}))),
        ("the saved font", vec![one(&goes), one(&comes)], of("file.revertToSaved", json!({}))),
        ("another style", vec![], of("font.instance.remove", json!({"instances": ["Book"]}))),
    ] {
        let mut session = Session::new();
        session.add_document(font(), None).unwrap();
        let mut app = GlyphCraftApp::with_edit_tab(session, Arc::new(Host::builder(APP).build()));
        for (id, params) in before {
            app.session.execute(&id, &params).unwrap();
        }
        app.drain();
        let doc = app.session.doc().unwrap();
        let (doc, book) = (doc.id, doc.font.instances[1].style_id);
        app.view.font_info.exports.selected = Picked::new(doc, vec![book]);
        let row = RowKey { param: true, key: "Filter".into(), index: 2 };
        app.view.font_info.rows = RowsView { doc: Some(doc), scope: Some(Scope::Instance), rows: vec![row] };
        app.session.execute(&change.0, &change.1).unwrap();
        app.drain();
        assert!(app.view.font_info.rows.rows.is_empty(), "{what}");
    }
}

/// A glyph that takes the name of one that is removed in the same change is not picked for it.
#[test]
fn a_glyph_that_takes_a_removed_name_is_not_picked() {
    let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
    for name in ["x.one", "x.two"] {
        run(&mut app, "glyph.newGlyph", json!({"name": name}));
    }
    app.tab(TabAct::Cells { selected: vec!["x.one".into(), "a".into()], anchor: None });
    app.view.shape_order.glyph = Some("x.one".into());
    let steps = json!([
        {"command": "glyph.removeGlyph", "params": {"glyphs": ["x.one"]}},
        {"command": "glyph.rename", "params": {"glyph": "x.two", "newName": "x.one"}},
    ]);
    run(&mut app, "command.batch", json!({"label": "Both", "steps": steps}));
    assert_eq!(app.view.tabs().selected(), ["a"]);
    assert_eq!(app.view.shape_order.glyph, None);
}

/// A dialog of Font Info writes into the row it was opened for, in the styles that are left, or nowhere.
#[test]
fn an_open_dialog_of_font_info_writes_where_it_was_opened_for() {
    struct Over;
    let filter_goes = |index: usize| {
        let params = json!({"scope": "instance", "targets": ["Book"], "name": "Filter", "index": index});
        ("font.customParameters.remove", params)
    };
    let style_goes = |name: &str| ("font.instance.remove", json!({"instances": [name]}));
    // Book has three rows of this name, and the dialog is open for the second.
    let row = Some(("Filter", 1));
    let cases = [
        ("nothing happens", vec![1], row, vec![], Some((vec![1], 1))),
        ("a style before it goes", vec![1], row, vec![style_goes("Thin")], Some((vec![0], 1))),
        ("the row before it goes", vec![1], row, vec![filter_goes(0)], Some((vec![1], 0))),
        ("the same, undone", vec![1], row, vec![filter_goes(0), ("edit.undo", json!({}))], Some((vec![1], 1))),
        ("the row goes", vec![1], row, vec![filter_goes(1)], None),
        ("its style goes", vec![1], row, vec![style_goes("Book")], None),
        ("one of two styles goes", vec![0, 2], None, vec![style_goes("Thin")], Some((vec![1], 0))),
        ("both go", vec![0, 2], None, vec![style_goes("Thin"), style_goes("Black")], None),
    ];
    for (what, styles, row, changes, want) in cases {
        let mut session = Session::new();
        session.add_document(font(), None).unwrap();
        let mut app = GlyphCraftApp::with_edit_tab(session, Arc::new(Host::builder(APP).build()));
        app.drain();
        font_info_rows::opened::<Over>(&mut app, &Target { scope: Scope::Instance, indices: styles }, row);
        for (id, params) in changes {
            app.session.execute(id, &params).unwrap();
            app.drain();
        }
        app.status.clear();
        let to = font_info_rows::answered::<Over>(&mut app);
        assert_eq!(to.map(|(target, index)| (target.indices, index)), want, "{what}");
        assert_eq!(app.status.is_empty(), want.is_some(), "{what}: {}", app.status);
    }
}

/// Two glyphs can take each other's name in one change.
#[test]
fn glyphs_that_exchange_their_names_keep_their_picks() {
    let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
    for name in ["x.one", "x.two"] {
        run(&mut app, "glyph.newGlyph", json!({"name": name}));
    }
    app.tab(TabAct::Cells { selected: vec!["x.one".into()], anchor: None });
    app.view.kerning.current = Some(row_id("x.one", "x.two"));
    let steps = [("x.one", "x.three"), ("x.two", "x.one"), ("x.three", "x.two")];
    let steps = steps.map(|(from, to)| json!({"command": "glyph.rename", "params": {"glyph": from, "newName": to}}));
    run(&mut app, "command.batch", json!({"label": "Exchange", "steps": steps}));
    assert_eq!(app.view.tabs().selected(), ["x.two"]);
    assert_eq!(app.view.kerning.current, Some(row_id("x.two", "x.one")));
}

/// A tab that is left without glyphs while another font is in front is gone when its font comes back.
#[test]
fn a_tab_left_empty_behind_another_font_is_gone() {
    let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
    let doc = app.session.doc().unwrap().id;
    run(&mut app, "glyph.newGlyph", json!({"name": "x.one"}));
    let had = app.view.tabs().tabs().len();
    crate::shell::tabs::open_glyphs(&mut app, &["x.one".into()]).unwrap();
    assert_eq!(app.view.tabs().tabs().len(), had + 1);
    app.session.add_document(font(), None).unwrap();
    app.drain();
    app.session.execute("edit.undo", &json!({"document": doc})).unwrap();
    app.drain();
    crate::app::close::activate(&mut app, doc).unwrap();
    app.drain();
    assert_eq!(app.view.tabs().tabs().len(), had);
    assert_ne!(app.view.tab().text.current_glyph(), Some("x.one"));
}
