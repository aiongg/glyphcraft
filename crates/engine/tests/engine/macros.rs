//! Macros and the Script commands: running, refusing, recording and the Macros folder.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use glyphcraft_engine::Session;
use glyphcraft_engine::extensions::LastRun;
use glyphcraft_engine::macros::MACRO_FORMAT_VERSION;
use glyphcraft_testkit::{rect, temp_dir};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn undo_labels(s: &Session) -> Vec<String> {
    s.doc().unwrap().history.undo.iter().map(|h| h.label.to_string()).collect()
}

/// A Macros folder held in memory, as the desktop app hands it over.
fn with_macros(s: &mut Session, files: &[(&str, Value)]) {
    let files = files.iter().map(|(path, m)| ((*path).to_string(), Ok(m.to_string().into_bytes()))).collect();
    s.extensions_mut().sync_macros(files, Default::default());
}

fn widen() -> Value {
    json!({
        "format": "glyphcraft.macro", "version": 1, "title": "Widen",
        "args": {"width": {"type": "int", "min": 0, "max": 5000, "default": 640}},
        "steps": [
            {"command": "glyph.newGlyph", "params": {"name": "w.alt"}},
            {"command": "spacing.setWidth", "params": {"glyphs": {"$arg": "glyphs"}, "value": {"$arg": "width"}}},
        ],
    })
}

#[test]
fn script_run_fills_placeholders_from_the_selection_as_one_undo_step() {
    let mut s = Session::with_document();
    let start = s.font().unwrap().clone();
    let out = run(&mut s, "script.run", json!({"macro": widen(), "glyphs": ["A"], "args": {"width": 700}}));
    assert_eq!(out["steps"], 2);
    let font = s.font().unwrap();
    assert!(font.glyph("w.alt").is_some());
    assert_eq!(font.glyph("A").unwrap().layers.first().map(|l| l.width), Some(700.0));
    assert_eq!(undo_labels(&s), ["Widen"]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap(), &start, "one undo takes back the whole macro");

    let dry = run(&mut s, "script.run", json!({"macro": widen(), "glyphs": ["A"], "dryRun": true}));
    assert_eq!(dry["steps"][1]["params"], json!({"glyphs": ["A"], "value": 640}));
    assert_eq!(s.font().unwrap(), &start, "a dry run changes nothing");
}

#[test]
fn script_run_refuses_unknown_commands_and_arguments_before_any_step_runs() {
    let mut s = Session::with_document();
    let start = s.font().unwrap().clone();
    let unknown_command = json!({"steps": [{"command": "glyph.newGlyph", "params": {"name": "x"}}, {"command": "glyph.noSuchThing"}]});
    let err = s.execute("script.run", &json!({"macro": unknown_command})).unwrap_err().to_string();
    assert!(err.contains("step 2") && err.contains("glyph.noSuchThing"), "{err}");
    let unknown_arg = json!({"steps": [{"command": "glyph.newGlyph", "params": {"name": {"$arg": "who"}}}]});
    let err = s.execute("script.run", &json!({"macro": unknown_arg})).unwrap_err().to_string();
    assert!(err.contains("who"), "{err}");
    assert!(s.execute("script.run", &json!({"macro": widen(), "glyphs": ["A"], "args": {"height": 3}})).is_err());
    let needs = json!({"requires": ["com.example.missing"], "steps": [{"command": "glyph.newGlyph", "params": {"name": "x"}}]});
    let err = s.execute("script.run", &json!({"macro": needs})).unwrap_err().to_string();
    assert!(err.contains("com.example.missing"), "{err}");
    let newer = json!({"format": "glyphcraft.macro", "version": MACRO_FORMAT_VERSION + 1});
    let err = s.execute("script.run", &json!({"macro": newer})).unwrap_err().to_string();
    assert!(err.contains("format version"), "{err}");
    assert_eq!(s.font().unwrap(), &start);
    assert!(undo_labels(&s).is_empty());
    assert!(s.extensions().last_run.is_none());
}

#[test]
fn script_run_failing_step_changes_nothing_and_is_named() {
    let mut s = Session::with_document();
    let start = s.font().unwrap().clone();
    let failing = json!({"steps": [
        {"command": "glyph.newGlyph", "params": {"name": "b.alt"}},
        {"command": "spacing.setWidth", "params": {"glyphs": ["nope"], "value": 1}},
    ]});
    let err = s.execute("script.run", &json!({"macro": failing})).unwrap_err().to_string();
    assert!(err.contains("step 2") && err.contains("spacing.setWidth"), "{err}");
    assert_eq!(s.font().unwrap(), &start);
    assert!(undo_labels(&s).is_empty());
    assert!(s.extensions().running_macros.is_empty());
}

#[test]
fn script_run_refuses_self_reference_and_deep_nesting() {
    let mut s = Session::with_document();
    let start = s.font().unwrap().clone();
    let mut files = vec![(
        "Self.fcmacro",
        json!({"format": "glyphcraft.macro", "version": 1, "steps": [{"command": "script.run", "params": {"macro": "Self"}}]}),
    )];
    let names: Vec<String> = (1..=9).map(|i| format!("M{i}.fcmacro")).collect();
    for i in 1..=9 {
        let step = if i < 9 {
            json!({"command": "script.run", "params": {"macro": format!("M{}", i + 1)}})
        } else {
            json!({"command": "glyph.newGlyph", "params": {"name": "deep"}})
        };
        files.push((names[i - 1].as_str(), json!({"format": "glyphcraft.macro", "version": 1, "steps": [step]})));
    }
    with_macros(&mut s, &files);
    let err = s.execute("script.run", &json!({"macro": "Self"})).unwrap_err().to_string();
    assert!(err.contains("runs itself"), "{err}");
    let err = s.execute("script.run", &json!({"macro": "M1"})).unwrap_err().to_string();
    assert!(err.contains("nested"), "{err}");
    assert_eq!(s.font().unwrap(), &start);
    // Eight levels are allowed.
    run(&mut s, "script.run", json!({"macro": "M2"}));
    assert!(s.font().unwrap().glyph("deep").is_some());
    assert_eq!(undo_labels(&s), ["M2"]);
    assert!(matches!(&s.extensions().last_run, Some(LastRun::Macro { path: Some(p), .. }) if p == "M2.fcmacro"));
}

#[test]
fn nested_macros_share_one_step_budget() {
    let mut s = Session::with_document();
    let start = s.font().unwrap().clone();
    let leaf = json!({"command": "colorPalette.list", "params": {}});
    let mut files = vec![("L4.fcmacro".to_string(), json!({"format": "glyphcraft.macro", "version": 1, "steps": vec![leaf; 1000]}))];
    for i in 1..=3 {
        let step = json!({"command": "script.run", "params": {"macro": format!("L{}", i + 1)}});
        files.push((format!("L{i}.fcmacro"), json!({"format": "glyphcraft.macro", "version": 1, "steps": vec![step; 100]})));
    }
    let files: Vec<(&str, Value)> = files.iter().map(|(p, m)| (p.as_str(), m.clone())).collect();
    with_macros(&mut s, &files);
    // 100 × 100 × 100 × 1,000 steps without a shared budget.
    let t = std::time::Instant::now();
    let err = s.execute("script.run", &json!({"macro": "L1"})).unwrap_err().to_string();
    assert!(err.contains("steps in all"), "{err}");
    assert!(t.elapsed() < std::time::Duration::from_secs(60), "{:?}", t.elapsed());
    assert_eq!(s.font().unwrap(), &start);
    // The next top-level run starts with the whole budget.
    let out = run(&mut s, "script.run", json!({"macro": "L3"}));
    assert_eq!(out["steps"], 100);
}

#[test]
fn the_results_a_run_keeps_share_one_limit() {
    use glyphcraft_engine::macros::MAX_RESULT_VALUES;
    let steps = json!([{"command": "colorPalette.list", "params": {}}]);
    let runs = [("command.batch", json!({"steps": steps})), ("script.run", json!({"macro": {"steps": steps}}))];
    for (id, params) in runs {
        let mut s = Session::with_document();
        // Inside a run whose steps' results are close to the limit.
        let e = s.one_step("Outer", |s| {
            s.extensions_mut().results_held = MAX_RESULT_VALUES - 3;
            s.execute(id, &params)
        });
        let e = e.unwrap_err().to_string();
        assert!(e.contains("results of the steps"), "{id}: {e}");
        // What a run held is given back: the next one has the whole limit.
        run(&mut s, id, params);
        assert_eq!(s.extensions().results_held, 0, "{id}");
    }
}

#[test]
fn a_cancelled_macro_is_a_cancel_not_a_failed_step() {
    use glyphcraft_engine::{EngineError, log::Console, work};
    let mut s = Session::with_document();
    let start = s.font().unwrap().clone();
    run(&mut s, "settings.set", json!({"id": "addons.useSystemConsoleForScriptOutput", "value": true}));
    let token = work::Token::new();
    let stop = token.clone();
    // The console gets a line after each step: the first one cancels the run.
    s.extensions_mut().console = Console::new(move |_| {
        stop.cancel();
    });
    let add = |name: &str| json!({"command": "glyph.newGlyph", "params": {"name": name}});
    let steps = json!({"steps": [add("x.one"), add("x.two")]});
    let result = work::with(token, None, || s.execute("script.run", &json!({"macro": steps})));
    assert!(matches!(result, Err(EngineError::Cancelled)), "{result:?}");
    assert_eq!(s.font().unwrap(), &start);
}

#[test]
fn a_recorded_macro_replays_to_the_same_font() {
    let mut s = Session::with_document();
    run(&mut s, "script.recordMacro", json!({"action": "start"}));
    run(&mut s, "glyph.newGlyph", json!({"name": "a.alt"}));
    run(&mut s, "font.customParameters.list", json!({"scope": "font"}));
    run(&mut s, "path.addPath", json!({"glyph": "a.alt", "nodes": rect(50.0, 0.0, 450.0, 500.0)}));
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["a.alt"], "value": 520}));
    let out = run(&mut s, "script.recordMacro", json!({"action": "stop", "title": "Make a.alt"}));
    assert_eq!(out["steps"], 3, "queries are not recorded: {out}");
    assert!(s.extensions().recording.is_none());

    let mut fresh = Session::with_document();
    run(&mut fresh, "script.run", json!({"macro": out["macro"]}));
    assert_eq!(fresh.font().unwrap(), s.font().unwrap());
    assert_eq!(undo_labels(&fresh), ["Make a.alt"]);

    // A re-run while recording is recorded as the macro it ran.
    run(&mut fresh, "edit.undo", json!({}));
    run(&mut fresh, "script.recordMacro", json!({"action": "start"}));
    run(&mut fresh, "script.rerunLast", json!({}));
    let again = run(&mut fresh, "script.recordMacro", json!({"action": "stop"}));
    assert_eq!(again["macro"]["steps"][0]["command"], "script.run");
    assert!(fresh.execute("script.recordMacro", &json!({"action": "stop"})).is_err(), "nothing is being recorded");
}

#[test]
fn rerun_last_runs_the_same_macro_on_a_new_selection() {
    let mut s = Session::with_document();
    assert!(s.execute("script.rerunLast", &json!({})).is_err(), "nothing has run yet");
    let set = json!({"format": "glyphcraft.macro", "version": 1, "title": "Set 610",
        "steps": [{"command": "spacing.setWidth", "params": {"glyphs": {"$arg": "glyphs"}, "value": 610}}]});
    with_macros(&mut s, &[("Spacing/Set 610.fcmacro", set)]);
    run(&mut s, "script.run", json!({"macro": "Set 610", "glyphs": ["A"]}));
    run(&mut s, "script.repeatLastAction", json!({"glyphs": ["B"]}));
    let font = s.font().unwrap();
    for name in ["A", "B"] {
        assert_eq!(font.glyph(name).unwrap().layers.first().map(|l| l.width), Some(610.0), "{name}");
    }
    assert_eq!(undo_labels(&s), ["Set 610", "Set 610"]);
}

/// Only a window has tabs of its own: without one an id that looks like theirs is a name like any other.
#[test]
fn a_tab_named_like_a_windows_is_recorded_without_a_window() {
    let mut s = Session::with_document();
    let params = json!({"tab": "window:notes", "glyphs": ["A"]});
    run(&mut s, "script.recordMacro", json!({"action": "start"}));
    run(&mut s, "editView.setText", params.clone());
    let out = run(&mut s, "script.recordMacro", json!({"action": "stop"}));
    assert_eq!((&out["macro"]["steps"][0]["params"], &out["leftOut"]), (&params, &json!(0)));
    assert!(s.journal().iter().any(|(id, given)| id == "editView.setText" && *given == params));
}

/// The list has what the folder has, also when a run that wrote a macro is undone; and the macro's steps are looked at as it runs.
#[test]
fn a_macro_written_by_a_run_that_fails_is_gone_from_the_list() {
    let dir = temp_dir("macros-undone").join("Macros");
    let mut s = Session::with_document();
    s.extensions_mut().macros_dir = Some(dir.clone());
    s.set_host_steps(|id, _| id == "layers.select");
    let new = |name: &str| json!({"command": "glyph.newGlyph", "params": {"name": name}});
    let save = |steps: Value| json!({"command": "script.saveActionSet", "params": {"name": "Made", "steps": steps, "replace": true}});
    let play = json!({"command": "script.run", "params": {"macro": "Made"}});
    run(&mut s, "command.batch", json!({"steps": [save(json!([new("a.one")])), play]}));
    let kept = s.extensions().find_macro("Made").unwrap().1.clone();
    for (steps, said) in [
        (json!([new("a.two"), save(json!([{"command": "layers.select", "params": {}}])), play]), "send it by itself"),
        (json!([save(json!([new("a.two")])), {"command": "glyph.newGlyph", "params": {"name": "a.one"}}]), "a.one"),
    ] {
        let e = s.execute("command.batch", &json!({"steps": steps})).unwrap_err().to_string();
        assert!(e.contains(said), "{e}");
        assert_eq!(s.extensions().find_macro("Made").unwrap().1, &kept);
        assert!(s.font().unwrap().glyph("a.two").is_none());
    }
    std::fs::remove_file(dir.join("Made.fcmacro")).unwrap();
    glyphcraft_engine::macros::poll(s.extensions_mut());
    assert!(s.execute("command.batch", &json!({"steps": [save(json!([])), {"command": "glyph.newGlyph", "params": {"name": "a.one"}}]})).is_err());
    assert!(s.extensions().find_macro("Made").is_none() && !dir.join("Made.fcmacro").exists());
}

/// A macro that is saved anew while another one runs it is run as it was saved, by its name and by its file, whichever way it
/// was saved.
#[test]
fn a_macro_saved_during_a_run_is_run_as_saved() {
    let dir = temp_dir("macros-saved-in-a-run");
    let mut s = Session::with_document();
    s.extensions_mut().macros_dir = Some(dir.join("Macros"));
    run(&mut s, "script.openScriptsFolder", json!({}));
    std::fs::create_dir_all(dir.join("Macros/Tools")).unwrap();
    let [beside, inside, deeper] = ["Beside", "Macros/Inside", "Macros/Tools/Deeper"].map(|file| dir.join(format!("{file}.fcmacro")));
    let [own, linked] = ["Own", "Linked"].map(|name| dir.join(format!("Macros/{name}.fcmacro")));
    // One of the folder is a link to a file elsewhere.
    #[cfg(unix)]
    {
        let away = dir.join("Away.fcmacro");
        std::fs::write(&away, json!({"format": "glyphcraft.macro", "version": 1, "title": "Linked", "steps": []}).to_string()).unwrap();
        std::os::unix::fs::symlink(&away, &linked).unwrap();
    }
    // The name, the file it is saved to (else the Macros folder), and what the run names it by.
    let cases = [
        ("Inner", None, json!("Inner")),
        ("Beside", Some(&beside), json!(beside)),
        ("Inside", Some(&inside), json!("Inside")),
        ("Deeper", Some(&deeper), json!("Tools/Deeper")),
        ("Own", None, json!(own)),
        ("Linked", None, json!(linked)),
    ];
    for (name, path, called) in cases {
        let save = |glyph: &str| {
            let steps = json!([{"command": "glyph.newGlyph", "params": {"name": format!("{name}.{glyph}")}}]);
            let mut params = json!({"name": name, "replace": true, "steps": steps});
            if let Some(path) = path {
                params["path"] = json!(path);
            }
            params
        };
        run(&mut s, "script.saveActionSet", save("one"));
        let call = json!({"command": "script.run", "params": {"macro": called}});
        let outer = json!({"steps": [call, {"command": "script.saveActionSet", "params": save("two")}, call]});
        run(&mut s, "script.run", json!({"macro": outer}));
        for glyph in ["one", "two"] {
            assert!(s.font().unwrap().glyph(&format!("{name}.{glyph}")).is_some(), "{name}.{glyph}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_macros_folder_is_listed_saved_to_and_run_from() {
    let dir = temp_dir("macros-folder").join("Macros");
    let mut s = Session::with_document();
    assert!(s.execute("script.reloadScripts", &json!({})).is_err(), "no Macros folder yet");
    s.extensions_mut().macros_dir = Some(dir.clone());
    let opened = run(&mut s, "script.openScriptsFolder", json!({}));
    assert_eq!(opened["path"], dir.display().to_string());
    std::fs::create_dir_all(dir.join("Tools")).unwrap();
    let write = |path: &str, title: &str| {
        let m = json!({"format": "glyphcraft.macro", "version": 1, "title": title, "steps": [{"command": "glyph.newGlyph", "params": {"name": path.replace(['/', '.'], "_")}}]});
        std::fs::write(dir.join(path), m.to_string()).unwrap();
    };
    write("b.fcmacro", "Alpha");
    write("a.fcmacro", "Zulu");
    write("c.fcmacro", "");
    write("Tools/t.fcmacro", "Tool");
    std::fs::write(dir.join("broken.fcmacro"), "{").unwrap();
    std::fs::write(dir.join("notes.txt"), "not a macro").unwrap();
    let out = run(&mut s, "script.reloadScripts", json!({}));
    assert_eq!(out["changed"], true);
    let titles: Vec<&str> = out["macros"].as_array().unwrap().iter().map(|e| e["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["Tool", "Alpha", "broken", "c", "Zulu"], "folders first, then titles; an untitled macro shows its file name");
    assert!(out["macros"][2]["error"].is_string());
    assert!(!glyphcraft_engine::macros::poll(s.extensions_mut()), "nothing changed since");

    run(&mut s, "script.run", json!({"macro": "Tools/t.fcmacro"}));
    assert!(s.font().unwrap().glyph("Tools_t_fcmacro").is_some());

    let saved = run(&mut s, "script.saveActionSet", json!({"name": "Make x", "steps": [{"command": "glyph.newGlyph", "params": {"name": "x.alt"}}]}));
    assert!(dir.join("Make x.fcmacro").is_file(), "{saved}");
    assert!(s.extensions().find_macro("Make x").is_some());
    assert!(s.execute("script.saveActionSet", &json!({"name": "Make x", "steps": []})).is_err(), "an existing file needs replace");
    assert!(s.execute("script.saveActionSet", &json!({"name": "Bad", "steps": [{"command": "no.such"}]})).is_err());
    assert!(!dir.join("Bad.fcmacro").exists(), "a refused set writes nothing");
    run(&mut s, "script.runActionSet", json!({"set": "Make x"}));
    assert!(s.font().unwrap().glyph("x.alt").is_some());

    run(&mut s, "script.recordMacro", json!({"action": "start"}));
    run(&mut s, "glyph.newGlyph", json!({"name": "rec"}));
    run(&mut s, "script.recordMacro", json!({"action": "stop", "name": "Recorded"}));
    let file = std::fs::read(dir.join("Recorded.fcmacro")).unwrap();
    let m = glyphcraft_engine::macros::Macro::parse(&file).unwrap();
    assert_eq!(m.steps.len(), 1);
    assert_eq!(m.title, "Recorded");
}

const FOUR_LINES: &str = "glyph.newGlyph {\"name\": \"one\"}\nglyph.newGlyph {\"name\": \"two\"}\n\nrun --cmd glyph.newGlyph --params '{\"name\": \"three\"}' --cmd glyph.newGlyph --params '{\"name\": \"four\"}'";

#[test]
fn script_run_text_runs_a_range_of_lines_as_one_undo_step() {
    let mut s = Session::with_document();
    let start = s.font().unwrap().clone();
    let out = run(&mut s, "script.runText", json!({"text": FOUR_LINES, "first": 2, "last": 4, "header": {"title": "Panel"}}));
    assert_eq!(out["steps"], 3, "line 3 is blank and line 4 names two commands");
    let font = s.font().unwrap();
    assert!(font.glyph("one").is_none(), "line 1 is outside the range");
    assert!(["two", "three", "four"].iter().all(|g| font.glyph(g).is_some()));
    assert_eq!(undo_labels(&s), ["Panel"]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap(), &start, "one undo takes back every line");

    let err = s.execute("script.runText", &json!({"text": FOUR_LINES, "first": 3, "last": 5})).unwrap_err().to_string();
    assert!(err.contains("1 to 4"), "{err}");
    let err = s.execute("script.runText", &json!({"text": FOUR_LINES, "first": 3, "last": 3})).unwrap_err().to_string();
    assert!(err.contains("no steps"), "{err}");
}

#[test]
fn script_run_text_names_a_bad_line_and_runs_nothing() {
    let mut s = Session::with_document();
    let start = s.font().unwrap().clone();
    let text = "glyph.newGlyph {\"name\": \"x\"}\nglyph.newGlyph {\"name\": \n glyph.noSuchThing\nglyph.newGlyph {\"name\": {\"$arg\": \"who\"}}";
    let err = s.execute("script.runText", &json!({"text": text})).unwrap_err().to_string();
    assert!(err.contains("line 2") && err.contains("2 more lines"), "{err}");
    assert_eq!(s.font().unwrap(), &start, "nothing runs when a line does not read");

    let parsed = run(&mut s, "script.parseText", json!({"text": text}));
    assert_eq!(parsed["lines"], 4);
    assert_eq!(parsed["steps"], json!([{"line": 1, "command": "glyph.newGlyph", "params": {"name": "x"}}]));
    let bad: Vec<u64> = parsed["errors"].as_array().unwrap().iter().map(|e| e["line"].as_u64().unwrap()).collect();
    assert_eq!(bad, [2, 3, 4]);
    assert!(parsed["errors"][1]["message"].as_str().unwrap().contains("glyph.noSuchThing"));
    let declared = run(&mut s, "script.parseText", json!({"text": text, "first": 4, "header": {"args": {"who": {"type": "string"}}}}));
    assert_eq!(declared["errors"], json!([]), "a declared argument reads");

    // A step that fails while running is named by its line, and its earlier lines are taken back.
    let failing = "glyph.newGlyph {\"name\": \"fresh\"}\n\nspacing.setWidth {\"glyphs\": [\"nope\"], \"value\": 1}";
    let err = s.execute("script.runText", &json!({"text": failing})).unwrap_err().to_string();
    assert!(err.contains("line 3") && err.contains("spacing.setWidth"), "{err}");
    assert_eq!(s.font().unwrap(), &start);
    assert!(undo_labels(&s).is_empty());
}

/// Open Scripts Folder is refused while no Macros folder is set (headless by default); with one set it creates the
/// folder and its missing parents, answers its path each time, and changes no font, undo step or recording.
#[test]
fn open_scripts_folder_creates_the_folder_or_is_refused_without_one() {
    let mut s = Session::with_document();
    let font = s.font().unwrap().clone();
    assert!(s.execute("script.openScriptsFolder", &json!({})).is_err(), "no Macros folder is set");

    let dir = temp_dir("open-scripts-folder").join("Deep").join("Macros");
    assert!(!dir.exists());
    s.extensions_mut().macros_dir = Some(dir.clone());
    run(&mut s, "script.recordMacro", json!({"action": "start"}));
    for _ in 0..2 {
        let opened = run(&mut s, "script.openScriptsFolder", json!({}));
        assert_eq!(opened, json!({"path": dir.display().to_string()}));
        assert!(dir.is_dir());
    }
    let recorded = run(&mut s, "script.recordMacro", json!({"action": "stop"}));
    assert_eq!(recorded["steps"], 0, "opening the folder is not recorded: {recorded}");
    assert_eq!(s.font().unwrap(), &font);
    assert!(undo_labels(&s).is_empty());

    // A file where the folder should be: refused, and the file is left alone.
    let file = temp_dir("open-scripts-folder-file").join("Macros");
    std::fs::write(&file, "not a folder").unwrap();
    s.extensions_mut().macros_dir = Some(file.clone());
    assert!(s.execute("script.openScriptsFolder", &json!({})).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "not a folder");
}

#[test]
fn a_step_takes_what_an_earlier_step_returned() {
    let mut s = Session::with_document();
    let before = s.font().unwrap().clone();
    let step_name = json!({"$step": 1, "pointer": "/name"});
    let steps = json!([
        {"command": "glyph.newGlyph"},
        {"command": "spacing.setWidth", "params": {"glyphs": [step_name.clone()], "value": 321}}
    ]);
    let dry = run(&mut s, "script.run", json!({"macro": {"steps": steps.clone()}, "dryRun": true}));
    assert_eq!(dry["steps"][1]["params"]["glyphs"], json!([step_name.clone()]));

    let out = run(&mut s, "script.run", json!({"macro": {"steps": steps}}));
    let name = out["results"][0]["name"].as_str().unwrap().to_string();
    assert_eq!(s.font().unwrap().glyph(&name).unwrap().layers[0].width, 321.0);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap(), &before);

    // The same as lines of macro text, where the number counts the steps run.
    let text = "glyph.newGlyph {\"name\": \"x.alt\"}\n\nspacing.setWidth {\"glyphs\": [{\"$step\": 1, \"pointer\": \"/name\"}], \"value\": 77}";
    run(&mut s, "script.runText", json!({"text": text}));
    assert_eq!(s.font().unwrap().glyph("x.alt").unwrap().layers[0].width, 77.0);
}

#[test]
fn a_reference_that_cannot_be_filled_changes_nothing() {
    let mut s = Session::with_document();
    let before = s.font().unwrap().clone();
    let widen = |glyph: Value| {
        json!({"args": {"name": {}}, "steps": [
            {"command": "glyph.newGlyph", "params": {"name": "x.alt"}},
            {"command": "spacing.setWidth", "params": {"glyphs": [glyph], "value": 1}},
            // A real reference, so the macro is one that reads them.
            {"command": "spacing.setWidth", "params": {"glyphs": [{"$step": 1, "pointer": "/name"}], "value": 2}}
        ]})
    };
    let nothing = "step 2 (`spacing.setWidth`) failed: step 1's result has nothing at \"/missing\"";
    for (glyph, args, why) in [
        (json!({"$step": 1, "pointer": "/missing"}), json!({}), nothing),
        (json!({"$step": 2}), json!({}), "earlier step"),
        // An argument's value is data: a reference in it is not followed.
        (json!({"$arg": "name"}), json!({"name": {"$step": 1, "pointer": "/name"}}), "step 2 (`spacing.setWidth`) failed"),
    ] {
        let p = json!({"macro": widen(glyph), "args": args});
        let e = s.execute("script.run", &p).unwrap_err().to_string();
        assert!(e.contains(why), "{e}");
        assert_eq!(s.font().unwrap(), &before);
    }
}
