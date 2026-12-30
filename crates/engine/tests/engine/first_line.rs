//! The first line of text after a font was opened: shaped, also while the feature code has an error
//! (`glyphcraft_engine::preview_shapers::text_shaper`).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_compile::{Options, compile_ttf};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::{LayoutTables, OpenedLayout, Snippet};
use glyphcraft_engine::prelude::*;
use glyphcraft_engine::preview_shapers::{PreviewPlace, opened, text_shaper, text_state};
use serde_json::{Value, json};

/// ka, halant, ssa and the i-matra: as shaped, the matra before the conjunct of the others.
const KSSI: &str = "\u{0915}\u{094D}\u{0937}\u{093F}";
const HALANT: u32 = 0x094D;
const I_MATRA: u32 = 0x093F;
const NEW: &str = "iMatra-deva.other";
const CONJUNCT: &str = "sub ka-deva halant-deva ssa-deva by k_ssa-deva;";

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn snippet(name: &str, code: &str) -> Snippet {
    Snippet { name: name.into(), code: code.into(), ..Snippet::default() }
}

/// Ka, ssa, halant and the i-matra with a conjunct in `akhn`, and a `liga` of f and i.
fn session(akhn: &str, liga: &str) -> Session {
    let mut s = Session::with_document();
    s.edit("devanagari", |font| {
        for (name, unicodes) in [
            ("ka-deva", vec![0x0915]),
            ("ssa-deva", vec![0x0937]),
            ("halant-deva", vec![HALANT]),
            ("iMatra-deva", vec![I_MATRA]),
            ("k_ssa-deva", vec![]),
            ("f_i", vec![]),
        ] {
            font.add_glyph(name, unicodes, 500.0)?;
        }
        let features = Arc::make_mut(&mut font.features);
        let systems = "languagesystem DFLT dflt;\nlanguagesystem latn dflt;\nlanguagesystem dev2 dflt;";
        features.prefixes.push(snippet("Languagesystems", systems));
        features.features.extend([snippet("akhn", akhn), snippet("liga", liga)]);
        Ok(())
    })
    .unwrap();
    s
}

/// The characters of the glyphs of `text` as laid out, `None` for one without a character, and what the layout says.
fn laid(s: &mut Session, text: &str) -> (Vec<Option<u32>>, Value) {
    let out = run(s, "textPreview.layout", json!({"text": text, "lineLength": 5000}));
    let font = Arc::clone(&s.doc().unwrap().font);
    let code = |name: &str| font.glyph(name).and_then(|glyph| glyph.unicodes.first().copied());
    let glyphs = out["lines"][0]["glyphs"].as_array().unwrap();
    (glyphs.iter().map(|glyph| code(glyph["name"].as_str().unwrap_or_default())).collect(), out["message"].clone())
}

/// `s`'s font compiled and opened again.
fn reopened(s: &Session, name: &str) -> Session {
    let bytes = compile_ttf(&s.doc().unwrap().font, &Options::default()).unwrap().bytes;
    let path = std::env::temp_dir().join(format!("glyphcraft-first-line-{name}-{}.ttf", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    let mut opened = Session::new();
    run(&mut opened, "file.open", json!({"path": path}));
    let _ = std::fs::remove_file(&path);
    opened
}

/// The code of an opened font can fail where its own tables are right. `akhn` is broken here, so only the tables have the conjunct.
#[test]
fn an_opened_font_is_shaped_with_its_own_tables_while_the_code_has_an_error() {
    let mut s = reopened(&session(CONJUNCT, "sub f i by f_i;"), "tables");
    assert!(opened(&s.doc().unwrap().font).is_some(), "nothing between reading and the first line changes names or code");
    assert_eq!(laid(&mut s, KSSI), (vec![Some(I_MATRA), None], Value::Null));

    s.edit("break", |font| {
        for entry in &mut Arc::make_mut(&mut font.features).features {
            entry.code = "sub nosuchglyph by a;".into();
        }
        Ok(())
    })
    .unwrap();
    assert!(opened(&s.doc().unwrap().font).is_none(), "after an edit of the code the tables of the file don't count");

    // As if the file had been read to this code. The tables alone are no change of the font, which an edit would drop.
    s.edit("as read", |font| {
        font.family_name = "As Read".into();
        let of = text_state(font);
        let tables = font.source.opened_layout.0.clone().unwrap();
        let (bytes, gone, given_back) = (tables.font.clone(), tables.gone.clone(), tables.given_back.clone());
        font.source.opened_layout = OpenedLayout(Some(Arc::new(LayoutTables { font: bytes, gone, given_back, of })));
        Ok(())
    })
    .unwrap();
    let (glyphs, message) = laid(&mut s, KSSI);
    assert_eq!(glyphs, [Some(I_MATRA), None]);
    assert!(message.is_string(), "the error is named: {message}");
}

#[test]
fn an_error_in_one_feature_leaves_the_others_and_is_named() {
    let mut s = session(CONJUNCT, "sub nosuchglyph by a;");
    let master = s.doc().unwrap().font.masters[0].id.clone();
    let (glyphs, message) = laid(&mut s, KSSI);
    assert_eq!(glyphs, [Some(I_MATRA), None]);
    assert!(message.is_string());
    let made = text_shaper(&mut s, &PreviewPlace::Master(master)).unwrap().unwrap();
    assert_eq!(made.left_out, ["liga"]);
}

#[test]
fn text_stays_shaped_after_a_glyph_is_added_and_after_one_is_renamed() {
    let mut s = reopened(&session(CONJUNCT, "sub f i by f_i;"), "edits");
    run(&mut s, "glyph.newGlyph", json!({"name": "extra"}));
    assert_eq!(laid(&mut s, KSSI).0, [Some(I_MATRA), None]);

    // The window goes on with the shaper it has under the new names until the next compile.
    let master = s.doc().unwrap().font.masters[0].id.clone();
    let before = text_shaper(&mut s, &PreviewPlace::Master(master)).unwrap().unwrap().shaper;
    let old = s.doc().unwrap().font.glyphs.iter().find(|glyph| glyph.unicodes.contains(&I_MATRA)).unwrap().name.clone();
    run(&mut s, "glyph.rename", json!({"glyph": old, "newName": NEW}));
    let after = before.renamed(&HashMap::from([(old.clone(), NEW.to_owned())]));
    assert_eq!(after.glyph_id(NEW), before.glyph_id(&old));
    assert_eq!(after.glyph_id(&old), None);
    let (glyphs, _) = laid(&mut s, KSSI);
    assert_eq!((glyphs.len(), glyphs[1]), (2, None));
}
