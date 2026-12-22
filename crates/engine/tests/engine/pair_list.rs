//! Stepping through pair lists and the Kerning window's rows headless, and the glyphs a phrase
//! stands for.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::Font;
use serde_json::{Value, json};

fn session() -> Session {
    let mut s = Session::new();
    let mut f = Font::new("Pairs");
    f.add_glyph("A.alt", vec![], 600.0).unwrap();
    s.add_document(f, None).unwrap();
    s
}

fn step(s: &mut Session, p: Value) -> Value {
    s.query("kerning.stepList", &p).unwrap_or_else(|e| panic!("kerning.stepList {p}: {e}"))
}

fn glyphs(s: &mut Session, text: &str) -> Vec<String> {
    let out = s.query("text.glyphsForString", &json!({"text": text})).unwrap();
    out["glyphs"].as_array().unwrap().iter().map(|g| g.as_str().unwrap().to_string()).collect()
}

#[test]
fn a_step_goes_through_each_rows_lines_and_stops_at_the_ends() {
    let mut s = session();
    let list = "A V\nnon\\nHOH\n@T o\n";
    let first = step(&mut s, json!({"text": list}));
    assert_eq!((first["row"].as_u64(), first["line"].as_u64()), (Some(0), Some(0)), "from no row, next goes to the first");
    assert_eq!(first["show"], json!({"kind": "pair", "left": "A", "right": "V"}));
    assert_eq!(first["sourceLine"], 1);

    let next = step(&mut s, json!({"text": list, "current": {"row": 0}}));
    assert_eq!((next["row"].as_u64(), next["line"].as_u64(), next["lines"].as_u64()), (Some(1), Some(0), Some(2)));
    assert_eq!(next["show"], json!({"kind": "phrase", "glyphs": ["n", "o", "n"]}));
    let second_line = step(&mut s, json!({"text": list, "current": {"row": 1, "line": 0}}));
    assert_eq!((second_line["row"].as_u64(), second_line["line"].as_u64()), (Some(1), Some(1)));
    assert_eq!(second_line["show"]["glyphs"], json!(["H", "O", "H"]));

    // Next past the last row stays on it; previous from the first stays too.
    let last = step(&mut s, json!({"text": list, "current": {"row": 2}}));
    assert_eq!((last["row"].as_u64(), last["line"].as_u64()), (Some(2), Some(0)));
    assert_eq!(last["show"], json!({"kind": "pair", "left": "@T", "right": "o"}));
    let back = step(&mut s, json!({"text": list, "current": {"row": 2}, "direction": "previous"}));
    assert_eq!((back["row"].as_u64(), back["line"].as_u64()), (Some(1), Some(1)), "previous goes to the last line of the row before");
    let start = step(&mut s, json!({"text": list, "current": {"row": 0}, "direction": "previous"}));
    assert_eq!(start["row"], 0);
    let from_none = step(&mut s, json!({"text": list, "direction": "previous"}));
    assert_eq!((from_none["row"].as_u64(), from_none["line"].as_u64()), (Some(2), Some(0)));

    let picked = step(&mut s, json!({"text": list, "index": 1}));
    assert_eq!((picked["row"].as_u64(), picked["line"].as_u64()), (Some(1), Some(0)));
    let builtin = step(&mut s, json!({"list": "phrases"}));
    assert_eq!(builtin["show"]["glyphs"], json!(["n", "n", "o", "n", "n", "o", "n", "o", "n"]));

    // The Kerning window's rows.
    let rows = json!([{"left": "A", "right": "V"}, {"left": "@T", "right": "@o"}]);
    let w = step(&mut s, json!({"list": "window", "rows": rows, "current": {"row": 1}}));
    assert_eq!(w["row"], 1, "next on the last row stays");
    assert_eq!(w["show"], json!({"kind": "pair", "left": "@T", "right": "@o"}));
    let w = step(&mut s, json!({"list": "window", "rows": rows, "current": {"row": 1}, "direction": "previous"}));
    assert_eq!(w["row"], 0);

    for bad in [
        json!({"text": list, "index": 3}),
        json!({"text": "# nothing\n"}),
        json!({"text": "A nothingNamedThis\n"}),
        json!({"list": "window", "rows": []}),
        json!({"list": "elsewhere"}),
        json!({"text": list, "direction": "sideways"}),
    ] {
        assert!(s.query("kerning.stepList", &bad).is_err(), "{bad}");
    }
}

#[test]
fn a_phrase_maps_words_to_glyphs_with_spaces_between_character_words() {
    let mut s = session();
    assert_eq!(glyphs(&mut s, "A space B"), ["A", "space", "B"], "words naming glyphs are those glyphs");
    assert_eq!(glyphs(&mut s, "Ha mb"), ["H", "a", "space", "m", "b"], "a space glyph between two character words");
    assert_eq!(glyphs(&mut s, "no A.alt on"), ["n", "o", "A.alt", "o", "n"], "a glyph name cuts the run");
    assert!(glyphs(&mut s, "  ").is_empty());
    assert!(s.query("text.glyphsForString", &json!({"text": "€"})).is_err(), "no glyph encodes it");
    assert!(s.query("text.glyphsForString", &json!({"text": "a".repeat(1_001)})).is_err(), "over 1000 glyphs");
    assert!(s.query("text.glyphsForString", &json!({"text": "a ".repeat(40_000)})).is_err(), "over 64 KiB");
}

fn kpl_session() -> Session {
    let mut f = Font::new("KPL");
    f.add_glyph("adieresis", vec![0xE4], 500.0).unwrap();
    f.add_glyph("adieresis.alt", vec![], 500.0).unwrap();
    f.add_glyph("Adieresis", vec![0xC4], 500.0).unwrap();
    f.add_glyph("Adieresis.sc", vec![], 500.0).unwrap();
    f.add_glyph("f_adieresis", vec![], 500.0).unwrap();
    f.add_glyph("T.sc", vec![], 500.0).unwrap();
    f.add_glyph("slash", vec![0x2F], 300.0).unwrap();
    f.add_glyph("lslash", vec![0x142], 300.0).unwrap();
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

#[test]
fn kpl_pair_rows_read_unicode_glyph_specifiers() {
    let mut s = kpl_session();
    let list = "#KPL:P: Pairs\nT adieresis\nT ä\nT ä.alt\nT f_ä\n\\u0054 \\u00e4\n";
    for (row, right) in ["adieresis", "adieresis", "adieresis.alt", "f_adieresis", "adieresis"].into_iter().enumerate() {
        let shown = step(&mut s, json!({"text": list, "index": row}));
        assert_eq!(shown["show"], json!({"kind": "pair", "left": "T", "right": right}), "row {row}");
    }
}

#[test]
fn kpl_word_rows_mark_the_pair_at_their_first_space() {
    let mut s = kpl_session();
    let list = "#KPL:W: Words\nT ypo\nk/lslash am\n/T.sc /Ä.sc/T.sc\n\\u0054// o a\n";
    let shows: [(&[&str], u64); 4] = [
        (&["T", "y", "p", "o"], 1),
        (&["k", "lslash", "a", "m"], 2),
        (&["T.sc", "Adieresis.sc", "T.sc"], 1),
        (&["T", "slash", "o", "space", "a"], 2),
    ];
    for (row, (glyphs, mark)) in shows.into_iter().enumerate() {
        let shown = step(&mut s, json!({"text": list, "index": row}));
        assert_eq!(shown["show"], json!({"kind": "phrase", "glyphs": glyphs, "mark": mark}), "row {row}");
    }
    let review = s.query("kerning.reviewRows", &json!({"text": "#KPL:W\nk/lslash am"})).unwrap();
    let row = &review["rows"][0];
    assert_eq!((&row["pair"], &row["left"], &row["right"], &row["mark"]), (&json!(true), &json!("lslash"), &json!("a"), &json!(2)));
}

#[test]
fn an_undocumented_mark_a_bad_specifier_and_a_long_list_do_no_harm() {
    let mut s = kpl_session();
    for text in ["|", "#KPL:P\nT ä.none", "#KPL:W\n/nothing o", "\\u12 A"] {
        assert!(s.query("kerning.stepList", &json!({"text": text})).is_err(), "{text:?}");
    }
    let long = "A V\n".repeat(100_000);
    let last = step(&mut s, json!({"text": long, "index": 99_999}));
    assert_eq!(last["sourceLine"], 100_000);
}
