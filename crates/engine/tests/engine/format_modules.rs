//! Format modules: `file.open` reads a file through one and `file.exportWithModule` writes the font through one; the
//! menus and pickers list their formats; and a module that returns a bad font or fails changes nothing.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use base64::Engine as _;
use glyphcraft_engine::Session;
use glyphcraft_engine::recovery::{self, Copies, INTERVAL};
use glyphcraft_plugins::wat;
use glyphcraft_testkit::temp_dir;
use serde_json::{Value, json};

const ID: &str = "org.test.toy";

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn err(s: &mut Session, id: &str, p: Value) -> String {
    match s.execute(id, &p) {
        Ok(v) => panic!("{id} should fail, gave {v}"),
        Err(e) => e.to_string(),
    }
}

fn install(s: &mut Session, text: &str) {
    let data = base64::engine::general_purpose::STANDARD.encode(::wat::parse_str(text).unwrap());
    run(s, "plugin.installFromFile", json!({"dataBase64": data, "replace": true}));
}

#[test]
fn a_toy_format_round_trips_a_font_and_its_document_is_view_only() {
    let dir = temp_dir("format-module-round-trip");
    let path = dir.join("Font.TOY");
    let path = path.to_str().unwrap();
    let mut s = Session::with_document();
    install(&mut s, &wat::toy_format(ID));
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["a"], "value": 321}));

    let out = run(&mut s, "file.exportWithModule", json!({"module": ID, "path": path}));
    let file = std::fs::read(path).unwrap();
    assert_eq!(out["bytes"], file.len());
    assert!(file.starts_with(b"T{"), "the module's own bytes are written");
    assert!(s.doc().unwrap().path.is_none(), "an export keeps the document's file");

    let mut t = Session::new();
    install(&mut t, &wat::toy_format(ID));
    let opened = run(&mut t, "file.open", json!({"path": path}));
    assert_eq!(opened["module"], ID);
    assert_eq!(opened["viewOnly"], true);
    let (before, after) = (s.font().unwrap(), t.font().unwrap());
    assert_eq!(after.glyphs.len(), before.glyphs.len());
    assert_eq!(after.glyph("a").unwrap().layers[0].width, 321.0);
    // Save has no writer for the format, so the file stays as it is.
    run(&mut t, "spacing.setWidth", json!({"glyphs": ["a"], "value": 400}));
    err(&mut t, "file.save", json!({}));
    assert_eq!(std::fs::read(path).unwrap(), file);
    // Exporting writes the change back.
    run(&mut t, "file.exportWithModule", json!({"module": ID, "path": path}));
    let mut u = Session::new();
    install(&mut u, &wat::toy_format(ID));
    run(&mut u, "file.open", json!({"path": path}));
    assert_eq!(u.font().unwrap().glyph("a").unwrap().layers[0].width, 400.0);
}

#[test]
fn an_export_writes_only_the_modules_own_kind_of_file() {
    let dir = temp_dir("format-module-extension");
    let source = dir.join("Font.glyphs");
    std::fs::write(&source, "keep me").unwrap();
    let mut s = Session::with_document();
    install(&mut s, &wat::toy_format(ID));
    let e = err(&mut s, "file.exportWithModule", json!({"module": ID, "path": source.to_str().unwrap()}));
    assert!(e.contains(".toy"), "{e}");
    assert_eq!(std::fs::read(&source).unwrap(), b"keep me");

    // Nor does a module that only opens.
    let open_only = wat::format_manifest(ID, &["toy"]).replace("\"version\"", "\"modes\":[\"open\"],\"version\"");
    install(&mut s, &wat::module_abi(2, &open_only, wat::ECHO, "", 2));
    let e = err(&mut s, "file.exportWithModule", json!({"module": ID, "path": dir.join("No.toy").to_str().unwrap()}));
    assert!(e.contains("does not export"), "{e}");
    assert!(s.query("menus.dynamicRows", &json!({})).unwrap()["export"].as_array().unwrap().is_empty());

    // A module that fails writes nothing.
    let path = dir.join("Font.toy");
    let failing = wat::module_abi(2, &wat::format_manifest(ID, &["toy"]), "(i64.const -3)", "", 2);
    install(&mut s, &failing);
    let e = err(&mut s, "file.exportWithModule", json!({"module": ID, "path": path.to_str().unwrap()}));
    assert!(e.contains("-3"), "{e}");
    assert!(!path.exists());
}

#[test]
fn what_a_module_returns_is_checked_like_an_opened_file() {
    let dir = temp_dir("format-module-checks");
    let path = dir.join("Font.toy");
    std::fs::write(&path, "x").unwrap();
    let path = path.to_str().unwrap();
    let native = glyphcraft_format::save(Session::with_document().font().unwrap()).unwrap();
    let mut bad: Value = serde_json::from_slice(&native).unwrap();
    bad["font"]["units_per_em"] = json!(0);
    let cases = [
        (bad.to_string(), "units"),
        (r#"{"format":"glyphcraft","version":999999,"font":{}}"#.to_string(), ""),
        (r#"{"format":"something else"}"#.to_string(), ""),
        (r#"{"error":"bad header"}"#.to_string(), "bad header"),
    ];
    let mut s = Session::new();
    for (output, why) in cases {
        install(&mut s, &wat::format_returning(ID, &["toy"], &output));
        let e = err(&mut s, "file.open", json!({"path": path}));
        assert!(e.to_lowercase().contains(why), "{why}: {e}");
        assert!(s.documents().is_empty());
    }
}

#[test]
fn a_module_is_chosen_by_name_or_by_extension_and_two_claimants_need_a_name() {
    let dir = temp_dir("format-module-choice");
    let native = glyphcraft_format::save(Session::with_document().font().unwrap()).unwrap();
    let tagged = [b"T".as_slice(), &native].concat();
    let (claimed, other) = (dir.join("Font.toy"), dir.join("Font.bin"));
    std::fs::write(&claimed, &tagged).unwrap();
    std::fs::write(&other, &tagged).unwrap();
    let mut s = Session::new();
    install(&mut s, &wat::toy_format(ID));
    // Another extension is not the module's unless it is named.
    err(&mut s, "file.open", json!({"path": other.to_str().unwrap()}));
    let opened = run(&mut s, "file.open", json!({"path": other.to_str().unwrap(), "module": ID}));
    assert_eq!(opened["module"], ID);

    install(&mut s, &wat::toy_format("org.test.toy2"));
    let e = err(&mut s, "file.open", json!({"path": claimed.to_str().unwrap()}));
    assert!(e.contains("org.test.toy2"), "{e}");
    let opened = run(&mut s, "file.open", json!({"path": claimed.to_str().unwrap(), "module": "org.test.toy2"}));
    assert_eq!(opened["module"], "org.test.toy2");

    // A module that cannot run says why, rather than leaving the file to the built-in readers.
    let mut off = Session::new();
    install(&mut off, &wat::toy_format(ID));
    off.extensions_mut().set_module_enabled(ID, false).unwrap();
    let e = err(&mut off, "file.open", json!({"path": claimed.to_str().unwrap()}));
    assert!(e.contains("turned off"), "{e}");
}

/// The parameter of [`toy_when_on`] as the manifest declares it.
const ON: &str = r#"{"type":"int","min":0,"max":9,"default":0}"#;

/// Opens a toy file only when its parameter `on`, the last value of the parameter block, is 1. `more` goes into the
/// manifest.
fn toy_when_on(on: &str, more: &str) -> String {
    let manifest = wat::format_manifest(ID, &["toy"]).replace("\"version\"", &format!("{more}\"params\":{{\"on\":{on}}},\"version\""));
    let run_body = "(if (result i64) (i32.eq (i32.load8_u (i32.sub (i32.add (local.get $pp) (local.get $pl)) (i32.const 3))) (i32.const 49))
      (then (i64.or (i64.shl (i64.extend_i32_u (i32.sub (local.get $il) (i32.const 1))) (i64.const 32))
        (i64.extend_i32_u (i32.add (local.get $in) (i32.const 1)))))
      (else (i64.const -7)))";
    wat::module_abi(2, &manifest, run_body, "", 2)
}

/// A toy file of the starting font with `width` on its `a`.
fn write_toy(path: &std::path::Path, width: f64) {
    let mut font = Session::with_document().font().unwrap().clone();
    font.glyph_mut("a").unwrap().layers[0].width = width;
    std::fs::write(path, [b"T".as_slice(), &glyphcraft_format::save(&font).unwrap()].concat()).unwrap();
}

fn warnings(reply: &Value) -> String {
    reply["warnings"].as_array().unwrap().iter().map(|w| w.as_str().unwrap()).collect::<Vec<_>>().join("\n")
}

/// Work on a file a format module opened comes back through the same module and parameters: nothing the file always held
/// counts as changed, a later change does, and the file is never written over with another format.
#[test]
fn recovered_work_reads_its_file_through_the_module_that_opened_it() {
    let dir = temp_dir("format-module-recovery");
    for name in ["Font.bin", "Font.toy"] {
        let path = dir.join(name);
        write_toy(&path, 300.0);
        let copies = dir.join(format!("{name}-copies"));
        let mut s = Session::new();
        s.recovery_start(Some(Box::new(Copies::at(&copies).unwrap())));
        install(&mut s, &toy_when_on(ON, ""));
        run(&mut s, "file.open", json!({"path": path, "module": ID, "params": {"on": 1}}));
        run(&mut s, "glyph.newGlyph", json!({"name": "mine"}));
        s.recovery_tick(0.0, false);
        s.recovery_tick(INTERVAL.as_secs_f64() + 1.0, false);
        drop(s);

        let mut t = Session::new();
        t.recovery_start(Some(Box::new(Copies::at(&copies).unwrap())));
        install(&mut t, &toy_when_on(ON, ""));
        let reply = run(&mut t, "app.recoverDocuments", json!({"answer": "recover"}));
        assert_eq!(warnings(&reply["recovered"]), "", "{name}");
        let doc = t.doc().unwrap();
        assert!(doc.modified() && doc.view_only() && doc.path.as_deref() == Some(path.as_path()), "{name}");
        let review = run(&mut t, "file.reviewExternalChanges", json!({}));
        assert_eq!(review["changed"], false, "{name}: {review}");
        let before = std::fs::read(&path).unwrap();
        err(&mut t, "file.save", json!({"force": true}));
        assert_eq!(std::fs::read(&path).unwrap(), before, "{name}");
        write_toy(&path, 654.0);
        let out = run(&mut t, "file.reviewExternalChanges", json!({"accept": "all"}));
        assert_eq!((out["glyphs"].as_array().unwrap().len(), &out["glyphs"][0]["glyph"]), (1, &json!("a")), "{name}: {out}");
        assert_eq!(t.font().unwrap().glyph("a").unwrap().layers[0].width, 654.0, "{name}");
        assert!(t.font().unwrap().glyph("mine").is_some(), "{name}");
        // The copy of the recovered document names the module too.
        t.recovery_tick(0.0, false);
        drop(t);

        // Without the module the work still opens, and says why its file is not read.
        let mut u = Session::new();
        u.recovery_start(Some(Box::new(Copies::at(&copies).unwrap())));
        let reply = run(&mut u, "app.recoverDocuments", json!({"answer": "recover"}));
        let said = warnings(&reply["recovered"]);
        assert!(said.contains(ID) && said.contains("not compared"), "{name}: {said}");
        assert!(u.font().unwrap().glyph("mine").is_some() && u.doc().unwrap().view_only(), "{name}");
        assert!(err(&mut u, "file.reviewExternalChanges", json!({})).contains("was not read here"), "{name}");
    }
}

/// A module that changed since is a warning whether or not it still takes the parameters, and a copy that names no module
/// has its file read by extension.
#[test]
fn a_changed_module_or_a_copy_without_one_still_recovers_the_work() {
    let dir = temp_dir("format-module-recovery-changed");
    let path = dir.join("Font.toy");
    write_toy(&path, 300.0);
    let mut work = Session::with_document();
    install(&mut work, &toy_when_on(ON, ""));
    let sha256 = run(&mut work, "plugin.info", json!({"id": ID}))["sha256"].clone();
    run(&mut work, "file.open", json!({"path": path, "params": {"on": 1}}));
    run(&mut work, "glyph.newGlyph", json!({"name": "mine"}));
    let copy = dir.join("copy.glyphcraft");
    std::fs::write(&copy, recovery::encode(work.font().unwrap()).unwrap()).unwrap();

    let full = json!({"path": copy, "original": path, "module": ID, "params": {"on": 1}, "moduleSha256": sha256});
    let old = json!({"path": copy, "original": path});
    let newer = toy_when_on(ON, "\"description\":\"Newer\",");
    let strict = toy_when_on(r#"{"type":"bool","default":false}"#, "");
    // The module, the parameters, whether the file is compared with, and what the warnings say.
    let cases = [
        (toy_when_on(ON, ""), &full, true, vec![]),
        (newer, &full, true, vec!["not the one"]),
        (strict, &full, false, vec!["not the one", "true or false", "not compared"]),
        // By extension, with the default parameter, which this module fails on.
        (toy_when_on(ON, ""), &old, false, vec!["-7", "not compared"]),
        (wat::toy_format(ID), &old, true, vec![]),
    ];
    for (i, (module, params, compared, said)) in cases.into_iter().enumerate() {
        let mut s = Session::new();
        install(&mut s, &module);
        let reply = run(&mut s, "file.openRecovered", params.clone());
        let text = warnings(&reply);
        assert!(said.iter().all(|w| text.contains(w)) && text.is_empty() == said.is_empty(), "{i}: {text}");
        assert!(s.font().unwrap().glyph("mine").is_some() && s.doc().unwrap().modified(), "{i}");
        assert_eq!(s.execute("file.reviewExternalChanges", &json!({})).is_ok(), compared, "{i}");
        // The file is the module's: no save writes a font of ours into it.
        let before = std::fs::read(&path).unwrap();
        err(&mut s, "file.save", json!({"force": true}));
        assert_eq!(std::fs::read(&path).unwrap(), before, "{i}");
    }
    let mut s = Session::new();
    assert!(err(&mut s, "file.openRecovered", json!({"path": copy, "params": {"on": 1}})).contains("module"));
    assert!(s.documents().is_empty());
}

#[test]
fn a_changed_file_is_read_again_as_it_was_opened() {
    let dir = temp_dir("format-module-reread");
    // By an extension the module does not claim, and by its own with a parameter that is not the default.
    for name in ["Font.bin", "Font.toy"] {
        let path = dir.join(name);
        write_toy(&path, 300.0);
        let mut s = Session::new();
        install(&mut s, &toy_when_on(ON, ""));
        assert!(err(&mut s, "file.open", json!({"path": path, "module": ID})).contains("-7"));
        run(&mut s, "file.open", json!({"path": path, "module": ID, "params": {"on": 1}}));
        write_toy(&path, 654.0);
        let out = run(&mut s, "file.reviewExternalChanges", json!({"accept": "all"}));
        assert_eq!((out["glyphs"].as_array().unwrap().len(), &out["glyphs"][0]["glyph"]), (1, &json!("a")), "{name}: {out}");
        assert_eq!(s.font().unwrap().glyph("a").unwrap().layers[0].width, 654.0, "{name}");
    }
}

#[test]
fn the_formats_are_listed_in_the_export_menu_the_pickers_and_the_module_list() {
    let mut s = Session::with_document();
    install(&mut s, &wat::toy_format(ID));
    let rows = s.query("menus.dynamicRows", &json!({})).unwrap();
    assert_eq!(rows["export"][0]["command"], "file.exportWithModule");
    assert_eq!(rows["export"][0]["params"], json!({"module": ID}));
    assert_eq!(rows["export"][0]["enabled"], true);

    let open = s.query("file.pickerRequest", &json!({"command": "file.open"})).unwrap();
    assert!(open["filters"][1]["extensions"].as_array().unwrap().contains(&json!("toy")));
    let save = s.query("file.pickerRequest", &json!({"command": "file.exportWithModule", "params": {"module": ID}})).unwrap();
    assert_eq!(save["suggestedExtension"], "toy");
    let class = s.query("file.classifyPath", &json!({"path": "/x/Font.toy"})).unwrap();
    assert_eq!(class["opensAs"], "font");

    let list = s.query("pluginManager.list", &json!({"type": "format"})).unwrap();
    assert_eq!(list["entries"][0]["id"], ID);
    let info = s.query("plugin.info", &json!({"id": ID})).unwrap();
    assert_eq!((&info["extensions"], &info["modes"]), (&json!(["toy"]), &json!(["open", "export"])));
}
