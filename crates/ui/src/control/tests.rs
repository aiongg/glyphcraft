use std::io::{BufRead, BufReader, Write};
use std::sync::Arc;

use craft::host::Host;
use glyphcraft_engine::Session;
use serde_json::{Value, json};

use super::handle;
use crate::app::{APP, GlyphCraftApp, Msg};
use crate::testing::TestApp;

/// Engine commands, the documents, the menus, refused requests and the methods of later packages, as an agent
/// sees them.
#[test]
fn the_control_protocol_drives_the_app() {
    let mut t = TestApp::new();
    let made = t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "agent"}}));
    assert_eq!(made["name"], "agent");
    assert_eq!(t.ok("document.inspect", json!({}))["documents"][0]["undo"], json!(["New Glyph"]));
    let commands = t.ok("engine.commands", json!({}));
    let shell: usize = crate::shell::commands::MODULES.iter().map(|m| m.commands.len()).sum();
    // `tool.select` is a shell command and the Select tool's command: listed once.
    let tools = glyphcraft_tools::tool::TOOLS.iter().filter(|t| crate::shell::commands::find(&format!("tool.{}", t.id)).is_none()).count();
    assert_eq!(tools + 1, glyphcraft_tools::tool::TOOLS.len());
    let expected = glyphcraft_engine::command_specs().len() + shell + tools;
    assert_eq!(commands["commands"].as_array().map(Vec::len), Some(expected));

    let menus = t.ok("ui.menu.list", json!({}));
    let menus = menus.as_array().cloned().unwrap_or_default();
    assert!(menus.len() >= 4, "{menus:?}");
    assert_eq!(menus[0]["title"], "File");
    let items: Vec<&Value> = menus.iter().flat_map(|m| m["items"].as_array().into_iter().flatten()).collect();
    assert!(items.iter().any(|i| i["command"] == "edit.undo"), "Undo is in a menu");
    let silent: Vec<&&Value> = items.iter().filter(|i| i["enabled"] != true && !i["disabled_reason"].is_string()).collect();
    assert!(silent.is_empty(), "a greyed item says why: {silent:?}");

    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    assert!(t.ok("document.inspect", json!({}))["documents"][0]["undo"].as_array().is_some_and(Vec::is_empty), "the menu undid New Glyph");
    assert!(t.error("ui.menu.invoke", json!({"command": "glyph.newGlyph.nope"})).contains("not a menu item"));

    // A tool's command makes the tool current.
    t.ok("engine.execute", json!({"command": "tool.draw"}));
    assert_eq!(t.ok("ui.inspect", json!({}))["tool"], "draw");

    for bad in [
        json!({"method": "nope"}),
        json!({"id": 2}),
        json!({"method": 5}),
        json!({"method": "engine.execute"}),
        json!({"method": "engine.execute", "params": {"command": "no.such"}}),
        json!({"method": "ui.render", "params": [1]}),
        json!([]),
        json!("x"),
    ] {
        let reply = handle(&mut t.app, &bad);
        assert_eq!(reply["ok"], false, "{bad}");
        assert!(reply["error"].as_str().is_some_and(|e| !e.is_empty()), "{bad}: {reply}");
    }
    assert_eq!(handle(&mut t.app, &json!({"id": 9, "method": "nope"}))["id"], 9, "the reply carries the request's id");

    // Methods of packages not built yet say which package brings them.
    for &(method, package) in super::LATER {
        let error = t.error(method, json!({}));
        assert!(error.contains("not built yet") && error.contains(package), "{method}: {error}");
    }
    assert!(t.error("ui.click", json!({"id": "ok"})).contains("no dialog is open"), "a dialog control press needs an open dialog");

    // Every method of the protocol the skeleton answers is in the table.
    let methods = t.ok("control.methods", json!({}));
    for method in [
        "engine.execute",
        "engine.commands",
        "document.inspect",
        "ui.inspect",
        "ui.set",
        "ui.render",
        "ui.resize",
        "ui.focus",
        "ui.click",
        "ui.drag",
        "ui.move",
        "ui.wheel",
        "ui.menu.list",
        "ui.menu.invoke",
    ] {
        assert!(methods["methods"].as_array().is_some_and(|m| m.contains(&json!(method))), "{method}");
    }
}

/// `ui.menu.invoke` plays a click: a filter with a dialog opens it on the shown glyph instead of running, and Close
/// with unsaved work asks about it instead of failing.
#[test]
fn a_menu_invoke_is_a_click() {
    let mut t = TestApp::new();
    t.ok("engine.execute", json!({"command": "path.addRectangle", "params": {"glyph": "A", "x": 100, "y": 100, "width": 200, "height": 200}}));
    t.app.sent.push(Msg::View(crate::app::ViewMsg::SelectGlyph("A".into())));
    t.frame();
    let undo = t.ok("document.inspect", json!({}))["documents"][0]["undo"].clone();
    assert_eq!(t.ok("ui.menu.invoke", json!({"command": "filter.roundCorners"})), json!({"dialog": "dialog.filterRoundCorners"}));
    assert_eq!(t.ok("ui.dialog.inspect", json!({}))["dialog"], "dialog.filterRoundCorners");
    assert_eq!(t.ok("document.inspect", json!({}))["documents"][0]["undo"], undo, "the filter did not run");
    t.ok("ui.dialog.cancel", json!({}));

    assert!(t.ok("ui.menu.invoke", json!({"command": "file.close"})).is_null());
    assert!(t.app.closing.is_open(), "Close asks about the unsaved square");
    assert_eq!(t.app.session.documents().len(), 1, "the document stays open");
}

/// `ui.render` draws filled glyphs without a window, the same bytes each time; a headless app cannot screenshot.
#[test]
fn ui_render_draws_glyph_pixels_and_a_headless_app_has_no_screenshot() {
    let mut t = TestApp::new();
    t.ok(
        "engine.execute",
        json!({"command": "path.addPath", "params": {"glyph": "A", "nodes": [{"x": 60, "y": 0}, {"x": 560, "y": 0}, {"x": 310, "y": 700}]}}),
    );
    let first = t.ok("ui.render", json!({"glyphs": ["A"], "size": 100}));
    assert_eq!((first["width"].as_u64(), first["height"].as_u64()), (Some(76), Some(116)), "{first}");
    assert_eq!(t.ok("ui.render", json!({"glyphs": ["A"], "size": 100}))["png"], first["png"], "the same bytes twice");
    assert_eq!(t.ok("ui.render", json!({"text": "AB", "scale": 0.1}))["glyphs"], json!(["A", "B"]));
    t.app.sent.push(Msg::View(crate::app::ViewMsg::SelectGlyph("A".into())));
    t.frame();
    assert_eq!(t.ok("ui.render", json!({}))["glyphs"], json!(["A"]), "nothing named: the shown glyph");
    // A headless agent's render of the same request is the same image.
    t.ok("engine.execute", json!({"command": "font.instance.add", "params": {"styleName": "Bold"}}));
    let args = json!({"glyphs": ["A"], "instance": 0, "showNodes": true});
    let (command, params) = glyphcraft_engine::cmd::preview_line::request(args.as_object().unwrap());
    let headless = t.app.session.query(command, &params).unwrap();
    assert_eq!(t.ok("ui.render", args)["png"], headless["png"]);
    for bad in [
        json!({"glyphs": ["nope"]}),
        json!({"text": "\u{1F600}"}),
        json!({"size": -1}),
        json!({"scale": 1e9}),
        json!({"glyphs": 5}),
        json!({"path": 5}),
        json!({"master": "nope"}),
        json!({"glyphs": ["A", "B"], "layer": "x"}),
    ] {
        t.error("ui.render", bad);
    }
    assert!(t.error("ui.screenshot", json!({})).starts_with("ui.screenshot:"));
}

/// What the user runs may export outside the destination; a control request runs with that off and leaves the
/// app's setting as it was.
#[test]
fn control_requests_export_inside_the_destination_and_keep_the_setting() {
    let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
    assert!(app.session.export_outside());
    let _ = handle(&mut app, &json!({"id": 1, "method": "engine.execute", "params": {"command": "glyph.getInfo", "params": {}}}));
    assert!(app.session.export_outside());
}

/// Requests read and write only inside the automation roots; the person at the keyboard is not confined.
#[test]
fn control_requests_honour_the_automation_roots() {
    let base = std::env::temp_dir().join(format!("glyphcraft-ui-control-roots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    for d in ["in", "out", "outside"] {
        std::fs::create_dir_all(base.join(d)).unwrap();
    }
    let at = |p: &str| base.join(p).to_str().unwrap().to_string();
    let mut t = TestApp::new();
    t.app.control.roots = glyphcraft_engine::file_access::AutomationRoots::new(Some(&base.join("in")), Some(&base.join("out"))).unwrap();
    let save = |path: String| json!({"command": "file.saveAs", "params": {"path": path}});

    assert!(t.error("engine.execute", save(at("outside/x.glyphcraft"))).contains("outside the write root"));
    assert!(!base.join("outside/x.glyphcraft").exists());
    t.ok("engine.execute", save(at("out/x.glyphcraft")));
    assert!(base.join("out/x.glyphcraft").exists());
    t.ok(
        "engine.execute",
        json!({"command": "path.addPath", "params": {"glyph": "A", "nodes": [{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 50, "y": 100}]}}),
    );
    assert!(t.error("ui.render", json!({"path": at("outside/r.png"), "glyphs": ["A"]})).contains("outside the write root"));
    t.ok("ui.render", json!({"path": at("out/r.png"), "glyphs": ["A"]}));
    assert!(base.join("out/r.png").exists());
    assert!(t.error("ui.screenshot", json!({"path": at("in/s.png")})).contains("outside the write root"));
    // The frame is written a frame later, outside the roots: to the path that was checked.
    let checked = std::fs::canonicalize(base.join("out")).unwrap().join("s.png");
    let roots = t.app.control.roots.clone();
    let path = glyphcraft_engine::file_access::confine(roots.as_ref(), || super::screenshot::path(&json!({"path": at("in/../out/s.png")})));
    assert_eq!(path.unwrap().as_deref(), checked.to_str());
    assert!(t.error("engine.execute", json!({"command": "script.run", "params": {"macro": "m"}})).contains("automation roots"));
    // The person at the keyboard is not confined.
    t.app.run_now(Msg::run("file.saveAs", json!({"path": at("outside/y.glyphcraft")})), false).unwrap();
    assert!(base.join("outside/y.glyphcraft").exists());
    let _ = std::fs::remove_dir_all(&base);
}

/// The window's own commands that keep a path for later refuse one outside the automation roots at once.
#[test]
fn paths_kept_for_later_stay_inside_the_automation_roots() {
    let base = std::env::temp_dir().join(format!("glyphcraft-ui-control-later-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    for d in ["root", "outside"] {
        std::fs::create_dir_all(base.join(d)).unwrap();
    }
    let mut t = crate::places::testing::started();
    let outside = base.join("outside");
    t.app.control.roots = glyphcraft_engine::file_access::AutomationRoots::new(Some(&base.join("root")), Some(&base.join("root"))).unwrap();
    for (command, params, root) in [
        ("places.go", json!({"place": "release", "page": "files", "folder": outside, "write": true}), "write root"),
        ("places.go", json!({"place": "compare", "path": outside.join("a.ttf")}), "read root"),
        ("places.go", json!({"place": "proof", "path": outside.join("a.txt")}), "read root"),
        ("places.go", json!({"place": "edit", "backgroundFont": outside.join("a.ttf")}), "read root"),
        ("places.go", json!({"place": "edit", "importTexts": outside.join("a.txt")}), "read root"),
        ("places.go", json!({"place": "edit", "savePicture": outside.join("a.png")}), "write root"),
        ("audit.panel.setView", json!({"exportOpen": true, "exportPath": outside.join("a.html")}), "write root"),
        ("tableViewer.openFont", json!({"path": outside.join("a.ttf")}), "read root"),
        ("tableViewer.compareWithFile", json!({"path": outside.join("a.ttf")}), "read root"),
        ("tableViewer.show", json!({"font": outside.join("a.ttf")}), "read root"),
        ("textPreview.showExportedFonts", json!({"source": "folder", "folder": outside}), "read root"),
        ("view.setReferenceFont", json!({"path": outside.join("a.ttf")}), "read root"),
        ("file.showInFinder", json!({"path": outside.join("a.ttf")}), "read root"),
    ] {
        let error = t.error("engine.execute", json!({"command": command, "params": params}));
        assert!(error.contains(&format!("outside the {root}")), "{command}: {error}");
    }
    assert_eq!(t.app.places.as_ref().unwrap().first.place, "weights", "a refused request shows nothing");
    t.ok("engine.execute", json!({"command": "places.go", "params": {"place": "release", "page": "files", "folder": base.join("root")}}));
    // An arrangement hands over folders and files that the person uses later: those outside are left out.
    let states = json!({
        "release": {"files": {"folders": {"/fonts/A.glyphcraft": outside, "/fonts/B.glyphcraft": base.join("root")}}},
        "compare": {"files": [outside.join("a.ttf"), base.join("root/a.ttf")]},
        "proof": {"file": outside.join("a.txt"), "templates": {
            "Out": {"text": "file", "file": outside.join("a.txt")}, "In": {"text": "file", "file": base.join("root/a.txt")}, "None": {},
        }},
        "edit": {
            "layers": {"behind": {"/fonts/A.glyphcraft": [{"from": {"file": outside.join("a.ttf")}}, {"from": {"file": base.join("root/a.ttf")}}, {"from": {"style": "Bold"}}]}},
            "scripts": [{"text": "a script of the request"}],
        },
    });
    t.ok("engine.execute", json!({"command": "places.arrange", "params": {"window": {"first": {"place": "weights", "states": states}}}}));
    t.frames(2);
    let work = t.app.places.as_ref().unwrap().stored_value()["work"].clone();
    assert_eq!(work["release.folders"], json!({"/fonts/B.glyphcraft": base.join("root")}));
    assert_eq!(work["compare.files"], json!([base.join("root/a.ttf")]));
    let window = t.app.places.as_ref().unwrap().stored_value()["last"].clone();
    assert_eq!(window["first"]["states"]["proof"]["file"], json!(null));
    assert_eq!(work["proof.templates"], json!({"In": {"text": "file", "file": base.join("root/a.txt")}, "None": {}}));
    let behind = json!({"/fonts/A.glyphcraft": [{"from": {"file": base.join("root/a.ttf")}}, {"from": {"style": "Bold"}}]});
    assert_eq!(work["edit.behind"], behind);
    assert!(!work["edit.scripts"].to_string().contains("of the request"), "the person would run it as their own: {work}");
    let _ = std::fs::remove_dir_all(&base);
}

/// `ui.set` shows and hides panels with their command; a bad key changes nothing.
#[test]
fn ui_set_turns_panels_on_and_off() {
    let mut t = TestApp::new();
    let shown = |t: &mut TestApp| t.ok("ui.inspect", json!({}))["panels"].clone();
    assert!(shown(&mut t).as_array().is_some_and(|p| p.contains(&json!("layers")) && !p.contains(&json!("textPreview"))));
    assert_eq!(t.ok("ui.set", json!({"layers": false, "textPreview": true})), json!({"layers": false, "textPreview": true}));
    let panels = shown(&mut t);
    assert!(panels.as_array().is_some_and(|p| !p.contains(&json!("layers")) && p.contains(&json!("textPreview"))), "{panels}");
    assert!(t.error("ui.set", json!({"layers": true, "nope": true})).contains("unknown key `nope`"));
    assert!(t.error("ui.set", json!({"layers": "yes"})).contains("true or false"));
    assert_eq!(shown(&mut t), panels, "a refused request moved nothing");
    t.error("ui.set", json!({}));
    t.error("ui.set", json!([1]));
}

/// Clicks, drags, moves and wheel turns reach the frames at window points; a bad request queues nothing.
#[test]
fn window_input_reaches_the_frames() {
    let mut t = TestApp::new();
    assert_eq!(t.ok("ui.move", json!({"x": 300, "y": 200})), json!({"queued": 1, "window": "main"}));
    assert_eq!(t.pointer(), Some(egui::pos2(300.0, 200.0)));
    t.ok("ui.drag", json!({"x": 400, "y": 300, "toX": 500, "toY": 350, "steps": 4, "mods": ["shift"]}));
    assert_eq!(t.pointer(), Some(egui::pos2(500.0, 350.0)));
    t.ok("ui.click", json!({"x": 600, "y": 410, "button": "right", "count": 2, "alt": true}));
    assert_eq!(t.pointer(), Some(egui::pos2(600.0, 410.0)));
    t.ok("ui.wheel", json!({"x": 640, "y": 400, "dy": -3}));
    assert_eq!(t.pointer(), Some(egui::pos2(640.0, 400.0)));
    assert_eq!(t.ok("ui.inspect", json!({}))["pendingInput"], false);
    for (method, bad) in [
        ("ui.click", json!({"x": 1e9, "y": 0})),
        ("ui.click", json!({"x": 1, "y": 1, "count": 17})),
        ("ui.click", json!({"x": 1, "y": 1, "button": "up"})),
        ("ui.click", json!({"x": 1, "y": 1, "mods": ["hyper"]})),
        ("ui.click", json!({"x": 1})),
        ("ui.drag", json!({"x": 1, "y": 1, "toX": 2, "toY": 2, "steps": 257})),
        ("ui.drag", json!({"x": 1, "y": 1})),
        ("ui.wheel", json!({"x": 1, "y": 1, "dy": 101})),
        ("ui.wheel", json!({"x": 1, "y": 1, "unit": "page"})),
        ("ui.move", json!({"x": "a", "y": 1})),
        ("ui.resize", json!({"width": 100, "height": 400})),
    ] {
        t.error(method, bad.clone());
        assert_eq!(t.pointer(), Some(egui::pos2(640.0, 400.0)), "{method} {bad} moved the pointer");
    }
    let mut windowless = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
    let reply = handle(&mut windowless, &json!({"method": "ui.click", "params": {"x": 1, "y": 1}}));
    assert!(reply["error"].as_str().is_some_and(|e| e.contains("no window")), "{reply}");
}

/// Over TCP: replies carry the request's id, window input is replied to once the frames carried it, and a line
/// that is no request closes the connection.
#[test]
fn the_listener_answers_between_frames() {
    let mut t = TestApp::new();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let ctx = t.frames.ctx.clone();
    let addr = t.app.control.listen(listener, &ctx).unwrap();
    let client = std::thread::spawn(move || {
        let stream = std::net::TcpStream::connect(addr).unwrap();
        stream.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
        let mut writer = stream.try_clone().unwrap();
        let mut reader = BufReader::new(stream);
        let mut replies = Vec::new();
        for line in [
            r#"{"id": 7, "method": "engine.execute", "params": {"command": "glyph.newGlyph", "params": {"name": "wire"}}}"#,
            r#"{"id": "m", "method": "ui.move", "params": {"x": 111, "y": 222}}"#,
            "[1, 2]",
        ] {
            writeln!(writer, "{line}").unwrap();
            let mut reply = String::new();
            reader.read_line(&mut reply).unwrap();
            replies.push(serde_json::from_str::<Value>(&reply).unwrap());
        }
        let mut rest = String::new();
        let closed = reader.read_line(&mut rest).map(|n| n == 0).unwrap_or(true);
        (replies, closed)
    });
    for _ in 0..2_000 {
        if client.is_finished() {
            break;
        }
        t.frame();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let (replies, closed) = client.join().unwrap();
    assert_eq!((&replies[0]["id"], &replies[0]["ok"], &replies[0]["result"]["name"]), (&json!(7), &json!(true), &json!("wire")), "{}", replies[0]);
    assert_eq!(replies[1], json!({"id": "m", "ok": true, "result": {"queued": 1, "window": "main"}}));
    assert_eq!(t.pointer(), Some(egui::pos2(111.0, 222.0)), "the reply came after the move ran");
    assert_eq!(replies[2]["ok"], false);
    assert!(closed, "a line that is no request closes the connection");
}

/// `tool.select` makes the named tool current and is still the Select tool's own command; `tool.list` names the tools.
#[test]
fn tool_select_and_tool_list_choose_and_name_the_tools() {
    let mut t = TestApp::new();
    let chosen = t.ok("engine.execute", json!({"command": "tool.select", "params": {"tool": "zoom"}}));
    assert_eq!(chosen, json!({"tool": "zoom", "previous": "select"}));
    let listed = t.ok("engine.execute", json!({"command": "tool.list"}));
    assert_eq!(listed["active"], "zoom");
    assert!(listed["tools"].as_array().is_some_and(|tools| tools.iter().any(|tool| tool["id"] == "draw")), "{listed}");

    // Without `tool`, as its toolbar button and key fire it, it is the Select tool's command.
    assert_eq!(t.ok("engine.execute", json!({"command": "tool.select"})), json!({"tool": "select", "previous": "zoom"}));

    // A `tool` naming no tool is refused and changes nothing.
    t.ok("engine.execute", json!({"command": "tool.draw"}));
    for bad in [json!({"tool": "nope"}), json!({"tool": 5})] {
        let error = t.error("engine.execute", json!({"command": "tool.select", "params": bad}));
        assert!(error.contains("tool"), "{error}");
        assert_eq!(t.ok("ui.inspect", json!({}))["tool"], "draw");
    }

    // The catalog takes `tool.select` once: as the Select tool's definition.
    assert!(t.app.catalog.error.is_none(), "{:?}", t.app.catalog.error);
}

/// The events ring records a command, the document it opened and a failure; `since` reads only what came after, and
/// `events.clear` empties the ring.
#[test]
fn events_record_commands_and_documents() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-events-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("events.glyphs").to_string_lossy().into_owned();
    let mut saved = Session::with_document();
    saved.execute("file.saveAs", &json!({"path": path})).unwrap();

    let mut t = TestApp::new();
    let start = t.ok("events.list", json!({}))["last"].clone();
    t.ok("engine.execute", json!({"command": "file.open", "params": {"path": path}}));
    let after = t.ok("events.list", json!({"since": start}));
    let events = after["events"].as_array().cloned().unwrap_or_default();
    assert!(events.iter().any(|e| e["kind"] == "command" && e["command"] == "file.open" && e["ok"] == true), "{after}");
    let opened = |e: &Value| e["kind"] == "document" && e["action"] == "opened" && e["path"].as_str().is_some_and(|p| p.ends_with("events.glyphs"));
    assert!(events.iter().any(opened), "{after}");
    assert_eq!(after["dropped"], false);

    let missing = dir.join("missing.glyphs").to_string_lossy().into_owned();
    t.error("engine.execute", json!({"command": "file.open", "params": {"path": missing}}));
    let failed = t.ok("events.list", json!({"since": after["last"].clone()}));
    let failed = failed["events"].as_array().cloned().unwrap_or_default();
    assert!(failed.iter().any(|e| e["command"] == "file.open" && e["ok"] == false && e["error"].is_string()), "{failed:?}");
    assert!(!failed.iter().any(opened), "only what came after `since`");

    assert!(t.ok("events.clear", json!({}))["cleared"].as_u64().is_some_and(|n| n > 0));
    assert_eq!(t.ok("events.list", json!({}))["events"], json!([]));
    assert!(t.error("events.list", json!({"since": -1})).contains("since"));
    assert!(t.error("ui.wait", json!({})).starts_with("ui.wait:"), "a host without frames refuses a wait");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `ui.wait` over TCP: after the request that opened a dialog, the idle wait returns with the dialog showing and its
/// event recorded; a frame count waits for the frames; a timeout above the limit is refused at once.
#[test]
fn ui_wait_returns_once_the_window_is_idle() {
    let mut t = TestApp::new();
    t.ok("engine.execute", json!({"command": "path.addRectangle", "params": {"glyph": "A", "x": 100, "y": 100, "width": 200, "height": 200}}));
    t.app.sent.push(Msg::View(crate::app::ViewMsg::SelectGlyph("A".into())));
    t.frame();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let ctx = t.frames.ctx.clone();
    let addr = t.app.control.listen(listener, &ctx).unwrap();
    let client = std::thread::spawn(move || {
        let stream = std::net::TcpStream::connect(addr).unwrap();
        stream.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
        let mut writer = stream.try_clone().unwrap();
        let mut reader = BufReader::new(stream);
        let mut replies = Vec::new();
        for line in [
            r#"{"id": 1, "method": "ui.menu.invoke", "params": {"command": "filter.roundCorners"}}"#,
            r#"{"id": 2, "method": "ui.wait", "params": {"timeoutMs": 10000}}"#,
            r#"{"id": 3, "method": "events.list"}"#,
            r#"{"id": 4, "method": "ui.wait", "params": {"frames": 3}}"#,
            r#"{"id": 5, "method": "ui.wait", "params": {"timeoutMs": 30001}}"#,
        ] {
            writeln!(writer, "{line}").unwrap();
            let mut reply = String::new();
            reader.read_line(&mut reply).unwrap();
            replies.push(serde_json::from_str::<Value>(&reply).unwrap());
        }
        replies
    });
    for _ in 0..2_000 {
        if client.is_finished() {
            break;
        }
        t.frame();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let replies = client.join().unwrap();
    assert_eq!(replies[0]["result"], json!({"dialog": "dialog.filterRoundCorners"}), "{}", replies[0]);
    let waited = &replies[1]["result"];
    assert_eq!((&waited["idle"], &waited["timedOut"]), (&json!(true), &json!(false)), "{}", replies[1]);
    assert!(waited["frames"].as_u64().is_some_and(|n| n >= super::wait::IDLE_FRAMES), "{waited}");
    let events = replies[2]["result"]["events"].as_array().cloned().unwrap_or_default();
    assert!(events.iter().any(|e| e["kind"] == "dialog" && e["action"] == "opened" && e["dialog"] == "dialog.filterRoundCorners"), "{events:?}");
    assert_eq!(replies[3]["result"]["frames"], 3, "{}", replies[3]);
    assert_eq!(replies[4]["ok"], false);
    assert!(replies[4]["error"].as_str().is_some_and(|e| e.contains("timeoutMs")), "{}", replies[4]);
    assert!(t.app.dialogs.open.is_some(), "the dialog is still open");
}

/// Over TCP: progress lines with the request's id go out before its reply, and a request that waits for the UI thread is
/// cancelled from another connection, without a frame, and does nothing.
#[test]
fn a_request_reports_progress_and_is_cancelled_by_its_key() {
    let mut t = TestApp::new();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let ctx = t.frames.ctx.clone();
    let addr = t.app.control.listen(listener, &ctx).unwrap();
    let connect = move || {
        let stream = std::net::TcpStream::connect(addr).unwrap();
        stream.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
        (stream.try_clone().unwrap(), BufReader::new(stream))
    };
    let read = |reader: &mut BufReader<std::net::TcpStream>| {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        serde_json::from_str::<Value>(&line).unwrap()
    };
    let (mut writer, mut reader) = connect();
    let glyph = |name: &str| json!({"command": "glyph.newGlyph", "params": {"name": name}});
    writeln!(writer, "{}", json!({"id": 1, "method": "engine.execute", "params": glyph("wire"), "cancelKey": "k"})).unwrap();
    let (mut other, mut answers) = connect();
    let cancelled = (0..500).any(|_| {
        writeln!(other, "{}", json!({"id": 2, "method": "control.cancel", "params": {"key": "k"}})).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        read(&mut answers)["result"]["cancelled"] == true
    });
    assert!(cancelled, "the key is known while the request waits");
    let client = std::thread::spawn(move || {
        let first = read(&mut reader);
        let batch = json!({"command": "command.batch", "params": {"steps": [glyph("one.test"), glyph("two.test")]}});
        writeln!(writer, "{}", json!({"id": 3, "method": "engine.execute", "params": batch, "progress": true})).unwrap();
        let mut rest = vec![read(&mut reader)];
        while rest.last().is_some_and(|line| line.get("ok").is_none()) {
            rest.push(read(&mut reader));
        }
        (first, rest)
    });
    for _ in 0..2_000 {
        if client.is_finished() {
            break;
        }
        t.frame();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let (first, rest) = client.join().unwrap();
    assert_eq!((&first["id"], &first["ok"], &first["error"]), (&json!(1), &json!(false), &json!("cancelled")));
    assert!(t.app.session.font().unwrap().glyphs.get("wire").is_none(), "the cancelled request did nothing");
    assert_eq!(rest[0]["id"], 3);
    assert_eq!(rest[0]["progress"]["total"], 2, "{rest:?}");
    assert_eq!(rest.last().unwrap()["ok"], true, "{rest:?}");
}

/// A dialog's number field takes arithmetic: the text `(10+20)/2` sets 15, and a division by zero is refused.
#[test]
fn a_dialog_number_field_takes_arithmetic() {
    let mut t = TestApp::new();
    t.ok("engine.execute", json!({"command": "path.addRectangle", "params": {"glyph": "A", "x": 100, "y": 100, "width": 200, "height": 200}}));
    t.app.sent.push(Msg::View(crate::app::ViewMsg::SelectGlyph("A".into())));
    t.frame();
    t.ok("ui.menu.invoke", json!({"command": "filter.roundCorners"}));
    let fields = t.ok("ui.dialog.inspect", json!({}))["fields"].as_array().cloned().unwrap_or_default();
    let field = fields.iter().find(|f| f["kind"] == "number" || f["kind"] == "integer").and_then(|f| f["id"].as_str()).unwrap().to_owned();
    let set = t.ok("ui.dialog.set", json!({"field": field, "value": "(10+20)/2"}));
    let value = set["fields"].as_array().unwrap().iter().find(|f| f["id"] == field.as_str()).unwrap()["value"].as_f64();
    assert_eq!(value, Some(15.0), "{set}");
    assert!(t.error("ui.dialog.set", json!({"field": field, "value": "1/0"})).contains("number"));
}

/// `ui.menu.list` names each row's Option alternate and lists the alternate after it with `alternateOf`; the
/// alternate is invoked by its own id, as a click with Alt held runs it. A row's own parameters are listed too.
#[test]
fn the_menu_list_reports_option_alternates_and_parameters() {
    let mut t = TestApp::new();
    let menus = t.ok("ui.menu.list", json!({}));
    let items: Vec<Value> = menus.as_array().into_iter().flatten().flat_map(|m| m["items"].as_array().cloned().unwrap_or_default()).collect();
    let at = |id: &str| items.iter().position(|i| i["command"] == id && i.get("alternateOf").is_none());
    let close = at("view.closeTab").expect("a Close Tab row");
    assert_eq!(items[close]["alternate"], "view.reopenLastClosedTab");
    let held = &items[close + 1];
    assert_eq!(
        (&held["command"], &held["alternateOf"], &held["label"]),
        (&json!("view.reopenLastClosedTab"), &json!("view.closeTab"), &json!("Reopen Last Closed Tab"))
    );
    assert_eq!(held["shortcut"], "Cmd+Alt+Shift+W", "the alternate keeps its own shortcut");
    assert!(at("view.reopenLastClosedTab").is_none(), "the alternate has no row of its own");
    let tidy = at("path.tidyUpPaths").expect("a Tidy Up Paths row");
    assert_eq!(items[tidy + 1]["alternateOf"], "path.tidyUpPaths");
    let same_width = items.iter().find(|i| i["label"] == "Same Width").expect("a Same Width row");
    assert!(same_width["params"].is_object(), "a row that gives its command parameters lists them: {same_width}");

    t.ok("engine.execute", json!({"command": "view.newTab", "params": {"glyphs": ["A"]}}));
    let tabs = t.ok("ui.inspect", json!({}))["tabs"].as_array().map_or(0, Vec::len);
    t.ok("ui.menu.invoke", json!({"command": "view.closeTab"}));
    t.ok("ui.menu.invoke", json!({"command": "view.reopenLastClosedTab"}));
    assert_eq!(t.ok("ui.inspect", json!({}))["tabs"].as_array().map_or(0, Vec::len), tabs, "the alternate reopened the closed tab");
}

/// A dialog with no field that has the keyboard still holds the window: text mode behind it takes nothing.
#[test]
fn text_is_not_typed_behind_a_dialog() {
    let mut t = TestApp::new();
    t.ok("engine.execute", json!({"command": "view.newTab", "params": {"glyphs": ["A"]}}));
    t.ok("engine.execute", json!({"command": "tool.select", "params": {"tool": "text"}}));
    assert_eq!(t.ok("ui.text", json!({"text": "A"}))["typed"], true);
    // However a request closes the dialog, it holds nothing from then on.
    let closes = [("ui.dialog.cancel", json!({})), ("ui.dialog.click", json!({"id": "ok"})), ("ui.dialog.key", json!({"key": "Return"}))];
    for (method, params) in closes {
        t.ok("ui.menu.invoke", json!({"command": "font.setStatusDefinitions"}));
        t.frames(2);
        let reply = t.ok("ui.text", json!({"text": "A"}));
        assert_eq!((&reply["typed"], &reply["dialog"]), (&json!(false), &json!(true)), "{method}");
        t.ok(method, params);
        assert_eq!(t.ok("ui.text", json!({"text": "A"}))["typed"], true, "{method}");
    }
}

/// The question about unsaved changes has the keyboard: what is typed reaches no dialog and no tool behind it, Tab
/// moves among its buttons and Escape cancels it.
#[test]
fn the_save_question_takes_the_keys() {
    let mut t = TestApp::new();
    t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "unsaved"}}));
    let tool = t.app.view.tool;
    assert!(crate::app::close::fired(&mut t.app, &craft::ui::runtime::commands::CommandRef::with_params("file.close", json!({}))));
    t.frames(4);
    assert!(t.app.closing.is_open());
    let focused = |t: &mut TestApp| {
        let all = t.ok("ui.elements", json!({}));
        let all = all["elements"].as_array().cloned().unwrap_or_default();
        all.into_iter().find(|e| e["focused"] == true && e["role"] == "button").map(|e| e["label"].clone())
    };
    let before = focused(&mut t);
    let reply = t.ok("ui.key", json!({"key": "Tab"}));
    assert_eq!((&reply["handled"], &reply["closePrompt"]), (&json!(true), &json!(true)));
    t.frames(2);
    let after = focused(&mut t);
    assert!(after.is_some() && after != before, "{before:?} {after:?}");
    assert_eq!(t.ok("ui.text", json!({"text": "p"}))["typed"], false);
    t.ok("ui.key", json!({"key": "p"}));
    assert_eq!(t.app.view.tool, tool, "a tool letter selects no tool");
    assert!(t.app.closing.is_open());
    t.ok("ui.key", json!({"key": "Escape"}));
    t.frames(3);
    assert!(!t.app.closing.is_open() && t.app.session.documents().len() == 1);
}
