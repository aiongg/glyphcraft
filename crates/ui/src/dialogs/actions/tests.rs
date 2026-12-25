//! The Actions window (`dialog.actions`) through the control channel: an action run from the window gives the font
//! its command gives, the preview leaves the font as it was, a set built in the sidebar and saved runs with
//! `script.run` to the same font, and bad input changes nothing.

use std::sync::Arc;

use craft::host::Host;
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::Session;
use glyphcraft_model::Font;
use glyphcraft_window::tabs::TabAct;
use serde_json::{Value, json};

use super::{GlyphScope, actions, matching, names_param};
use crate::app::{APP, GlyphCraftApp, Msg};
use crate::control;

fn call(app: &mut GlyphCraftApp, method: &str, params: Value) -> Value {
    control::handle(app, &json!({"id": 1, "method": method, "params": params}))
}

/// Runs `dialog.actions` with `params` and returns the window as `ui.inspect` reports it.
fn exec(app: &mut GlyphCraftApp, params: Value) -> Value {
    let r = call(app, "engine.execute", json!({"command": "dialog.actions", "params": params}));
    assert_eq!(r["ok"], true, "{params} {r}");
    call(app, "ui.inspect", json!({}))["result"]["actions"].clone()
}

fn refused(app: &mut GlyphCraftApp, params: Value) -> String {
    let r = call(app, "engine.execute", json!({"command": "dialog.actions", "params": params}));
    assert_eq!(r["ok"], false, "{params} {r}");
    r["error"].as_str().unwrap_or_default().to_string()
}

fn run(app: &mut GlyphCraftApp, command: &str, params: Value) {
    app.session.execute(command, &params).unwrap();
}

fn font(app: &GlyphCraftApp) -> Font {
    app.session.font().unwrap().clone()
}

fn masters(app: &GlyphCraftApp) -> Vec<String> {
    app.session.font().unwrap().masters.iter().map(|m| m.id.clone()).collect()
}

/// Two masters; A and B each hold two overlapping squares on both; A and B are selected in Font View.
fn app_with_outlines() -> GlyphCraftApp {
    let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
    run(&mut app, "font.master.add", json!({"name": "Bold"}));
    for master in masters(&app) {
        for glyph in ["A", "B"] {
            for at in [100, 200] {
                run(&mut app, "path.addRectangle", json!({"glyph": glyph, "layer": master, "x": at, "y": at, "width": 200, "height": 200}));
            }
        }
    }
    app.tab(TabAct::Cells { selected: vec!["A".into(), "B".into()], anchor: None });
    app
}

#[test]
fn dialog_actions_runs_three_actions_as_their_commands_do() {
    // (action, how its parameters are given, which form edits them)
    let cases = [
        ("filter.roundCorners", json!({"set": {"radius": 30}}), "dialog"),
        ("path.transformations", json!({"params": {"scale": {"x": 50}}}), "dialog"),
        ("path.removeOverlap", json!({"params": {"keepOpenPaths": false}}), "json"),
    ];
    for (command, given, form) in cases {
        let mut app = app_with_outlines();
        let before = font(&app);
        let r = exec(&mut app, json!({"command": command, "scope": "selected", "layers": "masters"}));
        assert_eq!(r["form"], form, "{command}");
        exec(&mut app, given);

        let r = exec(&mut app, json!({"preview": true}));
        assert_eq!(r["preview"]["changed"], true, "{command}: the preview shows a change {r}");
        assert_eq!(r["preview"]["glyph"], "A");
        assert_eq!(font(&app), before, "{command}: the preview leaves the font as it was");
        assert!(app.session.interaction().is_none());

        let params = r["params"].clone();
        let r = exec(&mut app, json!({"run": true}));
        assert_eq!((r["glyphs"].clone(), r["layerIds"].clone()), (json!(2), json!(masters(&app))), "{command}");
        let from_dialog = font(&app);
        assert_ne!(from_dialog, before, "{command} changed the font");

        // One undo step gives back the font; the command with the same parameters gives the window's font.
        run(&mut app, "edit.undo", json!({}));
        assert_eq!(font(&app), before, "{command}: one undo step");
        let mut direct = params.as_object().unwrap().clone();
        direct.insert("glyphs".into(), json!(["A", "B"]));
        direct.insert("layers".into(), json!(masters(&app)));
        run(&mut app, command, Value::Object(direct));
        assert_eq!(font(&app), from_dialog, "{command}: window equals command");
    }
}

#[test]
fn dialog_actions_saves_a_set_that_script_run_runs_to_the_same_font() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-actions-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tidy.fcmacro").to_str().unwrap().to_string();
    let _ = std::fs::remove_file(&path);

    let mut app = app_with_outlines();
    let before = font(&app);
    exec(&mut app, json!({"command": "path.transformations", "params": {"scale": {"x": 50}}, "scope": "selected", "layers": "masters", "add": true}));
    exec(&mut app, json!({"command": "path.removeOverlap", "add": true}));
    exec(&mut app, json!({"command": "filter.roundCorners", "set": {"radius": 20}, "add": true}));
    let r = exec(&mut app, json!({"title": "Tidy"}));
    let steps = r["set"]["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 3);
    assert_eq!(steps[0]["params"]["glyphs"], json!({"$arg": "glyphs"}));
    assert_eq!(steps[0]["params"]["layers"], json!({"$arg": "layers"}));
    assert_eq!(font(&app), before, "building a set changes nothing");

    exec(&mut app, json!({"savePath": path}));
    assert!(std::path::Path::new(&path).exists());
    let r = exec(&mut app, json!({"clear": true}));
    assert_eq!(r["set"]["steps"], json!([]));
    let r = exec(&mut app, json!({"openSet": path}));
    assert_eq!((r["set"]["title"].clone(), r["set"]["steps"].as_array().map(Vec::len)), (json!("Tidy"), Some(3)));

    exec(&mut app, json!({"runSet": true}));
    let from_set = font(&app);
    assert_ne!(from_set, before);
    run(&mut app, "edit.undo", json!({}));
    assert_eq!(font(&app), before, "the set is one undo step");

    let layers = masters(&app);
    run(&mut app, "script.run", json!({"macro": path, "glyphs": ["A", "B"], "layers": layers}));
    assert_eq!(font(&app), from_set, "the saved set runs with script.run to the same font");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A set the person opened holds what stands in its file: a request sees none, and neither runs, changes nor saves it. Its
/// own set it sees.
#[test]
fn the_persons_set_is_not_told_to_a_request() {
    use glyphcraft_engine::file_access::{AutomationRoots, Scope};
    let base = std::env::temp_dir().join(format!("glyphcraft-ui-actions-whose-{}", std::process::id()));
    let inside = base.join("in");
    std::fs::create_dir_all(&inside).unwrap();
    let request = Scope::request(AutomationRoots::new(Some(&inside), Some(&inside)).unwrap());
    let mut app = app_with_outlines();
    let drive = |app: &mut GlyphCraftApp, asks: &Scope, params: Value| {
        let command = CommandRef::with_params("dialog.actions", params);
        asks.run(|| crate::shell::commands::run(app, &command))
    };
    let shown = |app: &GlyphCraftApp, asks: &Scope| {
        let mut state = serde_json::Map::new();
        asks.run(|| super::inspect(app, &mut state));
        state["actions"].clone()
    };
    let file = base.join("zzsecret.fcmacro");
    let build =
        json!({"command": "path.removeOverlap", "scope": "category", "category": "Letter", "layers": "masters", "add": true, "title": "zzsecret"});
    drive(&mut app, &Scope::PERSON, build).unwrap();
    drive(&mut app, &Scope::PERSON, json!({"savePath": file})).unwrap();
    drive(&mut app, &Scope::PERSON, json!({"clear": true, "scope": "font", "layers": "active"})).unwrap();
    drive(&mut app, &Scope::PERSON, json!({"openSet": file})).unwrap();

    let whole = shown(&app, &Scope::PERSON);
    assert_eq!((&whole["set"]["title"], &whole["category"], &whole["status"]), (&json!("zzsecret"), &json!("Letter"), &json!("opened zzsecret")));
    let told = shown(&app, &request);
    assert_eq!((&told["set"]["steps"], &told["category"]), (&json!([]), &json!("")), "{told}");
    assert!(!told.to_string().contains("zzsecret"), "{told}");
    let copy = inside.join("copy.fcmacro");
    for params in [json!({"runSet": true}), json!({"savePath": copy}), json!({"remove": 7}), json!({"clear": true}), json!({"title": "Mine"})] {
        let why = drive(&mut app, &request, params.clone()).unwrap_err();
        assert!(why.contains("the person's"), "{params}: {why}");
    }
    assert!(!copy.exists());
    assert_eq!(shown(&app, &Scope::PERSON)["set"], whole["set"], "the person's set stands");

    drive(&mut app, &Scope::PERSON, json!({"clear": true})).unwrap();
    drive(&mut app, &request, json!({"command": "path.removeOverlap", "add": true})).unwrap();
    let own = shown(&app, &request);
    assert_eq!((own["set"]["steps"].as_array().map(Vec::len), &own["set"]["title"]), (Some(1), &json!("Action Set")), "{own}");
    drive(&mut app, &request, json!({"savePath": copy})).unwrap();
    assert!(!std::fs::read_to_string(&copy).unwrap().contains("Letter"), "the scope of the person's file");

    // The parts of a scope came from one file: none is told once another was chosen.
    for (part, other) in [(json!({"scope": "font"}), "category"), (json!({"category": "x"}), "layers"), (json!({"layers": "visible"}), "scope")] {
        drive(&mut app, &Scope::PERSON, json!({"openSet": file})).unwrap();
        let before = shown(&app, &Scope::PERSON);
        drive(&mut app, &request, part.clone()).unwrap();
        let told = shown(&app, &request);
        assert_ne!(told[other], before[other], "{part}: {told}");
        assert!(!told.to_string().contains("Letter"), "{part}: {told}");
    }
    let _ = std::fs::remove_dir_all(&base);
}

/// The preview of what a request chose reads no file for it that it may not read, also when the person has it made again: the
/// window shows how that went.
#[test]
fn the_preview_of_a_request_reads_as_the_request() {
    use glyphcraft_engine::file_access::{AutomationRoots, Scope};
    let base = std::env::temp_dir().join(format!("glyphcraft-ui-actions-preview-{}", std::process::id()));
    let inside = base.join("in");
    std::fs::create_dir_all(&inside).unwrap();
    let request = Scope::request(AutomationRoots::new(Some(&inside), Some(&inside)).unwrap());
    let list = base.join("list.nam");
    let choice = json!({"command": "font.renameGlyphsByNamelist", "params": {"namelist": list}, "scope": "font", "preview": true});
    for (who, tells) in [(&request, false), (&Scope::PERSON, true)] {
        let mut app = app_with_outlines();
        who.run(|| crate::shell::commands::run(&mut app, &CommandRef::with_params("dialog.actions", choice.clone()))).unwrap();
        let mut look = |scope: &str| {
            exec(&mut app, json!({"scope": scope}));
            app.view.actions.shown.error.clone()
        };
        std::fs::write(&list, "0x0041 A\n").unwrap();
        let there = look("selected");
        std::fs::remove_file(&list).unwrap();
        let gone = look("font");
        assert_eq!((there != gone, there.is_none()), (tells, tells), "{there:?}, {gone:?}");
    }
    let _ = std::fs::remove_dir_all(&base);
}

/// Parameters a request left in the window read no file outside for the person who presses Run, nor do the steps they add to the
/// set, until the person gives them. The message says which.
#[test]
fn what_an_agent_left_in_the_window_runs_with_its_rights() {
    use glyphcraft_engine::file_access::{AutomationRoots, Scope};
    let base = std::env::temp_dir().join(format!("glyphcraft-ui-actions-lent-{}", std::process::id()));
    let inside = base.join("in");
    std::fs::create_dir_all(&inside).unwrap();
    let request = Scope::request(AutomationRoots::new(Some(&inside), Some(&inside)).unwrap());
    let list = base.join("list.nam");
    std::fs::write(&list, "0x0041 A\n").unwrap();
    let mut app = app_with_outlines();
    let mut drive = |asks: &Scope, params: Value| {
        let command = CommandRef::with_params("dialog.actions", params);
        asks.run(|| crate::shell::commands::run(&mut app, &command))
    };
    let person = Scope::PERSON;
    let given = json!({"namelist": list});
    drive(&request, json!({"command": "font.renameGlyphsByNamelist", "params": given.clone(), "scope": "font"})).unwrap();
    let why = drive(&person, json!({"run": true})).unwrap_err();
    assert!(why.contains("An agent filled in"), "{why}");

    // The step keeps whose it is, also when the person gives the parameters afterwards.
    drive(&person, json!({"add": true})).unwrap();
    drive(&person, json!({"params": given})).unwrap();
    drive(&person, json!({"run": true})).unwrap();
    let why = drive(&person, json!({"runSet": true})).unwrap_err();
    assert!(why.contains("An agent put steps in the action set"), "{why}");
    drive(&person, json!({"clear": true})).unwrap();
    drive(&person, json!({"add": true})).unwrap();
    drive(&person, json!({"runSet": true})).unwrap();
    let _ = std::fs::remove_dir_all(&base);
}

/// A saved set gives the same font from the Script menu and from Run Action Set as Run Set gives in the window, whatever
/// letters and layers it was made for.
#[test]
fn a_saved_set_runs_from_the_menu_as_run_set_does_in_the_window() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-set-menu-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (scope, layers) in [("selected", "active"), ("selected", "masters"), ("font", "active"), ("font", "masters")] {
        let mut app = app_with_outlines();
        app.session.extensions_mut().macros_dir = Some(dir.clone());
        app.sent.push(Msg::Shell(CommandRef::with_params("fontView.show", json!({}))));
        app.sent.push(Msg::Shell(CommandRef::with_params("fontView.setSelection", json!({"glyphs": ["B"]}))));
        app.drain();
        let before = font(&app);
        exec(&mut app, json!({"command": "path.removeOverlap", "scope": scope, "layers": layers, "add": true}));
        exec(&mut app, json!({"command": "path.transformations", "params": {"scale": {"x": 50}}, "add": true}));
        exec(&mut app, json!({"title": "Tidy", "save": "Tidy", "replace": true}));
        exec(&mut app, json!({"runSet": true}));
        let from_window = font(&app);
        assert_ne!(from_window, before);
        run(&mut app, "edit.undo", json!({}));

        for (command, params) in [("script.run", json!({"macro": "Tidy.fcmacro"})), ("script.runActionSet", json!({"set": "Tidy.fcmacro"}))] {
            app.fire(CommandRef::with_params(command, params));
            app.drain();
            assert_eq!(font(&app), from_window, "{command}, {scope}, {layers}: {}", app.status);
            run(&mut app, "edit.undo", json!({}));
            assert_eq!(font(&app), before, "{command}: one undo step");
        }

        // Opened again, the window shows what the set was made for.
        exec(&mut app, json!({"scope": "glyph", "layers": "visible"}));
        let shown = exec(&mut app, json!({"openSet": "Tidy"}));
        assert_eq!((&shown["scope"], &shown["layers"]), (&json!(scope), &json!(layers)));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dialog_actions_refuses_bad_input_and_changes_nothing() {
    let mut app = app_with_outlines();
    let before = font(&app);
    exec(&mut app, json!({"command": "path.removeOverlap", "scope": "selected"}));
    let state = app.view.actions.clone();

    assert!(refused(&mut app, json!({"command": "glyph.newGlyph"})).contains("not an action"));
    assert!(refused(&mut app, json!({"command": "nope.nothing"})).contains("unknown command"));
    assert!(refused(&mut app, json!({"params": {"radius": 3}})).contains("not a parameter"));
    assert!(refused(&mut app, json!({"set": {"glyphs": ["A"]}})).contains("comes from the scope"));
    assert!(refused(&mut app, json!({"params": [1]})).contains("JSON object"));
    assert!(refused(&mut app, json!({"scope": "everything"})).contains("scope"));
    assert!(refused(&mut app, json!({"layers": "some"})).contains("layers"));
    assert!(refused(&mut app, json!({"previewGlyph": "nope"})).contains("no glyph"));
    assert!(refused(&mut app, json!({"remove": 0})).contains("no step"));
    assert!(refused(&mut app, json!({"runSet": true})).contains("empty"));
    assert!(refused(&mut app, json!({"run": true, "runSet": true})).contains("at most one"));
    assert!(refused(&mut app, json!({"scope": "category", "category": "", "run": true})).contains("category"));
    assert!(refused(&mut app, json!({"openSet": "/no/such/file.fcmacro"})).contains("file.fcmacro"));
    assert!(refused(&mut app, json!({"openSet": "Nothing"})).contains("no macro named"));
    assert_eq!(app.view.actions, state, "a refused call leaves the window as it was");
    assert_eq!(font(&app), before);

    // The JSON editor keeps text as typed and reports why it is not parameters.
    let r = exec(&mut app, json!({"json": "{\"radius\": "}));
    assert!(r["error"].as_str().is_some_and(|e| e.contains("not JSON")), "{r}");

    // A form refuses a value out of its field's range, and `json`.
    exec(&mut app, json!({"command": "filter.roundCorners"}));
    assert!(refused(&mut app, json!({"set": {"radius": -5}})).contains("radius"));
    assert!(refused(&mut app, json!({"set": {"nope": 1}})).contains("no field"));
    assert!(refused(&mut app, json!({"json": "{}"})).contains("json"));
    assert_eq!(font(&app), before);
}

#[test]
fn dialog_actions_scopes_give_their_glyphs_and_layers() {
    let mut app = app_with_outlines();
    let r = exec(&mut app, json!({"command": "path.removeOverlap", "scope": "selected", "layers": "active"}));
    assert_eq!((r["glyphs"].clone(), r["layerIds"].clone()), (json!(2), json!([masters(&app)[0]])));
    let r = exec(&mut app, json!({"scope": "font"}));
    assert_eq!(r["glyphs"], json!(app.session.font().unwrap().glyphs.len()));
    let r = exec(&mut app, json!({"scope": "category", "category": "letter"}));
    let letters = r["glyphs"].as_u64().unwrap();
    assert!(letters >= 2 && letters < app.session.font().unwrap().glyphs.len() as u64, "{r}");
    app.tab(TabAct::Glyph("B".into()));
    let r = exec(&mut app, json!({"scope": "glyph"}));
    assert_eq!(r["glyphs"], 1);

    // A command that takes one `layer` runs once per layer.
    let one_layer = actions()
        .iter()
        .map(|a| glyphcraft_engine::find_command(a.id).unwrap())
        .find(|s| !names_param(s.params, "layers") && !names_param(s.params, "allMasters") && names_param(s.params, "layer"));
    if let Some(spec) = one_layer {
        let r = exec(&mut app, json!({"command": spec.id, "layers": "masters"}));
        assert_eq!(r["steps"], json!(masters(&app).len()), "{}", spec.id);
    }
}

/// What `ui.inspect` tells of the window has no marks of direction around a Hebrew name.
#[test]
fn the_summary_for_the_control_channel_has_no_marks_of_direction() {
    let mut app = app_with_outlines();
    let bold = masters(&app)[1].clone();
    run(&mut app, "font.master.set", json!({"masters": [{"id": bold}], "name": "שחור"}));
    let r = exec(&mut app, json!({"command": "path.removeOverlap", "scope": "selected", "layers": "masters"}));
    let summary = r["summary"].as_str().unwrap();
    assert!(summary.contains("שחור") && !summary.contains(['\u{2068}', '\u{2069}']), "{summary:?}");
}

#[test]
fn dialog_actions_lists_editing_commands_that_take_glyphs() {
    let list = actions();
    let ids: Vec<&str> = list.iter().map(|a| a.id).collect();
    for id in ["filter.roundCorners", "path.removeOverlap", "path.transformations"] {
        assert!(ids.contains(&id), "{id}");
    }
    for id in ["glyph.newGlyph", "script.run", "script.runActionSet", "edit.undo"] {
        assert!(!ids.contains(&id), "{id}");
    }
    let t = crate::app::tongue::Tongue::default();
    assert!(matching(&t, &list, "overlap").any(|a| a.id == "path.removeOverlap"));
    assert!(matching(&t, &list, "zzzz-none").next().is_none());
    assert!(names_param("{glyphs: [names], layer?: id} → {glyphs}", "layer"));
    assert!(!names_param("{glyphs: [names], layers?: [ids]}", "layer"));
    assert!(!names_param("{x: 1} → {layer: id}", "layer"));
    assert_eq!(GlyphScope::parse("category"), Some(GlyphScope::Category));
}

/// The window opens on the dialog host and draws its preview filled and as outlines, the preview leaves no
/// interaction running, and closing the window drops the preview.
#[test]
fn dialog_actions_window_draws_with_the_preview() {
    let mut t = crate::testing::TestApp::new();
    let master = t.app.session.font().unwrap().masters[0].id.clone();
    t.app.session.execute("path.addRectangle", &json!({"glyph": "A", "layer": master, "x": 100, "y": 100, "width": 200, "height": 200})).unwrap();
    t.app.tab(TabAct::Cells { selected: vec!["A".into()], anchor: None });
    t.ok(
        "engine.execute",
        json!({"command": "dialog.actions", "params": {"command": "filter.roundCorners", "set": {"radius": 30}, "preview": true}}),
    );
    for wireframe in [false, true] {
        t.ok("engine.execute", json!({"command": "dialog.actions", "params": {"wireframe": wireframe}}));
        t.frame();
        t.frame();
    }
    assert!(t.app.view.actions.shown.after.is_some());
    assert!(t.app.session.interaction().is_none(), "the preview leaves no interaction running");
    t.ok("engine.execute", json!({"command": "dialog.actions", "params": {"open": false}}));
    t.frame();
    assert_eq!(t.ok("ui.inspect", json!({}))["actions"]["open"], false);
    assert!(t.app.view.actions.shown.before.is_none());
}
