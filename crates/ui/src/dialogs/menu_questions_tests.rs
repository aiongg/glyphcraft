//! Menu items that ask for what their command needs: each is chosen from the menu, answered, and gives what the command
//! gives; each is greyed out with a reason while it has nothing to work on.

use std::path::PathBuf;
use std::sync::Arc;

use craft::host::Host;
use craft::menu::{Item, ItemKind, Node};
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::Session;
use glyphcraft_engine::model::Font;
use glyphcraft_model::LayerSide;
use glyphcraft_tools::{Item as Selected, Selection};
use glyphcraft_window::tabs::TabAct;
use serde_json::{Value, json};

use crate::app::clipboard::{self, PasteKind};
use crate::app::{APP, GlyphCraftApp, Msg, ViewMsg};
use crate::control;

/// Glyphs A (a square), B and C (empty) with A in the edit view.
fn app() -> GlyphCraftApp {
    let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
    for name in ["A", "B", "C"] {
        app.session.execute("glyph.newGlyph", &json!({"name": name})).ok();
    }
    app.session.execute("path.addRectangle", &json!({"glyph": "A", "x": 100, "y": 0, "width": 400, "height": 700})).unwrap();
    app.sent.push(Msg::View(ViewMsg::SelectGlyph("A".into())));
    app.drain();
    app
}

fn font(app: &GlyphCraftApp) -> Arc<Font> {
    app.session.doc().unwrap().font.clone()
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-questions-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Every menu bar row that runs `id`.
fn rows(app: &GlyphCraftApp, id: &str) -> Vec<Item> {
    fn collect(nodes: &[Node], id: &str, out: &mut Vec<Item>) {
        for node in nodes {
            match node {
                Node::Item(item) if item.command.id == id => out.push(item.clone()),
                Node::Submenu { children, .. } => collect(children, id, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for menu in &app.catalog.menu.menus {
        collect(&menu.children, id, &mut out);
    }
    out
}

/// Why the one row of `id` is greyed out; `None` while it can be chosen.
fn greyed(app: &GlyphCraftApp, id: &str) -> Option<String> {
    let rows = rows(app, id);
    assert_eq!(rows.len(), 1, "{id} has one row");
    (!rows[0].enabled).then(|| rows[0].tooltip.clone().unwrap_or_default())
}

/// Chooses the menu item `id` and returns the dialog it opened.
fn choose(app: &mut GlyphCraftApp, id: &str) -> Value {
    assert_eq!(greyed(app, id), None, "{id} can be chosen");
    app.fire(CommandRef::new(id));
    app.drain();
    let shown = super::form::inspect(app);
    assert_eq!(shown["open"], true, "{id} opens a dialog: {}", app.status);
    shown
}

fn set(app: &mut GlyphCraftApp, field: &str, value: Value) {
    control::dispatch(app, "ui.dialog.set", &json!({"field": field, "value": value})).unwrap_or_else(|e| panic!("{field}: {e}"));
}

fn confirm(app: &mut GlyphCraftApp) -> Value {
    let reply = control::dispatch(app, "ui.dialog.confirm", &json!({})).unwrap_or_else(|e| panic!("OK: {e}"));
    app.drain();
    reply
}

fn font_view(app: &mut GlyphCraftApp, glyphs: Value) {
    app.sent.push(Msg::Shell(CommandRef::with_params("fontView.show", json!({}))));
    app.sent.push(Msg::Shell(CommandRef::with_params("fontView.setSelection", json!({"glyphs": glyphs}))));
    app.drain();
}

#[test]
fn bitmap_strikes_are_added_exported_and_removed() {
    let mut app = app();
    for id in ["window.bitmapEditor", "bitmap.exportStrikes"] {
        assert!(greyed(&app, id).is_some_and(|why| why.contains("no bitmap strikes")), "{id}");
    }
    choose(&mut app, "bitmap.setStrikes");
    set(&mut app, "add", json!("12, 16"));
    set(&mut app, "depth", json!("4"));
    confirm(&mut app);
    let labels = |app: &GlyphCraftApp| font(app).bitmap_strikes.iter().map(|s| s.label()).collect::<Vec<_>>();
    assert_eq!(labels(&app), ["12@4", "16@4"]);
    assert_eq!(greyed(&app, "window.bitmapEditor"), None);

    let dir = temp("strikes");
    choose(&mut app, "bitmap.exportStrikes");
    set(&mut app, "strikes", json!(["16@4"]));
    set(&mut app, "destination", json!(dir));
    let done = confirm(&mut app);
    assert_eq!(done["params"]["strikes"], json!([{"ppem": 16, "depth": 4}]));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    let _ = std::fs::remove_dir_all(&dir);

    choose(&mut app, "bitmap.setStrikes");
    set(&mut app, "remove", json!(["12@4"]));
    confirm(&mut app);
    assert_eq!(labels(&app), ["16@4"]);

    // What is no size keeps the dialog open.
    choose(&mut app, "bitmap.setStrikes");
    set(&mut app, "add", json!("big"));
    assert!(control::dispatch(&mut app, "ui.dialog.confirm", &json!({})).is_err());
    assert_eq!(super::form::inspect(&app)["open"], true);
}

#[test]
fn the_selected_glyphs_take_the_width_of_the_named_glyph() {
    let mut app = app();
    app.session.execute("spacing.setWidth", &json!({"glyphs": ["A"], "value": 731})).unwrap();
    font_view(&mut app, json!([]));
    assert!(greyed(&app, "edit.copyMetrics").is_some());
    font_view(&mut app, json!(["B", "C"]));
    choose(&mut app, "edit.copyMetrics");
    set(&mut app, "from", json!("A"));
    confirm(&mut app);
    let width = |name: &str| font(&app).glyph(name).unwrap().layers[0].width;
    assert_eq!((width("B"), width("C")), (731.0, 731.0));
}

#[test]
fn a_component_gives_its_transformation_to_the_others() {
    let mut app = app();
    assert!(greyed(&app, "component.copyTransformation").is_some(), "A has no components");
    for _ in 0..3 {
        app.session.execute("glyph.addComponent", &json!({"glyph": "B", "component": "A"})).unwrap();
    }
    app.sent.push(Msg::View(ViewMsg::SelectGlyph("B".into())));
    app.drain();
    app.tools.selection = Selection::from_items([Selected::Shape(1)]);
    app.drain();
    let shown = choose(&mut app, "component.copyTransformation");
    assert_eq!(shown["params"]["component"], 1, "the selected component is the source");
    assert_eq!(shown["params"]["to"], json!([{"components": [0, 2]}]), "the others take it");
    set(&mut app, "onto", json!(["2"]));
    let done = confirm(&mut app);
    assert_eq!(done["result"]["targets"][0]["components"], json!([2]));
}

#[test]
fn a_selection_is_stored_under_a_name_and_recalled_from_the_submenu() {
    let mut app = app();
    assert!(greyed(&app, "edit.storeSelection").is_some());
    assert!(greyed(&app, "edit.recallSelection").is_some_and(|why| why.contains("no stored selections")));
    let nodes = Selection::from_items([Selected::Point(0, 0), Selected::Point(0, 2)]);
    app.tools.selection = nodes.clone();
    app.drain();
    let shown = choose(&mut app, "edit.storeSelection");
    assert_eq!(shown["params"]["name"], "Selection 1");
    confirm(&mut app);

    app.tools.selection = Selection::default();
    app.drain();
    let row = rows(&app, "edit.recallSelection").remove(0);
    assert_eq!(row.label, "Selection 1");
    app.fire(row.command);
    app.drain();
    assert_eq!(app.tools.selection.points, nodes.points, "{}", app.status);
}

#[test]
fn record_macro_starts_with_a_check_mark_and_saves_under_a_name() {
    let mut app = app();
    let dir = temp("macros");
    app.session.extensions_mut().macros_dir = Some(dir.clone());
    let checked = |app: &GlyphCraftApp| matches!(rows(app, "script.recordMacro")[0].kind, ItemKind::Check(true));
    let start = |app: &mut GlyphCraftApp| {
        app.fire(CommandRef::new("script.recordMacro"));
        app.drain();
    };
    start(&mut app);
    assert!(checked(&app) && super::form::inspect(&app)["open"] == false);
    app.sent.push(Msg::run("spacing.setWidth", json!({"glyphs": ["A"], "value": 640})));
    app.drain();
    choose(&mut app, "script.recordMacro");
    set(&mut app, "name", json!("Widen"));
    confirm(&mut app);
    assert!(!checked(&app));
    let row = rows(&app, "script.runActionSet").remove(0);
    assert_eq!((row.label.as_str(), row.enabled), ("Widen", true), "a saved macro is an action set to run");

    start(&mut app);
    choose(&mut app, "script.recordMacro");
    control::dispatch(&mut app, "ui.dialog.click", &json!({"id": "discard"})).unwrap();
    app.drain();
    assert!(!checked(&app) && app.session.extensions().macros.len() == 1, "Discard saves nothing");

    // The Actions window's set, under a name.
    assert!(greyed(&app, "script.saveActionSet").is_some());
    app.sent.push(Msg::Shell(CommandRef::with_params("dialog.actions", json!({"openSet": "Widen"}))));
    app.drain();
    choose(&mut app, "script.saveActionSet");
    set(&mut app, "name", json!("Widen Again"));
    confirm(&mut app);
    assert!(dir.join("Widen Again.fcmacro").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A macro recorded on A, run from the Script menu with B and C chosen, changes B and C. A macro that names its letter
/// says which one it changed, and one with nothing to work on says that.
#[test]
fn a_recorded_macro_acts_on_the_chosen_letters_from_the_menu() {
    let mut app = app();
    let dir = temp("chosen");
    app.session.extensions_mut().macros_dir = Some(dir.clone());
    for name in ["A", "B", "C"] {
        app.session.execute("path.addRectangle", &json!({"glyph": name, "x": 150, "y": 0, "width": 70, "height": 300})).unwrap();
        app.session.execute("path.addRectangle", &json!({"glyph": name, "x": 220, "y": 0, "width": 200, "height": 60})).unwrap();
    }
    app.drain();
    app.fire(CommandRef::new("script.recordMacro"));
    app.drain();
    app.fire(CommandRef::new("transform.mirrorHorizontal"));
    app.drain();
    choose(&mut app, "script.recordMacro");
    set(&mut app, "name", json!("Turn"));
    confirm(&mut app);

    let row = rows(&app, "script.run").remove(0);
    let before = font(&app);
    font_view(&mut app, json!(["B", "C"]));
    app.fire(row.command.clone());
    app.drain();
    let now = font(&app);
    assert_eq!(before.glyph("A"), now.glyph("A"), "the letter it was recorded on stays");
    for name in ["B", "C"] {
        assert_ne!(before.glyph(name), now.glyph(name), "{name}: {}", app.status);
    }

    font_view(&mut app, json!([]));
    app.fire(row.command);
    app.drain();
    let said = crate::app::plain_text::status(&app.status).into_owned();
    assert_eq!(said, "Turn: nothing is chosen: choose glyphs first");
    assert_eq!(font(&app), now);

    let old = json!({"title": "Old", "steps": [{"command": "transform.mirrorHorizontal", "params": {"glyph": "A"}}]});
    font_view(&mut app, json!(["B"]));
    app.fire(CommandRef::with_params("script.run", json!({ "macro": old })));
    app.drain();
    assert_eq!(app.status, "Old: A changed");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn construction_rules_build_glyphs_and_the_status_line_names_a_bad_rule() {
    let mut app = app();
    choose(&mut app, "font.buildFromConstructions");
    set(&mut app, "rules", json!("Adouble = A & A\nnot a rule"));
    confirm(&mut app);
    assert!(font(&app).glyph("Adouble").is_some());
    assert!(app.status.contains("1 built") && app.status.contains("line 2"), "{}", app.status);
}

#[test]
fn kerning_groups_are_stored_for_two_or_more_selected_glyphs_else_for_all() {
    let mut app = app();
    let shown = choose(&mut app, "kerning.buildGroups");
    assert_eq!((&shown["params"]["glyphs"], &shown["params"]["apply"]), (&Value::Null, &json!(true)), "the edited glyph alone makes no group");
    super::form::cancel(&mut app).unwrap();
    app.session.execute("path.addRectangle", &json!({"glyph": "B", "x": 100, "y": 0, "width": 400, "height": 700})).unwrap();
    font_view(&mut app, json!(["A", "B"]));
    choose(&mut app, "kerning.buildGroups");
    confirm(&mut app);
    let groups = |name: &str| font(&app).glyph(name).unwrap().kern_groups.clone();
    assert_eq!(groups("A"), groups("B"));
    assert!(app.status.contains("1 left group,"), "{}", app.status);
}

/// Four rows step through the group members; without a pair one greyed row stands for them.
#[test]
fn group_members_are_stepped_from_a_submenu() {
    let mut app = app();
    assert!(greyed(&app, "kerning.stepGroupMember").is_some(), "one glyph is no pair");
    app.sent.push(Msg::Shell(CommandRef::with_params("editView.setText", json!({"glyphs": ["A", "B"]}))));
    app.drain();
    app.sent.push(Msg::Shell(CommandRef::with_params("editView.setCursor", json!({"index": 1}))));
    app.drain();
    let steps: Vec<Value> = rows(&app, "kerning.stepGroupMember").into_iter().map(|row| row.command.params.clone()).collect();
    assert_eq!(steps.len(), 4, "{steps:?}");
    assert!(steps.contains(&json!({"side": "right", "direction": "previous"})));
}

#[test]
fn a_kept_version_comes_back() {
    let mut app = app();
    assert!(greyed(&app, "file.listVersions").is_some(), "the font has no file");
    let dir = temp("versions");
    app.session.set_versions_dir(Some(dir.join("Versions")));
    let run = |app: &mut GlyphCraftApp, id: &str, params: Value| app.run_request(Msg::run(id, params)).unwrap_or_else(|e| panic!("{id}: {e}"));
    run(&mut app, "settings.set", json!({"id": "user.useVersions", "value": true}));
    run(&mut app, "file.saveAs", json!({"path": dir.join("Font.glyphcraft")}));
    app.fire(CommandRef::new("file.listVersions"));
    app.drain();
    assert!(app.status.contains("no earlier version"), "{}", app.status);

    let before = font(&app).glyph("A").unwrap().layers[0].width;
    run(&mut app, "spacing.setWidth", json!({"glyphs": ["A"], "value": 999}));
    run(&mut app, "file.save", json!({}));
    choose(&mut app, "file.listVersions");
    confirm(&mut app);
    assert_eq!(font(&app).glyph("A").unwrap().layers[0].width, before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn paste_after_takes_copied_glyphs_from_the_clipboard() {
    let mut app = app();
    let copied = app.session.execute("edit.copy", &json!({"glyphs": ["A"]})).unwrap()["json"].as_str().unwrap().to_string();
    let width = |app: &GlyphCraftApp| font(app).glyph("A").unwrap().layers[0].width;
    let before = width(&app);
    app.fire(CommandRef::new("edit.pasteAfter"));
    assert_eq!(app.clipboard.request.take(), Some(PasteKind::After));
    clipboard::paste(&mut app, "plain text", PasteKind::After);
    app.drain();
    assert!(app.status.contains("no copied glyphs"), "{}", app.status);
    clipboard::paste(&mut app, &copied, PasteKind::After);
    app.drain();
    assert_eq!(width(&app), before * 2.0, "{}", app.status);
}

/// Selected Glyphs with no glyph selected is refused: the command would take every glyph.
#[test]
fn the_selected_glyphs_box_without_a_selection_changes_nothing() {
    let mut app = app();
    app.run_request(Msg::Shell(CommandRef::with_params("fontView.show", json!({})))).unwrap();
    app.drain();
    app.tab(TabAct::Cells { selected: Vec::new(), anchor: None });
    choose(&mut app, "audit.checkOutlines");
    set(&mut app, "selectedGlyphs", json!(true));
    let refused = super::form::confirm(&mut app).unwrap_err();
    assert!(refused.contains("select glyphs first"), "{refused}");
    assert_eq!(super::form::inspect(&app)["open"], true);
    set(&mut app, "selectedGlyphs", json!(false));
    confirm(&mut app);
}

#[test]
fn foreground_commands_are_off_while_the_background_is_edited() {
    let mut app = app();
    app.tab(TabAct::Side(LayerSide::Background));
    app.drain();
    for id in ["component.copyTransformation", "filter.nonLinearTransform"] {
        let why = crate::app::menu_states::greyed(&app).into_iter().find(|(row, _)| *row == id).map(|(_, why)| why);
        assert!(why.as_ref().is_some_and(|why| why.contains("background")), "{id}: {why:?}");
    }
}
