//! The rules of the feature code as data: font.features.rules, addRule, setRule, moveRule and removeRules.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_compile::preview::{PreviewKind, layout_font};
use glyphcraft_engine::feature_state::SessionFeaturesExt as _;
use glyphcraft_engine::model::Snippet;
use glyphcraft_engine::{EngineError, Session};
use glyphcraft_shaping::{FeatureSetting, ShapeRequest, ShapingFont, Tag, shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A font with the glyphs the tests name.
fn font() -> Session {
    let mut s = Session::with_document();
    for name in ["a", "b", "c", "d", "f", "i", "f_i", "a.alt", "a.sc", "a.swsh"] {
        if s.font().unwrap().glyphs.get(name).is_none() {
            run(&mut s, "glyph.newGlyph", json!({"name": name}));
        }
    }
    s
}

fn feature(s: &mut Session, tag: &str, code: &str) {
    run(s, "font.features.addFeature", json!({"tag": tag, "code": code}));
}

/// The rules the query gives for `p`.
fn rules(s: &mut Session, p: Value) -> Vec<Value> {
    run(s, "font.features.rules", p)["rules"].as_array().unwrap().clone()
}

#[test]
fn the_query_gives_letters_classes_places_and_who_made_a_rule() {
    let mut s = font();
    run(&mut s, "font.features.addClass", json!({"name": "Low", "code": "a b c"}));
    run(&mut s, "font.features.addPrefix", json!({"name": "Shared", "code": "lookup up {\n  sub a by a.alt;\n} up;"}));
    feature(&mut s, "calt", "# first\nsub @Low a' by a.alt;\nsub b' lookup up c;\n");
    let all = rules(&mut s, json!({}));
    assert_eq!(all.len(), 3);
    let (shared, first) = (&all[0], &all[1]);
    assert_eq!((shared["feature"].clone(), shared["lookup"].clone(), shared["usedIn"].clone()), (Value::Null, json!("up"), json!(["calt"])));
    assert_eq!((first["kind"].clone(), first["change"].clone()), (json!("contextual"), json!("single")));
    assert_eq!((first["before"][0]["class"].clone(), first["before"][0]["glyphs"].clone()), (json!("Low"), json!(["a", "b", "c"])));
    assert_eq!((first["line"].clone(), first["column"].clone(), first["range"].clone()), (json!(2), json!(1), json!([8, 29])));
    assert_eq!((first["origin"].clone(), first["editable"].clone()), (json!("hand"), json!(true)));
    // The lookup counts as part of the feature that runs it.
    assert_eq!(rules(&mut s, json!({"feature": "calt"})).len(), 3);
    assert_eq!(rules(&mut s, json!({"glyph": "c"})).len(), 2);
    assert_eq!(rules(&mut s, json!({"kinds": ["single"]})).len(), 1);
    assert_eq!(rules(&mut s, json!({"ids": [first["id"]]}))[0]["text"], "sub @Low a' by a.alt;");
}

#[test]
fn the_query_gives_pages() {
    let mut s = font();
    feature(&mut s, "ss01", &"sub a by b;\n".repeat(450));
    let page = run(&mut s, "font.features.rules", json!({"from": 400}));
    assert_eq!((page["total"].clone(), page["rules"].as_array().unwrap().len(), page["next"].clone()), (json!(450), 50, Value::Null));
    assert_eq!(run(&mut s, "font.features.rules", json!({}))["next"], 200);
    let ids: std::collections::HashSet<String> =
        rules(&mut s, json!({"limit": 1000})).iter().map(|r| r["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(ids.len(), 450);
}

// ── Writing ─────────────────────────────────────────────────────────────────────────────────────

/// Runs a command that must be refused with a message holding `needle`; the font stays the very same.
fn refused(s: &mut Session, id: &str, p: Value, needle: &str) {
    let before = Arc::clone(&s.doc().unwrap().font);
    match s.execute(id, &p) {
        Err(EngineError::BadParams { message, .. }) => assert!(message.contains(needle), "{id} {p}: {message}"),
        other => panic!("{id} {p}: expected a refusal naming `{needle}`, got {other:?}"),
    }
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().font), "{id} {p}: a refused command changed the font");
}

fn code(s: &mut Session, tag: &str) -> String {
    run(s, "font.features.get", json!({"kind": "feature", "name": tag}))["code"].as_str().unwrap().to_string()
}

fn make_automatic(s: &mut Session, tag: &str) {
    s.edit("automatic", |font| {
        Arc::make_mut(&mut font.features).features.iter_mut().filter(|e| e.name == tag).for_each(|e| e.automatic = true);
        Ok(())
    })
    .unwrap();
}

/// Code by hand with everything an edit must leave alone.
const HAND: &str = "# Swashes, by hand\n@Low = [a  b\tc];\n\nlookup up {\n    lookupflag IgnoreMarks; # marks\n    sub a by a.alt;\n} up;\n\nsub  a  by  a.swsh ;   # the big one\nlookupflag 0;\nscript latn;\nlanguage TRK exclude_dflt;\n  sub @Low' d by b;\n";

#[test]
fn every_kind_of_rule_can_be_added_and_undone_in_one_step() {
    let mut s = font();
    let empty = Arc::clone(&s.doc().unwrap().font);
    let r = run(&mut s, "font.features.addRule", json!({"feature": "swsh", "input": ["a"], "results": ["a.swsh"]}));
    assert_eq!((r["added"].clone(), r["text"].clone(), r["warnings"].clone()), (json!(true), json!("sub a by a.swsh;"), json!([])));
    assert_eq!(code(&mut s, "swsh"), "# GlyphCraft rules: Features\nsub a by a.swsh;\n# GlyphCraft rules end");
    let read = rules(&mut s, json!({"ids": [r["id"]]}));
    assert_eq!((read[0]["origin"].clone(), read[0]["maker"].clone()), (json!("app"), json!("Features")));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap().features, empty.features);

    for p in [
        json!({"feature": "liga", "input": ["f", "i"], "results": ["f_i"]}),
        json!({"feature": "ccmp", "input": ["f_i"], "results": ["f", "i"]}),
        json!({"feature": "salt", "input": ["a"], "results": [["a.alt", "a.sc"]], "choice": true}),
        json!({"feature": "calt", "input": ["a"], "results": ["a.alt"], "before": [["b", "c"]], "after": ["d"]}),
        json!({"feature": "calt", "input": ["a"], "exception": true, "before": ["b"], "after": ["d"], "maker": "Joins"}),
        json!({"feature": "locl", "input": ["a"], "results": ["a.alt"], "script": "latn", "language": "TRK"}),
        json!({"feature": "ss02", "input": ["a"], "results": []}),
    ] {
        run(&mut s, "font.features.addRule", p);
    }
    let kinds: Vec<Value> = rules(&mut s, json!({})).iter().map(|r| r["kind"].clone()).collect();
    assert_eq!(kinds, ["ligature", "multiple", "alternates", "exception", "contextual", "single", "delete"].map(Value::from));
    let built = run(&mut s, "font.features.compile", json!({}));
    assert_eq!(built["ok"], true, "{built}");
}

#[test]
fn one_rule_changes_and_the_rest_of_the_code_stays_byte_for_byte() {
    let mut s = font();
    feature(&mut s, "swsh", HAND);
    let id = |s: &mut Session, text: &str| -> Value { rules(s, json!({})).iter().find(|r| r["text"] == text).unwrap()["id"].clone() };
    let one = id(&mut s, "sub  a  by  a.swsh ;");
    let r = run(&mut s, "font.features.setRule", json!({"id": one, "results": ["a.sc"]}));
    assert_eq!(code(&mut s, "swsh"), HAND.replace("a.swsh ;", "a.sc ;"));
    // The rule has a new id; the old one names nothing.
    assert_ne!(r["id"], one);
    refused(&mut s, "font.features.setRule", json!({"id": one, "results": ["a.alt"]}), "there is no rule");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(code(&mut s, "swsh"), HAND);

    // A rule in a language, written with a class.
    let other = id(&mut s, "sub @Low' d by b;");
    run(&mut s, "font.features.setRule", json!({"id": other, "after": [["d", "f"]]}));
    assert_eq!(code(&mut s, "swsh"), HAND.replace("@Low' d by", "@Low' [d f] by"));
    let other = id(&mut s, "sub @Low' [d f] by b;");
    run(&mut s, "font.features.removeRules", json!({"ids": [other]}));
    assert_eq!(code(&mut s, "swsh"), HAND.replace("  sub @Low' d by b;\n", ""));
}

#[test]
fn a_rule_that_does_not_compile_changes_nothing_and_is_named() {
    let mut s = font();
    feature(&mut s, "calt", HAND);
    let p = json!({"feature": "calt", "input": ["a"], "results": ["a.alt"], "before": ["@Nowhere"]});
    refused(&mut s, "font.features.addRule", p.clone(), "`sub @Nowhere a' by a.alt;` does not compile");
    refused(&mut s, "font.features.addRule", json!({"feature": "ss01", "input": ["a"], "results": ["nope"]}), "no glyph `nope`");
    refused(&mut s, "font.features.addRule", json!({"feature": "ss01", "input": ["a"], "results": ["a.alt} ss01; sub"]}), "no glyph");
    refused(&mut s, "font.features.addRule", json!({"feature": "ss01", "input": ["@a]; x"], "results": ["a"]}), "class name");
    refused(&mut s, "font.features.addRule", json!({"feature": "ss01", "input": ["a"], "results": ["b"], "maker": "x\n} ss01;"}), "maker");
    refused(&mut s, "font.features.addRule", json!({"feature": "ss01", "input": ["a"], "results": ["b"], "script": "l;"}), "script");
    refused(&mut s, "font.features.addRule", json!({"feature": "ss01", "input": ["a"]}), "`results` is required");
    refused(&mut s, "font.features.addRule", json!({"input": ["a"], "results": ["b"]}), "say where");
    refused(&mut s, "font.features.removeRules", json!({"ids": ["feature:calt:0"]}), "there is no rule");
}

#[test]
fn a_generated_rule_is_refused_until_it_is_taken_over() {
    let mut s = font();
    feature(&mut s, "liga", "sub f i by f_i;");
    make_automatic(&mut s, "liga");
    let id = rules(&mut s, json!({}))[0]["id"].clone();
    refused(&mut s, "font.features.setRule", json!({"id": id, "results": ["a"]}), "takeOver");
    refused(&mut s, "font.features.removeRules", json!({"ids": [id]}), "takeOver");
    refused(&mut s, "font.features.addRule", json!({"feature": "liga", "input": ["a", "b"], "results": ["c"]}), "takeOver");
    let r = run(&mut s, "font.features.setRule", json!({"id": id, "results": ["a"], "takeOver": true}));
    assert_eq!(r["tookOver"], true);
    let entry = run(&mut s, "font.features.get", json!({"kind": "feature", "name": "liga"}));
    assert_eq!((entry["automatic"].clone(), entry["code"].clone()), (json!(false), json!("sub f i by a;")));
    // One undo step for both.
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(run(&mut s, "font.features.get", json!({"kind": "feature", "name": "liga"}))["automatic"], true);
}

#[test]
fn code_with_errors_can_be_mended_rule_by_rule() {
    let mut s = font();
    feature(&mut s, "ss01", "sub a by nope;\nsub b by c;\n");
    // Another feature takes a rule all the same, but not one with an error of its own.
    run(&mut s, "font.features.addRule", json!({"feature": "ss02", "input": ["a"], "results": ["b"]}));
    refused(&mut s, "font.features.addRule", json!({"feature": "ss02", "input": ["@Nowhere"], "results": ["b"]}), "does not compile");
    let broken = rules(&mut s, json!({"feature": "ss01"}));
    run(&mut s, "font.features.setRule", json!({"id": broken[1]["id"], "results": ["d"]}));
    run(&mut s, "font.features.removeRules", json!({"ids": [broken[0]["id"]]}));
    assert_eq!(code(&mut s, "ss01"), "sub b by d;\n");
    assert_eq!(run(&mut s, "font.features.compile", json!({}))["ok"], true);
}

/// The check of an edited rule writes no automatic code. Where that is of an earlier state of the font, or lists a feature
/// that goes with the edit, it refuses no rule, and it hides no error of one: the length of a class is compared only in
/// code whose names are all right.
#[test]
fn a_rule_is_checked_without_writing_the_automatic_code() {
    let mut s = font();
    feature(&mut s, "liga", "sub f by gone;\nsub f i by f_i;");
    make_automatic(&mut s, "liga");
    let written = |s: &Session| s.automatic_code_of(s.doc().unwrap()).count();
    for kept in [false, true] {
        if kept {
            assert_eq!(run(&mut s, "font.features.compile", json!({}))["ok"], true, "an export writes the code anew");
        }
        let before = written(&s);
        let added = run(&mut s, "font.features.addRule", json!({"feature": "ss02", "input": ["a"], "results": ["b"]}));
        refused(&mut s, "font.features.addRule", json!({"feature": "ss02", "input": ["@Nowhere"], "results": ["b"]}), "does not compile");
        let uneven = json!({"feature": "ss02", "input": [["c", "d"]], "results": [["a.alt", "a.sc", "a.swsh"]]});
        refused(&mut s, "font.features.addRule", uneven, "does not compile");
        s.edit("aalt", |font| {
            let aalt = Snippet { name: "aalt".into(), code: "feature ss02;".into(), automatic: true, ..Snippet::default() };
            Arc::make_mut(&mut font.features).features.insert(0, aalt);
            Ok(())
        })
        .unwrap();
        let id = rules(&mut s, json!({"feature": "ss02"}))[0]["id"].clone();
        assert!(added["id"].is_string());
        let removed = run(&mut s, "font.features.removeRules", json!({"ids": [id]}));
        assert_eq!(removed["removedEntries"], json!([{"kind": "feature", "name": "ss02"}]));
        assert_eq!(written(&s), before, "kept: {kept}");
        s.edit("no aalt", |font| {
            Arc::make_mut(&mut font.features).features.retain(|e| e.name != "aalt");
            Ok(())
        })
        .unwrap();
    }
}

/// The stored automatic code may be of an earlier state of the font: a rule is refused only for what is wrong beside the code
/// an export writes, also where a name the font has no more was in a class.
#[test]
fn a_rule_that_fits_the_automatic_class_of_an_export_is_taken() {
    for stored in ["A B", "A B gone"] {
        let mut s = font();
        // An export writes the class for all the capitals of the font.
        let small: Vec<String> = ('a'..='z').map(|c| format!("{c}.sc")).collect();
        for name in &small {
            if s.font().unwrap().glyphs.get(name).is_none() {
                run(&mut s, "glyph.newGlyph", json!({"name": name}));
            }
        }
        run(&mut s, "font.features.addClass", json!({"name": "Uppercase", "code": stored}));
        run(&mut s, "font.features.addClass", json!({"name": "Small", "code": small.join(" ")}));
        s.edit("automatic", |font| {
            Arc::make_mut(&mut font.features).classes.iter_mut().filter(|e| e.name == "Uppercase").for_each(|e| e.automatic = true);
            Ok(())
        })
        .unwrap();
        let written = s.automatic_code_of(s.doc().unwrap()).count();
        let uneven = json!({"feature": "c2sc", "input": ["@Uppercase"], "results": [["a.sc", "b.sc", "c.sc"]]});
        refused(&mut s, "font.features.addRule", uneven, "the same number of glyphs");
        let added = run(&mut s, "font.features.addRule", json!({"feature": "c2sc", "input": ["@Uppercase"], "results": ["@Small"]}));
        assert_eq!(added["text"], "sub @Uppercase by @Small;", "{stored}");
        let set = run(&mut s, "font.features.setRule", json!({"id": added["id"], "before": ["a"]}));
        assert_eq!(set["warnings"], json!([]), "{stored}");
        assert_eq!(s.automatic_code_of(s.doc().unwrap()).count(), written, "nothing is kept of a check");
        let class = s.font().unwrap().features.classes.iter().find(|e| e.name == "Uppercase").unwrap().code.clone();
        assert_eq!(class, stored, "the stored code stays as it is");
        assert_eq!(run(&mut s, "font.features.compile", json!({}))["ok"], true, "{stored}");
        run(&mut s, "font.features.removeRules", json!({"ids": [set["id"]]}));
    }
}

#[test]
fn an_included_file_stays_and_is_no_rule() {
    let mut s = font();
    feature(&mut s, "ss01", "include(nowhere.fea);\nsub b by c;\n");
    let read = rules(&mut s, json!({}));
    assert_eq!((read[0]["kind"].clone(), read[0]["editable"].clone()), (json!("text"), json!(false)));
    refused(&mut s, "font.features.removeRules", json!({"ids": [read[0]["id"]]}), "can't be read as a rule");
    run(&mut s, "font.features.setRule", json!({"id": read[1]["id"], "results": ["d"]}));
    assert_eq!(code(&mut s, "ss01"), "include(nowhere.fea);\nsub b by d;\n");
}

/// The code of many UFOs is a list of files: their rules are read when asked for, and the files stay as they are.
#[test]
fn the_rules_of_included_files_are_read_in_the_place_of_the_statement() {
    let folder = std::env::temp_dir().join(format!("glyphcraft-rules-included-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("features")).unwrap();
    let smcp = "feature smcp {\n  sub [a @Low] by [a.sc a.alt];\n} smcp;";
    std::fs::write(folder.join("all.fea"), format!("@Low = [b];\ninclude(features/caps.fea);\n{}", "feature ss01 { sub c by d; } ss01;\n")).unwrap();
    std::fs::write(folder.join("features/caps.fea"), format!("# Capitals\n{smcp}\n")).unwrap();
    let mut s = font();
    run(&mut s, "font.features.addPrefix", json!({"name": "Files", "code": "include(all.fea);"}));
    feature(&mut s, "calt", "sub a by b;");
    let stored = s.font().unwrap().clone();
    refused(&mut s, "font.features.rules", json!({"included": true}), "save the font");
    let mut s = Session::new();
    s.add_document(stored, Some(folder.join("Test.glyphcraft"))).unwrap();

    // As stored the files are one statement.
    assert_eq!(rules(&mut s, json!({"feature": "smcp"})), [] as [Value; 0]);
    let read = run(&mut s, "font.features.rules", json!({"feature": "smcp", "included": true}));
    let rule = &read["rules"][0];
    assert_eq!((read["total"].clone(), read["file"].clone(), read["code"].clone()), (json!(1), json!("features/caps.fea"), json!(smcp)));
    assert_eq!(read["files"], json!(["all.fea", "features/caps.fea"]));
    assert_eq!(
        (rule["input"][0]["glyphs"].clone(), rule["included"].clone(), rule["editable"].clone()),
        (json!(["a", "b"]), json!(true), json!(false))
    );
    assert_eq!(rule["entry"], json!({"kind": "prefix", "name": "Files", "index": 0}));
    refused(&mut s, "font.features.removeRules", json!({"ids": [rule["id"]]}), "there is no rule");
    // A rule of the font's own is what it was.
    let own = run(&mut s, "font.features.rules", json!({"feature": "calt", "included": true}));
    assert_eq!(
        (own["rules"][0]["editable"].clone(), own["rules"][0]["included"].clone(), own["file"].clone()),
        (json!(true), json!(false), Value::Null)
    );
    std::fs::remove_file(folder.join("features/caps.fea")).unwrap();
    refused(&mut s, "font.features.rules", json!({"included": true}), "features/caps.fea");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn rules_move_and_the_last_rule_of_the_app_takes_its_feature_with_it() {
    let mut s = font();
    for (before, result) in [("b", "a.alt"), ("c", "a.sc")] {
        run(&mut s, "font.features.addRule", json!({"feature": "calt", "input": ["a"], "results": [result], "before": [before]}));
    }
    let ids: Vec<Value> = rules(&mut s, json!({})).iter().map(|r| r["id"].clone()).collect();
    run(&mut s, "font.features.moveRule", json!({"id": ids[1], "above": ids[0]}));
    let moved: Vec<Value> = rules(&mut s, json!({})).iter().map(|r| r["id"].clone()).collect();
    assert_eq!(moved, [ids[1].clone(), ids[0].clone()]);
    refused(&mut s, "font.features.moveRule", json!({"id": ids[0], "above": ids[0]}), "beside itself");
    let r = run(&mut s, "font.features.removeRules", json!({"ids": ids}));
    assert_eq!((r["removed"].clone(), r["removedEntries"][0]["name"].clone()), (json!(2), json!("calt")));
    assert!(s.font().unwrap().features.features.is_empty());
}

// ── Exceptions, compiled and shaped ─────────────────────────────────────────────────────────────

/// A font with a drawing-free glyph for each letter and form the exceptions are tried on.
fn letters_font() -> Session {
    let mut s = Session::with_document();
    for name in ["t.fina", "t.alt", "f.fina", "t_i", "s_t", "t_h", "x.alt"] {
        run(&mut s, "glyph.newGlyph", json!({"name": name}));
    }
    s
}

/// The glyphs `text` becomes with the feature calt of the compiled font.
fn shaped(s: &Session, text: &str) -> String {
    let font = Arc::clone(&s.doc().unwrap().font);
    let master = font.masters.first().map(|m| m.id.clone()).unwrap();
    let built = layout_font(&font, &master, PreviewKind::GsubOnly).unwrap();
    let shaper = ShapingFont::new(Arc::from(built.bytes.as_slice()), &built.private_use).unwrap();
    let on = [FeatureSetting::global(Tag::new(b"calt"), true)];
    let ask = ShapeRequest { script: Some(Tag::new(b"latn")), features: &on, ..ShapeRequest::new(text) };
    let glyphs = shape(&shaper, &ask).unwrap();
    glyphs.iter().map(|g| built.glyph_order[usize::from(g.glyph)].clone()).collect::<Vec<_>>().join(" ")
}

fn add(s: &mut Session, mut p: Value) -> Value {
    p["feature"] = json!("calt");
    run(s, "font.features.addRule", p)
}

fn keep_t() -> Value {
    json!({"input": ["t"], "after": [["a", "c", "e"]], "exception": true})
}

#[test]
fn an_exception_holds_for_every_kind_of_replacement_made_before_or_after_it() {
    // The replacement, a text, and what it becomes.
    let kinds = [
        (json!({"input": ["t"], "results": ["t.fina"]}), "tat", "t a t.fina"),
        (json!({"input": [["t", "f"]], "results": [["t.fina", "f.fina"]]}), "taft", "t a f.fina t.fina"),
        (json!({"input": ["t"], "results": [["t.alt", "t.fina"]], "choice": true}), "tat", "t a t.alt"),
        (json!({"input": ["t"], "results": ["s", "s"]}), "tat", "t a s s"),
        (json!({"input": ["t"], "results": []}), "tat", "t a"),
    ];
    for (replacement, text, want) in kinds {
        for exception_first in [true, false] {
            let mut s = letters_font();
            let both = if exception_first { [keep_t(), replacement.clone()] } else { [replacement.clone(), keep_t()] };
            for rule in both {
                assert_eq!(add(&mut s, rule)["warnings"], json!([]));
            }
            assert_eq!(shaped(&s, text), want, "{}", code(&mut s, "calt"));
        }
    }
    // A ligature whose first letter is kept.
    let mut s = letters_font();
    add(&mut s, json!({"input": ["t", "h"], "results": ["t_h"]}));
    assert_eq!(shaped(&s, "th"), "t_h");
    add(&mut s, json!({"input": ["t"], "before": ["s"], "exception": true}));
    assert_eq!(shaped(&s, "thsth"), "t_h s t h", "{}", code(&mut s, "calt"));
}

#[test]
fn a_replacement_that_keeps_to_an_exception_takes_no_letter_from_a_ligature() {
    // In every order the three rules can be made in.
    let (join, form) = (json!({"input": ["t", "i"], "results": ["t_i"]}), json!({"input": ["t"], "results": ["t.fina"]}));
    let all = [join, form, keep_t()];
    for order in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
        let mut s = letters_font();
        for at in order {
            add(&mut s, all[at].clone());
        }
        // A rule for other letters between them changes nothing.
        add(&mut s, json!({"input": ["x"], "results": ["x.alt"]}));
        assert_eq!(shaped(&s, "titaxt"), "t_i t a x.alt t.fina", "{order:?}: {}", code(&mut s, "calt"));
    }
}

#[test]
fn without_its_exception_a_replacement_is_a_plain_one_again() {
    let mut s = letters_font();
    let exception = add(&mut s, keep_t());
    add(&mut s, json!({"input": ["t"], "results": ["t.fina"]}));
    assert!(code(&mut s, "calt").contains("sub t' by t.fina;"));
    run(&mut s, "font.features.removeRules", json!({"ids": [exception["id"]]}));
    assert_eq!(code(&mut s, "calt"), "# GlyphCraft rules: Features\nsub t by t.fina;\n# GlyphCraft rules end");
    assert_eq!(shaped(&s, "ta"), "t.fina a");
}

#[test]
fn code_by_hand_stays_and_an_exception_without_effect_is_said_and_mended_when_asked() {
    let hand = "ignore sub t' [a c e];\nsub t by t.fina;\n";
    let mut s = letters_font();
    feature(&mut s, "calt", hand);
    let read = rules(&mut s, json!({}));
    assert_eq!((read[0]["idle"]["repair"].clone(), read[1]["idle"].clone()), (json!(true), Value::Null));
    // Another rule leaves both lines as they are.
    add(&mut s, json!({"input": ["x"], "results": ["x.alt"]}));
    assert!(code(&mut s, "calt").starts_with(hand));
    assert_eq!(shaped(&s, "ta"), "t.fina a");
    run(&mut s, "font.features.holdException", json!({"id": read[0]["id"]}));
    assert!(code(&mut s, "calt").starts_with("ignore sub t' [a c e];\nsub t' by t.fina;\n"));
    assert_eq!(shaped(&s, "tatx"), "t a t.fina x.alt");
    assert_eq!(rules(&mut s, json!({}))[0]["idle"], Value::Null);
    // Another lookup, moving rules: said, with nothing to press.
    for code in ["ignore sub t' a;\nlookup one { sub t by t.fina; } one;\n", "ignore pos t' a;\npos t 10;\n"] {
        let mut s = letters_font();
        feature(&mut s, "calt", code);
        assert_eq!(rules(&mut s, json!({}))[0]["idle"]["repair"], false, "{code}");
    }
}

#[test]
fn a_rule_that_an_exception_can_not_reach_is_named() {
    // The exception looks at the t; the ligature is found at its s.
    let mut s = letters_font();
    add(&mut s, keep_t());
    let reply = add(&mut s, json!({"input": ["s", "t"], "results": ["s_t"]}));
    assert_eq!(reply["warnings"], json!(["the exception `ignore sub t' [a c e];` has no effect on `sub s t by s_t;`"]));
}

// ── Names, rules that are off, the start and end of a word ──────────────────────────────────────

/// A font with letters, figures and the signs beside them.
fn words_font() -> Session {
    let mut s = Session::with_document();
    for name in ["f.short", "f.alt", "one", "hyphen", "quoteright", "period", "acutecomb"] {
        if s.font().unwrap().glyphs.get(name).is_none() {
            run(&mut s, "glyph.newGlyph", json!({"name": name}));
        }
    }
    s
}

#[test]
fn a_rule_at_the_end_of_a_word_changes_that_letter_and_no_other() {
    let mut s = words_font();
    let end = add(&mut s, json!({"input": ["f"], "results": ["f.short"], "after": [["<end>", "k"]], "name": "Short f"}));
    assert_eq!(end["warnings"], json!([]));
    // A rule below it still has its turn at the same letter.
    run(&mut s, "font.features.addRule", json!({"below": end["id"], "input": ["f"], "results": ["f.alt"], "after": ["a"]}));
    let read = rules(&mut s, json!({"columns": true}));
    assert_eq!(read.len(), 2, "{}", code(&mut s, "calt"));
    assert_eq!((read[0]["fits"].clone(), read[0]["form"].clone(), read[0]["name"].clone()), (json!(true), json!("before"), json!("Short f")));
    assert_eq!((read[0]["after"][0]["edge"].clone(), read[0]["after"][0]["glyphs"].clone()), (json!(true), json!(["k"])));
    let members: Vec<Value> = read[0]["after"][0]["members"].as_array().unwrap().iter().map(|m| m["text"].clone()).collect();
    assert_eq!(members, ["k", "<end>"]);
    for (text, want) in [
        ("of", "o f.short"),
        ("off", "o f f.short"),
        ("ofk", "o f.short k"),
        ("ofo", "o f o"),
        ("fa", "f.alt a"),
        // Figures belong to a word, a hyphen and a period end it, an apostrophe only at its end.
        ("f1", "f one"),
        ("f-o", "f.short hyphen o"),
        ("f.", "f.short period"),
        ("f\u{2019}s", "f quoteright s"),
        ("f\u{2019}", "f.short quoteright"),
        ("f\u{301}", "f.short acutecomb"),
        ("f\u{301}o", "f acutecomb o"),
    ] {
        assert_eq!(shaped(&s, text), want, "{text}: {}", code(&mut s, "calt"));
    }
    let classes = &s.font().unwrap().features.classes;
    assert_eq!(classes.iter().map(|c| (c.name.as_str(), c.automatic)).collect::<Vec<_>>(), [("WordLetters", true), ("InsideWord", true)]);
    // One undo step for the rule and its classes.
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert!(s.font().unwrap().features.classes.is_empty());
}

#[test]
fn a_rule_at_the_start_of_a_word_or_for_a_whole_word_changes_the_right_letter() {
    let mut s = words_font();
    let start = add(&mut s, json!({"input": ["f"], "results": ["f.short"], "before": ["<start>"]}));
    for (text, want) in
        [("fof", "f.short o f"), ("o-f", "o hyphen f.short"), ("1f", "one f"), ("o\u{2019}f", "o quoteright f"), ("\u{2019}f", "quoteright f.short")]
    {
        assert_eq!(shaped(&s, text), want, "{text}");
    }
    let id = run(&mut s, "font.features.setRule", json!({"id": start["id"], "after": ["<end>"]}))["id"].clone();
    for (text, want) in [("f", "f.short"), ("fo", "f o"), ("of", "o f"), ("o-f-o", "o hyphen f.short hyphen o")] {
        assert_eq!(shaped(&s, text), want, "{text}");
    }
    // Without its places at the word it is a rule like any other again.
    run(&mut s, "font.features.setRule", json!({"id": id, "before": ["o"], "after": []}));
    assert_eq!(code(&mut s, "calt"), "# GlyphCraft rules: Features\nsub o f' by f.short;\n# GlyphCraft rules end");
    refused(
        &mut s,
        "font.features.addRule",
        json!({"feature": "calt", "input": ["f"], "results": ["f.alt"], "before": ["<start>", "o"]}),
        "one place",
    );
}

#[test]
fn names_and_rules_that_are_off_survive_every_format() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-rule-names-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for file in ["Names.glyphcraft", "Names.glyphs", "Names.ufo"] {
        let mut s = words_font();
        let one = add(&mut s, json!({"input": ["f"], "results": ["f.short"], "after": ["k"], "name": "Before k"}));
        add(&mut s, json!({"input": ["f"], "results": ["f.alt"], "after": ["<end>"], "name": "At the end", "active": false}));
        let path = dir.join(file).to_string_lossy().into_owned();
        run(&mut s, "file.saveAs", json!({"path": path}));
        let mut other = Session::new();
        run(&mut other, "file.open", json!({"path": path}));
        let read: Vec<(Value, Value, Value)> =
            rules(&mut other, json!({"feature": "calt"})).iter().map(|r| (r["name"].clone(), r["active"].clone(), r["form"].clone())).collect();
        let want = [("Before k", true), ("At the end", false)].map(|(name, active)| (json!(name), json!(active), json!("before")));
        assert_eq!(read.len(), 2, "{file}");
        assert!(want.iter().all(|w| read.contains(w)), "{file}: {read:?}");
        assert_eq!(shaped(&other, "fkf"), "f.short k f", "{file}");
        assert!(one["id"].is_string());
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_rule_switched_off_does_nothing_and_comes_back_as_it_was() {
    let mut s = words_font();
    for p in [
        json!({"input": ["f"], "results": ["f.short"], "after": ["<end>"]}),
        json!({"input": ["f"], "results": ["f.alt"], "after": ["k"], "name": "K"}),
    ] {
        let id = add(&mut s, p)["id"].clone();
        let before = code(&mut s, "calt");
        let shape = shaped(&s, "fkf");
        run(&mut s, "font.features.setRule", json!({"id": id, "active": false}));
        assert_ne!(shaped(&s, "fkf"), shape);
        assert_eq!(rules(&mut s, json!({"ids": [id]}))[0]["active"], false, "it keeps its id");
        run(&mut s, "font.features.setRule", json!({"id": id, "active": true}));
        assert_eq!(code(&mut s, "calt"), before);
        assert_eq!(shaped(&s, "fkf"), shape);
    }
}

#[test]
fn a_duplicate_stands_right_below_and_live_classes_do_not_change_beside_others() {
    let mut s = words_font();
    let end = add(&mut s, json!({"input": ["f"], "results": ["f.short"], "after": ["<end>"], "name": "End"}));
    let copy = run(&mut s, "font.features.duplicateRule", json!({"id": end["id"]}));
    let read = rules(&mut s, json!({"columns": true}));
    assert_eq!((read.len(), read[1]["id"].clone(), read[1]["name"].clone()), (2, copy["id"].clone(), json!("End")));
    assert_eq!((read[1]["taken"]["neverUsed"].clone(), read[1]["taken"]["by"][0]["id"].clone()), (json!(true), end["id"].clone()));
    assert_eq!(read[0]["taken"], json!({"known": true, "why": null, "neverUsed": false, "by": []}));
    let live = json!({"feature": "calt", "input": ["@WordLetters"], "results": ["@WordLetters"], "after": ["f"]});
    refused(&mut s, "font.features.addRule", live, "equally many");
    // A filter as a class: glyphs that are added later join it.
    let rules_of_filter = json!({"all": [{"property": "category", "op": "is", "value": "Number"}]});
    run(&mut s, "font.features.addClass", json!({"name": "Figures", "rules": rules_of_filter}));
    add(&mut s, json!({"input": ["f"], "results": ["f.alt"], "before": ["@Figures"]}));
    add(&mut s, json!({"input": ["f"], "results": ["f.alt"], "after": [["period", "$[rightKerningGroup == \"O\"]"]]}));
    let read = rules(&mut s, json!({"columns": true, "feature": "calt"}));
    let live = |side: &str| read.iter().any(|r| r[side][0]["members"].as_array().is_some_and(|m| m.iter().any(|m| m["live"] == true)));
    assert!(live("before") && live("after"));
}

#[test]
fn an_exception_above_a_rule_for_the_edge_of_a_word_is_named() {
    let mut s = words_font();
    add(&mut s, json!({"input": ["f"], "after": ["o"], "exception": true}));
    let reply = add(&mut s, json!({"input": ["f"], "results": ["f.short"], "before": ["<start>"]}));
    let want = "the exception `ignore sub f' o;` has no effect on the rule that changes `f` at the start or end of a word";
    assert_eq!(reply["warnings"], json!([want]));
}
