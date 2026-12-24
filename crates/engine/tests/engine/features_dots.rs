//! Taking the dots off i and j under marks above: font.features.softDotted and font.features.takeDotsOff.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::{EngineError, Session};
use serde_json::{Value, json};

const TAKE: &str = "font.features.takeDotsOff";

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A font with these characters, each drawn, and `empty`, each without an outline.
fn font(drawn: &[(&str, &str)], empty: &[(&str, &str)]) -> Session {
    let mut s = Session::with_document();
    for (name, code) in drawn.iter().chain(empty) {
        if s.font().unwrap().glyphs.get(name).is_none() {
            run(&mut s, "glyph.newGlyph", json!({"name": name}));
        }
        run(&mut s, "glyph.setUnicodes", json!({"glyphs": [name], "unicodes": [code]}));
    }
    for (name, _) in drawn {
        run(&mut s, "path.addRectangle", json!({"glyph": name, "x": 0, "y": 0, "width": 100, "height": 500}));
    }
    s
}

const LETTERS: [(&str, &str); 6] =
    [("i", "0069"), ("j", "006A"), ("idotless", "0131"), ("jdotless", "0237"), ("acutecomb", "0301"), ("verticallineabovecomb", "030D")];

/// Code by hand that names one of the two marks, in the words of the generated code.
const HAND: &str = "lookup ccmp_DFLT_1 {\n\t@CombiningTopAccents = [acutecomb];\n\tsub i' @CombiningTopAccents by idotless;\n} ccmp_DFLT_1; # mine\n";

/// The features as (tag, generated, turned on).
fn entries(s: &Session) -> Vec<(String, bool, bool)> {
    s.font().unwrap().features.features.iter().map(|e| (e.name.clone(), e.automatic, !e.disabled)).collect()
}

fn listed(list: &[(&str, bool)]) -> Vec<(String, bool, bool)> {
    list.iter().map(|(tag, automatic)| (tag.to_string(), *automatic, true)).collect()
}

/// Whatever the font has, one press leaves a generated ccmp that is up to date and compiles, after the code written by
/// hand, which keeps every byte; one undo takes it back, and a second press changes nothing.
#[test]
fn the_generated_code_stands_after_the_code_written_by_hand() {
    let by_hand = |s: &mut Session, kind: &str| {
        let (id, p) = match kind {
            "prefix" => ("font.features.addPrefix", json!({"name": "Mine", "code": format!("feature ccmp {{\n{HAND}}} ccmp;")})),
            _ => ("font.features.addFeature", json!({"tag": "ccmp", "code": HAND})),
        };
        run(s, id, p);
    };
    for (case, after, index) in [
        ("none", listed(&[("ccmp", true), ("liga", false)]), 0),
        ("prefix", listed(&[("ccmp", true), ("liga", false)]), 0),
        ("feature", listed(&[("liga", false), ("ccmp", false), ("ccmp", true)]), 2),
        ("out of date", listed(&[("liga", false), ("ccmp", true)]), 1),
        ("turned off", listed(&[("liga", false), ("ccmp", true)]), 1),
    ] {
        let mut s = font(&LETTERS, &[]);
        run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub i j by jdotless;"}));
        match case {
            "prefix" | "feature" => by_hand(&mut s, case),
            "out of date" | "turned off" => {
                run(&mut s, "font.features.addFeature", json!({"tag": "ccmp", "automatic": true}));
                s.edit("an older state", |font| {
                    let entry = &mut Arc::make_mut(&mut font.features).features[1];
                    if case == "turned off" {
                        entry.disabled = true;
                    } else {
                        entry.code = entry.code.replace(" verticallineabovecomb", "");
                    }
                    Ok(())
                })
                .unwrap();
            }
            _ => {}
        }
        let before = Arc::clone(&s.doc().unwrap().font);
        let query = run(&mut s, "font.features.softDotted", json!({}));
        assert_eq!(query["repair"], true, "{case}");
        assert_eq!(query["letters"][0], json!({"glyph": "i", "form": ["idotless"], "lacks": null, "undrawn": null}), "{case}");
        assert!(Arc::ptr_eq(&before, &s.doc().unwrap().font), "{case}: a query changes nothing");

        let r = run(&mut s, TAKE, json!({}));
        let added = !["out of date", "turned off"].contains(&case);
        assert_eq!(r, json!({"changed": true, "added": added, "index": index}), "{case}");
        assert_eq!(entries(&s), after, "{case}");
        let features = Arc::clone(&s.font().unwrap().features);
        let code = &features.features[index].code;
        assert!(code.contains("sub i' ") && code.contains("sub j' ") && code.contains("acutecomb verticallineabovecomb]"), "{case}\n{code}");
        for (old, new) in before.features.prefixes.iter().zip(&features.prefixes) {
            assert_eq!(old, new, "{case}");
        }
        let hand = |f: &glyphcraft_engine::model::Features| f.features.iter().filter(|e| !e.automatic).cloned().collect::<Vec<_>>();
        assert_eq!(hand(&before.features), hand(&features), "{case}");
        let built = run(&mut s, "font.features.compile", json!({}));
        assert_eq!(built["ok"], true, "{case}: {built}");

        let done = Arc::clone(&s.doc().unwrap().font);
        assert_eq!(run(&mut s, "font.features.softDotted", json!({}))["repair"], false, "{case}");
        assert_eq!(run(&mut s, TAKE, json!({})), json!({"changed": false, "added": false, "index": index}), "{case}");
        assert!(Arc::ptr_eq(&done, &s.doc().unwrap().font), "{case}: nothing is left to do");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(s.font().unwrap().features, before.features, "{case}");
    }
}

/// Where no dot can go, or a letter would vanish, the command says why and changes nothing.
#[test]
fn it_is_refused_where_a_letter_has_nothing_to_become() {
    let [i, j, idotless, jdotless, acute, _] = LETTERS;
    let query = |s: &mut Session| run(s, "font.features.softDotted", json!({}));
    for (drawn, empty, why, letter) in [
        (vec![i, acute], vec![], "no letter of the font has a form", json!({"name": "idotless", "unicode": "0131"})),
        (vec![i, idotless], vec![], "no mark above", Value::Null),
        (vec![i, j, jdotless, acute], vec![idotless], "`idotless` is not drawn", Value::Null),
    ] {
        let mut s = font(&drawn, &empty);
        let before = Arc::clone(&s.doc().unwrap().font);
        match s.execute(TAKE, &json!({})) {
            Err(EngineError::BadParams { message, .. }) => assert!(message.contains(why), "{message}"),
            other => panic!("expected a refusal naming `{why}`, got {other:?}"),
        }
        assert!(Arc::ptr_eq(&before, &s.doc().unwrap().font));
        let said = query(&mut s);
        assert_eq!((said["repair"].clone(), said["letters"][0]["lacks"].clone()), (json!(false), letter), "{said}");
        assert_eq!(said["letters"][0]["undrawn"].is_null(), empty.is_empty(), "{said}");
    }
    // An empty form of a letter that is empty itself keeps nobody from the others.
    let mut s = font(&[i, idotless, acute], &[j, jdotless]);
    assert_eq!(run(&mut s, TAKE, json!({}))["changed"], true);
}
