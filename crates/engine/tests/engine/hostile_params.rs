//! Hostile text through command parameters (H9.crash.3): huge, deep and malformed settings text,
//! shortcut sets, macro text, URLs, Add Glyphs text, glyph order files and regular expressions.
//! Each command answers within two seconds with an error message or a capped result, and a
//! refused call leaves the font, the settings and the open documents as they were.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glyphcraft_engine::Session;
use glyphcraft_engine::io::{SaveFormat, save};
use glyphcraft_engine::model::Font;
use glyphcraft_engine::model::glyphdata::items::{MAX_ITEMS, MAX_TEXT_BYTES};
use glyphcraft_engine::shortcuts::MAX_CUSTOM;
use serde_json::{Value, json};

/// Longest any one hostile call may take, in a debug build.
const LIMIT: Duration = Duration::from_secs(2);

fn short(text: &str) -> String {
    text.chars().take(160).collect()
}

/// Runs `id` and checks the time. On an error, nothing the session holds has changed.
fn bounded(s: &mut Session, id: &str, p: &Value) -> Result<Value, String> {
    let font = s.doc().ok().map(|d| d.font.clone());
    let settings = s.settings().clone();
    let documents = s.documents().len();
    let start = Instant::now();
    let out = s.execute(id, p).map_err(|e| e.to_string());
    let took = start.elapsed();
    assert!(took < LIMIT, "{id} took {took:?} on {}", short(&p.to_string()));
    if let Err(e) = &out {
        assert!(!e.is_empty(), "{id}: an empty error message");
        assert!(e.len() < 8 << 10, "{id}: the error repeats the input: {}", short(e));
        if let Some(font) = font {
            assert!(Arc::ptr_eq(&s.doc().unwrap().font, &font), "{id}: a refused call changed the font");
        }
        assert_eq!(s.settings(), &settings, "{id}: a refused call changed the settings");
        assert_eq!(s.documents().len(), documents, "{id}: a refused call opened or closed documents");
    }
    out
}

/// [`bounded`], and the call must be refused.
fn refused(s: &mut Session, id: &str, p: &Value) -> String {
    match bounded(s, id, p) {
        Ok(v) => panic!("{id} accepted {}: {}", short(&p.to_string()), short(&v.to_string())),
        Err(e) => e,
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-hostile-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn settings_text_that_is_huge_deep_or_wide_is_refused_whole() {
    let mut s = Session::with_document();
    let mut wide = String::from("[settings]\n");
    for i in 0..10_000 {
        wide.push_str(&format!("\"x.key{i}\" = {i}\n"));
    }
    refused(&mut s, "settings.importText", &json!({ "text": wide }));

    let mut repeated = String::from("[settings]\n");
    for _ in 0..10_000 {
        repeated.push_str("\"editing.powerNudge\" = true\n");
    }
    refused(&mut s, "settings.importText", &json!({ "text": repeated }));

    for depth in [50, 1_000] {
        let deep = format!("[settings]\n\"editing.powerNudge\" = {}1{}\n", "{a = ".repeat(depth), " }".repeat(depth));
        refused(&mut s, "settings.importText", &json!({ "text": deep }));
        let arrays = format!("[settings]\n\"fontView.filters\" = {}{}\n", "[".repeat(depth), "]".repeat(depth));
        refused(&mut s, "settings.importText", &json!({ "text": arrays }));
    }

    let long = format!("[settings]\n\"user.crashReportName\" = \"{}\"\n", "x".repeat(2 << 20));
    refused(&mut s, "settings.importText", &json!({ "text": long }));
    let long_key = format!("[settings]\n\"{}\" = 1\n", "k".repeat(2 << 20));
    refused(&mut s, "settings.importText", &json!({ "text": long_key }));
    refused(&mut s, "settings.importText", &json!({ "text": format!("[settings]\n\"editing.powerNudge\" = \"{}", "\\".repeat(1 << 20)) }));
}

#[test]
fn a_shortcut_set_that_is_malformed_or_huge_is_capped_or_refused() {
    let mut s = Session::with_document();
    refused(&mut s, "settings.importShortcuts", &json!({ "shortcuts": "Cmd+K" }));
    refused(&mut s, "settings.importShortcuts", &json!({ "shortcuts": {"command": "glyph.newGlyph"} }));
    refused(&mut s, "settings.importShortcuts", &json!({}));

    let malformed = json!([
        1,
        "glyph.newGlyph",
        null,
        [],
        {"command": 5, "shortcut": "Cmd+K"},
        {"command": "glyph.newGlyph"},
        {"command": "", "shortcut": "Cmd+K"},
        {"command": "x".repeat(10_000), "shortcut": "Cmd+K"},
        {"command": "glyph.newGlyph", "shortcut": format!("Cmd+{}", "K".repeat(1 << 20))},
        {"command": "glyph.newGlyph", "shortcut": "+".repeat(1_000)},
        {"command": "glyph.newGlyph", "shortcut": "Cmd+Cmd+Cmd+K"},
        {"command": "glyph.newGlyph", "shortcut": "Hyper+K"},
        {"command": "glyph.newGlyph", "shortcut": "K"},
        {"command": "glyph.newGlyph", "shortcut": "Cmd+\u{0}"},
    ]);
    if let Ok(out) = bounded(&mut s, "settings.importShortcuts", &json!({ "shortcuts": malformed })) {
        let problems = out["problems"].as_array().unwrap();
        assert!(!problems.is_empty(), "{out}");
        assert!(problems.iter().all(|p| p.as_str().is_some_and(|t| t.len() < 4096)), "a problem repeats the input");
        assert!(out["imported"].as_u64().unwrap() <= 1);
    }

    let many: Vec<Value> = (0..100_000).map(|i| json!({"command": format!("x.command{i}"), "shortcut": ""})).collect();
    if let Ok(out) = bounded(&mut s, "settings.importShortcuts", &json!({ "shortcuts": many })) {
        assert!(out["imported"].as_u64().unwrap() <= u64::try_from(MAX_CUSTOM).unwrap(), "{}", short(&out.to_string()));
        let problems = out["problems"].as_array().unwrap();
        assert!(problems.iter().any(|p| p.as_str().unwrap().contains(&MAX_CUSTOM.to_string())), "{problems:?}");
    }

    let dir = scratch("shortcuts");
    let big = dir.join("big.json");
    std::fs::write(&big, format!("[{}]", "{\"command\": \"x\", \"shortcut\": \"Cmd+K\"},".repeat(60_000))).unwrap();
    refused(&mut s, "settings.importShortcuts", &json!({ "path": big }));
    let junk = dir.join("junk.json");
    std::fs::write(&junk, [0xffu8, 0xfe, b'[', b'{', 0, 0x80]).unwrap();
    let _ = bounded(&mut s, "settings.importShortcuts", &json!({ "path": junk }));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn macro_text_with_deep_parameters_or_megabyte_lines_is_refused() {
    let mut s = Session::with_document();
    for depth in [64, 200, 10_000] {
        let params = format!("{}1{}", "{\"a\": ".repeat(depth), "}".repeat(depth));
        let line = format!("glyph.newGlyph {params}");
        refused(&mut s, "script.runText", &json!({ "text": line }));
        let _ = bounded(&mut s, "script.parseText", &json!({ "text": line }));
    }
    let nested = (0..64).fold(json!({"name": "deep"}), |inner, _| json!({ "a": inner }));
    let m = json!({"title": "Deep", "steps": [{"command": "glyph.newGlyph", "params": nested}]});
    refused(&mut s, "script.run", &json!({ "macro": m }));

    let megabyte_line = format!("glyph.newGlyph {{\"name\": \"{}\"}}", "a".repeat((1 << 20) + 1));
    refused(&mut s, "script.runText", &json!({ "text": megabyte_line }));
    let megabyte_id = format!("{} {{}}", "glyph.".repeat(200_000));
    refused(&mut s, "script.runText", &json!({ "text": megabyte_id }));
    let run_line = format!("run{}", " --cmd glyph.newGlyph --params {}".repeat(2_000));
    refused(&mut s, "script.runText", &json!({ "text": run_line }));
    let too_big = "\n".repeat((4 << 20) + 1);
    refused(&mut s, "script.runText", &json!({ "text": too_big }));
    let errors = "no.such.command\n".repeat(50_000);
    let e = refused(&mut s, "script.runText", &json!({ "text": errors }));
    assert!(e.contains("line 1"), "{}", short(&e));
    refused(&mut s, "script.runText", &json!({ "text": "glyph.newGlyph {}", "first": u64::MAX, "last": 0 }));
}

#[test]
fn urls_that_are_long_or_badly_escaped_are_refused() {
    let mut s = Session::with_document();
    let long = format!("glyphcraft://show/?path=/{}", "a".repeat(100 << 10));
    let e = refused(&mut s, "url.open", &json!({ "url": long }));
    assert!(e.contains("KiB"), "{}", short(&e));
    for url in [
        "glyphcraft://show/?path=%",
        "glyphcraft://show/?path=%4",
        "glyphcraft://show/?path=%G1",
        "glyphcraft://show/?path=%FF%FE",
        "glyphcraft://show/?path=%C0%80",
        "glyphcraft://show/?path=%ED%A0%80",
        "glyphcraft://show/?path=%00",
        "glyphcraft://show/?path=/tmp/%00x.glyphcraft",
        "glyphcraft://show/?%=1",
        "glyphcraft://show/?glyph=A&layer=%",
        "glyphcraft:",
        "glyphcraft://",
        "glyphcraft://show",
        "glyphcraft://open/?path=/x",
        "glyphcraft://show/?path=/x#frag",
        "glyphcraft://show/?path=/a b",
        "glyphcraft://show/?path=/é",
    ] {
        refused(&mut s, "url.open", &json!({ "url": url }));
    }
    // Under the length limit: thousands of glyphs with no file to attach to, and many files that
    // do not exist. Skipped with warnings, then refused because no file opened.
    let glyphs = format!("glyphcraft://show/?{}", "glyph=A&layer=m01&".repeat(3_000));
    refused(&mut s, "url.open", &json!({ "url": glyphs }));
    let files = format!("glyphcraft://show/?{}", "path=/no/such/file.glyphcraft&glyph=A&".repeat(100));
    refused(&mut s, "url.open", &json!({ "url": files }));
    let paths: Vec<Value> = (0..1_000).map(|i| json!({"path": format!("/no/such/{i}.glyphcraft")})).collect();
    refused(&mut s, "url.open", &json!({ "files": paths }));
}

#[test]
fn add_glyphs_text_over_its_limits_is_refused() {
    let mut s = Session::with_document();
    let over = "a".repeat(MAX_TEXT_BYTES + 1);
    refused(&mut s, "glyph.addGlyphs", &json!({ "text": over }));
    let many = "A ".repeat(70_000);
    assert!(many.len() <= MAX_TEXT_BYTES && 70_000 > MAX_ITEMS);
    refused(&mut s, "glyph.addGlyphs", &json!({ "text": many }));
    refused(&mut s, "glyph.addGlyphs", &json!({ "text": " \n\t ".repeat(1_000) }));
    for text in ["uni0000:u10FFFF", "u10FFFF:uni0000", "u110000", "uniD800 uniDFFF", "a:", ":a", "=", "+=", "a+=", "=a"] {
        if let Ok(out) = bounded(&mut s, "glyph.addGlyphs", &json!({ "text": text })) {
            assert!(out["added"].as_array().unwrap().len() <= 65_536, "{text}");
        }
    }
    let recipe = format!("{}=big", vec!["A"; 3_000].join("+"));
    if let Ok(out) = bounded(&mut s, "glyph.addGlyphs", &json!({ "text": recipe })) {
        assert!(out["composed"].as_array().unwrap().is_empty(), "{out}");
    }
    let long_name = format!("{} B", "n".repeat(300));
    if let Ok(out) = bounded(&mut s, "glyph.addGlyphs", &json!({ "text": long_name })) {
        assert!(!out["skipped"].as_array().unwrap().is_empty(), "{out}");
    }
}

#[test]
fn a_glyph_order_file_with_too_many_or_too_long_lines_is_refused() {
    let dir = scratch("order");
    let font = dir.join("Order.glyphcraft");
    save(&Font::new("Order Sans"), &font, SaveFormat::Native).unwrap();
    let before = std::fs::read(&font).unwrap();
    let mut s = Session::new();
    for (name, text) in [
        ("lines.txt", "A\n".repeat(300_000)),
        ("unknown.txt", (0..300_000).map(|i| format!("g{i}\n")).collect::<String>()),
        ("long.txt", format!("A\n{}\nB\n", "x".repeat(2_000))),
    ] {
        let order = dir.join(name);
        std::fs::write(&order, text).unwrap();
        let out = dir.join(format!("out-{name}.glyphcraft"));
        refused(&mut s, "font.reorderGlyphs", &json!({ "font": font, "orderFile": order, "output": out }));
        assert!(!out.exists(), "{name}: a refused reorder wrote its output");
    }
    let order = dir.join("junk.txt");
    std::fs::write(&order, [0xffu8, 0xfe, b'\n', 0, b'A', b'\n', 0x80]).unwrap();
    let _ = bounded(&mut s, "font.reorderGlyphs", &json!({ "font": font, "orderFile": order, "output": dir.join("junk.glyphcraft") }));
    let list: Vec<String> = (0..70_000).map(|i| format!("g{i}")).collect();
    refused(&mut s, "font.reorderGlyphs", &json!({ "font": font, "order": list, "output": dir.join("list.glyphcraft") }));
    assert_eq!(std::fs::read(&font).unwrap(), before, "the input is never changed");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn find_and_replace_with_a_catastrophic_or_huge_pattern_returns() {
    let mut s = Session::with_document();
    let name = format!("{}x", "a".repeat(250));
    s.execute("glyph.newGlyph", &json!({ "name": name })).unwrap();
    // A backtracking engine takes exponential time on these; the regular-expression engine
    // here is linear.
    for find in ["(a+)+$", "(a|a)+$", "(a*)*b", "(a|aa)+$", "^(a+)+x$"] {
        let out = bounded(&mut s, "edit.findAndReplace", &json!({ "glyphs": [name], "find": find, "replace": "b", "regex": true }));
        if let Ok(out) = out {
            let renamed = out["renamed"].as_array().unwrap().len();
            assert!(renamed <= 1, "{find}: {out}");
            if renamed == 1 {
                s.execute("edit.undo", &json!({})).unwrap();
            }
        }
    }
    for find in ["(a{1000}){1000}", "((((((((((a{100}){100}){100}){100}){100}){100}){100}){100}){100}){100})", "[\\w\\W]{10000}{10000}", "("] {
        let _ = bounded(&mut s, "edit.findAndReplace", &json!({ "glyphs": [name], "find": find, "replace": "b", "regex": true }));
    }
    refused(&mut s, "edit.findAndReplace", &json!({ "glyphs": [name], "find": "a".repeat(256), "replace": "b" }));
    refused(&mut s, "edit.findAndReplace", &json!({ "glyphs": [name], "find": "a", "replace": "b".repeat(256) }));
    refused(&mut s, "edit.findAndReplace", &json!({ "glyphs": [name], "find": "(a)", "replace": "\\9", "regex": true }));
    // Every `a` doubled gives a name over the length limit: refused, nothing renamed.
    refused(&mut s, "edit.findAndReplace", &json!({ "glyphs": [name], "find": "a", "replace": "aa" }));
}
