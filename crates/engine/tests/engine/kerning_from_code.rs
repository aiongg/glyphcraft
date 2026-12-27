//! `kerning.takeFromCode`: the exported font kerns the same before and after, and Undo gives the code back.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_compile::{Flavour, Options, compile};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Font, Snippet, Target};
use glyphcraft_shaping::{Direction, FeatureSetting, ShapeRequest, ShapingFont, Tag, shape};
use serde_json::json;

const LETTERS: [char; 7] = ['A', 'V', 'T', 'o', 'e', '.', 'y'];

fn snippet(name: &str, code: &str) -> Snippet {
    Snippet { name: name.into(), code: code.into(), ..Snippet::default() }
}

/// The advance of the first of every two letters in the exported font.
fn exported(s: &Session) -> Vec<(String, i32)> {
    exported_with(s, &[])
}

fn exported_with(s: &Session, features: &[FeatureSetting]) -> Vec<(String, i32)> {
    let font = Arc::clone(&s.doc().unwrap().font);
    let made = compile(&font, &Target::Master("m01".into()), Flavour::TrueType, &Options::default()).unwrap();
    let shaper = ShapingFont::new(Arc::from(made.bytes.as_slice()), &[]).unwrap();
    let mut out = Vec::new();
    for a in LETTERS {
        for b in LETTERS {
            let text = format!("{a}{b}");
            let request = ShapeRequest { script: Some(Tag::new(b"latn")), direction: Direction::LeftToRight, features, ..ShapeRequest::new(&text) };
            let advance = shape(&shaper, &request).unwrap()[0].x_advance;
            out.push((text, advance));
        }
    }
    out
}

#[test]
fn the_font_kerns_the_same_and_undo_gives_the_code_back() {
    let mut f = Font::new("Kern");
    for c in LETTERS {
        let name = if c == '.' { "period".to_string() } else { c.to_string() };
        f.add_glyph(&name, vec![u32::from(c)], 600.0).ok();
    }
    Arc::make_mut(&mut f.kerning).ltr.set("m01", "A", "V", -5.0);
    let features = Arc::make_mut(&mut f.features);
    features.features.retain(|s| s.name != "kern");
    features.features.push(snippet(
        "kern",
        "pos A V -40;\n@round = [o e];\npos @round period -30;\nlookup tees {\n  pos T o -50;\n} tees;\npos [A y] e -10;\npos y e -25;\n",
    ));
    features.prefixes.push(snippet("Own", "feature kern {\n  pos V A -15;\n} kern;\n"));
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    let code = |s: &Session| {
        let features = &s.doc().unwrap().font.features;
        (features.features.clone(), features.prefixes.clone())
    };
    let (before, written) = (exported(&s), code(&s));

    let out = s.execute("kerning.takeFromCode", &json!({})).unwrap();
    // The two rules that share the pair y e stay.
    assert_eq!((out["taken"].as_u64(), out["keptCount"].as_u64()), (Some(4), Some(2)), "{out}");
    assert_eq!(out["groups"].as_array().unwrap().len(), 1, "{out}");
    assert_eq!(exported(&s), before);
    let left = code(&s);
    let kern = &left.0.iter().find(|s| s.name == "kern").unwrap().code;
    assert!(kern.contains("pos y e -25;") && !kern.contains("period") && !kern.contains("tees"), "{kern}");
    assert!(!left.1.iter().any(|s| s.code.contains("feature kern")), "{:?}", left.1);

    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(code(&s), written);
    assert_eq!(exported(&s), before);
}

/// Each code, the features turned on, and how many of its rules the kerning takes. The font kerns the same afterwards.
#[test]
fn rules_that_other_code_uses_or_that_hide_others_stay() {
    let cases = [
        ("lookup K {\n  pos A V -50;\n} K;\npos T o -30;\n", "lookup K;\n", 1),
        // Named in a comment alone, the lookup is not used.
        ("lookup K {\n  pos A V -50;\n} K;\npos T o -30;\n", "# not lookup K;\npos T e 10;\n", 2),
        // A has classes in the first table, so the second one says nothing about it.
        ("pos [A V] T -50;\nsubtable;\npos [A y] o -20;\npos e period -15;\n", "", 1),
        ("pos [A V] T -50;\npos [A y] o -20;\n", "", 0),
        // One table, and tables whose first glyphs differ.
        ("pos [A V] T -50;\npos [A V] o -20;\npos y [o e] -10;\n", "", 3),
        ("pos [A V] T -50;\nsubtable;\npos [T y] o -20;\n", "", 2),
        // Rules of single glyphs have no such end.
        ("pos A T -50;\nsubtable;\npos A o -20;\n", "", 2),
        // The rule in the middle keeps the first and the last in different tables, though neither meets it.
        ("pos [A V] [T o] -50;\npos [y e] [o period] -20;\npos [A V] period -10;\n", "", 0),
    ];
    for (kern, other, taken) in cases {
        let mut f = Font::new("Kern");
        for c in LETTERS {
            let name = if c == '.' { "period".to_string() } else { c.to_string() };
            f.add_glyph(&name, vec![u32::from(c)], 600.0).ok();
        }
        let features = Arc::make_mut(&mut f.features);
        features.features.retain(|s| s.name != "kern");
        features.features.push(snippet("kern", kern));
        if !other.is_empty() {
            features.features.push(snippet("ss01", other));
        }
        let mut s = Session::new();
        s.add_document(f, None).unwrap();
        let [ss01, kern_off] = [(b"ss01", 1), (b"kern", 0)].map(|(tag, value)| FeatureSetting { tag: Tag::new(tag), value, range: None });
        let on = [ss01, kern_off];
        let all = |s: &Session| [exported(s), exported_with(s, &on[..1]), exported_with(s, &on)];
        let before = all(&s);
        let out = s.execute("kerning.takeFromCode", &json!({}));
        if taken == 0 {
            assert!(out.is_err() || out.as_ref().unwrap()["taken"] == 0, "{kern}: {out:?}");
        } else {
            let out = out.unwrap();
            assert_eq!(out["taken"].as_u64(), Some(taken), "{kern}: {out}");
        }
        assert_eq!(all(&s), before, "{kern}");
    }
}
