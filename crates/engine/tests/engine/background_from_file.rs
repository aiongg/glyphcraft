//! A background from a font file (4.2.2): where it came from stays with the file, no export writes it, and a font file
//! without its outlines changes nothing.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use glyphcraft_engine::Session;
use glyphcraft_engine::io::{SaveFormat, open, save};
use glyphcraft_engine::model::Font;
use glyphcraft_engine::model::backgrounds::BACKGROUND_SOURCE;
use glyphcraft_testkit::{rect, snapshot, temp_dir};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// A font file whose `A` is a square.
fn square_font(path: &Path) {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 300.0, 700.0)}));
    run(&mut s, "file.exportStatic", json!({"destination": path, "timestamp": 0}));
}

/// Where the table `tag` of the font file `bytes` starts and ends.
fn table(bytes: &[u8], tag: &[u8; 4]) -> (usize, usize) {
    let record = bytes[12..].chunks_exact(16).find(|r| r.starts_with(tag)).unwrap();
    let number = |at: usize| u32::from_be_bytes(record[at..at + 4].try_into().unwrap()) as usize;
    (number(8), number(8) + number(12))
}

/// Where the backgrounds of `A` came from, one entry per layer that says it.
fn sources(font: &Font) -> Vec<String> {
    let glyph = font.glyph("A").unwrap();
    glyph.layers.iter().filter_map(|l| l.info.user_data.get(BACKGROUND_SOURCE)).map(|v| format!("{v:?}")).collect()
}

#[test]
fn a_background_from_a_font_is_saved_with_its_source_and_never_exported() {
    let dir = temp_dir("background-from-font");
    let from = dir.join("From.ttf");
    square_font(&from);
    let mut s = Session::with_document();
    run(&mut s, "layers.backgroundFromFile", json!({"files": [from], "glyphs": ["A"]}));
    let kept = sources(s.font().unwrap());
    assert_eq!(kept.len(), 1);
    for part in ["From.ttf", "file", "glyph", "style"] {
        assert!(kept[0].contains(part), "{part}: {}", kept[0]);
    }

    for (name, format) in [("Here.glyphcraft", SaveFormat::Native), ("Here.glyphs", SaveFormat::Glyphs)] {
        let path = dir.join(name);
        save(s.font().unwrap(), &path, format).unwrap();
        assert_eq!(sources(&open(&path, None).unwrap().0), kept, "{name}");
    }

    let exported = dir.join("Here.ttf");
    run(&mut s, "file.exportStatic", json!({"destination": exported, "timestamp": 0}));
    let font = open(&exported, None).unwrap().0;
    let glyph = font.glyph("A").unwrap();
    assert!(glyph.layers.iter().all(|l| l.shapes.is_empty()), "the background got into the exported font");
}

#[test]
fn a_damaged_font_file_is_refused_and_changes_nothing() {
    let dir = temp_dir("background-damaged");
    let whole = dir.join("Whole.ttf");
    square_font(&whole);
    let bytes = std::fs::read(&whole).unwrap();
    let mut huge_counts = vec![0x00, 0x01, 0x00, 0x00];
    huge_counts.resize(300, 0xff);
    let (outlines, end) = table(&bytes, b"glyf");
    let damaged = [
        ("half.ttf", bytes[..bytes.len() / 2].to_vec()),
        ("in-outlines.ttf", bytes[..(outlines + end) / 2].to_vec()),
        ("counts.ttf", huge_counts),
        ("empty.ttf", Vec::new()),
    ];

    let mut s = Session::with_document();
    let before = snapshot(&s);
    for (name, content) in damaged {
        let path = dir.join(name);
        std::fs::write(&path, content).unwrap();
        let refused = s.execute("layers.backgroundFromFile", &json!({"files": [path], "glyphs": ["A"]}));
        assert!(refused.is_err(), "{name}");
    }
    assert_eq!(snapshot(&s), before);

    // Cut behind the outlines, the file still has the whole letter.
    let path = dir.join("behind-outlines.ttf");
    std::fs::write(&path, &bytes[..end]).unwrap();
    for file in [&whole, &path] {
        run(&mut s, "layers.backgroundFromFile", json!({"files": [file], "glyphs": ["A"]}));
    }
    let glyph = s.font().unwrap().glyph("A").unwrap();
    let drawn: Vec<_> = glyph.layers.iter().filter(|l| l.info.user_data.get(BACKGROUND_SOURCE).is_some()).map(|l| &l.shapes).collect();
    assert_eq!(drawn.len(), 2);
    assert!(!drawn[0].is_empty());
    assert_eq!(drawn[0], drawn[1]);
}
