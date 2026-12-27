use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use craft::host::{Host, Picked, ScriptedFiles};
use craft::ui::contract::Tracked;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::testing::Fixture;
use glyphcraft_engine::Session;
use glyphcraft_engine::model::Layer;
use serde_json::{Value, json};

use super::{DropAction, Props, drop_action, drop_command, row_command, row_entries, show};
use crate::app::models::layers::{ColorEntry, LayerRow, LayersModel};
use crate::app::{APP, GlyphCraftApp, Msg, ViewMsg};

/// A font whose glyph A has a second master `m02`, three backups under `m01` and one under `m02`; the ids of the
/// backups.
fn two_masters() -> (GlyphCraftApp, [String; 4]) {
    let mut session = Session::with_document();
    session
        .edit("setup", |font| {
            let mut m = font.default_master()?.clone();
            m.id = "m02".into();
            m.name = "Bold".into();
            Arc::make_mut(&mut font.masters).push(m);
            for name in ["A", "B"] {
                font.glyph_mut(name)?.layers.push(Layer::new("m02", 600.0));
            }
            Ok(())
        })
        .unwrap();
    let mut add = |master: &str, name: &str| {
        session.execute("layers.addBackupLayer", &json!({"glyphs": ["A"], "master": master, "name": name})).unwrap()["layer"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let ids = [add("m01", "one"), add("m01", "two"), add("m01", "three"), add("m02", "other")];
    let mut app = GlyphCraftApp::with_edit_tab(session, Arc::new(Host::builder(APP).build()));
    app.sent.push(Msg::View(ViewMsg::SelectGlyph("A".into())));
    app.drain();
    (app, ids)
}

fn shell(app: &mut GlyphCraftApp, id: &str, params: Value) {
    app.sent.push(Msg::Shell(CommandRef::with_params(id, params)));
    app.drain();
}

fn row<'m>(model: &'m LayersModel, id: &str) -> &'m LayerRow {
    model.row(id).unwrap()
}

/// Drops within a master reorder by the index `layers.reorder` takes; a drop under another master is refused; a
/// backup dropped on its master's row becomes the master layer; a drop where the row already is does nothing. The
/// reorder then reaches the engine and the panel's rows.
#[test]
fn drops_reorder_within_a_master_and_refuse_others() {
    let (mut app, [one, two, three, other]) = two_masters();
    let model = app.models.layers.clone();
    assert_eq!(model.shown, ["m01", one.as_str(), two.as_str(), three.as_str(), "m02", other.as_str()]);
    let r = |id: &str| Some(row(&model, id));

    // Between m01 and `one`: first among m01's layers.
    assert_eq!(drop_action(&model, &three, r("m01"), r(&one), r(&one)), DropAction::Reorder(0));
    // Between `two` and `three` for `one`: after `two`.
    assert_eq!(drop_action(&model, &one, r(&two), r(&three), r(&two)), DropAction::Reorder(1));
    // Onto another master's rows.
    assert_eq!(drop_action(&model, &one, r("m02"), r(&other), r(&other)), DropAction::Refused);
    assert_eq!(drop_action(&model, &one, r(&three), r("m02"), r("m02")), DropAction::Reorder(2), "below the last row of its own master");
    assert_eq!(drop_action(&model, &one, r(&three), r("m02"), None), DropAction::Reorder(2));
    assert_eq!(drop_action(&model, &one, r("m02"), r(&other), None), DropAction::Refused);
    // Where it already is.
    assert_eq!(drop_action(&model, &two, r(&one), r(&two), r(&two)), DropAction::Nothing);
    // A backup over its master's row.
    assert_eq!(drop_action(&model, &two, None, r("m01"), r("m01")), DropAction::UseAsMaster);
    // A master row does not move.
    assert_eq!(drop_action(&model, "m02", r(&one), r(&two), None), DropAction::Refused);

    app.sent.extend(drop_command(&model, &three, DropAction::Reorder(0)));
    app.drain();
    assert!(app.status.is_empty(), "{}", app.status);
    assert_eq!(app.models.layers.shown, ["m01", three.as_str(), one.as_str(), two.as_str(), "m02", other.as_str()]);
}

/// A selected row the filters hide is out of the selection the buttons act on, and back when it shows again.
#[test]
fn a_hidden_row_is_not_selected() {
    let (mut app, [one, ..]) = two_masters();
    shell(&mut app, "layers.select", json!({"layer": one}));
    assert_eq!(app.models.layers.selection, [one.as_str()]);
    shell(&mut app, "layers.hideBackupLayers", json!({"on": true}));
    assert!(!app.models.layers.selection.contains(&one), "{:?}", app.models.layers.selection);
    shell(&mut app, "layers.hideBackupLayers", json!({"on": false}));
    assert_eq!(app.models.layers.selection, [one.as_str()]);
}

/// Cmd on a row adds it to the rows that show, not to hidden ones.
#[test]
fn a_toggle_leaves_hidden_rows_out() {
    let (mut app, [one, ..]) = two_masters();
    shell(&mut app, "layers.select", json!({"layer": one}));
    shell(&mut app, "layers.hideBackupLayers", json!({"on": true}));
    shell(&mut app, "layers.select", json!({"layer": "m02", "extend": "toggle"}));
    shell(&mut app, "layers.hideBackupLayers", json!({"on": false}));
    assert_eq!(app.models.layers.selection, ["m02"]);
}

/// A click picks the active layer, Shift and Cmd extend the row selection from it, a master switch draws the glyph
/// in that master, the filters hide rows, and a command that fails changes nothing.
#[test]
fn layer_selection_masters_and_filters() {
    let (mut app, [one, two, _, other]) = two_masters();
    assert_eq!(app.models.layers.active_layer.as_deref(), Some("m01"));

    shell(&mut app, "layers.select", json!({"layer": two, "extend": "range"}));
    assert_eq!(app.models.layers.selection, ["m01", one.as_str(), two.as_str()]);
    assert_eq!(app.models.layers.active_layer.as_deref(), Some("m01"), "extending keeps the active layer");
    shell(&mut app, "layers.select", json!({"layer": one, "extend": "toggle"}));
    assert_eq!(app.models.layers.selection, ["m01", two.as_str()]);

    shell(&mut app, "layers.select", json!({"layer": other}));
    assert_eq!(app.models.layers.active_layer.as_deref(), Some(other.as_str()));
    assert_eq!(app.models.layers.active_master.as_deref(), Some("m02"));

    shell(&mut app, "view.selectMaster", json!({"master": 1}));
    assert_eq!(app.models.masters.current.as_deref(), Some("m02"));
    assert_eq!(app.models.layers.active_layer.as_deref(), Some("m02"));

    shell(&mut app, "layers.onlyShowLayersFromCurrentMaster", json!({}));
    assert_eq!(app.models.layers.shown, ["m02", other.as_str()]);
    shell(&mut app, "layers.hideBackupLayers", json!({"on": true}));
    assert_eq!(app.models.layers.shown, ["m02"]);

    let before = (app.view.layers.clone(), app.view.tab().clone());
    shell(&mut app, "view.selectMaster", json!({"master": 2}));
    assert!(app.status.starts_with("view.selectMaster"), "{}", app.status);
    shell(&mut app, "layers.select", json!({"layer": "nope"}));
    assert!(app.status.starts_with("layers.select"), "{}", app.status);
    assert_eq!((app.view.layers.clone(), app.view.tab().clone()), before, "a command that fails changes nothing");
}

/// The panel posts what its rows and buttons ask for: a click on a row selects that layer, New Backup Layer backs up
/// the active layer, and Use as Master waits for a selected backup.
#[test]
fn rows_and_buttons_post_their_commands() {
    let (app, [one, ..]) = two_masters();
    let model = Tracked::new((*app.models.layers).clone());
    let posted = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&posted);
    let mut fixture = Fixture::new(move |ui| {
        let mut sent = Vec::new();
        show(ui, Props { model: &model, sent: &mut sent });
        seen.borrow_mut().extend(sent);
    });
    fixture.settle();
    let row = fixture.by_label("one").expect("the row of the backup `one`");
    fixture.click(&row).settle();
    let backup = fixture.by_label("New Backup Layer").expect("the New Backup Layer button");
    fixture.click(&backup).settle();
    let use_as_master = fixture.by_label("Use as Master").expect("the Use as Master button");
    fixture.click(&use_as_master).settle();
    let posted = posted.borrow();
    let [select, Msg::Run(add)] = posted.as_slice() else { panic!("{posted:?}") };
    assert_eq!(*select, Msg::Shell(CommandRef::with_params("layers.select", json!({"layer": one}))));
    let mut params = add.params.clone();
    let name = params.as_object_mut().unwrap().remove("name").expect("the local date and time");
    assert!(name.as_str().is_some_and(|n| n.len() == 16), "{name}");
    assert_eq!((add.id.as_str(), params), ("layers.addBackupLayer", json!({"glyphs": ["A"], "master": "m01", "from": "m01"})));
}

/// Colour Layer turns the selected backup into a layer of the kind picked and is off on a master layer; the menu of an
/// iColor row then offers Choose Image…, which asks for the file and links it to the layer.
#[test]
fn the_colour_layer_menu_makes_a_colour_layer_and_its_image_is_chosen_from_a_file() {
    let (mut app, [one, ..]) = two_masters();
    let words = super::LayersWords::default();
    let menu =
        |app: &GlyphCraftApp, id: &str| row_entries(&app.models.layers, row(&app.models.layers, id), &words, &crate::app::tongue::Tongue::default());
    let refused =
        |app: &GlyphCraftApp, id: &str| menu(app, id).iter().any(|e| e.value().is_some_and(|v| v == "layer.convertToColor") && !e.is_enabled());
    assert!(refused(&app, "m01") && !refused(&app, &one));

    press_all(&mut app, &["Color Layer"]);
    assert!(app.models.layers.all.iter().all(|r| r.color.is_none()), "the master layer is selected: the button is off");
    shell(&mut app, "layers.select", json!({"layer": one}));
    press_all(&mut app, &["Color Layer", "iColor"]);
    assert!(matches!(row(&app.models.layers, &one).color, Some(ColorEntry::IColor { .. })), "{}", app.status);

    let picture = std::env::temp_dir().join("glyphcraft-one.png");
    app.host = Arc::new(Host::builder(APP).files(Arc::new(ScriptedFiles::answering(vec![Picked::Paths(vec![picture])]))).build());
    press_all(&mut app, &["Color Layer", "Choose Image…"]);
    app.drain();
    let font = app.session.font().unwrap();
    let image = font.glyph("A").unwrap().layers.iter().find(|l| l.id == one).unwrap().info.image.clone();
    assert!(image.and_then(|i| i.path).is_some_and(|p| p.ends_with("glyphcraft-one.png")), "{}", app.status);
}

/// Clicks the button `label` of the panel as `app` shows it and runs what it posts.
fn press(app: &mut GlyphCraftApp, label: &str) {
    press_all(app, &[label]);
}

/// Clicks the controls `labels` one after the other (a button, then an item of its menu) and runs what they post.
fn press_all(app: &mut GlyphCraftApp, labels: &[&str]) {
    let model = Tracked::new((*app.models.layers).clone());
    let posted = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&posted);
    let mut fixture = Fixture::new(move |ui| {
        let mut sent = Vec::new();
        show(ui, Props { model: &model, sent: &mut sent });
        seen.borrow_mut().extend(sent);
    });
    fixture.settle();
    for label in labels {
        let control = fixture.by_label(label).unwrap_or_else(|| panic!("no control {label}"));
        fixture.click(&control).settle();
    }
    app.sent.extend(posted.borrow_mut().drain(..));
    app.drain();
    assert!(app.status.is_empty(), "{}", app.status);
}

fn names(app: &GlyphCraftApp) -> Vec<String> {
    app.models.layers.all.iter().map(|r| r.name.clone()).collect()
}

/// With Font View in front the section lists the layers all selected glyphs have, by name where their ids differ, and
/// each command changes all of them in one undo step; nothing selected lists nothing.
#[test]
fn the_font_view_selection_shares_rows_and_changes_together() {
    let (mut app, _) = two_masters();
    shell(&mut app, "fontView.show", json!({}));
    assert!(app.models.layers.glyphs.is_empty(), "nothing is selected");
    app.session.execute("layers.addBackupLayer", &json!({"glyphs": ["B"], "master": "m01", "name": "two"})).unwrap();
    shell(&mut app, "fontView.setSelection", json!({"glyphs": ["A", "B"]}));
    let master = app.session.font().unwrap().masters[0].name.clone();
    assert_eq!(names(&app), [master.as_str(), "two", "Bold"], "B has no `one`, `three` or `other`");
    assert_eq!(app.models.layers.active_layer.as_deref(), Some("m01"));

    press(&mut app, "New Backup Layer");
    let layers = |app: &GlyphCraftApp, glyph: &str| app.session.font().unwrap().glyph(glyph).unwrap().layers.len();
    assert_eq!((layers(&app, "A"), layers(&app, "B")), (7, 4));
    assert_eq!(names(&app).len(), 4, "the new backup is shared");
    app.session.execute("edit.undo", &json!({})).unwrap();
    app.drain();
    assert_eq!((layers(&app, "A"), layers(&app, "B")), (6, 3), "one undo step");

    // `two` has an id of its own in each glyph.
    let two = app.models.layers.all[1].id.clone();
    shell(&mut app, "layers.select", json!({"layer": two}));
    assert_eq!(app.models.layers.selection, std::slice::from_ref(&two));
    assert!(app.view.tab().layers.is_empty(), "a click in Font View picks the row only");
    press(&mut app, "Delete Layer");
    assert_eq!((layers(&app, "A"), layers(&app, "B")), (5, 2));
    app.session.execute("edit.undo", &json!({})).unwrap();
    app.drain();
    assert_eq!((layers(&app, "A"), layers(&app, "B")), (6, 3), "one undo step");
}

/// The glyphs of a text selection share the section as Font View's do; a click shows each of them in the row's layer.
#[test]
fn a_click_shows_the_text_selection_in_the_layer() {
    let (mut app, _) = two_masters();
    app.session.execute("layers.addBackupLayer", &json!({"glyphs": ["B"], "master": "m01", "name": "two"})).unwrap();
    shell(&mut app, "editView.setText", json!({"glyphs": ["A", "B"]}));
    shell(&mut app, "editView.toggleTextMode", json!({"mode": "text"}));
    shell(&mut app, "editView.setCursor", json!({"index": 2, "anchor": 0}));
    assert_eq!(app.models.layers.glyphs, ["A", "B"]);
    let row = app.models.layers.all[1].clone();
    assert_eq!(row.name, "two");
    shell(&mut app, "layers.select", json!({"layer": row.id}));
    assert!(app.status.is_empty(), "{}", app.status);
    let shown = |glyph: &str| app.view.tab().layers.get(glyph).map(String::as_str);
    assert_eq!((shown("A"), shown("B")), (Some(row.layer_in(0)), Some(row.layer_in(1))));
    assert_ne!(row.layer_in(0), row.layer_in(1));
    assert_eq!(app.models.layers.active_layer.as_deref(), Some(row.id.as_str()));
}

/// The row menu of one of three selected rows acts on all three; the active layer deleted, the glyph shows its master
/// layer, also when that is not the current master's.
#[test]
fn the_row_menu_acts_on_the_selected_rows_and_the_master_follows_a_deleted_layer() {
    let (mut app, [one, two, three, other]) = two_masters();
    shell(&mut app, "layers.select", json!({"layer": one}));
    shell(&mut app, "layers.select", json!({"layer": three, "extend": "range"}));
    let model = app.models.layers.clone();
    assert_eq!(model.selection, [one.clone(), two.clone(), three.clone()]);
    let words = super::LayersWords::default();
    let refused = |id: &str| {
        row_entries(&model, row(&model, &two), &words, &crate::app::tongue::Tongue::default())
            .iter()
            .any(|e| e.value().is_some_and(|v| v == id) && !e.is_enabled())
    };
    assert!(refused("layers.useAsMaster") && !refused("layers.delete"), "three backups of one master");
    app.sent.extend(row_command(&model, row(&model, &two), "layers.delete"));
    app.drain();
    assert_eq!(app.models.layers.shown, ["m01", "m02", other.as_str()]);
    assert_eq!(app.models.layers.active_layer.as_deref(), Some("m01"));

    shell(&mut app, "layers.select", json!({"layer": other}));
    let model = app.models.layers.clone();
    app.sent.extend(row_command(&model, row(&model, &other), "layers.delete"));
    app.drain();
    assert_eq!(app.models.layers.active_layer.as_deref(), Some("m02"), "the deleted layer's master, not the current one");
}

/// Choosing Alternate on one of several selected rows opens the editor on all of them, filled with the first one's
/// values; what is typed there goes to every layer, For All Masters adds one under the other masters, OK is one undo
/// step and Cancel changes nothing. Unticking takes the status off the selected rows that have it.
#[test]
fn the_special_layer_editors_act_on_the_selected_rows_and_on_all_masters() {
    let (mut app, [one, two, _, other]) = two_masters();
    app.session.execute("font.axes.add", &json!({"name": "Weight", "tag": "wght", "value": 0})).unwrap();
    app.session.execute("font.master.setAxisLocation", &json!({"masters": [0], "location": [100]})).unwrap();
    app.session.execute("font.master.setAxisLocation", &json!({"masters": [1], "location": [900]})).unwrap();
    shell(&mut app, "layers.select", json!({"layer": one}));
    shell(&mut app, "layers.select", json!({"layer": other, "extend": "toggle"}));
    let model = (*app.models.layers).clone();
    assert_eq!(model.selection, [one.clone(), other.clone()]);
    assert_eq!(
        row_command(&model, row(&model, &two), "layers.setAlternate"),
        Some(super::edit_special("A", &[two.as_str()], super::Part::Alternate)),
        "a row outside the selection stands alone"
    );
    let call = |app: &mut GlyphCraftApp, method: &str, params: Value| crate::control::dispatch(app, method, &params).unwrap();
    let label = |app: &GlyphCraftApp, id: &str| app.models.layers.row(id).and_then(|r| r.bracket.clone());
    let steps = |app: &GlyphCraftApp| app.session.doc().unwrap().history.undo.len();

    let before = app.session.doc().unwrap().font.clone();
    app.sent.extend(row_command(&model, row(&model, &one), "layers.setAlternate"));
    app.drain();
    let opened = call(&mut app, "ui.dialog.inspect", json!({}));
    assert_eq!((&opened["dialog"], &opened["params"]["layers"]), (&json!("popover.alternateLayer"), &json!([one, other])), "{opened}");
    call(&mut app, "ui.dialog.set", json!({"field": "wght.min", "value": "600"}));
    call(&mut app, "ui.dialog.cancel", json!({}));
    assert_eq!(app.session.doc().unwrap().font.glyphs, before.glyphs, "Cancel");

    app.sent.extend(row_command(&model, row(&model, &one), "layers.setAlternate"));
    app.drain();
    let count = steps(&app);
    call(&mut app, "ui.dialog.set", json!({"field": "wght.min", "value": "600"}));
    call(&mut app, "ui.dialog.confirm", json!({}));
    app.drain();
    assert_eq!(steps(&app), count + 1, "one undo step");
    assert_eq!((label(&app, &one).as_deref(), label(&app, &other).as_deref()), (Some("[600‹wg]"), Some("[600‹wg]")));

    // The editor opens on the layer's range. With another range the other master has no layer, so it gets one.
    let model = (*app.models.layers).clone();
    app.sent.push(super::edit_special("A", &[one.as_str()], super::Part::Alternate));
    app.drain();
    let opened = call(&mut app, "ui.dialog.inspect", json!({}));
    assert_eq!(opened["params"]["ranges"], json!({"wght": {"min": 600.0}}), "{opened}");
    call(&mut app, "ui.dialog.set", json!({"field": "wght.min", "value": "700"}));
    call(&mut app, "ui.dialog.set", json!({"field": "allMasters", "value": true}));
    let done = call(&mut app, "ui.dialog.confirm", json!({}));
    app.drain();
    assert_eq!(done["params"]["allMasters"], true);
    let of = |master: &str| app.models.layers.all.iter().filter(|r| r.master == master && r.bracket.as_deref() == Some("[700‹wg]")).count();
    assert_eq!((of("m01"), of("m02")), (1, 1), "a layer under the other master");

    app.status.clear();
    app.sent.extend(row_command(&model, row(&model, &one), "layers.setAlternate"));
    app.drain();
    assert!(app.status.is_empty(), "{}", app.status);
    assert_eq!((label(&app, &one), label(&app, &other)), (None, None), "unticked on both");

    // Intermediate leaves the master rows of the selection out.
    let mut model = (*app.models.layers).clone();
    model.selection = vec!["m01".into(), one.clone(), other.clone()];
    let msg = row_command(&model, row(&model, &one), "layers.setIntermediate");
    assert_eq!(msg, Some(super::edit_special("A", &[one.as_str(), other.as_str()], super::Part::Intermediate)));
}
