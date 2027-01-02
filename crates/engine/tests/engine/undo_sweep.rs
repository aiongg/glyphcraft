//! Every command, then Undo: the font must be exactly as it was, and Redo must give the changed one again.
//!
//! `undo_calls.jsonl` holds a call that succeeds for each command, one a line: `run`, the command and its parameters, and
//! `after`, the commands that run first on a new font. A line with `font` and `made` names a list of such commands, which the
//! lines with `on` start from. `preview` holds the commands that run after the font is noted, such as the opening of a dialog
//! that shows its result at once. `$TMP` in a text is a scratch folder. A new command needs a line there, or one in
//! [`WITHOUT_A_CALL`] with the reason. The file is read when the test runs, so a change to it needs no build.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::{BTreeMap, BTreeSet};

use glyphcraft_engine::{Session, command_specs};
use glyphcraft_testkit::{Value, json, temp_dir};
use serde::Deserialize;

type Step = (String, Value);

#[derive(Deserialize)]
#[serde(untagged)]
enum Line {
    Font { font: String, made: Vec<Step> },
    Call(Call),
}

#[derive(Deserialize)]
pub(crate) struct Call {
    pub run: Step,
    #[serde(default)]
    on: Option<String>,
    #[serde(default)]
    pub after: Vec<Step>,
    #[serde(default)]
    preview: Vec<Step>,
}

/// Commands without a call, and why.
const WITHOUT_A_CALL: &[(&str, &str)] = &[
    ("app.loadExtensions", "needs safe mode, which no command turns on"),
    ("file.revertTo", "its version id holds the time of the save; `versions.rs` runs it with Undo"),
    ("file.tracePages", "needs a scanned page, which no command makes; its one step is that of `glyph.addTraced`"),
    ("script.openScriptsFolder", "a session here has no scripts folder"),
    ("script.reloadScripts", "a session here has no scripts folder"),
    ("sharing.answerDevice", "needs a device in the network"),
    ("transform.restart", "`from` is a revision of the running program, which the file of calls cannot name"),
];

/// Commands known to fail this test: engine faults, to be repaired.
const FAULTS: &[(&str, &str)] = &[];

/// Commands that change the font without an undo step on purpose, and why.
const WITHOUT_A_STEP: &[(&str, &str)] = &[
    ("dialog.open", "a preview; `dialog.confirm` makes the step"),
    ("dialog.set", "a preview; `dialog.confirm` makes the step"),
    ("document.setDisplayStrings", "the texts of the window, kept in the file"),
    ("editView.storeDisplayStrings", "the texts of the window, kept in the file"),
    ("file.save", "the font takes on what the file says of its source"),
    ("file.saveAs", "the font takes on what the file says of its source"),
    ("font.record.note", "a note in the file, not part of the font"),
];

pub(crate) fn calls() -> Vec<Call> {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/engine/undo_calls.jsonl")).unwrap();
    let mut fonts: BTreeMap<String, Vec<Step>> = BTreeMap::new();
    let mut calls = Vec::new();
    for line in text.lines() {
        match serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}")) {
            Line::Font { font, made } => {
                fonts.insert(font, made);
            }
            Line::Call(mut call) => {
                if let Some(on) = &call.on {
                    call.after.splice(0..0, fonts.get(on).unwrap_or_else(|| panic!("no font `{on}` before: {line}")).iter().cloned());
                }
                calls.push(call);
            }
        }
    }
    calls
}

/// `$TMP` in every text of `v` becomes the folder `dir`.
fn placed(v: &Value, dir: &str) -> Value {
    match v {
        Value::String(s) => json!(s.replace("$TMP", dir)),
        Value::Array(a) => a.iter().map(|v| placed(v, dir)).collect(),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), placed(v, dir))).collect()),
        v => v.clone(),
    }
}

/// The font of each open document, whole.
fn fonts(s: &Session) -> Vec<(u64, Value)> {
    s.documents().iter().map(|d| (d.id, serde_json::to_value(d.font.as_ref()).unwrap())).collect()
}

/// What of `now` differs from `was`, among the documents that `was` has and are still open.
fn differs(was: &[(u64, Value)], now: &[(u64, Value)]) -> Vec<u64> {
    was.iter().filter(|(id, font)| now.iter().any(|(i, f)| i == id && f != font)).map(|(id, _)| *id).collect()
}

fn steps(s: &Session, id: u64) -> usize {
    s.documents().iter().find(|d| d.id == id).map_or(0, |d| d.history.undo.len())
}

/// What another program does to a file: opens it, runs `steps` and saves it.
fn other_program(params: &Value) -> Result<(), String> {
    let mut s = Session::new();
    let steps: Vec<Step> = serde_json::from_value(params["steps"].clone()).map_err(|e| e.to_string())?;
    s.execute("file.open", &json!({"path": params["path"]})).map_err(|e| format!("another program: {e}"))?;
    for (id, params) in &steps {
        s.execute(id, params).map_err(|e| format!("another program, `{id}`: {e}"))?;
    }
    s.execute("file.save", &json!({})).map_err(|e| format!("another program's save: {e}"))?;
    Ok(())
}

/// Runs the call, then Undo and Redo in each document it changed. Whether it changed a font.
fn check(call: &Call, dir: &str) -> Result<bool, String> {
    let mut s = Session::with_document();
    for (id, params) in &call.after {
        if id == "test.otherProgram" {
            other_program(&placed(params, dir))?;
            continue;
        }
        s.execute(id, &placed(params, dir)).map_err(|e| format!("the call before it, `{id}`: {e}"))?;
    }
    let (id, params) = &call.run;
    let before = fonts(&s);
    let had: Vec<usize> = before.iter().map(|(doc, _)| steps(&s, *doc)).collect();
    // Run as with the glyph it names open, so that kerning and guides are that glyph's steps.
    s.work_in(params.get("glyph").and_then(Value::as_str));
    for (id, params) in &call.preview {
        s.execute(id, &placed(params, dir)).map_err(|e| format!("its preview, `{id}`: {e}"))?;
    }
    s.execute(id, &placed(params, dir)).map_err(|e| format!("the call no longer succeeds, give it another: {e}"))?;
    let after = fonts(&s);
    let changed = differs(&before, &after);
    if matches!(id.as_str(), "edit.undo" | "edit.redo") || WITHOUT_A_STEP.iter().any(|(c, _)| c == id) {
        return Ok(!changed.is_empty());
    }
    for doc in &changed {
        let at = before.iter().position(|(i, _)| i == doc).unwrap();
        if steps(&s, *doc) != had[at] + 1 {
            return Err(format!("it made {} undo steps, not one", steps(&s, *doc) as i64 - had[at] as i64));
        }
        let at = s.position_of(*doc).unwrap();
        s.set_active(at).unwrap();
        s.execute("edit.undo", &json!({})).map_err(|e| format!("Undo: {e}"))?;
    }
    if !differs(&before, &fonts(&s)).is_empty() {
        return Err("Undo does not give back the same font".into());
    }
    for doc in &changed {
        let at = s.position_of(*doc).unwrap();
        s.set_active(at).unwrap();
        s.execute("edit.redo", &json!({})).map_err(|e| format!("Redo: {e}"))?;
    }
    if !differs(&after, &fonts(&s)).is_empty() {
        return Err("Redo does not give the changed font again".into());
    }
    for doc in &changed {
        glyph_by_glyph(&mut s, *doc, &before, &after)?;
    }
    Ok(!changed.is_empty())
}

/// A step taken back and done again one glyph at a time. A font-wide step may refuse a glyph; where it does not, it is
/// taken back whole and Redo brings all of it back.
fn glyph_by_glyph(s: &mut Session, doc: u64, before: &[(u64, Value)], after: &[(u64, Value)]) -> Result<(), String> {
    let at = s.position_of(doc).unwrap();
    s.set_active(at).unwrap();
    let Some(step) = s.documents()[at].history.undo.last() else { return Ok(()) };
    if step.whole || !step.includes.is_empty() || step.filters.is_some() {
        let glyphs: Vec<String> = s.documents()[at].font.glyphs.iter().map(|g| g.name.clone()).collect();
        for glyph in glyphs {
            if s.execute("edit.undo", &json!({"glyph": glyph})).is_err() {
                continue;
            }
            s.execute("edit.redo", &json!({"glyph": glyph})).map_err(|e| format!("Redo of a font-wide step in `{glyph}`: {e}"))?;
            if differs(after, &fonts(s)).contains(&doc) {
                return Err(format!("Redo of a font-wide step in `{glyph}` does not give the changed font again"));
            }
        }
        return Ok(());
    }
    let glyphs = step.direct.to_vec();
    if glyphs.is_empty() {
        return Ok(());
    }
    for glyph in &glyphs {
        // The letter that was open takes back the parts of the glyphs it is made of with its own.
        if s.execute("edit.history", &json!({"glyph": glyph})).map_err(|e| e.to_string())?["next"].is_null() {
            continue;
        }
        s.execute("edit.undo", &json!({"glyph": glyph})).map_err(|e| format!("Undo in `{glyph}`: {e}"))?;
    }
    if differs(before, &fonts(s)).contains(&doc) {
        return Err("Undo glyph by glyph does not give back the same font".into());
    }
    for glyph in glyphs.iter().rev() {
        s.execute("edit.redo", &json!({"glyph": glyph})).map_err(|e| format!("Redo in `{glyph}`: {e}"))?;
    }
    if differs(after, &fonts(s)).contains(&doc) {
        return Err("Redo glyph by glyph does not give the changed font again".into());
    }
    Ok(())
}

const CHUNKS: usize = 4;

fn sweep(chunk: usize) {
    let mut wrong = Vec::new();
    for (n, call) in calls().iter().enumerate().filter(|(n, _)| n % CHUNKS == chunk) {
        let dir = temp_dir(&format!("undo-{n}"));
        let id = call.run.0.as_str();
        let result = check(call, &dir.to_string_lossy());
        let _ = std::fs::remove_dir_all(&dir);
        match (result, FAULTS.iter().any(|(f, _)| *f == id)) {
            (Err(e), false) => wrong.push(format!("line {}, {id}: {e}", n + 1)),
            (Ok(_), true) => wrong.push(format!("line {}, {id}: it works now, take it out of FAULTS", n + 1)),
            _ => {}
        }
    }
    assert!(wrong.is_empty(), "{} calls failed:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn undo_gives_back_the_font_0() {
    sweep(0);
}

#[test]
fn undo_gives_back_the_font_1() {
    sweep(1);
}

#[test]
fn undo_gives_back_the_font_2() {
    sweep(2);
}

#[test]
fn undo_gives_back_the_font_3() {
    sweep(3);
}

#[test]
fn every_command_has_a_call_or_a_reason() {
    let have: BTreeSet<String> = calls().into_iter().map(|c| c.run.0).chain(WITHOUT_A_CALL.iter().map(|(id, _)| (*id).to_string())).collect();
    let missing: Vec<&str> = command_specs().iter().filter(|c| c.journal && !have.contains(c.id)).map(|c| c.id).collect();
    assert!(missing.is_empty(), "add a call to undo_calls.jsonl for: {missing:?}");
}
