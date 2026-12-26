//! Generated features as a shaper applies them: Update, the compiled code, and harfrust. The
//! positional forms of joining scripts, which need the script's own language system, and the
//! numerators and denominators of frac.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_compile::preview::{PreviewKind, layout_font};
use glyphcraft_compile::var::{VariableOptions, compile_variable};
use glyphcraft_compile::{Options, compile_ttf};
use glyphcraft_engine::Session;
use glyphcraft_model::{Anchor, Axis, Layer, Master, PerAxis};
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

/// A rename leaves the stored automatic code as it is, so it names a glyph the font no longer has. An export writes the
/// code anew, and the editor compiles what an export writes: neither, once that is turned off.
/// The ligatures carry `.liga`, without which their rules go to dlig, which is off by default.
#[test]
fn after_a_rename_the_editor_shapes_as_an_export_does() {
    let mut s = updated(&[("f_i.liga", None), ("t_t.liga", None)]);
    let stored = Arc::clone(&s.doc().unwrap().font.features);
    let liga = stored.features.iter().find(|e| e.name == "liga").unwrap().code.clone();
    let line = liga.lines().position(|l| l.contains("sub f i by f_i.liga;")).unwrap() + 1;
    s.execute("glyph.rename", &json!({"glyph": "f", "newName": "eff"})).unwrap();
    let r = s.execute("font.features.compile", &json!({"targets": "all"})).unwrap();
    assert_eq!((&r["ok"], &r["preview"]), (&json!(true), &json!(true)), "{r}");
    assert_eq!(s.doc().unwrap().font.features, stored, "the code stays as it is stored");

    let texts = ["fi", "tt"];
    let export = compile_ttf(&s.doc().unwrap().font, &Options::default()).unwrap();
    let shaper = ShapingFont::new(Arc::from(export.bytes.as_slice()), &[]).unwrap();
    let exported: Vec<Vec<String>> = texts
        .iter()
        .map(|text| {
            let req = ShapeRequest { script: Some(Tag::new(b"Latn")), direction: Direction::LeftToRight, ..ShapeRequest::new(text) };
            shape(&shaper, &req).unwrap().iter().map(|g| export.glyph_order[usize::from(g.glyph)].clone()).collect()
        })
        .collect();
    let previewed = shaped(&s, b"Latn", Direction::LeftToRight, &[], &texts);
    assert_eq!(previewed, exported);
    assert_eq!(previewed[1], ["t_t.liga"]);

    s.edit("as stored", |font| {
        Arc::make_mut(&mut font.info).params.set("Update Features", glyphcraft_model::plist::Value::Bool(false));
        Ok(())
    })
    .unwrap();
    assert!(compile_ttf(&s.doc().unwrap().font, &Options::default()).is_err());
    let r = s.execute("font.features.compile", &json!({})).unwrap();
    let error = r["diagnostics"].as_array().unwrap().iter().find(|d| d["severity"] == "error").unwrap();
    assert_eq!((&error["entry"]["name"], &error["line"]), (&json!("liga"), &json!(line)), "{r}");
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

/// The glyphs of `text` in the font as the export compiles it, from left to right: place in the text, advance, offset
/// from the pen. No two characters of `text` are the same.
fn placed(s: &Session, script: &[u8; 4], direction: Direction, text: &str) -> Vec<(usize, i32, i32, i32)> {
    let font = Arc::clone(&s.doc().unwrap().font);
    placed_in(&compile_ttf(&font, &Options::default()).unwrap().bytes, script, direction, text)
}

/// [`placed`] in a compiled font.
fn placed_in(bytes: &[u8], script: &[u8; 4], direction: Direction, text: &str) -> Vec<(usize, i32, i32, i32)> {
    let shaper = ShapingFont::new(Arc::from(bytes), &[]).unwrap();
    let letters = shaper.nominal(text.chars());
    let req = ShapeRequest { script: Some(Tag::new(script)), direction, ..ShapeRequest::new(text) };
    let run = shape(&shaper, &req).unwrap();
    run.iter().map(|g| (letters.iter().position(|l| *l == Some(g.glyph)).unwrap(), g.x_advance, g.x_offset, g.y_offset)).collect()
}

/// The basic Latin letters, two Cyrillic ones and two small capitals; an acute that attaches to A and Be when
/// `anchors`; and `pairs` as kerning.
fn kerned(anchors: bool, pairs: &[(&str, &str, f64)]) -> Session {
    let mut s = Session::with_document();
    s.edit("letters", |font| {
        for (name, cp, width) in [
            ("acutecomb", Some(0x0301), 0.0),
            ("Be-cy", Some(0x0411), 500.0),
            ("Te-cy", Some(0x0422), 520.0),
            ("a.sc", None, 450.0),
            ("v.sc", None, 440.0),
        ] {
            font.add_glyph(name, cp.into_iter().collect(), width)?;
        }
        let master = font.masters.first().map(|m| m.id.clone()).unwrap_or_default();
        let places =
            [("A", Anchor::new("top", 300.0, 700.0)), ("Be-cy", Anchor::new("top", 250.0, 720.0)), ("acutecomb", Anchor::new("_top", 40.0, 500.0))];
        for (name, anchor) in places.into_iter().filter(|_| anchors) {
            if let Some(layer) = font.glyph_mut(name)?.layer_mut(&master) {
                layer.anchors.push(anchor);
            }
        }
        Ok(())
    })
    .unwrap();
    kern(&mut s, pairs);
    s
}

fn kern(s: &mut Session, pairs: &[(&str, &str, f64)]) {
    s.edit("kerning", |font| {
        let master = font.masters.first().map(|m| m.id.clone()).unwrap_or_default();
        for (left, right, value) in pairs {
            Arc::make_mut(&mut font.kerning).ltr.set(&master, left, right, *value);
        }
        Ok(())
    })
    .unwrap();
}

const LATIN: &str = "A\u{0301}V";
const CYRILLIC: &str = "\u{0411}\u{0301}\u{0422}";

/// The kerning brings a `GPOS` record for each script it kerns, and a shaper reads no other: the marks are in it, whether
/// the code lists the script, as Update makes it, or not.
#[test]
fn marks_attach_in_every_kerned_script() {
    let latin = |s: &Session| placed(s, b"Latn", Direction::LeftToRight, LATIN);
    // The pen stands 600 right of A: 300 - 40 - 600 across, 700 - 500 up.
    let mut s = kerned(true, &[]);
    assert_eq!(latin(&s), [(0, 600, 0, 0), (1, 0, -340, 200), (2, 600, 0, 0)]);
    // A pair moves V and the pen by its value and leaves the mark where it is on A.
    kern(&mut s, &[("A", "V", -80.0)]);
    let attached = [(0, 520, 0, 0), (1, 0, -260, 200), (2, 600, 0, 0)];
    assert_eq!(latin(&s), attached);
    s.execute("font.features.update", &json!({})).unwrap();
    assert_eq!(languagesystems(&s), "languagesystem DFLT dflt;\n\nlanguagesystem latn dflt;\n");
    assert_eq!(latin(&s), attached);

    // Two scripts, in the order of their first glyphs. The font has the prefix of a time before the kerning, which
    // the export brings up to date.
    let mut s = kerned(true, &[]);
    s.execute("font.features.update", &json!({})).unwrap();
    assert_eq!(languagesystems(&s), "languagesystem DFLT dflt;\n");
    kern(&mut s, &[("A", "V", -80.0), ("Be-cy", "Te-cy", -30.0)]);
    assert_eq!(latin(&s), attached);
    assert_eq!(placed(&s, b"Cyrl", Direction::LeftToRight, CYRILLIC), [(0, 470, 0, 0), (1, 0, -260, 220), (2, 520, 0, 0)]);
    s.execute("font.features.update", &json!({})).unwrap();
    assert_eq!(languagesystems(&s), "languagesystem DFLT dflt;\n\nlanguagesystem latn dflt;\n\nlanguagesystem cyrl dflt;\n");
}

#[test]
fn the_kerned_scripts_are_listed_where_the_font_attaches_marks() {
    let after = |mut s: Session| {
        s.execute("font.features.update", &json!({})).unwrap();
        languagesystems(&s)
    };
    let default = "languagesystem DFLT dflt;\n";
    assert_eq!(after(kerned(true, &[])), default, "no kerning");
    assert_eq!(after(kerned(false, &[("A", "V", -80.0)])), default, "no marks to attach");
    // Small capitals have no code point: the smcp feature Update writes tells their script.
    assert_eq!(after(kerned(true, &[("a.sc", "v.sc", -20.0)])), format!("{default}\nlanguagesystem latn dflt;\n"));
    // Marks attached by hand count too.
    let mut s = kerned(false, &[("Be-cy", "Te-cy", -30.0)]);
    let mark = "markClass acutecomb <anchor 40 500> @top;\npos base Be-cy <anchor 250 720> mark @top;\n";
    s.execute("font.features.addFeature", &json!({"tag": "mark", "code": mark})).unwrap();
    assert_eq!(after(s), format!("{default}\nlanguagesystem cyrl dflt;\n"));
}

/// Hebrew text reads `GPOS` only under `hebr`, which the kerning brings: the mark sits on its letter and the pair is
/// kerned, in the font as the export compiles it, before Update and after it.
#[test]
fn hebrew_marks_attach_and_pairs_kern() {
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
    let placed = |s: &Session| placed(s, b"Hebr", Direction::RightToLeft, "\u{05D0}\u{05B7}\u{05D1}");
    let (alef, patah, bet) = (0, 1, 2);
    // Alef is drawn 50 left of the pen, so its anchor less the mark's is 310 - 50 - 40 across and 0 - 10 up.
    let expected = [(bet, 550, 0, 0), (patah, 0, 220, -10), (alef, 550, -50, 0)];
    assert_eq!(placed(&s), expected);
    s.execute("font.features.update", &json!({})).unwrap();
    assert_eq!(languagesystems(&s), "languagesystem DFLT dflt;\n\nlanguagesystem hebr dflt;\n");
    assert_eq!(placed(&s), expected);
}

/// The variable font has the marks in the record its kerning brings, as the static one does.
#[test]
fn marks_attach_in_a_kerned_script_of_a_variable_font() {
    let mut s = kerned(true, &[]);
    s.edit("a second master", |font| {
        font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
        let masters = Arc::make_mut(&mut font.masters);
        masters[0].location = PerAxis::as_read(vec![100.0]);
        let (light, bold) =
            (masters[0].id.clone(), Master { id: "bold".into(), name: "Bold".into(), location: PerAxis::as_read(vec![900.0]), ..masters[0].clone() });
        masters.push(bold);
        for at in 0..font.glyphs.len() {
            let mut glyph = font.glyphs.get_mut_at(at).unwrap();
            let layer = glyph.layer_mut(&light).unwrap().clone();
            glyph.layers.push(Layer { id: "bold".into(), master: "bold".into(), ..layer });
        }
        Ok(())
    })
    .unwrap();
    let latin = |s: &Session| {
        let font = Arc::clone(&s.doc().unwrap().font);
        let var = compile_variable(&font, None, &Options::default(), &VariableOptions::default()).unwrap();
        placed_in(&var.compiled.bytes, b"Latn", Direction::LeftToRight, LATIN)
    };
    assert_eq!(latin(&s), [(0, 600, 0, 0), (1, 0, -340, 200), (2, 600, 0, 0)]);
    s.edit("kerning", |font| {
        let ltr = &mut Arc::make_mut(&mut font.kerning).ltr;
        for (master, value) in font.masters.iter().zip([-80.0, -40.0]) {
            ltr.set(&master.id, "A", "V", value);
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(latin(&s), [(0, 520, 0, 0), (1, 0, -260, 200), (2, 600, 0, 0)]);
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
/// `4 n1/d2` is `four space one.numr fraction two.dnom`. `/` is the fraction glyph and `|` the slash.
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
            '½' => names.push("onehalf".to_string()),
            '¼' => names.push("onequarter".to_string()),
            '⅒' => names.push("onetenth".to_string()),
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

/// A font with `figures` and `others`, the figures and bars with their code points, and Update run.
fn with_figures(figures: &[&str], others: &[&str]) -> Session {
    let code = |name: &str| match name {
        "slash" => Some(0x2F),
        "fraction" => Some(0x2044),
        _ => (0x30u32..).zip(FIGURES).find(|(_, f)| *f == name).map(|(cp, _)| cp),
    };
    let glyphs: Vec<(&str, Option<u32>)> = figures.iter().chain(others).map(|n| (*n, code(n))).collect();
    updated(&glyphs)
}

/// Checks what each text, written with `/`, shapes to with `tag` on: with the slash, then with the typed fraction bar.
/// In what is expected of the slash, `|` is a slash that stays; the typed bar has a `/` there.
#[track_caller]
fn check_fractions(s: &Session, tag: &[u8; 4], bars: &[char], cases: &[(&str, &str)]) {
    let on = [FeatureSetting::global(Tag::new(tag), true)];
    for bar in bars {
        let texts: Vec<String> = cases.iter().map(|(text, _)| text.replace('/', &bar.to_string())).collect();
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        let got = shaped(s, b"Latn", Direction::LeftToRight, &on, &texts);
        for ((text, (_, want)), got) in texts.iter().zip(cases).zip(&got) {
            let want = if *bar == '/' { want.to_string() } else { want.replace('|', "/") };
            assert_eq!(got, &expected(&want), "{text}");
        }
    }
}

const BOTH_BARS: [char; 2] = ['/', '\u{2044}'];

/// A precomposed fraction is a whole number's, never a part's: 11/4 is not 1¼.
#[test]
fn precomposed_fractions_stay_out_of_longer_numbers() {
    let cases = [
        ("1/2", "½"),
        ("11/4", "11|4"),
        ("1/25", "1|25"),
        ("21/2025", "21|2025"),
        ("1/2/3", "1|2|3"),
        ("3/1/2", "3|1|2"),
        ("1 1/2", "1 ½"),
        ("1/2 1/4", "½ ¼"),
        ("/1/2", "|1|2"),
        ("1/2/", "1|2|"),
        // 1/1 is no fraction of the font, 1/10 is.
        ("1/10", "⅒"),
        ("1/100", "1|100"),
        ("11/10", "11|10"),
    ];
    let made = ["onehalf", "onequarter", "onetenth"];
    let both = with_figures(&FIGURES, &["slash", "fraction", made[0], made[1], made[2]]);
    check_fractions(&both, b"frac", &BOTH_BARS, &cases);
    let slash = with_figures(&FIGURES, &["slash", made[0], made[1], made[2]]);
    check_fractions(&slash, b"frac", &['/'], &cases);
    let bar = with_figures(&FIGURES, &["fraction", made[0], made[1], made[2]]);
    check_fractions(&bar, b"frac", &['\u{2044}'], &cases);
}

#[test]
fn nut_fractions_stay_out_of_longer_numbers() {
    let s = with_figures(&FIGURES, &["slash", "fraction", "oneovertwo", "oneoverfour", "oneoverten", "oneoveronehundred"]);
    let afrc = [FeatureSetting::global(Tag::new(b"afrc"), true)];
    let texts = ["1/2", "11/4", "1/25", "1/2/3", "1 1/2", "1/10", "1/100", "1/1000", "1/101", "1\u{2044}100"];
    let expected = [
        "oneovertwo",
        "one one slash four",
        "one slash two five",
        "one slash two slash three",
        "one space oneovertwo",
        "oneoverten",
        "oneoveronehundred",
        "one slash one zero zero zero",
        "one slash one zero one",
        "oneoveronehundred",
    ];
    let got = shaped(&s, b"Latn", Direction::LeftToRight, &afrc, &texts);
    for ((text, want), got) in texts.iter().zip(expected).zip(&got) {
        assert_eq!(got.join(" "), want, "{text}");
    }
}

#[test]
fn numerators_and_denominators_take_the_whole_number() {
    let forms: Vec<String> = FIGURES.iter().flat_map(|f| [format!("{f}.numr"), format!("{f}.dnom")]).collect();
    let mut others = vec!["slash", "fraction", "onehalf", "onequarter"];
    others.extend(forms.iter().map(String::as_str));
    let s = with_figures(&FIGURES, &others);
    let cases = [("1/2", "n1/d2"), ("11/4", "n1n1/d4"), ("1/25", "n1/d2d5"), ("21/2025", "n2n1/d2d0d2d5"), ("1 1/2", "1 n1/d2")];
    check_fractions(&s, b"frac", &BOTH_BARS, &cases);
    check_fractions(&s, b"frac", &['/'], &[("1/2/3", "n1/d2/d3")]);
    // The shaper itself turns numr on before each typed bar.
    check_fractions(&s, b"frac", &['\u{2044}'], &[("1/2/3", "n1/n2/d3")]);
}

/// Only 1 and 2 have numerators and denominators: 31/2 is not 3½, nor 1/23 a half and a 3.
#[test]
fn a_number_with_a_figure_that_has_no_fraction_form_stays_whole() {
    let mut s = with_figures(&["one", "two", "three"], &["slash", "fraction", "one.numr", "one.dnom", "two.numr", "two.dnom"]);
    let cases = [
        ("1/2", "n1/d2"),
        ("12/21", "n1n2/d2d1"),
        ("3 1/2 3", "3 n1/d2 3"),
        ("31/2", "31|2"),
        ("13/2", "13|2"),
        ("312/1", "312|1"),
        ("1/23", "1|23"),
        ("1/32", "1|32"),
        ("1/213", "1|213"),
        ("3/1", "3|1"),
    ];
    check_fractions(&s, b"frac", &['/'], &cases);
    // A typed fraction bar stays one, and the side that has every form takes it. Without numr and dnom, which the shaper
    // turns on by itself at such a bar, only frac is at work.
    s.edit("frac alone", |font| {
        Arc::make_mut(&mut font.features).features.retain(|f| f.name == "frac");
        Ok(())
    })
    .unwrap();
    let typed = [("1/2", "n1/d2"), ("31/2", "31/d2"), ("312/1", "312/d1"), ("1/23", "n1/23"), ("1/213", "n1/213")];
    check_fractions(&s, b"frac", &['\u{2044}'], &typed);
}
