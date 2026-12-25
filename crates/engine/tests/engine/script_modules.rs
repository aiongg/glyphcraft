//! Script modules run by `script.run {module}`: what they read, one undo step for all their steps,
//! the user's permission (`script.allowCommands`), and hostile scripts, which change nothing.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use base64::Engine as _;
use glyphcraft_engine::Session;
use glyphcraft_plugins::{fixtures, wat};
use serde_json::{Value, json};

const ID: &str = "org.test.script";

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn err(s: &mut Session, id: &str, p: Value) -> String {
    match s.execute(id, &p) {
        Ok(v) => panic!("{id} should fail, gave {v}"),
        Err(e) => e.to_string(),
    }
}

fn install(s: &mut Session, bytes: &[u8]) {
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    run(s, "plugin.installFromFile", json!({"dataBase64": data, "replace": true}));
}

/// Installs a script that always returns `output`.
fn install_returning(s: &mut Session, commands: &[&str], output: &Value) {
    install(s, &fixtures::returning_abi(2, &wat::script_manifest(ID, commands), &output.to_string()));
}

/// A session with the script installed from WebAssembly text and everything it lists allowed.
fn with_script(text: &str) -> Session {
    let mut s = Session::with_document();
    install(&mut s, &::wat::parse_str(text).unwrap());
    run(&mut s, "script.allowCommands", json!({"module": ID}));
    s
}

fn undo_labels(s: &Session) -> Vec<String> {
    s.doc().unwrap().history.undo.iter().map(|h| h.label.to_string()).collect()
}

#[test]
fn a_script_adds_small_caps_for_every_lowercase_letter_in_one_undo_step() {
    let mut s = with_script(&wat::small_caps_script(ID));
    let before = s.font().unwrap().clone();

    let dry = run(&mut s, "script.run", json!({"module": ID, "dryRun": true}));
    assert_eq!(dry["steps"].as_array().unwrap().len(), 26);
    assert_eq!(s.font().unwrap(), &before);

    let out = run(&mut s, "script.run", json!({"module": ID}));
    assert_eq!((out["steps"].as_u64(), out["results"].as_array().unwrap().len()), (Some(26), 26));
    let font = s.font().unwrap();
    assert!(('a'..='z').all(|c| font.glyph(&format!("{c}.sc")).is_some()));
    assert!(font.glyph("A.sc").is_none());
    assert_eq!(undo_labels(&s), [format!("Test {ID}")]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap(), &before);
}

#[test]
fn a_script_reads_a_layer_it_asks_for_and_its_log_is_returned() {
    let mut s = with_script(&wat::double_width_script(ID));
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["a"], "value": 321}));
    let out = run(&mut s, "script.run", json!({"module": ID}));
    assert_eq!(s.font().unwrap().glyph("a").unwrap().layers[0].width, 642.0);
    assert_eq!(out["log"], json!(["reading a", "doubled"]));
}

#[test]
fn a_script_runs_only_commands_the_user_allowed() {
    let steps = json!({"steps": [{"command": "glyph.newGlyph", "params": {"name": "x.alt"}}]});
    let mut s = Session::with_document();
    install_returning(&mut s, &["glyph.newGlyph"], &steps);
    let e = err(&mut s, "script.run", json!({"module": ID}));
    assert!(e.contains("not allowed: glyph.newGlyph"), "{e}");
    assert!(s.font().unwrap().glyph("x.alt").is_none());

    let out = run(&mut s, "script.allowCommands", json!({"module": ID}));
    assert_eq!((&out["allowed"], &out["missing"]), (&json!(["glyph.newGlyph"]), &json!([])));
    run(&mut s, "script.run", json!({"module": ID}));
    assert!(s.font().unwrap().glyph("x.alt").is_some());

    // A new version asks again for everything it lists, and is allowed only what it lists.
    install_returning(&mut s, &["glyph.newGlyph", "glyph.removeGlyph"], &json!({"steps": []}));
    let e = err(&mut s, "script.run", json!({"module": ID}));
    assert!(e.contains("not allowed: glyph.newGlyph, glyph.removeGlyph"), "{e}");
    assert!(err(&mut s, "script.allowCommands", json!({"module": ID, "commands": ["path.addPath"]})).contains("does not list"));
    run(&mut s, "script.allowCommands", json!({"module": ID, "commands": []}));
    assert!(err(&mut s, "script.run", json!({"module": ID})).contains("glyph.newGlyph, glyph.removeGlyph"));

    // Removing the module takes its permission with it.
    run(&mut s, "script.allowCommands", json!({"module": ID}));
    run(&mut s, "pluginManager.remove", json!({"id": ID}));
    install_returning(&mut s, &["glyph.newGlyph"], &steps);
    assert!(err(&mut s, "script.run", json!({"module": ID})).contains("not allowed"));

    // A macro cannot give the permission for the user.
    let e = err(&mut s, "script.run", json!({"macro": {"steps": [{"command": "script.allowCommands", "params": {"module": ID}}]}}));
    assert!(e.contains("cannot be a macro step"), "{e}");
    let batch = json!({"steps": [{"command": "script.allowCommands", "params": {"module": ID}}]});
    let e = err(&mut s, "script.run", json!({"macro": {"steps": [{"command": "command.batch", "params": batch}]}}));
    assert!(e.contains("a macro cannot allow commands"), "{e}");
    assert!(err(&mut s, "script.run", json!({"module": ID})).contains("not allowed"));
}

#[test]
fn the_permission_is_for_the_file_the_user_allowed() {
    let add = |name: &str| json!({"steps": [{"command": "glyph.newGlyph", "params": {"name": name}}]});
    let mut s = Session::with_document();
    install_returning(&mut s, &["glyph.newGlyph"], &add("x.one"));
    run(&mut s, "script.allowCommands", json!({"module": ID}));
    // The same file again keeps it.
    install_returning(&mut s, &["glyph.newGlyph"], &add("x.one"));
    run(&mut s, "script.run", json!({"module": ID}));

    // Another file with the same id and the same commands does not get it, run anew or again.
    install_returning(&mut s, &["glyph.newGlyph"], &add("x.two"));
    assert!(err(&mut s, "script.run", json!({"module": ID})).contains("not allowed: glyph.newGlyph"));
    assert!(err(&mut s, "script.rerunLast", json!({})).contains("not allowed: glyph.newGlyph"));
    assert!(s.font().unwrap().glyph("x.two").is_none());
    run(&mut s, "script.allowCommands", json!({"module": ID}));
    run(&mut s, "script.run", json!({"module": ID}));
    assert!(s.font().unwrap().glyph("x.two").is_some());
}

#[test]
fn overwriting_a_module_file_takes_the_permission_of_the_module_it_held() {
    let data = std::env::temp_dir().join(format!("glyphcraft-script-modules-{}", std::process::id()));
    std::fs::remove_dir_all(&data).ok();
    std::fs::create_dir_all(&data).unwrap();
    let mut s = Session::with_document();
    assert!(glyphcraft_engine::extensions::open_folders(s.extensions_mut(), Some(&data), false).is_empty());
    let put = |s: &mut Session, id: &str, file: &str| {
        let bytes = fixtures::returning_abi(2, &wat::script_manifest(id, &["glyph.newGlyph"]), r#"{"steps":[]}"#);
        let bytes = base64::engine::general_purpose::STANDARD.encode(bytes);
        run(s, "plugin.installFromFile", json!({"dataBase64": bytes, "name": file, "replace": true}));
    };
    put(&mut s, ID, "script.wasm");
    run(&mut s, "script.allowCommands", json!({"module": ID}));
    put(&mut s, "org.test.other", "script.wasm");
    put(&mut s, ID, "again.wasm");
    assert!(err(&mut s, "script.run", json!({"module": ID})).contains("not allowed"));
    std::fs::remove_dir_all(&data).ok();
}

#[test]
fn commands_that_reach_past_the_font_can_be_neither_allowed_nor_run() {
    for command in [
        "file.save",
        "settings.set",
        "script.run",
        "command.batch",
        "plugin.installFromFile",
        "layers.menuAction",
        "layers.drop",
        "transform.setOrigin",
        "font.addVariation",
        "no.such",
    ] {
        let mut s = Session::with_document();
        install_returning(&mut s, &[command], &json!({"steps": []}));
        assert!(err(&mut s, "script.allowCommands", json!({"module": ID})).contains(command), "{command}");
        assert!(err(&mut s, "script.run", json!({"module": ID})).contains(command), "{command}");
    }
}

/// Steps that show only as the run goes on: those a script works out, and those an earlier step's result names.
#[test]
fn a_step_the_host_runs_itself_undoes_a_run_that_could_not_be_looked_into() {
    let new = |name: &str| json!({"command": "glyph.newGlyph", "params": {"name": name}});
    let mut s = Session::with_document();
    let font = s.font().unwrap();
    let (glyph, layer) = (font.glyphs.iter().next().unwrap().name.clone(), font.masters[0].id.clone());
    let select = json!({"command": "layers.select", "params": {"glyphs": [glyph], "layer": layer}});
    install_returning(&mut s, &["glyph.newGlyph", "layers.select"], &json!({"steps": [new("x.alt"), select]}));
    run(&mut s, "script.allowCommands", json!({"module": ID}));
    let script = json!({"command": "script.run", "params": {"module": ID}});
    let given = json!({"command": {"$step": 1, "pointer": "/name"}, "params": {"glyphs": [glyph], "layer": layer}});
    let named = json!({"macro": {"steps": [new("layers.select"), {"command": "command.batch", "params": {"steps": [given]}}]}});

    s.set_host_steps(|id, _| id == "layers.select");
    let before = (s.font().unwrap().clone(), undo_labels(&s));
    for (id, params) in [
        ("script.run", json!({"module": ID})),
        ("command.batch", json!({"steps": [new("y.alt"), script]})),
        ("script.run", named.clone()),
        ("command.batch", json!({"steps": [new("y.alt"), {"command": "script.run", "params": named}]})),
    ] {
        let e = err(&mut s, id, params.clone());
        assert!(e.contains("`layers.select`") && e.contains("send it by itself"), "{params}: {e}");
        assert_eq!((s.font().unwrap(), undo_labels(&s)), (&before.0, before.1.clone()), "{params}");
    }
    run(&mut s, "script.run", json!({"module": ID, "dryRun": true}));
}

#[test]
fn hostile_scripts_change_nothing() {
    let add = |name: &str| json!({"command": "glyph.newGlyph", "params": {"name": name}});
    let cases = [
        (
            "a step the manifest does not list",
            json!({"steps": [add("x.one"), {"command": "glyph.removeGlyph", "params": {"glyphs": ["A"]}}]}),
            "step 2",
        ),
        ("a step that fails after others", json!({"steps": [add("x.one"), add("A")]}), "step 2"),
        ("a glyph the font does not have", json!({"layers": [{"glyph": "nope"}]}), "nope"),
        ("a layer the glyph does not have", json!({"layers": [{"glyph": "A", "layer": "nope"}]}), "nope"),
        ("the same layers for ever", json!({"layers": [{"glyph": "A"}]}), "does not have already"),
        ("too many steps", json!({"steps": vec![add("x.one"); glyphcraft_plugins::error::MAX_SCRIPT_ITEMS + 1]}), "more than"),
        ("neither steps nor layers", json!({"log": ["hi"]}), "either"),
    ];
    let mut s = Session::with_document();
    let before = s.font().unwrap().clone();
    for (what, output, why) in cases {
        install_returning(&mut s, &["glyph.newGlyph"], &output);
        run(&mut s, "script.allowCommands", json!({"module": ID}));
        let e = err(&mut s, "script.run", json!({"module": ID}));
        assert!(e.contains(why), "{what}: {e}");
        assert_eq!(s.font().unwrap(), &before, "{what}");
        assert!(undo_labels(&s).is_empty(), "{what}");
    }
    let e = err(&mut s, "script.run", json!({"module": ID, "macro": "x"}));
    assert!(e.contains("not both"), "{e}");
    assert!(err(&mut s, "plugin.runFilter", json!({"id": ID, "glyphs": ["A"]})).contains("script module"));
}

/// The Script menu's last row, which is the one script module's.
fn menu_row(s: &mut Session) -> Value {
    s.query("menus.dynamicRows", &json!({})).unwrap()["script"].as_array().unwrap().last().unwrap().clone()
}

#[test]
fn the_script_menu_lists_scripts_after_macros_and_greys_one_that_cannot_run() {
    let mut s = Session::with_document();
    install_returning(&mut s, &["glyph.newGlyph"], &json!({"steps": []}));
    s.extensions_mut().put_macro("zz.fcmacro".into(), Default::default());
    assert_eq!(s.query("menus.dynamicRows", &json!({})).unwrap()["script"][0]["params"], json!({"macro": "zz.fcmacro"}));
    let row = menu_row(&mut s);
    assert_eq!((&row["label"], &row["command"]), (&json!(format!("Test {ID}")), &json!("script.run")));
    assert_eq!((&row["params"], &row["enabled"]), (&json!({"module": ID}), &json!(false)));
    assert!(row["tooltip"].as_str().unwrap().contains("not allowed: glyph.newGlyph"), "{row}");

    run(&mut s, "script.allowCommands", json!({"module": ID}));
    assert_eq!(menu_row(&mut s)["enabled"], json!(true));
    run(&mut s, "plugin.setEnabled", json!({"id": ID, "enabled": false}));
    let row = menu_row(&mut s);
    assert_eq!(row["enabled"], json!(false));
    assert!(row["tooltip"].as_str().unwrap().contains("turned off"), "{row}");

    // The targets of a menu command reach the script as they reach a macro.
    let targets = json!({"targets": [{"glyph": "a"}]});
    let rows = s.query("menus.dynamicRows", &targets).unwrap();
    assert_eq!(rows["script"].as_array().unwrap().last().unwrap()["params"], json!({"module": ID, "glyphs": ["a"]}));
}

#[test]
fn rerunning_the_last_script_runs_the_module_again_and_is_recorded_as_it() {
    let mut s = with_script(&wat::double_width_script(ID));
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["a"], "value": 321}));
    run(&mut s, "script.run", json!({"module": ID}));
    run(&mut s, "script.recordMacro", json!({"action": "start"}));
    run(&mut s, "script.rerunLast", json!({}));
    assert_eq!(s.font().unwrap().glyph("a").unwrap().layers[0].width, 1284.0);
    let recorded = run(&mut s, "script.recordMacro", json!({"action": "stop"}));
    assert_eq!(recorded["macro"]["steps"], json!([{"command": "script.run", "params": {"module": ID}}]));

    // The permission is checked again.
    run(&mut s, "script.allowCommands", json!({"module": ID, "commands": []}));
    assert!(err(&mut s, "script.rerunLast", json!({})).contains("not allowed"));
    assert_eq!(s.font().unwrap().glyph("a").unwrap().layers[0].width, 1284.0);
}

#[test]
fn a_script_module_takes_a_shortcut_of_its_own() {
    let mut s = with_script(&wat::small_caps_script(ID));
    let target = json!({"command": "script.run", "params": {"module": ID}});
    let mut set = target.clone();
    set["shortcut"] = json!("Cmd+Alt+Shift+F12");
    assert_eq!(run(&mut s, "settings.setShortcut", set)["set"], json!(true));

    let listed = |s: &mut Session| {
        let out = run(s, "settings.listShortcuts", json!({"scope": "customized"}));
        (out["shortcuts"][0].clone(), out["problems"].clone())
    };
    let (row, problems) = listed(&mut s);
    assert_eq!((&row["params"], &row["label"], &row["section"]), (&target["params"], &json!(format!("Test {ID}")), &json!("Script")));
    assert_eq!(problems, json!([]));
    let key = json!({"key": "F12", "cmd": true, "alt": true, "shift": true});
    let found = s.query("shortcuts.resolve", &key).unwrap();
    assert_eq!((&found["command"], &found["params"]), (&target["command"], &target["params"]));

    // A macro of the same name has a key of its own, and a removed module's key is kept and named.
    let both = json!({"command": "script.run", "params": {"macro": "m", "module": ID}, "shortcut": "Cmd+Alt+Shift+F11"});
    assert!(err(&mut s, "settings.setShortcut", both).contains("module"));
    run(&mut s, "pluginManager.remove", json!({"id": ID}));
    let (row, problems) = listed(&mut s);
    assert_eq!(row["params"], target["params"]);
    assert!(problems[0].as_str().unwrap().contains(&format!("no script module `{ID}`")), "{problems}");
    assert_eq!(run(&mut s, "settings.removeShortcut", target)["shortcut"], Value::Null);
}

#[test]
fn the_extension_list_filters_by_scripts() {
    let mut s = with_script(&wat::small_caps_script(ID));
    let ids = |s: &mut Session, kind: &str| {
        let out = run(s, "pluginManager.list", json!({"type": kind}));
        out["entries"].as_array().unwrap().iter().map(|e| e["id"].clone()).collect::<Vec<_>>()
    };
    assert_eq!(ids(&mut s, "script"), [json!(ID)]);
    assert!(ids(&mut s, "filter").is_empty());
}

/// `docs/plans/M13.md`: a script over 1,000 glyphs runs in under a second. Run with
/// `cargo test -p glyphcraft-engine --profile measure --test engine -- --ignored --nocapture script_speed`.
#[test]
#[ignore = "a measurement; run it with the measure profile"]
fn script_speed_over_a_thousand_glyphs() {
    let mut s = with_script(&wat::small_caps_script(ID));
    let filler: Vec<Value> = (0..1_000).map(|i| json!({"command": "glyph.newGlyph", "params": {"name": format!("fill{i}")}})).collect();
    run(&mut s, "command.batch", json!({"steps": filler}));
    let start = std::time::Instant::now();
    run(&mut s, "script.run", json!({"module": ID}));
    let took = start.elapsed();
    println!("script over {} glyphs: {took:?}", s.font().unwrap().glyphs.len());
    assert!(took.as_secs_f64() < 1.0, "{took:?}");
}
