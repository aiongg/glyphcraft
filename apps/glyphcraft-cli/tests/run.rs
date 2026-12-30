//! `glyphcraft-cli run --session`, `--undo-group`, TOML parameter files and a repeated `--in`, run
//! as a user runs them.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use glyphcraft_engine::Session;
use serde_json::{Value, json};

/// Runs the CLI with `stdin` on its standard input.
fn cli_with(args: &[&str], stdin: &str) -> (i32, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A run that refuses its arguments may be gone before it is written to.
    let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
    let out = child.wait_with_output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

fn cli(args: &[&str]) -> (i32, String, String) {
    cli_with(args, "")
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-run-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Saves a new font with the glyphs `names` added, as `file` in `dir`.
fn source(dir: &Path, file: &str, names: &[&str]) -> String {
    let mut s = Session::with_document();
    for name in names {
        s.execute("glyph.newGlyph", &json!({"name": name})).unwrap();
    }
    let path = dir.join(file);
    s.execute("file.saveAs", &json!({"path": path})).unwrap();
    path.to_string_lossy().into_owned()
}

fn lines(text: &str) -> Vec<Value> {
    text.lines().map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{l}: {e}"))).collect()
}

#[test]
fn a_session_answers_each_request_line_with_its_id() {
    let requests = [
        json!({"id": 1, "method": "engine.execute", "params": {"command": "glyph.newGlyph", "params": {"name": "Q.alt"}}}),
        json!({"id": "two", "command": "glyph.newGlyph", "params": {"name": "Q.alt"}}),
        json!({"id": 3, "method": "control.methods"}),
    ]
    .map(|r| r.to_string())
    .join("\n");
    let (code, stdout, stderr) = cli_with(&["run", "--settings-dir", "", "--session"], &format!("{requests}\nnot json\n"));
    assert_eq!(code, 0, "{stderr}");
    let replies = lines(&stdout);
    assert_eq!(replies.len(), 4, "{stdout}");
    assert_eq!((replies[0]["id"].clone(), replies[0]["ok"].clone()), (json!(1), json!(true)), "{stdout}");
    assert_eq!((replies[1]["id"].clone(), replies[1]["ok"].clone()), (json!("two"), json!(false)), "the glyph exists now: {stdout}");
    assert!(replies[1]["error"].is_string());
    assert_eq!(replies[2]["id"], json!(3));
    assert!(replies[2]["result"]["methods"].is_array());
    assert_eq!((replies[3]["id"].clone(), replies[3]["ok"].clone()), (Value::Null, json!(false)), "a line that is no request is answered, not fatal");
}

#[test]
fn a_session_runs_on_the_documents_the_run_opened_and_saves_them_at_the_end() {
    let dir = scratch("session-save");
    let file = source(&dir, "A.glyphcraft", &["OnlyHere"]);
    let request = json!({"id": 1, "command": "glyph.newGlyph", "params": {"name": "Added"}}).to_string();
    let (code, stdout, stderr) = cli_with(&["run", "--settings-dir", "", "--in", &file, "--session", "--save"], &format!("{request}\n"));
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(lines(&stdout)[0]["ok"], json!(true), "{stdout}");
    let (code, _, stderr) = cli(&["run", "--settings-dir", "", "--in", &file, "--cmd", "glyph.newGlyph", "--params", r#"{"name": "Added"}"#]);
    assert_eq!(code, 4, "the saved file holds the glyph the session added: {stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_session_previews_live_and_saves_no_preview_left_open() {
    let dir = scratch("session-preview");
    let file = source(&dir, "A.glyphcraft", &[]);
    let preview = |name: &str| json!({"id": 2, "method": "interaction.preview", "params": {"command": "glyph.newGlyph", "params": {"name": name}}});
    let begin = json!({"id": 1, "method": "interaction.begin", "params": {"label": "Add"}});
    let requests = [begin.clone(), preview("Kept"), json!({"id": 3, "method": "interaction.commit"}), begin, preview("Dropped")];
    let input: String = requests.iter().map(|r| format!("{r}\n")).collect();
    let (code, stdout, stderr) = cli_with(&["run", "--settings-dir", "", "--in", &file, "--session", "--save"], &input);
    assert_eq!(code, 0, "{stderr}");
    assert!(lines(&stdout).iter().take(5).all(|r| r["ok"] == json!(true)), "{stdout}");
    for (name, exit) in [("Kept", 4), ("Dropped", 0)] {
        let params = json!({"name": name}).to_string();
        let (code, _, stderr) = cli(&["run", "--settings-dir", "", "--in", &file, "--cmd", "glyph.newGlyph", "--params", &params]);
        assert_eq!(code, exit, "{name}: {stderr}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failing_step_in_an_undo_group_keeps_nothing() {
    let dir = scratch("undo-fail");
    let kept = dir.join("kept.glyphcraft");
    let script = dir.join("steps.txt");
    std::fs::write(
        &script,
        format!("glyph.newGlyph {{\"name\": \"Q.alt\"}}\nfile.saveAs {{\"path\": {}}}\nglyph.newGlyph {{\"name\": \"A\"}}\n", json!(kept)),
    )
    .unwrap();
    let (code, stdout, stderr) = cli(&["run", "--settings-dir", "", "--undo-group", "Three steps", "--script", script.to_str().unwrap()]);
    assert_eq!(code, 4, "{stderr}");
    assert!(stdout.is_empty(), "no result line is printed for steps that were undone: {stdout}");
    assert!(stderr.contains("nothing was kept"), "{stderr}");
    assert!(!kept.exists(), "the file a step wrote is removed again");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_undo_group_is_one_undo_step() {
    let script = scratch("undo-one").join("steps.txt");
    std::fs::write(&script, "glyph.newGlyph {\"name\": \"X1\"}\nglyph.newGlyph {\"name\": \"X2\"}\n").unwrap();
    let requests = [
        json!({"id": 1, "command": "edit.undo"}),
        json!({"id": 2, "command": "glyph.newGlyph", "params": {"name": "X1"}}),
        json!({"id": 3, "command": "glyph.newGlyph", "params": {"name": "X2"}}),
    ]
    .map(|r| r.to_string())
    .join("\n");
    let (code, stdout, stderr) =
        cli_with(&["run", "--settings-dir", "", "--undo-group", "Two glyphs", "--script", script.to_str().unwrap(), "--session"], &requests);
    assert_eq!(code, 0, "{stderr}");
    let replies = lines(&stdout);
    assert_eq!(replies.len(), 5, "two step results, then three replies: {stdout}");
    assert_eq!(replies[0]["command"], json!("glyph.newGlyph"));
    for reply in &replies[2..] {
        assert_eq!(reply["ok"], json!(true), "one undo removed both glyphs: {stdout}");
    }
    let _ = std::fs::remove_dir_all(script.parent().unwrap());
}

#[test]
fn an_undo_group_refuses_what_it_cannot_group() {
    let (code, _, stderr) = cli(&["run", "--undo-group", "x", "--keep-going", "--cmd", "file.new"]);
    assert_eq!(code, 2, "{stderr}");
    let dir = scratch("undo-cli-line");
    let script = dir.join("steps.txt");
    std::fs::write(&script, "file.new\nglyphcraft-cli commands\n").unwrap();
    let (code, _, stderr) = cli(&["run", "--undo-group", "x", "--script", script.to_str().unwrap()]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("steps.txt:2"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_toml_parameter_file_gives_the_parameters_of_a_command() {
    let dir = scratch("toml");
    let params = dir.join("p.toml");
    std::fs::write(&params, "name = \"Q.alt\"\nwidth = 640\n").unwrap();
    let (code, stdout, stderr) = cli(&["run", "--settings-dir", "", "--cmd", "glyph.newGlyph", "--params-file", params.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(lines(&stdout)[0]["command"], json!("glyph.newGlyph"));
    assert!(stdout.contains("Q.alt"), "the TOML name reached the command: {stdout}");
    std::fs::write(&params, "name = \n").unwrap();
    let (code, _, stderr) = cli(&["run", "--cmd", "glyph.newGlyph", "--params-file", params.to_str().unwrap()]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("p.toml"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn steps_run_on_the_last_file_opened_and_activate_switches() {
    let dir = scratch("two-in");
    let a = source(&dir, "A.glyphcraft", &["OnlyOne"]);
    let b = source(&dir, "B.glyphcraft", &[]);
    let new_glyph = r#"{"name": "OnlyOne"}"#;
    let (code, _, stderr) = cli(&["run", "--settings-dir", "", "--in", &a, "--in", &b, "--cmd", "glyph.newGlyph", "--params", new_glyph]);
    assert_eq!(code, 0, "the steps ran on the second file, which has no OnlyOne: {stderr}");
    let activate = json!({"path": a}).to_string();
    let (code, _, stderr) = cli(&[
        "run",
        "--settings-dir",
        "",
        "--in",
        &a,
        "--in",
        &b,
        "--cmd",
        "document.activate",
        "--params",
        &activate,
        "--cmd",
        "glyph.newGlyph",
        "--params",
        new_glyph,
    ]);
    assert_eq!(code, 5, "after document.activate the steps ran on the first file, which has OnlyOne: {stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_automation_roots_belong_to_the_session() {
    let (code, _, stderr) = cli(&["run", "--automation-read-root", "."]);
    assert_eq!(code, 2, "{stderr}");
}

#[test]
fn a_session_shares_standard_input_with_nothing_else() {
    let dir = scratch("session-stdin");
    let script = dir.join("steps.txt");
    std::fs::write(&script, "glyphcraft-cli convert - --to ttf\n").unwrap();
    let script = script.to_str().unwrap();
    let request = "{\"id\": 1, \"command\": \"glyph.newGlyph\", \"params\": {\"name\": \"fromInput\"}}\n";
    for with in [
        &["--cmd", "glyph.newGlyph", "--params", "-", "--session"][..],
        &["--session", "--cmd", "glyph.newGlyph", "--params", "-"],
        &["--session", "--cmd", "glyph.newGlyph", "--params-file", "-"],
        &["--session", "--script", "-"],
        &["--session", "--in", "-"],
        &["--session", "--script", script],
    ] {
        let args: Vec<&str> = ["run", "--settings-dir", ""].iter().chain(with).copied().collect();
        let (code, stdout, stderr) = cli_with(&args, request);
        assert_eq!((code, stdout.as_str()), (2, ""), "{with:?}: {stderr}");
        assert!(stderr.contains("--session reads its requests from"), "{with:?}: {stderr}");
    }
    // Without a session, - still reads the parameters.
    let (code, _, stderr) = cli_with(&["run", "--settings-dir", "", "--cmd", "glyph.newGlyph", "--params", "-"], "{\"name\": \"fromInput\"}");
    assert_eq!(code, 0, "{stderr}");
}

#[test]
fn options_take_their_value_with_an_equals_sign_and_come_from_a_response_file() {
    let dir = scratch("spelling");
    let file = source(&dir, "A.glyphcraft", &["Kept"]);
    let saved = dir.join("B.glyphcraft");
    let words = dir.join("args.txt");
    std::fs::write(&words, "--cmd glyph.newGlyph\n--params '{\"name\": \"Added\"}'\n").unwrap();
    let words = format!("@{}", words.display());
    let (code, stdout, stderr) = cli(&["run", "--settings-dir=", &format!("--in={file}"), &words, &format!("--save={}", saved.display())]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(lines(&stdout)[0]["command"], "glyph.newGlyph");
    assert!(saved.is_file());
    let (code, _, stderr) = cli(&["run", "--keep-going=yes"]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("--keep-going takes no value"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `--connect` names what it cannot do before it looks for a window, and never opens one.
#[test]
fn a_run_in_the_window_needs_one_that_takes_agents() {
    let settings = scratch("connect");
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli"))
            .args(["run", "--connect", "--cmd", "glyph.newGlyph"])
            .args(args)
            .env("GLYPHCRAFT_SETTINGS_DIR", &settings)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
    };
    for (args, word) in [
        (&["--session"][..], "--session"),
        (&["--settings-dir", "x"], "--settings-dir"),
        (&["--dry-run"], "--dry-run"),
        (&["--no-clobber"], "--no-clobber"),
        (&["--in", "-"], "standard input"),
    ] {
        let (code, stdout, stderr) = run(args);
        assert_eq!((code, stdout.as_str()), (2, ""), "{args:?}: {stderr}");
        assert!(stderr.contains(word), "{args:?}: {stderr}");
    }
    for (consent, word) in [("false", "agents may not use GlyphCraft"), ("true", "no GlyphCraft window takes agents")] {
        std::fs::create_dir_all(&settings).unwrap();
        std::fs::write(settings.join("agents.json"), format!("{{\"connectAgents\": {consent}}}")).unwrap();
        let (code, stdout, stderr) = run(&["--save"]);
        assert_eq!((code, stdout.as_str()), (4, ""), "{stderr}");
        assert!(stderr.contains(word), "{stderr}");
    }
    let _ = std::fs::remove_dir_all(&settings);
}
