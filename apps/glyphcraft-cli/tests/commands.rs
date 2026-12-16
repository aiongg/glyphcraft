//! `glyphcraft-cli commands`, beyond the kind, area and describe cases in `tests/global.rs`: the
//! pattern, the subcommand listing narrowed by a pattern, a window command described, and the lines
//! it refuses.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::process::Command;

use serde_json::Value;

fn cli(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli")).args(args).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

fn catalogue(args: &[&str]) -> Vec<Value> {
    let (code, stdout, stderr) = cli(args);
    assert_eq!(code, 0, "{args:?}: {stderr}");
    let v: Value = serde_json::from_str(&stdout).unwrap();
    v["commands"].as_array().unwrap().clone()
}

fn id(c: &Value) -> &str {
    c["id"].as_str().unwrap()
}

#[test]
fn a_pattern_keeps_the_commands_whose_id_or_label_contains_it() {
    let all = catalogue(&["commands"]);
    let some = catalogue(&["commands", "newGlyph"]);
    assert!(!some.is_empty() && some.len() < all.len(), "{} of {}", some.len(), all.len());
    assert!(some.iter().any(|c| id(c) == "glyph.newGlyph"), "{some:?}");
    for c in &some {
        let label = c["label"].as_str().unwrap_or_default().to_lowercase();
        assert!(id(c).to_lowercase().contains("newglyph") || label.contains("newglyph"), "{c}");
    }
    assert!(catalogue(&["commands", "no-command-has-this-in-its-name"]).is_empty());

    // With --kind the pattern still applies, to window commands too.
    let engine = catalogue(&["commands", "glyph.", "--kind", "engine"]);
    assert!(!engine.is_empty() && engine.iter().all(|c| c["kind"] == "engine"), "{engine:?}");
    assert!(
        engine.iter().all(|c| id(c).to_lowercase().contains("glyph.") || c["label"].as_str().unwrap_or_default().to_lowercase().contains("glyph."))
    );

    // Every entry of the full catalogue can be described.
    let first = id(&all[0]).to_string();
    let (code, stdout, stderr) = cli(&["commands", "--describe", &first]);
    assert_eq!(code, 0, "{stderr}");
    let one: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(one["id"], first.as_str());
    assert!(one["example"]["control"]["method"] == "engine.execute", "{one}");
}

#[test]
fn a_window_command_is_described_with_a_control_example_only() {
    let ui = catalogue(&["commands", "--kind", "ui"]);
    let window = id(&ui[0]).to_string();
    let (code, stdout, stderr) = cli(&["commands", "--describe", &window]);
    assert_eq!(code, 0, "{stderr}");
    let one: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(one["kind"], "ui");
    assert!(one["example"].get("cli").is_none() && one["example"]["note"].is_string(), "{one}");
}

#[test]
fn the_subcommand_listing_narrows_by_name_or_summary() {
    let (code, stdout, stderr) = cli(&["commands", "--cli", "and merge sources"]);
    assert_eq!(code, 0, "{stderr}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines[0].starts_with("sources ") && lines[0].contains("(shell)"), "the subcommand itself runs no one command: {stdout}");
    assert!(lines.iter().any(|l| l.trim_start().starts_with("diff") && l.contains("source.diff")), "actions with their command: {stdout}");
    assert!(lines.iter().any(|l| l.trim_start().starts_with("merge") && l.contains("source.merge")), "{stdout}");
    assert_eq!(lines.len(), 3, "only the subcommand whose summary matches: {stdout}");

    let (code, stdout, stderr) = cli(&["commands", "--cli", "Describe Fonts", "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let v: Value = serde_json::from_str(&stdout).unwrap();
    let names: Vec<&str> = v["subcommands"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["info"], "the pattern ignores case: {v}");
}

#[test]
fn lines_that_cannot_be_run_are_usage_errors() {
    assert_eq!(cli(&["commands", "glyph", "path"]).0, 2, "two patterns");
    assert_eq!(cli(&["commands", "--kind", "window"]).0, 2, "an unknown kind");
    assert_eq!(cli(&["commands", "--describe", "glyph.noSuchCommand"]).0, 2);
    assert_eq!(cli(&["commands", "--bogus"]).0, 2, "an unknown option");
}
