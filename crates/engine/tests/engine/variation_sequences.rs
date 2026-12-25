//! The font's Unicode variation sequences (H2.cmpl.4): the `font.variationSequences.*`
//! commands, the source formats and the `cmap` format 14 subtable.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_engine::Session;
use serde_json::{Value, json};
use skrifa::charmap::MapVariant;
use skrifa::{FontRef, MetadataProvider};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-uvs-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The starter font plus `zero.uv001`, `a.alt` and `a.uv019`.
fn session() -> Session {
    let mut s = Session::with_document();
    for name in ["zero", "zero.uv001", "a.alt", "a.uv019"] {
        if s.font().unwrap().glyph(name).is_none() {
            run(&mut s, "glyph.newGlyph", json!({ "name": name }));
        }
    }
    s
}

fn export(s: &mut Session, out: &Path) -> (Vec<u8>, Value) {
    let result = run(s, "font.compile", json!({"formats": ["ttf"], "destination": out, "timestamp": 0}));
    (std::fs::read(out).unwrap(), result)
}

/// What `base` followed by `selector` selects: `None` unlisted, `Some(None)` the character's own
/// glyph, else the name's glyph id.
fn variant(bytes: &[u8], base: u32, selector: u32) -> Option<Option<u32>> {
    FontRef::new(bytes).unwrap().charmap().map_variant(base, selector).map(|v| match v {
        MapVariant::UseDefault => None,
        MapVariant::Variant(g) => Some(g.to_u32()),
    })
}

#[test]
fn listed_sequences_and_glyph_names_reach_the_cmap() {
    let dir = temp("compile");
    let mut s = session();
    run(&mut s, "font.variationSequences.add", json!({"base": "U+0061", "selector": "FE01", "glyph": "a.alt"}));
    run(&mut s, "font.variationSequences.add", json!({"base": "0061", "selector": "FE02", "glyph": "a"}));
    let list = run(&mut s, "font.variationSequences.list", json!({}));
    assert_eq!(
        list["sequences"],
        json!([
            {"base": "0030", "selector": "FE00", "glyph": "zero.uv001", "fromName": true},
            {"base": "0061", "selector": "FE01", "glyph": "a.alt", "fromName": false},
            {"base": "0061", "selector": "FE02", "glyph": "a", "fromName": false},
            {"base": "0061", "selector": "E0102", "glyph": "a.uv019", "fromName": true},
        ])
    );
    let (bytes, _) = export(&mut s, &dir.join("a.ttf"));
    assert!(variant(&bytes, 0x30, 0xFE00).unwrap().is_some());
    assert!(variant(&bytes, 0x61, 0xFE01).unwrap().is_some());
    assert_eq!(variant(&bytes, 0x61, 0xFE02), Some(None), "the character's own glyph is a default sequence");
    assert!(variant(&bytes, 0x61, 0xE0102).unwrap().is_some());
    assert_eq!(variant(&bytes, 0x61, 0xFE00), None);
}

#[test]
fn commands_refuse_what_cannot_be_listed_and_change_nothing() {
    let mut s = session();
    for (params, says) in [
        (json!({"base": "0061", "selector": "0041", "glyph": "a.alt"}), "not a variation selector"),
        (json!({"base": "D800", "selector": "FE00", "glyph": "a.alt"}), "code point"),
        (json!({"base": "110000", "selector": "FE00", "glyph": "a.alt"}), "code point"),
        (json!({"base": "0061", "selector": "FE00", "glyph": "nothere"}), "no glyph"),
    ] {
        let e = s.execute("font.variationSequences.add", &params).unwrap_err().to_string();
        assert!(e.contains(says), "{params}: {e}");
    }
    let e = s.execute("font.variationSequences.remove", &json!({"base": "0030", "selector": "FE00"})).unwrap_err().to_string();
    assert!(e.contains("zero.uv001"), "{e}");
    assert!(s.font().unwrap().info.variation_sequences.is_empty());
}

#[test]
fn a_sequence_is_replaced_removed_and_follows_a_rename() {
    let mut s = session();
    run(&mut s, "font.variationSequences.add", json!({"base": "0061", "selector": "FE01", "glyph": "a"}));
    run(&mut s, "font.variationSequences.add", json!({"base": "0061", "selector": "FE01", "glyph": "a.alt"}));
    assert_eq!(s.font().unwrap().info.variation_sequences.len(), 1);
    run(&mut s, "glyph.rename", json!({"glyph": "a.alt", "newName": "a.other"}));
    assert_eq!(s.font().unwrap().info.variation_sequences[0].glyph, "a.other");
    run(&mut s, "font.variationSequences.remove", json!({"base": "0061", "selector": "FE01"}));
    assert!(s.font().unwrap().info.variation_sequences.is_empty());
}

/// A new glyph with the name of a removed one does not take over its sequences. Undo and Revert Glyph bring them back with
/// the glyph.
#[test]
fn sequences_go_with_their_glyph_and_come_back_with_it() {
    let dir = temp("removed");
    let mut s = session();
    for (selector, glyph) in [("FE00", "a.alt"), ("FE01", "zero")] {
        run(&mut s, "font.variationSequences.add", json!({"base": "0061", "selector": selector, "glyph": glyph}));
    }
    run(&mut s, "file.saveAs", json!({"path": dir.join("Sequences.glyphcraft")}));
    let named = |s: &Session| s.font().unwrap().info.variation_sequences.iter().map(|v| v.glyph.clone()).collect::<Vec<String>>();

    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["a.alt"]}));
    run(&mut s, "glyph.newGlyph", json!({"name": "a.alt"}));
    assert_eq!(named(&s), ["zero"]);
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(named(&s), ["a.alt", "zero"], "one undo step with the glyph");

    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["a.alt"]}));
    run(&mut s, "file.revertGlyph", json!({"glyphs": ["a.alt"]}));
    assert_eq!(named(&s), ["a.alt", "zero"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Also where a new glyph has the name by now. What another glyph's bitmap became since stays.
#[test]
fn revert_glyph_brings_back_the_sequences_and_bitmaps_of_a_removed_glyph() {
    use glyphcraft_engine::model::{BitmapReference, BitmapStrike, StrikeGlyph};
    let dir = temp("bitmaps");
    let mut s = session();
    run(&mut s, "font.variationSequences.add", json!({"base": "0061", "selector": "FE00", "glyph": "a.alt"}));
    s.edit("bitmaps", |font| {
        let mut strike = BitmapStrike::new(12, 1);
        strike.glyphs = ["a", "a.alt", "zero"].map(|name| StrikeGlyph::empty(name, 6)).to_vec();
        for i in [0, 2] {
            strike.glyphs[i].references.push(BitmapReference { glyph: "a.alt".into(), x: 1, y: 0 });
        }
        font.bitmap_strikes = Arc::new(vec![strike]);
        Ok(())
    })
    .unwrap();
    run(&mut s, "file.saveAs", json!({"path": dir.join("Bitmaps.glyphcraft")}));
    let (sequences, strikes) = (s.font().unwrap().info.variation_sequences.clone(), s.font().unwrap().bitmap_strikes.clone());
    assert_eq!((sequences.len(), strikes.len()), (1, 1));

    for new in [None, Some(0), Some(321)] {
        run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["a.alt"]}));
        assert_eq!(s.font().unwrap().bitmap_strikes[0].glyphs.len(), 2);
        if let Some(width) = new {
            run(&mut s, "glyph.newGlyph", json!({"name": "a.alt"}));
            if width > 0 {
                run(&mut s, "spacing.setWidth", json!({"glyphs": ["a.alt"], "value": width}));
            }
        }
        run(&mut s, "file.revertGlyph", json!({"glyphs": ["a.alt"]}));
        let font = s.font().unwrap();
        assert_eq!((&font.info.variation_sequences, &font.bitmap_strikes), (&sequences, &strikes), "{new:?}");
    }

    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["a.alt"]}));
    s.edit("advance", |font| {
        Arc::make_mut(&mut font.bitmap_strikes)[0].glyphs[0].advance = 9;
        Ok(())
    })
    .unwrap();
    run(&mut s, "file.revertGlyph", json!({"glyphs": ["a.alt"]}));
    let now = &s.font().unwrap().bitmap_strikes[0].glyphs;
    assert_eq!((now[0].advance, now[0].references.len()), (9, 0));
    assert_eq!(now[1..], strikes[0].glyphs[1..]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_list_is_saved_in_a_ufo_and_in_a_glyphs_file() {
    let dir = temp("formats");
    for file in ["out.ufo", "out.glyphs"] {
        let mut s = session();
        run(&mut s, "font.variationSequences.add", json!({"base": "0061", "selector": "FE01", "glyph": "a.alt"}));
        let path = dir.join(file);
        run(&mut s, "file.saveAs", json!({"path": path}));
        let mut back = Session::new();
        run(&mut back, "file.open", json!({"path": path}));
        let listed = run(&mut back, "font.variationSequences.list", json!({}));
        let a_alt = listed["sequences"].as_array().unwrap().iter().find(|v| v["selector"] == "FE01").cloned();
        assert_eq!(a_alt, Some(json!({"base": "0061", "selector": "FE01", "glyph": "a.alt", "fromName": false})), "{file}: {listed}");
        // A UFO holds the sequences of the glyph names too, as its names give none.
        assert_eq!(listed["sequences"].as_array().unwrap().len(), 3, "{file}: {listed}");
        // Removing the last listed one takes the key out of the file.
        for v in listed["sequences"].as_array().unwrap().iter().filter(|v| v["fromName"] == false) {
            run(&mut back, "font.variationSequences.remove", json!({"base": v["base"], "selector": v["selector"]}));
        }
        run(&mut back, "file.save", json!({}));
        let text = match file {
            "out.ufo" => std::fs::read_to_string(path.join("lib.plist")).unwrap_or_default(),
            _ => std::fs::read_to_string(&path).unwrap(),
        };
        assert!(!text.contains("unicodeVariationSequences"), "{file}: {text}");
    }
}

/// A value of another form stays in the file as it is, until the font lists a sequence of its own.
#[test]
fn a_ufo_value_that_is_no_list_is_kept_until_a_sequence_is_added() {
    let dir = temp("malformed");
    let path = dir.join("in.ufo");
    let mut s = Session::with_document();
    run(&mut s, "file.saveAs", json!({"path": path}));
    let lib = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>public.unicodeVariationSequences</key><dict><key>0041</key><string>a</string></dict></dict></plist>\n";
    std::fs::write(path.join("lib.plist"), lib).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": path}));
    let copy = dir.join("copy.ufo");
    run(&mut s, "file.saveAs", json!({"path": copy}));
    assert!(std::fs::read_to_string(copy.join("lib.plist")).unwrap().contains("<key>0041</key>"));
    run(&mut s, "font.variationSequences.add", json!({"base": "0061", "selector": "FE01", "glyph": "a"}));
    run(&mut s, "file.save", json!({}));
    let mut back = Session::new();
    run(&mut back, "file.open", json!({"path": copy}));
    let listed = run(&mut back, "font.variationSequences.list", json!({}));
    assert_eq!(listed["sequences"], json!([{"base": "0061", "selector": "FE01", "glyph": "a", "fromName": false}]));
    let _ = std::fs::remove_dir_all(&dir);
}
