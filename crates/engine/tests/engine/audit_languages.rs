//! `check.layout.languageShaping`: the rules drawn from the language data, on compiled fonts.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_model::glyphdata::{GeneralCategory, GlyphData, sets};
use serde_json::{Value, json};

const CHECK: &str = "check.layout.languageShaping";

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// The results that name the language `id`, as (code, message).
fn audit(s: &mut Session, id: &str, config: Value) -> Vec<(String, String)> {
    let r = run(s, "audit.run", json!({"profile": "strict", "checks": [CHECK], "config": config, "maxResults": 10000}));
    let tag = format!("({id})");
    r["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["code"].as_str().unwrap().to_string(), f["message"].as_str().unwrap().to_string()))
        .filter(|f| f.1.contains(&tag))
        .collect()
}

fn document() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "Don't use Production Names", "value": true}));
    s
}

/// Adds the exemplar characters of a language that a new font lacks, and returns each
/// character's glyph name.
fn add_language(s: &mut Session, id: &str) -> Vec<(char, String)> {
    let data = GlyphData::new().unwrap();
    let language = sets::builtin().unwrap().languages.iter().find(|l| l.id == id).unwrap();
    language
        .characters
        .iter()
        .map(|&cp| {
            let c = char::from_u32(cp).unwrap();
            if c.is_ascii_alphabetic() {
                return (c, c.to_string());
            }
            let name = data.nice_name(cp);
            let mut params = json!({"name": name, "unicodes": [cp]});
            if data.general_category(cp) == GeneralCategory::Mn {
                params["width"] = json!(0);
            }
            run(s, "glyph.newGlyph", params);
            (c, name)
        })
        .collect()
}

fn anchor(s: &mut Session, glyph: &str, name: &str, x: i32) {
    run(s, "anchor.add", json!({"glyph": glyph, "name": name, "x": x, "y": 500}));
}

/// A font with Yoruba's characters, and a top anchor on every base of its sequences but `without`.
fn yoruba(without: Option<char>) -> Session {
    let mut s = document();
    let names = add_language(&mut s, "yo");
    for (c, name) in &names {
        if matches!(c, '\u{300}' | '\u{301}' | '\u{304}') {
            anchor(&mut s, name, "_top", -150);
        }
        if matches!(c, 'm' | 'M' | 'n' | 'N' | '\u{1EB9}' | '\u{1EB8}' | '\u{1ECD}' | '\u{1ECC}') && without != Some(*c) {
            anchor(&mut s, name, "top", 250);
        }
    }
    s
}

#[test]
fn marks_attach_with_anchors_and_are_reported_without() {
    assert_eq!(audit(&mut yoruba(None), "yo", json!({})), []);
    let found = audit(&mut yoruba(Some('\u{1EB9}')), "yo", json!({}));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "unattached-mark");
    assert!(found[0].1.contains("U+1EB9 U+0301") && !found[0].1.contains("U+006D"), "{}", found[0].1);
}

#[test]
fn a_language_the_font_barely_covers_says_nothing_and_min_coverage_sets_the_bar() {
    let mut s = document();
    for id in ["yo", "ar", "de"] {
        assert_eq!(audit(&mut s, id, json!({})), [], "{id}: A-Z and a-z alone are under 90%");
    }
    let found = audit(&mut s, "de", json!({CHECK: {"minCoverage": 0.8}}));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "missing-exemplars");
    assert!(found[0].1.contains("U+00E4"), "{}", found[0].1);
}

#[test]
fn arabic_letters_without_initial_forms_are_reported() {
    let mut s = document();
    let data = GlyphData::new().unwrap();
    let letters: Vec<String> = add_language(&mut s, "ar")
        .into_iter()
        .filter(|(c, _)| data.general_category(u32::from(*c)) == GeneralCategory::Lo)
        .map(|(_, name)| name)
        .collect();
    let forms = |s: &mut Session, form: &str| {
        let mut code = String::from("script arab;\n");
        for name in &letters {
            let shaped = format!("{name}.{form}");
            run(s, "glyph.newGlyph", json!({"name": shaped}));
            code.push_str(&format!("sub {name} by {shaped};\n"));
        }
        run(s, "font.features.addFeature", json!({"tag": form, "code": code}));
    };
    forms(&mut s, "medi");
    forms(&mut s, "fina");
    let found = audit(&mut s, "ar", json!({}));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "unjoined-letter");
    assert!(found[0].1.contains("U+0628 (init)"), "{}", found[0].1);
    forms(&mut s, "init");
    assert_eq!(audit(&mut s, "ar", json!({})), []);
}

/// Arabic writes alef maksura at the end of a word only: a final form is all it needs.
#[test]
fn alef_maksura_needs_no_initial_or_medial_form_in_arabic() {
    let mut s = document();
    let name = add_language(&mut s, "ar").into_iter().find(|(c, _)| *c == '\u{649}').unwrap().1;
    let shaped = format!("{name}.fina");
    run(&mut s, "glyph.newGlyph", json!({"name": shaped}));
    run(&mut s, "font.features.addFeature", json!({"tag": "fina", "code": format!("script arab;\nsub {name} by {shaped};\n")}));
    let found = audit(&mut s, "ar", json!({}));
    assert!(found.iter().any(|f| f.0 == "unjoined-letter"), "the other letters have no forms: {found:?}");
    assert!(found.iter().all(|f| !f.1.contains("U+0649")), "{found:?}");
}

/// A font with Turkish's characters and a small cap of i from `code`.
fn turkish(code: &str) -> Session {
    let mut s = document();
    add_language(&mut s, "tr");
    for name in ["i.sc", "i.loclTRK.sc"] {
        run(&mut s, "glyph.newGlyph", json!({"name": name}));
    }
    run(&mut s, "font.features.addFeature", json!({"tag": "smcp", "code": code}));
    s
}

#[test]
fn turkish_small_caps_need_their_own_i() {
    let found = audit(&mut turkish("sub i by i.sc;"), "tr", json!({}));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "missing-localised-form");
    let localised = "script latn;\nsub i by i.sc;\nlanguage TRK exclude_dflt;\nsub i by i.loclTRK.sc;";
    assert_eq!(audit(&mut turkish(localised), "tr", json!({})), []);
}

/// Hundreds of languages are written with nearly the same letters: those that lack the same ones share a result.
#[test]
fn languages_that_lack_the_same_letters_share_one_result() {
    let mut s = document();
    let r = run(&mut s, "audit.run", json!({"profile": "strict", "checks": [CHECK], "maxResults": 10000}));
    let lists: Vec<&str> = r["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["code"] == "missing-exemplars")
        .map(|f| f["message"].as_str().unwrap().split_once("the font does not map: ").unwrap().1)
        .collect();
    assert!(!lists.is_empty(), "A-Z and a-z cover nine tenths of many alphabets");
    assert_eq!(lists.iter().collect::<std::collections::BTreeSet<_>>().len(), lists.len(), "a list stands twice: {lists:?}");
}
