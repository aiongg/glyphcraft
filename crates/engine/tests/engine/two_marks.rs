//! Two marks on one letter in a finished font file: they keep their places when the file is opened, saved as a document,
//! opened again and exported. The measure is what the first file shapes to.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_compile::{Options, compile_ttf};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Font, Snippet};
use glyphcraft_shaping::{ShapeRequest, ShapingFont, shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn entry(name: &str, code: &str) -> Snippet {
    Snippet { name: name.into(), code: code.into(), ..Default::default() }
}

/// Of the lookups, anchors can give back `ABOVE` and `ASIDE` only one by one: `DOTS` shares the ring, but not the acute, with
/// `ABOVE`, so it stays code and the dot has no anchor of its own. The tilde is in `ABOVE` and in `ASIDE`, the ring in
/// `ABOVE` and in `DOTS`: the later one counts. The ligature takes its marks as one letter does.
fn finished() -> Font {
    let mut f = Font::new("Two Marks");
    for (name, cp, width) in [
        ("uniA7B5", 0xA7B5, 500.0),
        ("fi", 0xFB01, 640.0),
        ("uni0301", 0x301, 0.0),
        ("uni0303", 0x303, 0.0),
        ("uni0307", 0x307, 0.0),
        ("uni030A", 0x30A, 0.0),
    ] {
        f.add_glyph(name, vec![cp], width).unwrap();
    }
    let features = Arc::make_mut(&mut f.features);
    features.prefixes.push(entry(
        "marks",
        "markClass uni0301 <anchor 4 500> @ABOVE;\nmarkClass uni0303 <anchor 0 505> @ABOVE;\nmarkClass uni030A <anchor 10 480> @ABOVE;\n\
         markClass uni0303 <anchor 30 515> @ASIDE;\n\
         markClass uni0307 <anchor 5 520> @DOTS;\nmarkClass uni030A <anchor 10 480> @DOTS;\n\
         table GDEF { GlyphClassDef [uniA7B5], [fi], [uni0301 uni0303 uni0307 uni030A], ; } GDEF;",
    ));
    features.features.push(entry(
        "mark",
        "lookup ABOVE { pos base uniA7B5 <anchor 250 700> mark @ABOVE; pos base fi <anchor 330 760> mark @ABOVE; } ABOVE;\n\
         lookup ASIDE { pos base uniA7B5 <anchor 410 610> mark @ASIDE; } ASIDE;\n\
         lookup DOTS { pos base uniA7B5 <anchor 240 640> mark @DOTS; pos base fi <anchor 320 740> mark @DOTS; } DOTS;",
    ));
    features.features.push(entry(
        "mkmk",
        "lookup STACKED { lookupflag UseMarkFilteringSet [uni0301 uni0303 uni0307 uni030A];\n\
         pos mark uni0307 <anchor 7 930> mark @ABOVE; pos mark uni0301 <anchor 60 880> mark @ABOVE; } STACKED;",
    ));
    f
}

const WORDS: [&str; 9] = [
    "\u{A7B5}\u{307}\u{301}",
    "\u{A7B5}\u{301}\u{307}",
    "\u{A7B5}\u{301}\u{301}",
    "\u{A7B5}\u{307}\u{30A}",
    "\u{A7B5}\u{30A}",
    "\u{A7B5}\u{303}",
    "\u{FB01}\u{301}",
    "\u{FB01}\u{307}\u{301}",
    "\u{FB01}\u{30A}",
];

/// Glyph name, x and y of every word.
fn placed(font: &Font) -> (Vec<Vec<(String, i32, i32)>>, Vec<u8>) {
    let built = compile_ttf(font, &Options::default()).unwrap();
    let shaper = ShapingFont::new(Arc::from(built.bytes.as_slice()), &[]).unwrap();
    let words = WORDS.iter().map(|word| {
        let mut pen = 0;
        let mut out = Vec::new();
        for g in shape(&shaper, &ShapeRequest::new(word)).unwrap().iter() {
            out.push((built.glyph_order[usize::from(g.glyph)].clone(), pen + g.x_offset, g.y_offset));
            pen += g.x_advance;
        }
        out
    });
    (words.collect(), built.bytes)
}

fn opened(path: &std::path::Path) -> Session {
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    s
}

#[test]
fn two_marks_on_one_letter_keep_their_places_through_open_save_and_export() {
    let (want, bytes) = placed(&finished());
    let at = |word: usize, glyph: usize| (want[word][glyph].1, want[word][glyph].2);
    assert_eq!(at(0, 2), (at(0, 1).0 + 3, at(0, 1).1 + 430), "the fixture has the acute on the dot");
    assert_eq!((at(4, 1), at(5, 1)), ((230, 160), (380, 95)), "the fixture has the later lookup count");

    let dir = std::env::temp_dir().join(format!("glyphcraft-two-marks-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (file, document) = (dir.join("finished.ttf"), dir.join("saved.glyphcraft"));
    std::fs::write(&file, bytes).unwrap();
    let mut s = opened(&file);
    assert_eq!(placed(&s.doc().unwrap().font).0, want, "opened and exported");
    let preview = run(&mut s, "textPreview.layout", json!({ "lines": WORDS }));
    for ((word, want), line) in WORDS.iter().zip(&want).zip(preview["lines"].as_array().unwrap()) {
        let near = |g: &Value, key: &str| g[key].as_f64().unwrap().round() as i32;
        let shown: Vec<_> =
            line["glyphs"].as_array().unwrap().iter().map(|g| (g["name"].as_str().unwrap().to_string(), near(g, "x"), near(g, "y"))).collect();
        assert_eq!(&shown, want, "{word:?} in the preview");
    }
    // What anchors can give back is not left as code.
    let font = &s.doc().unwrap().font;
    assert!(font.glyphs.get("uniA7B5").unwrap().layers[0].anchors.iter().any(|a| a.name == "top"));
    run(&mut s, "file.saveAs", json!({ "path": document }));
    assert_eq!(placed(&opened(&document).doc().unwrap().font).0, want, "saved, opened again and exported");
    std::fs::remove_dir_all(&dir).unwrap();
}
