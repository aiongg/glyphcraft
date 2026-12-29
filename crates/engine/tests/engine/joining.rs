//! Joining scripts in the lines of a tab, in a finished font file that is opened, in a font whose forms are only named, and
//! in the font exported again. What the compiled file shapes to is the measure for all of them.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_compile::{Options, compile_ttf};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Font, Snippet};
use glyphcraft_shaping::{Direction, ShapeRequest, ShapingFont, Tag, shape};
use serde_json::{Value, json};

/// Script tag of the shaper and of the code, a dual-joining letter, a mark, a dual-joining letter the fonts lack.
const SCRIPTS: [(&[u8; 4], &str, char, char, char); 3] = [
    (b"Arab", "arab", '\u{0628}', '\u{064E}', '\u{062A}'),
    (b"Nkoo", "nko ", '\u{07DE}', '\u{07EB}', '\u{07D3}'),
    (b"Adlm", "adlm", '\u{1E926}', '\u{1E944}', '\u{1E927}'),
];

/// The features of a new tab that these fonts have.
const TAB: [&str; 4] = ["isol", "init", "medi", "fina"];

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn entry(name: &str, code: String) -> Snippet {
    Snippet { name: name.into(), code, ..Default::default() }
}

/// The name an export gives the glyph of a character, so that the file opens with the same names.
fn coded(c: char) -> String {
    let code = u32::from(c);
    if code > 0xFFFF { format!("u{code:X}") } else { format!("uni{code:04X}") }
}

/// A font as many finished ones are built: `ccmp` takes the letter apart into its body and its dot, and only the body has
/// joining forms. Dot and vowel sign are placed by code, not by anchors.
fn taken_apart(tag: &str, letter: char, sign: char) -> Font {
    let mut f = Font::new("Joining");
    for (name, cp, width) in [
        (coded(letter).as_str(), Some(letter), 500.0),
        ("body", None, 505.0),
        ("body.init", None, 310.0),
        ("body.medi", None, 320.0),
        ("body.fina", None, 530.0),
        ("dot", None, 0.0),
        (coded(sign).as_str(), Some(sign), 0.0),
    ] {
        f.add_glyph(name, cp.map(u32::from).into_iter().collect(), width).unwrap();
        if width == 0.0 {
            let mut g = f.glyph_mut(name).unwrap();
            g.info.category = Some("Mark".into());
            g.info.sub_category = Some("Nonspacing".into());
        }
    }
    let features = Arc::make_mut(&mut f.features);
    features.prefixes.push(entry("Languagesystems", format!("languagesystem DFLT dflt;\nlanguagesystem {tag} dflt;")));
    features.prefixes.push(entry("marks", format!("markClass dot <anchor 10 -20> @BELOW;\nmarkClass {} <anchor 30 510> @ABOVE;", coded(sign))));
    features.features.push(entry("ccmp", format!("sub {} by body dot;", coded(letter))));
    for form in ["init", "medi", "fina"] {
        features.features.push(entry(form, format!("sub body by body.{form};")));
    }
    let places: String = [("body", 250), ("body.init", 150), ("body.medi", 160), ("body.fina", 270)]
        .iter()
        .map(|(g, x)| format!("pos base {g} <anchor {x} -40> mark @BELOW <anchor {} 700> mark @ABOVE;\n", x + 5))
        .collect();
    features.features.push(entry("mark", places));
    f
}

type Placed = Vec<(String, i32, i32)>;

/// Glyph, x and y of `text` in a compiled font, from left to right.
fn in_file(bytes: &[u8], names: &[String], script: &[u8; 4], text: &str) -> Placed {
    in_file_read(bytes, names, script, Direction::RightToLeft, text)
}

fn in_file_read(bytes: &[u8], names: &[String], script: &[u8; 4], direction: Direction, text: &str) -> Placed {
    let shaper = ShapingFont::new(Arc::from(bytes), &[]).unwrap();
    let req = ShapeRequest { script: Some(Tag::new(script)), direction, ..ShapeRequest::new(text) };
    let mut pen = 0;
    shape(&shaper, &req)
        .unwrap()
        .iter()
        .map(|g| {
            let at = (names[usize::from(g.glyph)].clone(), pen + g.x_offset, g.y_offset);
            pen += g.x_advance;
            at
        })
        .collect()
}

/// The same from the lines of a tab, in the order of the names, counted from the leftmost glyph.
fn in_lines(s: &mut Session, text: &str) -> Placed {
    in_lines_read(s, Direction::RightToLeft, text)
}

fn in_lines_read(s: &mut Session, direction: Direction, text: &str) -> Placed {
    let direction = if direction == Direction::RightToLeft { "rtl" } else { "ltr" };
    run(s, "editView.setWritingDirection", json!({"direction": direction, "bidi": true}));
    run(s, "editView.setText", json!({"chars": text}));
    let layout = run(s, "editView.layout", json!({}));
    let mut all = Vec::new();
    for item in layout["items"].as_array().unwrap() {
        let extra = item["extra"].as_array().cloned().unwrap_or_default();
        for g in std::iter::once(item).chain(&extra).filter(|g| g["glyph"].is_string()) {
            all.push((g["glyph"].as_str().unwrap().to_string(), g["x"].as_f64().unwrap().round() as i32, g["y"].as_f64().unwrap().round() as i32));
        }
    }
    from_left(all)
}

fn from_left(mut all: Placed) -> Placed {
    let left = all.iter().map(|g| g.1).min().unwrap_or(0);
    for g in &mut all {
        g.1 -= left;
    }
    all.sort();
    all
}

fn names(placed: &Placed) -> Vec<&str> {
    placed.iter().map(|g| g.0.as_str()).collect()
}

fn joining_on(s: &mut Session) {
    for tag in TAB {
        run(s, "editView.setFeature", json!({"tag": tag, "mode": "add"}));
    }
}

/// Fails when a line switches off a feature the script needs (`ccmp` here: without it no letter has a form), and when marks
/// that are placed by code stay at the pen.
#[test]
fn a_finished_font_joins_in_the_lines_and_when_exported_again() {
    for (script, tag, letter, sign, lacking) in SCRIPTS {
        let built = compile_ttf(&taken_apart(tag, letter, sign), &Options::default()).unwrap();
        let path = std::env::temp_dir().join(format!("glyphcraft-joining-{}-{}.ttf", tag.trim(), std::process::id()));
        std::fs::write(&path, &built.bytes).unwrap();
        let mut s = Session::new();
        run(&mut s, "file.open", json!({ "path": path }));
        let _ = std::fs::remove_file(&path);
        joining_on(&mut s);
        let again = compile_ttf(&s.doc().unwrap().font, &Options::default()).unwrap();

        let words = [
            format!("{letter}{letter}{letter}"),
            format!("{letter}{sign}{letter}{sign}"),
            format!("{letter}"),
            // Joiners the font has no glyph for: a joined form on its own, and two that don't join.
            format!("{letter}\u{200D}"),
            format!("{letter}{letter}\u{200C}{letter}"),
            // A joining letter the font lacks: its neighbours join to it all the same.
            format!("{letter}{lacking}{letter}"),
        ];
        let wanted: Vec<Placed> = words.iter().map(|w| in_file(&built.bytes, &built.glyph_order, script, w)).collect();
        let forms = |p: &Placed| p.iter().filter(|g| g.0.starts_with("body")).map(|g| g.0.clone()).collect::<Vec<_>>();
        assert_eq!(forms(&wanted[0]), ["body.fina", "body.medi", "body.init"], "{tag}: the fixture joins");
        let preview = run(&mut s, "textPreview.layout", json!({ "lines": words }));
        for ((word, want), line) in words.iter().zip(&wanted).zip(preview["lines"].as_array().unwrap()) {
            let shown = |p: &Placed| from_left(p.iter().filter(|g| g.0 != ".notdef" && g.0 != "space").cloned().collect());
            let near = |g: &Value, key: &str| g[key].as_f64().unwrap().round() as i32;
            let previewed: Placed = line["glyphs"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|g| Some((g["name"].as_str()?.to_string(), near(g, "x"), near(g, "y"))))
                .collect();
            let lines = in_lines(&mut s, word);
            if word.contains(lacking) {
                // The window gives a missing letter a room of its own.
                assert_eq!(names(&shown(&lines)), names(&shown(want)), "{tag}: {word:?} in the lines");
                assert_eq!(names(&shown(&previewed)), names(&shown(want)), "{tag}: {word:?} in the preview");
            } else {
                assert_eq!(shown(&lines), shown(want), "{tag}: {word:?} in the lines");
                assert_eq!(shown(&previewed), shown(want), "{tag}: {word:?} in the preview");
            }
            let exported = in_file(&again.bytes, &again.glyph_order, script, word);
            assert_eq!(shown(&exported), shown(want), "{tag}: {word:?} exported again");
        }
    }
}

/// A font without any code: the endings of the names are enough, in the lines and in the export.
#[test]
fn named_forms_join_in_the_lines_as_in_the_export() {
    for (script, tag, letter, ..) in SCRIPTS {
        let mut s = Session::with_document();
        s.edit("glyphs", |font| {
            font.add_glyph("letter", vec![letter.into()], 500.0)?;
            for (form, width) in [("isol", 540.0), ("init", 310.0), ("medi", 320.0), ("fina", 530.0)] {
                font.add_glyph(&format!("letter.{form}"), vec![], width)?;
            }
            Ok(())
        })
        .unwrap();
        run(&mut s, "font.features.update", json!({}));
        joining_on(&mut s);
        let built = compile_ttf(&s.doc().unwrap().font, &Options::default()).unwrap();
        for (word, want) in
            [(format!("{letter}{letter}{letter}"), vec!["letter.fina", "letter.init", "letter.medi"]), (format!("{letter}"), vec!["letter.isol"])]
        {
            let exported = from_left(in_file(&built.bytes, &built.glyph_order, script, &word));
            assert_eq!(names(&exported), want, "{tag}: {word:?} exported");
            assert_eq!(in_lines(&mut s, &word), exported, "{tag}: {word:?} in the lines");
        }
    }
}

/// A pair of the table, more of it from the code before a third letter, and the same from right to left. In the compiled font
/// the two add up. A line has to show that sum, not the pair twice, and a pair set since at once.
#[test]
fn kerning_of_the_code_adds_to_the_pair_in_the_lines_as_in_the_file() {
    const LETTERS: [(&str, char); 6] =
        [("A", 'A'), ("V", 'V'), ("T", 'T'), ("alef-hb", '\u{05D0}'), ("bet-hb", '\u{05D1}'), ("gimel-hb", '\u{05D2}')];
    let mut s = Session::with_document();
    s.edit("glyphs", |font| {
        for (at, (name, c)) in LETTERS.iter().enumerate() {
            if font.glyph(name).is_none() {
                font.add_glyph(name, vec![(*c).into()], 500.0 + 10.0 * at as f64)?;
            }
        }
        let code = "pos A' 37 V T;\npos alef-hb' <-23 0 -23 0> bet-hb gimel-hb;";
        Arc::make_mut(&mut font.features).features = vec![entry("kern", code.into())];
        Ok(())
    })
    .unwrap();
    joining_on(&mut s);
    run(&mut s, "kerning.setPair", json!({"left": "V", "right": "T", "value": -15}));
    let mut seen = Vec::new();
    for value in [-60, -80] {
        run(&mut s, "kerning.setPair", json!({"left": "A", "right": "V", "value": value}));
        run(&mut s, "kerning.setPair", json!({"left": "alef-hb", "right": "bet-hb", "value": value, "direction": "rtl"}));
        let built = compile_ttf(&s.doc().unwrap().font, &Options::default()).unwrap();
        for (script, direction, word) in [
            (b"Latn", Direction::LeftToRight, "AVT"),
            (b"Latn", Direction::LeftToRight, "AVA"),
            (b"Hebr", Direction::RightToLeft, "\u{05D0}\u{05D1}\u{05D2}"),
            (b"Hebr", Direction::RightToLeft, "\u{05D0}\u{05D1}\u{05D0}"),
        ] {
            let want = from_left(in_file_read(&built.bytes, &built.glyph_order, script, direction, word));
            assert_eq!(in_lines_read(&mut s, direction, word), want, "{word:?} with the pair at {value}");
            seen.push(want);
        }
    }
    // The fixture tells all of them apart: with and without the code's part, and with either pair.
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), 8, "{seen:?}");
}

/// Accents above one another have glyphs of their own, put there by `ccmp`, which no tab has on. A letter that carries marks
/// takes it all the same, one without marks is not taken apart. A mark the font puts on no letter does not part a pair.
#[test]
fn a_capital_with_two_accents_has_the_glyphs_of_the_file_in_the_lines() {
    let mut f = Font::new("Accents");
    for (name, c, width) in [
        ("A", Some('A'), 600.0),
        ("V", Some('V'), 580.0),
        ("Ldot", Some('\u{013F}'), 540.0),
        ("L", Some('L'), 520.0),
        ("dot", Some('\u{00B7}'), 210.0),
        ("circumflexcomb", Some('\u{0302}'), 0.0),
        ("acutecomb", Some('\u{0301}'), 0.0),
        ("horncomb", Some('\u{031B}'), 0.0),
        ("circumflexcomb.case", None, 0.0),
        ("acutecomb.case", None, 0.0),
    ] {
        // A new font has some letters already.
        if f.glyph(name).is_none() {
            f.add_glyph(name, c.into_iter().map(u32::from).collect(), width).unwrap();
        }
    }
    let features = Arc::make_mut(&mut f.features);
    let classes = "markClass [circumflexcomb acutecomb] <anchor 10 500> @TOP;\nmarkClass [circumflexcomb.case acutecomb.case] <anchor 20 710> @TOP;";
    features.prefixes.push(entry("marks", classes.into()));
    features.features.push(entry(
        "ccmp",
        "sub Ldot by L dot;\nlookup stacked {\n  sub circumflexcomb' acutecomb by circumflexcomb.case;\n  sub circumflexcomb.case acutecomb' by acutecomb.case;\n} stacked;".into(),
    ));
    features.features.push(entry("mark", "pos base A <anchor 300 720> mark @TOP;\npos base V <anchor 290 720> mark @TOP;".into()));
    features
        .features
        .push(entry("mkmk", "pos mark circumflexcomb.case <anchor 20 930> mark @TOP;\npos mark circumflexcomb <anchor 10 700> mark @TOP;".into()));
    let table =
        "table GDEF {\n  GlyphClassDef [A V L Ldot dot], , [circumflexcomb acutecomb horncomb circumflexcomb.case acutecomb.case], ;\n} GDEF;";
    features.prefixes.push(entry("classes", table.into()));
    let mut s = Session::with_document();
    s.edit("font", |font| {
        *font = f;
        Ok(())
    })
    .unwrap();
    joining_on(&mut s);
    run(&mut s, "kerning.setPair", json!({"left": "A", "right": "V", "value": -70}));
    let built = compile_ttf(&s.doc().unwrap().font, &Options::default()).unwrap();
    for (word, want) in [
        ("A\u{0302}\u{0301}", vec!["A", "acutecomb.case", "circumflexcomb.case"]),
        ("VA\u{0302}\u{0301}V", vec!["A", "V", "V", "acutecomb.case", "circumflexcomb.case"]),
        ("A\u{0302}V", vec!["A", "V", "circumflexcomb"]),
        ("A\u{031B}V", vec!["A", "V", "horncomb"]),
    ] {
        let exported = from_left(in_file_read(&built.bytes, &built.glyph_order, b"Latn", Direction::LeftToRight, word));
        assert_eq!(names(&exported), want, "{word:?} in the file");
        assert_eq!(in_lines_read(&mut s, Direction::LeftToRight, word), exported, "{word:?} in the lines");
    }
    assert_eq!(
        names(&in_lines_read(&mut s, Direction::LeftToRight, "A\u{0301}\u{013F}")),
        ["A", "Ldot", "acutecomb"],
        "a letter without marks stays whole"
    );
}
