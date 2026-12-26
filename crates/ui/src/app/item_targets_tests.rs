//! The menu items that take one thing of the edited glyph, or something of the font: what they wait for, what they take,
//! and what their dialogs do.

use std::sync::Arc;

use craft::host::Host;
use craft::menu::{Item as MenuItem, Node};
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Node as FontNode, NodeKind, Path, Shape, guide_data};
use glyphcraft_tools::{GuideRef, GuideScope, Item, Selection};
use serde_json::{Value, json};

use crate::app::{APP, GlyphCraftApp, Msg, ViewMsg};
use crate::canvas::images::drop::picked;
use crate::control;

fn call(app: &mut GlyphCraftApp, method: &str, params: Value) -> Value {
    control::dispatch(app, method, &params).unwrap_or_else(|e| panic!("{method}: {e}"))
}

/// Glyph A in the edit view with two squares, 200 and 300 units wide, an open path of three nodes and a level guide.
fn app() -> GlyphCraftApp {
    let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
    let mut run = |id: &str, params: Value| app.session.execute(id, &params).unwrap_or_else(|e| panic!("{id}: {e}"));
    run("path.addRectangle", json!({"glyph": "A", "x": 100, "y": 100, "width": 200, "height": 200}));
    run("path.addRectangle", json!({"glyph": "A", "x": 400, "y": 100, "width": 300, "height": 300}));
    let nodes = json!([{"x": 0, "y": 500}, {"x": 100, "y": 700}, {"x": 200, "y": 500}]);
    run("path.addPath", json!({"glyph": "A", "nodes": nodes, "closed": false}));
    run("guide.add", json!({"glyph": "A", "x": 0, "y": 200, "angle": 0}));
    app.sent.push(Msg::View(ViewMsg::SelectGlyph("A".into())));
    app.drain();
    app
}

fn choose(app: &mut GlyphCraftApp, items: impl IntoIterator<Item = Item>) {
    app.select(Selection::from_items(items));
    app.status.clear();
    app.drain();
}

fn nodes(list: &[(usize, usize)]) -> Vec<Item> {
    list.iter().map(|&(s, n)| Item::Point(s, n)).collect()
}

fn guide() -> Vec<Item> {
    vec![Item::Guide(GuideRef { scope: GuideScope::Local, index: 0 })]
}

fn path(app: &GlyphCraftApp, shape: usize) -> Path {
    match &app.session.font().unwrap().glyph("A").unwrap().layers[0].shapes[shape] {
        Shape::Path(p) => p.clone(),
        _ => panic!("shape {shape} is not a path"),
    }
}

fn find<'a>(list: &'a [Node], id: &str) -> Vec<&'a MenuItem> {
    list.iter()
        .flat_map(|node| match node {
            Node::Item(item) if item.command.id == id => vec![item],
            Node::Submenu { children, .. } => find(children, id),
            _ => Vec::new(),
        })
        .collect()
}

/// The menu bar rows that run `id`.
fn rows<'a>(app: &'a GlyphCraftApp, id: &str) -> Vec<&'a MenuItem> {
    app.catalog.menu.menus.iter().flat_map(|menu| find(&menu.children, id)).collect()
}

/// In English too the drawn menus write a reason as a message of the window; the control channel keeps the engine's words.
#[test]
fn a_drawn_row_says_its_reason_with_a_capital() {
    let mut app = app();
    choose(&mut app, Vec::new());
    app.catalog.speak(&app.tongue);
    let tips = |bar: &craft::menu::MenuBar| -> Vec<Option<String>> {
        bar.menus.iter().flat_map(|menu| find(&menu.children, "path.slideNode")).map(|row| row.tooltip.clone()).collect()
    };
    let (raw, drawn) = (tips(&app.catalog.menu), tips(app.catalog.drawn_menu()));
    assert!(!raw.is_empty());
    assert!(raw.iter().all(|tip| tip.as_deref() == Some("select one node first")), "{raw:?}");
    assert!(drawn.len() == raw.len() && drawn.iter().all(|tip| tip.as_deref() == Some("Select one node first")), "{drawn:?}");
}

/// Each item is greyed out with what to select until the selection fits, and firing it then says the same.
#[test]
fn an_item_waits_for_the_selection_it_can_take() {
    let edge = nodes(&[(0, 0), (0, 1)]);
    let square = nodes(&[(0, 0), (0, 1), (0, 2), (0, 3)]);
    let open = nodes(&[(2, 0), (2, 1), (2, 2)]);
    let everything: Vec<Item> = [square.clone(), nodes(&[(1, 0), (1, 1), (1, 2), (1, 3)]), open.clone()].concat();
    // The item, a selection it takes, one it does not take, and the reason.
    let table = [
        ("path.makeInkTrap", edge.clone(), nodes(&[(2, 0)]), "select a corner node first"),
        ("path.loopCorner", edge.clone(), nodes(&[(2, 0)]), "select a corner node first"),
        ("path.setServantNode", edge.clone(), guide(), "select nodes first"),
        ("path.makeParallel", square.clone(), edge.clone(), "select the four end nodes of two straight segments first"),
        (
            "path.makeParallel",
            nodes(&[(0, 0), (0, 1), (1, 1), (1, 2)]),
            everything.clone(),
            "select the four end nodes of two straight segments first",
        ),
        ("path.slideNode", nodes(&[(0, 0)]), edge.clone(), "select one node first"),
        ("path.insertNodeAt", edge.clone(), square.clone(), "select one segment first"),
        ("path.replaceWithCorner", edge.clone(), everything.clone(), "select one segment of a path, or a whole open path first"),
        ("path.replaceWithCorner", open.clone(), Vec::new(), "select one segment of a path, or a whole open path first"),
        ("path.nameContour", edge.clone(), everything.clone(), "select one contour first"),
        ("path.scaleToSameSize", everything.clone(), edge.clone(), "select one or more whole paths first"),
        ("guide.setThickness", guide(), edge.clone(), "select one guide first"),
        ("guide.addMarkers", guide(), edge, "select one guide first"),
    ];
    let mut app = app();
    for (id, fits, wrong, why) in table {
        choose(&mut app, wrong);
        for row in rows(&app, id) {
            assert_eq!((row.enabled, row.tooltip.as_deref()), (false, Some(why)), "{id}");
        }
        app.fire(CommandRef::new(id));
        assert!(app.status.ends_with(why) && !app.status.contains(id), "{id}: {}", app.status);
        assert!(app.dialogs.open.is_none(), "{id} opened a dialog");
        choose(&mut app, fits);
        assert!(!rows(&app, id).is_empty() && rows(&app, id).iter().all(|row| row.enabled), "{id} takes its selection");
    }
}

/// Set Status, Autotrace Image and the bitmap items wait for what the font has to have.
#[test]
fn an_item_waits_for_what_the_font_lacks() {
    let mut app = app();
    for (id, word) in [
        ("glyph.setStatus", "statuses"),
        ("glyph.autotraceImage", "image"),
        ("bitmap.regenerateGlyphs", "strikes"),
        ("bitmap.removeGlyphs", "strikes"),
    ] {
        let row = rows(&app, id);
        assert!(!row[0].enabled && row[0].tooltip.as_deref().is_some_and(|why| why.contains(word)), "{id}: {:?}", row[0].tooltip);
    }
    app.session.execute("bitmap.setStrikes", &json!({"add": [{"ppem": 12}]})).unwrap();
    app.session.execute("font.setStatusDefinitions", &json!({"statuses": [{"code": 3, "name": "Final", "color": [0, 1, 0]}]})).unwrap();
    app.drain();
    for id in ["glyph.setStatus", "bitmap.regenerateGlyphs", "bitmap.removeGlyphs"] {
        assert!(rows(&app, id)[0].enabled, "{id}");
    }
}

/// Same Width and Same Height are two rows, and each scales the selected paths in its direction.
#[test]
fn same_width_and_same_height_are_rows_of_their_own() {
    let mut app = app();
    choose(&mut app, nodes(&[(0, 0), (0, 1), (0, 2), (0, 3), (1, 0), (1, 1), (1, 2), (1, 3)]));
    let labels: Vec<&str> = rows(&app, "path.scaleToSameSize").iter().map(|row| row.label.as_str()).collect();
    assert_eq!(labels, ["Same Width", "Same Height"]);
    let width = rows(&app, "path.scaleToSameSize")[0].command.clone();
    app.fire(width);
    app.drain();
    let xs: Vec<f64> = path(&app, 0).nodes.iter().map(|n| n.x).collect();
    let extent = xs.iter().copied().fold(f64::MIN, f64::max) - xs.iter().copied().fold(f64::MAX, f64::min);
    assert_eq!(extent, 300.0, "{}", app.status);
    assert_eq!(rows(&app, "path.setServantNode").len(), 4, "one row per direction, and none");
}

/// Fires `id` on `items`, sets `fields` in its dialog and confirms.
fn answer(app: &mut GlyphCraftApp, id: &str, items: Vec<Item>, fields: &[(&str, Value)]) {
    choose(app, items);
    app.fire(CommandRef::new(id));
    let shown = call(app, "ui.dialog.inspect", json!({}));
    assert_eq!((&shown["open"], &shown["error"]), (&json!(true), &Value::Null), "{id}: {} {shown}", app.status);
    for (field, value) in fields {
        call(app, "ui.dialog.set", json!({"field": field, "value": value}));
    }
    call(app, "ui.dialog.confirm", json!({}));
    app.drain();
}

/// The dialogs of the Path menu act on the selected node, segment, contour and guide.
#[test]
fn the_path_dialogs_act_on_the_selection() {
    let mut app = app();
    let edge = || nodes(&[(0, 0), (0, 1)]);
    answer(&mut app, "path.nameContour", edge(), &[("name", json!("bowl"))]);
    choose(&mut app, edge());
    app.fire(CommandRef::new("path.nameContour"));
    assert_eq!(call(&mut app, "ui.dialog.inspect", json!({}))["params"]["name"], "bowl", "it opens on the present name");
    call(&mut app, "ui.dialog.cancel", json!({}));

    let before = path(&app, 0);
    answer(&mut app, "path.slideNode", nodes(&[(0, 0)]), &[("distance", json!(25))]);
    let (from, to) = (before.nodes[0].point(), path(&app, 0).nodes[0].point());
    assert!((from.distance(to) - 25.0).abs() < 0.01, "the node slid from {from:?} to {to:?}");

    answer(&mut app, "path.insertNodeAt", edge(), &[]);
    assert_eq!(path(&app, 0).nodes.len(), 5, "it opens on the middle of the segment, where a node fits");

    let guide_now = |app: &GlyphCraftApp| app.session.font().unwrap().glyph("A").unwrap().layers[0].info.guides[0].clone();
    answer(&mut app, "guide.setThickness", guide(), &[("thickness", json!(40))]);
    assert_eq!(guide_data::thickness(&guide_now(&app)), Some(40.0));
    answer(&mut app, "guide.addMarkers", guide(), &[]);
    assert!(!guide_data::markers(&guide_now(&app)).is_empty(), "markers where the guide crosses the squares");
    answer(&mut app, "guide.addMarkers", guide(), &[("place", json!("clear"))]);
    assert!(guide_data::markers(&guide_now(&app)).is_empty());
}

/// The dialogs of the Glyph and Filter menus act on the edited glyph; a failed expression names no parameter or command.
#[test]
fn the_glyph_dialogs_act_on_the_edited_glyph() {
    let mut app = app();
    app.session.execute("font.setStatusDefinitions", &json!({"statuses": [{"code": 3, "name": "Final", "color": [0, 1, 0]}]})).unwrap();
    let status = |app: &GlyphCraftApp| glyphcraft_engine::cmd::status::stored_status(app.session.font().unwrap(), "A");
    answer(&mut app, "glyph.setStatus", Vec::new(), &[("status", json!("3"))]);
    assert_eq!(status(&app), Some(3));
    answer(&mut app, "glyph.setStatus", Vec::new(), &[("status", json!("none"))]);
    assert_eq!(status(&app), None);

    let x = path(&app, 0).nodes[0].x;
    answer(&mut app, "filter.nonLinearTransform", Vec::new(), &[("x", json!("x + 10"))]);
    assert_eq!(path(&app, 0).nodes[0].x, x + 10.0);

    answer(&mut app, "glyph.addSmallCaps", Vec::new(), &[]);
    assert!(app.session.font().unwrap().glyph("a.sc").is_some(), "{}", app.status);
    answer(&mut app, "glyph.addSubSuperscripts", Vec::new(), &[("kind", json!("subs"))]);
    assert!(app.session.font().unwrap().glyph("A.subs").is_some(), "{}", app.status);
}

/// Files of outlines go to the window Import Outlines, one for the open glyph too. Targets that were given stay.
#[test]
fn chosen_outlines_show_before_they_are_added() {
    let mut app = app();
    let import = |params: Value| CommandRef::with_params("file.importOutlines", params);
    let window = |files: Value| CommandRef::with_params("dialog.importOutlines", json!({ "files": files }));
    for files in [json!(["/x/K-logo.svg"]), json!(["/x/A.svg", "/x/B.pdf"])] {
        assert_eq!(picked(&app, import(json!({ "files": files }))), window(files));
    }
    let layer = app.session.font().unwrap().masters[0].id.clone();
    for given in [json!({"files": ["/x/K-logo.svg"], "glyphs": ["B"]}), json!({"files": ["/x/A.svg"], "layer": layer})] {
        assert_eq!(picked(&app, import(given.clone())), import(given));
    }

    app.sent.push(Msg::Shell(CommandRef::new("fontView.show")));
    app.sent.push(Msg::Shell(CommandRef::with_params("fontView.setSelection", json!({"glyphs": ["A"]}))));
    app.drain();
    assert_eq!(picked(&app, import(json!({"files": ["/x/K-logo.svg"]}))), window(json!(["/x/K-logo.svg"])));
}

/// Files chosen for Add Image… go on the edited glyph when it is one, and by their names when there are several; in Font
/// View one file goes on every selected glyph.
#[test]
fn chosen_images_get_their_glyphs() {
    let mut app = app();
    let file = |name: &str| std::env::temp_dir().join(name).to_string_lossy().into_owned();
    let add = |files: Vec<String>| CommandRef::with_params("glyph.addImage", json!({"files": files}));
    let one = picked(&app, add(vec![file("x.png")]));
    assert_eq!(one.params["glyphs"], json!(["A"]));
    let several = picked(&app, add(vec![file("A.png"), file("B.png")]));
    assert!(several.params.get("glyphs").is_none() && several.params["layer"].is_string(), "{:?}", several.params);

    app.sent.push(Msg::Shell(CommandRef::new("fontView.show")));
    app.sent.push(Msg::Shell(CommandRef::with_params("fontView.setSelection", json!({"glyphs": ["A", "B"]}))));
    app.drain();
    let selected = picked(&app, add(vec![file("x.png")]));
    assert_eq!(selected.params["glyphs"], json!(["A", "B"]));
}

/// Path › Curves › Balance Handles waits for a curve segment and gives its two handles one length.
#[test]
fn balance_handles_is_in_the_path_menu() {
    let mut app = app();
    app.session
        .edit("a curve", |font| {
            let node = FontNode::new;
            let nodes = vec![
                node(0.0, 0.0, NodeKind::Line),
                node(0.0, 90.0, NodeKind::OffCurve),
                node(300.0, 210.0, NodeKind::OffCurve),
                node(300.0, 0.0, NodeKind::Curve),
            ];
            for layer in &mut font.glyph_mut("A")?.layers {
                layer.shapes = vec![Shape::Path(Path::new(true, nodes.clone()))];
            }
            Ok(())
        })
        .unwrap();
    let id = "fitCurve.balanceHandles";
    choose(&mut app, nodes(&[(0, 0)]));
    assert!(rows(&app, id).iter().all(|row| !row.enabled && row.tooltip.as_deref() == Some("select a curve segment first")));
    choose(&mut app, nodes(&[(0, 1)]));
    assert!(!rows(&app, id).is_empty() && rows(&app, id).iter().all(|row| row.enabled));
    app.fire(CommandRef::new(id));
    app.drain();
    let curve = path(&app, 0);
    let y = |n: usize| curve.nodes[n].y;
    assert_eq!((y(1), y(2)), (150.0, 150.0), "{}", app.status);
}

/// The keys of Fit Curve, and its rows in Search, give their step, the selected segment and the range its panel shows.
#[test]
fn each_key_of_fit_curve_gives_its_step() {
    let mut app = app();
    app.session
        .edit("a quarter of a circle", |font| {
            let node = FontNode::new;
            let nodes = vec![
                node(100.0, 0.0, NodeKind::Line),
                node(100.0, 60.0, NodeKind::OffCurve),
                node(60.0, 100.0, NodeKind::OffCurve),
                node(0.0, 100.0, NodeKind::Curve),
            ];
            for layer in &mut font.glyph_mut("A")?.layers {
                layer.shapes = vec![Shape::Path(Path::new(false, nodes.clone()))];
            }
            Ok(())
        })
        .unwrap();
    let id = "fitCurve.applyStep";
    let step = |n: u64| CommandRef::with_params(id, json!({ "step": n }));
    let handles = |app: &GlyphCraftApp| (path(app, 0).nodes[1].y, path(app, 0).nodes[2].x);
    choose(&mut app, []);
    app.fire(step(8));
    app.drain();
    assert_eq!(handles(&app), (60.0, 60.0));
    assert_eq!(app.status, "Fit Curve: select a curve segment first");
    for (command, percent) in [(CommandRef::new(id), 48.0), (step(8), 74.0)] {
        choose(&mut app, nodes(&[(0, 1)]));
        app.fire(command);
        app.drain();
        assert_eq!(handles(&app), (percent, percent), "{}", app.status);
    }
    let mac = cfg!(target_os = "macos");
    for (key, percent) in [("1", 48.0), ("3", 55.0), ("8", 74.0)] {
        choose(&mut app, nodes(&[(0, 1)]));
        let reply = call(&mut app, "ui.key", json!({"key": key, "ctrl": mac, "cmd": !mac, "alt": true, "shift": !mac}));
        assert_eq!(reply["command"], id, "{key}");
        assert_eq!(handles(&app), (percent, percent), "{key}: {}", app.status);
    }
}
