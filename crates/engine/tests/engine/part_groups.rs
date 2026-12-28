//! A glyph that is built of others is in their kerning groups from the start, whichever command builds it.
//! What Add Accent does where a mark reaches past its letter is in `mark_groups.rs`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::KernGroups;
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// The letters A to Z and a to z, each in the groups `<name>.l` and `<name>.r` and with a box drawn in it, and three marks.
fn session() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "glyph.addGlyphs", json!({"text": "acutecomb circumflexcomb horncomb"}));
    let letters: Vec<String> = ('A'..='Z').chain('a'..='z').map(String::from).collect();
    for name in &letters {
        run(&mut s, "path.addPath", json!({"glyph": name, "nodes": rect(50.0, 0.0, 550.0, 500.0)}));
    }
    s.edit("groups", |f| {
        for name in &letters {
            let side = |side: &str| Some(format!("{name}.{side}"));
            f.glyph_mut(name)?.kern_groups = KernGroups { left: side("l"), right: side("r"), ..KernGroups::default() };
        }
        Ok(())
    })
    .unwrap();
    s
}

fn groups(s: &Session, glyph: &str) -> [String; 2] {
    let glyph = s.font().unwrap().glyph(glyph).unwrap_or_else(|| panic!("no glyph {glyph}")).clone();
    [glyph.kern_groups.left.clone(), glyph.kern_groups.right.clone()].map(Option::unwrap_or_default)
}

#[test]
fn every_command_that_builds_a_glyph_puts_it_in_the_groups_of_its_parts() {
    let add = |text: &str| ("glyph.addGlyphs", json!({"text": text}));
    let new = |name: &str| ("glyph.newGlyph", json!({"name": name}));
    let rules = |rules: &str| ("font.buildFromConstructions", json!({"rules": rules}));
    // The commands, the glyph, and the letters that give its left and right group.
    #[allow(clippy::type_complexity)]
    let cases: Vec<(Vec<(&str, Value)>, &str, [&str; 2])> = vec![
        (vec![add("eacute")], "eacute", ["e", "e"]),
        (vec![add("d+e=de")], "de", ["d", "e"]),
        (vec![add("e+acutecomb=xx xx+d=yy")], "yy", ["e", "d"]),
        // The part comes after the glyph that is built of it.
        (vec![add("Ohornacute Ohorn")], "Ohornacute", ["O", "O"]),
        (vec![("glyphInfo.addToFont", json!({"names": ["eacute"]}))], "eacute", ["e", "e"]),
        (vec![new("eacute"), ("glyph.createComposite", json!({"glyph": "eacute"}))], "eacute", ["e", "e"]),
        (vec![new("eacute"), ("glyph.createCompositeAllMasters", json!({"glyphs": ["eacute"]}))], "eacute", ["e", "e"]),
        (vec![rules("de = d & e")], "de", ["d", "e"]),
        (vec![rules("*de = d & e")], "de", ["d", "e"]),
        (vec![rules("ed = e & d\nded = d & ed")], "ded", ["d", "d"]),
        (vec![add("d+e=host"), ("glyph.componentFromSelection", json!({"glyph": "host", "name": "part"}))], "part", ["d", "e"]),
        (vec![("glyph.duplicateGlyph", json!({"glyphs": ["e"]}))], "e.001", ["e", "e"]),
    ];
    for (commands, glyph, [left, right]) in cases {
        let mut s = session();
        for (id, params) in &commands {
            run(&mut s, id, params.clone());
        }
        assert_eq!(groups(&s, glyph), [format!("{left}.l"), format!("{right}.r")], "{glyph} of {commands:?}");
    }
}

/// Generate builds a missing letter from its parts, those it adds itself among them; a part the font lacks is added too. One with a
/// part nobody knows is empty, and in no group. One undo takes everything back.
#[test]
fn generate_builds_missing_letters_from_their_parts() {
    let mut s = session();
    run(&mut s, "fontView.addListFilter", json!({"name": "Want", "glyphs": "e eacute edieresis adieresis zz ecaron caroncomb e_zork"}));
    let before = s.doc().unwrap().font.clone();
    let out = run(&mut s, "fontView.generateMissingGlyphs", json!({"entry": "filters/Want"}));
    assert_eq!(out["added"], json!(["eacute", "edieresis", "adieresis", "zz", "ecaron", "caroncomb", "e_zork"]));
    assert_eq!(out["composed"], json!(["eacute", "edieresis", "adieresis", "ecaron"]), "{out}");
    let empty: Vec<&Value> = out["notComposed"].as_array().unwrap().iter().map(|n| &n["glyph"]).collect();
    assert_eq!((empty, &out["parts"]), (vec![&json!("e_zork")], &json!(["dieresiscomb"])), "{out}");
    assert_eq!(["eacute", "ecaron", "edieresis", "e_zork"].map(|g| groups(&s, g)), [["e.l", "e.r"], ["e.l", "e.r"], ["e.l", "e.r"], ["", ""]]);
    assert_eq!(s.font().unwrap().glyph("eacute").unwrap().layers[0].shapes.len(), 2);

    // An empty letter that was there: Create Composite adds the part in the same step, and leaves out a letter with an unknown one.
    let added = s.doc().unwrap().font.clone();
    run(&mut s, "glyph.newGlyph", json!({"name": "eogonek"}));
    let out = run(&mut s, "glyph.createComposite", json!({"glyphs": ["eogonek"]}));
    assert_eq!((&out["parts"], groups(&s, "eogonek")), (&json!(["ogonekcomb"]), ["e.l", "e.r"].map(String::from)));
    let built = s.doc().unwrap().font.clone();
    assert!(s.execute("glyph.createComposite", &json!({"glyphs": ["e_zork"]})).is_err());
    assert!(std::sync::Arc::ptr_eq(&s.doc().unwrap().font, &built));
    let out = run(&mut s, "glyph.createComposite", json!({"glyphs": ["eogonek", "e_zork"]}));
    assert_eq!((&out["glyphs"][0]["glyph"], &out["notComposed"][0]["glyph"]), (&json!("eogonek"), &json!("e_zork")), "{out}");
    // Building the same letter again changed nothing, so it is no step of its own.
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap().glyphs, added.glyphs, "the part goes with the letter");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap().glyphs, before.glyphs, "one undo step");
}

#[test]
fn a_glyph_that_was_there_keeps_its_groups_or_none() {
    let mut s = session();
    run(&mut s, "glyph.addGlyphs", json!({"text": "aacute eacute"}));
    s.edit("own", |f| {
        f.glyph_mut("aacute")?.kern_groups = KernGroups { left: Some("own".into()), ..KernGroups::default() };
        f.glyph_mut("eacute")?.kern_groups = KernGroups::default();
        Ok(())
    })
    .unwrap();
    run(&mut s, "glyph.createComposite", json!({"glyphs": ["aacute", "eacute"]}));
    run(&mut s, "font.buildFromConstructions", json!({"rules": "aacute = a + acutecomb\neacute = e + acutecomb"}));
    assert_eq!([groups(&s, "aacute"), groups(&s, "eacute")], [["own", ""], ["", ""]]);

    // Add Glyphs with Replace empties a glyph or builds it anew; it stays where it was kerned.
    run(&mut s, "glyph.addGlyphs", json!({"text": "a e+acutecomb=aacute e+acutecomb=eacute", "onExisting": "replace"}));
    assert_eq!(["a", "aacute", "eacute"].map(|g| groups(&s, g)), [["a.l", "a.r"], ["own", ""], ["", ""]]);
}
