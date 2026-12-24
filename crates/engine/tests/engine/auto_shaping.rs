//! Generated features as a shaper applies them: Update, the compiled code, and harfrust. The
//! positional forms of joining scripts, which need the script's own language system, and the
//! numerators and denominators of frac.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_compile::preview::{PreviewKind, layout_font};
use glyphcraft_compile::{Options, compile_ttf};
use glyphcraft_engine::Session;
use glyphcraft_model::Anchor;
use glyphcraft_shaping::{Direction, FeatureSetting, ShapeRequest, ShapingFont, Tag, shape};
use serde_json::json;

/// A new document with `glyphs` added (name, code point) and Update run.
fn updated(glyphs: &[(&str, Option<u32>)]) -> Session {
    let mut s = Session::with_document();
    s.edit("glyphs", |font| {
        for (name, cp) in glyphs {
            font.add_glyph(name, cp.iter().copied().collect(), 500.0)?;
        }
        Ok(())
    })
    .unwrap();
    s.execute("font.features.update", &json!({})).unwrap();
    s
}

fn languagesystems(s: &Session) -> String {
    let font = Arc::clone(&s.doc().unwrap().font);
    font.features.prefixes.iter().find(|p| p.name == "Languagesystems").unwrap().code.clone()
}

/// The glyph names `texts` shape to, each in the order of its characters.
fn shaped(s: &Session, script: &[u8; 4], direction: Direction, features: &[FeatureSetting], texts: &[&str]) -> Vec<Vec<String>> {
    let font = Arc::clone(&s.doc().unwrap().font);
    let master = font.masters.first().map(|m| m.id.clone()).unwrap();
    let built = layout_font(&font, &master, PreviewKind::GsubOnly).unwrap();
    let shaper = ShapingFont::new(Arc::from(built.bytes.as_slice()), &built.private_use).unwrap();
    texts
        .iter()
        .map(|text| {
            let req = ShapeRequest { script: Some(Tag::new(script)), direction, features, ..ShapeRequest::new(text) };
            let mut names: Vec<String> =
                shape(&shaper, &req).unwrap().iter().map(|g| built.glyph_order.get(usize::from(g.glyph)).cloned().unwrap_or_default()).collect();
            if direction == Direction::RightToLeft {
                names.reverse();
            }
            names
        })
        .collect()
}

#[test]
fn syriac_words_take_every_positional_form() {
    let s = updated(&[
        ("alaph-syriac", Some(0x0710)),
        ("beth-syriac", Some(0x0712)),
        ("dalath-syriac", Some(0x0715)),
        ("alaph-syriac.fina", None),
        ("alaph-syriac.med2", None),
        ("alaph-syriac.fin2", None),
        ("alaph-syriac.fin3", None),
        ("beth-syriac.init", None),
        ("beth-syriac.medi", None),
        ("beth-syriac.fina", None),
    ]);
    assert_eq!(languagesystems(&s), "languagesystem DFLT dflt;\n\nlanguagesystem syrc dflt;\n");
    let words = shaped(
        &s,
        b"Syrc",
        Direction::RightToLeft,
        &[],
        &[
            "\u{0712}\u{0712}\u{0712}",
            "\u{0712}\u{0710}",
            // An alaph joined to the letter before it, inside a word.
            "\u{0712}\u{0710}\u{0712}",
            // A final alaph after a letter that does not join, and after dalath.
            "\u{0710}\u{0710}",
            "\u{0715}\u{0710}",
            "\u{0712}",
        ],
    );
    assert_eq!(words[0], ["beth-syriac.init", "beth-syriac.medi", "beth-syriac.fina"]);
    assert_eq!(words[1], ["beth-syriac.init", "alaph-syriac.fina"]);
    assert_eq!(words[2], ["beth-syriac.init", "alaph-syriac.med2", "beth-syriac"]);
    assert_eq!(words[3], ["alaph-syriac", "alaph-syriac.fin2"]);
    assert_eq!(words[4], ["dalath-syriac", "alaph-syriac.fin3"]);
    assert_eq!(words[5], ["beth-syriac"], "a letter on its own keeps its default form");
}

/// Scripts of the Universal Shaping Engine, one of them (Hanifi Rohingya) without glyph names or
/// a script id in the glyph database.
#[test]
fn the_other_joining_scripts_shape_under_their_own_tag() {
    for (base, cp, script, tag, direction) in [
        ("ba-nko", 0x07D3, b"Nkoo", "nko", Direction::RightToLeft),
        ("ab-mandaic", 0x0841, b"Mand", "mand", Direction::RightToLeft),
        ("ba-adlam", 0x1E926, b"Adlm", "adlm", Direction::RightToLeft),
        ("ba-rohingya", 0x10D01, b"Rohg", "rohg", Direction::RightToLeft),
        ("ba-mong", 0x182A, b"Mong", "mong", Direction::LeftToRight),
    ] {
        let form = |suffix: &str| format!("{base}.{suffix}");
        let (init, medi, fina) = (form("init"), form("medi"), form("fina"));
        let s = updated(&[(base, Some(cp)), (init.as_str(), None), (medi.as_str(), None), (fina.as_str(), None)]);
        assert_eq!(languagesystems(&s), format!("languagesystem DFLT dflt;\n\nlanguagesystem {tag} dflt;\n"));
        let word: String = std::iter::repeat_n(char::from_u32(cp).unwrap(), 3).collect();
        assert_eq!(shaped(&s, script, direction, &[], &[word.as_str()])[0], [init, medi, fina], "{base}");
    }
}

/// Arabic letters join under `DFLT`, so they add no line of their own.
#[test]
fn arabic_joins_without_a_language_system() {
    let s = updated(&[("beh-ar", Some(0x0628)), ("beh-ar.init", None), ("beh-ar.medi", None), ("beh-ar.fina", None)]);
    assert_eq!(languagesystems(&s), "languagesystem DFLT dflt;\n");
    let words = shaped(&s, b"Arab", Direction::RightToLeft, &[], &["\u{0628}\u{0628}\u{0628}"]);
    assert_eq!(words[0], ["beh-ar.init", "beh-ar.medi", "beh-ar.fina"]);
}

/// Hebrew text reads `GPOS` only under `hebr`, so Update lists the script: the mark sits on its letter and the pair is
/// kerned, in the font as the export compiles it.
#[test]
fn hebrew_marks_attach_and_pairs_kern_after_update() {
    let mut s = Session::with_document();
    s.edit("hebrew", |font| {
        let master = font.masters.first().map(|m| m.id.clone()).unwrap_or_default();
        for (name, cp, width, anchor) in [
            ("alef-hb", 0x05D0, 600.0, Some(Anchor::new("bottom", 310.0, 0.0))),
            ("bet-hb", 0x05D1, 550.0, None),
            ("patah-hb", 0x05B7, 0.0, Some(Anchor::new("_bottom", 40.0, 10.0))),
        ] {
            font.add_glyph(name, vec![cp], width)?;
            if let Some(layer) = font.glyph_mut(name)?.layer_mut(&master) {
                layer.anchors.extend(anchor);
            }
        }
        Arc::make_mut(&mut font.kerning).rtl.set(&master, "alef-hb", "bet-hb", -50.0);
        Ok(())
    })
    .unwrap();
    // The letters of "alef patah bet" from left to right: place in the text, advance, offset from the pen.
    let placed = |s: &Session| -> Vec<(usize, i32, i32, i32)> {
        let font = Arc::clone(&s.doc().unwrap().font);
        let bytes = compile_ttf(&font, &Options::default()).unwrap().bytes;
        let shaper = ShapingFont::new(Arc::from(bytes.as_slice()), &[]).unwrap();
        let letters = shaper.nominal("\u{05D0}\u{05B7}\u{05D1}".chars());
        let req =
            ShapeRequest { script: Some(Tag::new(b"Hebr")), direction: Direction::RightToLeft, ..ShapeRequest::new("\u{05D0}\u{05B7}\u{05D1}") };
        let run = shape(&shaper, &req).unwrap();
        run.iter().map(|g| (letters.iter().position(|l| *l == Some(g.glyph)).unwrap(), g.x_advance, g.x_offset, g.y_offset)).collect()
    };
    let (alef, patah, bet) = (0, 1, 2);
    // Without the statement the kerning alone brings a record for the script, and the mark is loose.
    assert_eq!(placed(&s), [(bet, 550, 0, 0), (patah, 0, 0, 0), (alef, 550, -50, 0)]);
    s.execute("font.features.update", &json!({})).unwrap();
    assert_eq!(languagesystems(&s), "languagesystem DFLT dflt;\n\nlanguagesystem hebr dflt;\n");
    // Alef is drawn 50 left of the pen, so its anchor less the mark's is 310 - 50 - 40 across and 0 - 10 up.
    assert_eq!(placed(&s), [(bet, 550, 0, 0), (patah, 0, 220, -10), (alef, 550, -50, 0)]);
}

/// The shaper turns on `vert` for vertical text by itself, and not `vrt2`.
#[test]
fn vertical_text_takes_the_vert_forms_without_asking() {
    let s = updated(&[("parenleft", Some(0x28)), ("parenleft.vert", None), ("a-hira", Some(0x3042))]);
    let font = Arc::clone(&s.doc().unwrap().font);
    let tags: Vec<&str> = font.features.features.iter().map(|f| f.name.as_str()).filter(|t| t.starts_with('v')).collect();
    assert_eq!(tags, ["vert", "vrt2"]);
    let vertical = shaped(&s, b"Hira", Direction::TopToBottom, &[], &["(\u{3042}"]);
    assert_eq!(vertical[0], ["parenleft.vert", "a-hira"]);
    let horizontal = shaped(&s, b"Hira", Direction::LeftToRight, &[], &["(\u{3042}"]);
    assert_eq!(horizontal[0], ["parenleft", "a-hira"]);
}

const FIGURES: [&str; 10] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];

/// `text` as glyph names, with `n` and `d` before a figure for its numerator and denominator:
/// `4 n1/d2` is `four space one.numr fraction two.dnom`.
fn expected(text: &str) -> Vec<String> {
    let mut form = "";
    let mut names = Vec::new();
    for c in text.chars() {
        match c {
            'n' => form = ".numr",
            'd' => form = ".dnom",
            ' ' => names.push("space".to_string()),
            '/' => names.push("fraction".to_string()),
            '|' => names.push("slash".to_string()),
            c => {
                names.push(format!("{}{form}", FIGURES[c.to_digit(10).unwrap() as usize]));
                form = "";
            }
        }
    }
    names
}

#[test]
fn frac_changes_only_the_figures_joined_to_a_fraction_bar() {
    let mut glyphs: Vec<(String, Option<u32>)> = vec![("slash".into(), Some(0x2F)), ("fraction".into(), Some(0x2044))];
    for (cp, figure) in (0x30u32..).zip(FIGURES) {
        glyphs.push((figure.to_string(), Some(cp)));
        glyphs.push((format!("{figure}.numr"), None));
        glyphs.push((format!("{figure}.dnom"), None));
    }
    let glyphs: Vec<(&str, Option<u32>)> = glyphs.iter().map(|(n, cp)| (n.as_str(), *cp)).collect();
    let s = updated(&glyphs);
    let frac = [FeatureSetting::global(Tag::new(b"frac"), true)];
    let cases = [
        ("2024 1/2", "2024 n1/d2"),
        ("12/345", "n1n2/d3d4d5"),
        ("1/2 3/4 56", "n1/d2 n3/d4 56"),
        // A figure between two bars is a denominator.
        ("1/2/3", "n1/d2/d3"),
        // A typed fraction bar.
        ("7 8\u{2044}9", "7 n8/d9"),
        // The longest numerator, and one figure more.
        ("1234567890/1", "n1n2n3n4n5n6n7n8n9n0/d1"),
        ("71234567890/1", "7n1n2n3n4n5n6n7n8n9n0/d1"),
        // A slash without figures on both sides is no fraction bar.
        ("2024", "2024"),
        ("12/ /34", "12| |34"),
    ];
    let texts: Vec<&str> = cases.iter().map(|(text, _)| *text).collect();
    let on = shaped(&s, b"Latn", Direction::LeftToRight, &frac, &texts);
    for ((text, want), got) in cases.iter().zip(&on) {
        assert_eq!(got, &expected(want), "{text}");
    }
    assert_eq!(shaped(&s, b"Latn", Direction::LeftToRight, &[], &["1/2"])[0], expected("1|2"), "frac is off by default");
}
