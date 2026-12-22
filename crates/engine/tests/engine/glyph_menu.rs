//! `fontView.glyphMenu`: Font View's glyph menu as a query.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Font, Glyph, GlyphTable, MAX_GLYPH_TAGS};
use serde_json::{Value, json};

/// `Aa` (exported) and `Bb` (not exported); the font uses `tags` tags, `t0000` upwards. A glyph
/// holds at most `MAX_GLYPH_TAGS`, so `Aa` takes the first ones and the rest go to extra glyphs.
fn session(tags: usize) -> Session {
    let mut f = Font::new("Menu");
    let names: Vec<String> = (0..tags).map(|i| format!("t{i:04}")).collect();
    let mut chunks = names.chunks(MAX_GLYPH_TAGS);
    let mut a = Glyph::new("Aa");
    a.info.tags = chunks.next().unwrap_or_default().to_vec();
    let mut b = Glyph::new("Bb");
    b.export = false;
    let mut glyphs = vec![Arc::new(a), Arc::new(b)];
    for (i, chunk) in chunks.enumerate() {
        let mut g = Glyph::new(format!("tagged{i}"));
        g.info.tags = chunk.to_vec();
        glyphs.push(Arc::new(g));
    }
    f.glyphs = GlyphTable::from_glyphs(glyphs);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn menu(s: &mut Session, glyphs: &[&str]) -> Value {
    s.query("fontView.glyphMenu", &json!({"glyphs": glyphs})).unwrap()
}

#[test]
fn two_glyphs_one_exported_make_exports_some_and_choosing_turns_it_on() {
    let mut s = session(0);
    let out = menu(&mut s, &["Aa", "Bb"]);
    assert_eq!(out["exports"]["state"], "some");
    assert_eq!(out["exports"]["params"], json!({"glyphs": ["Aa", "Bb"], "export": true}));
    let out = menu(&mut s, &["Aa"]);
    assert_eq!(out["exports"]["state"], "all");
    assert_eq!(out["exports"]["params"]["export"], false);
    assert_eq!(menu(&mut s, &["Bb"])["exports"]["state"], "none");
}

#[test]
fn the_shared_colour_is_checked_and_a_differing_one_is_mixed() {
    let mut s = session(0);
    s.execute("glyph.setColorLabel", &json!({"glyphs": ["Aa", "Bb"], "color": "blue"})).unwrap();
    let out = menu(&mut s, &["Aa", "Bb"]);
    let checked: Vec<_> = out["colors"]["swatches"].as_array().unwrap().iter().filter(|c| c["checked"] == true).map(|c| c["name"].clone()).collect();
    assert_eq!(checked, [json!("blue")]);
    assert_eq!(out["colors"]["mixed"], false);
    assert_eq!(out["colors"]["swatches"].as_array().unwrap().len(), 12);
    s.execute("glyph.setColorLabel", &json!({"glyphs": ["Bb"], "color": null})).unwrap();
    let out = menu(&mut s, &["Aa", "Bb"]);
    assert_eq!(out["colors"]["mixed"], true);
    assert!(out["colors"]["swatches"].as_array().unwrap().iter().all(|c| c["checked"] == false));
    assert_eq!(out["colors"]["swatches"][3]["params"], json!({"glyphs": ["Aa", "Bb"], "color": 3}));
    assert_eq!(out["layerColors"]["swatches"][0]["command"], "glyph.setLayerColorLabel");
}

#[test]
fn tags_are_listed_up_to_512_and_a_larger_font_adds_more_tags() {
    let mut s = session(300);
    let out = menu(&mut s, &["Aa", "Bb"]);
    assert_eq!(out["tags"]["items"].as_array().unwrap().len(), 300);
    assert_eq!(out["tags"]["more"], false);
    assert_eq!(out["tags"]["items"][0]["state"], "some");
    assert_eq!(menu(&mut s, &["Aa"])["tags"]["items"][0]["state"], "all");

    let mut s = session(600);
    let out = menu(&mut s, &["Aa"]);
    assert_eq!(out["tags"]["items"].as_array().unwrap().len(), 512);
    assert_eq!(out["tags"]["more"], true);
}

#[test]
fn a_menu_for_many_glyphs_lists_fewer_tags_and_says_so() {
    let mut s = session(300);
    let names: Vec<String> = (0..4_096).map(|i| format!("many{i}")).collect();
    let mut font = s.font().unwrap().clone();
    font.glyphs = GlyphTable::from_glyphs(font.glyphs.iter().cloned().chain(names.iter().map(|n| Arc::new(Glyph::new(n.as_str())))).collect());
    s.add_document(font, None).unwrap();

    let out = s.query("fontView.glyphMenu", &json!({"glyphs": names})).unwrap();
    let items = out["tags"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 256);
    assert_eq!(out["tags"]["more"], true);
    assert_eq!(items[255]["params"]["glyphs"].as_array().unwrap().len(), 4_096);
    // Half as many glyphs leave room for every tag.
    let out = s.query("fontView.glyphMenu", &json!({"glyphs": &names[..2_048]})).unwrap();
    assert_eq!(out["tags"]["items"].as_array().unwrap().len(), 300);
    assert_eq!(out["tags"]["more"], false);
}

#[test]
fn status_items_appear_only_when_the_font_defines_statuses() {
    let mut s = session(0);
    assert!(menu(&mut s, &["Aa"]).get("status").is_none());
    s.execute(
        "font.setStatusDefinitions",
        &json!({"statuses": [{"code": 1, "name": "Draft", "color": [1, 0, 0, 1], "isDefault": true}, {"code": 2, "name": "Done", "color": [0, 1, 0, 1]}]}),
    )
    .unwrap();
    s.execute("glyph.setStatus", &json!({"glyphs": ["Bb"], "status": 2})).unwrap();
    let out = menu(&mut s, &["Aa", "Bb"]);
    let states: Vec<_> = out["status"]["items"].as_array().unwrap().iter().map(|i| i["state"].clone()).collect();
    assert_eq!(states, [json!("some"), json!("some")]);
    let out = menu(&mut s, &["Bb"]);
    assert_eq!(out["status"]["items"][1]["state"], "all");
    assert_eq!(out["status"]["items"][1]["color"], json!([0, 255, 0, 255]));
    assert_eq!(out["status"]["none"]["params"]["status"], Value::Null);
}

#[test]
fn copy_formats_and_hinting_items_run_commands_on_the_glyphs() {
    let mut s = session(0);
    let out = menu(&mut s, &["Aa", "Bb"]);
    let formats: Vec<_> = out["copyNames"].as_array().unwrap().iter().map(|c| c["format"].as_str().unwrap().to_string()).collect();
    assert_eq!(formats, ["spaceSeparated", "onePerLine", "commaSeparated", "slashed", "pythonList", "unicodes"]);
    let hints: Vec<_> = out["hinting"].as_array().unwrap().iter().map(|h| h["command"].as_str().unwrap().to_string()).collect();
    assert_eq!(hints, ["hint.tt.autohintGlyph", "hint.tt.removeHints", "hint.ps.autohintGlyph", "hint.ps.clearGlyphHints"]);
    assert!(out["hinting"][0]["params"].get("layer").is_some());
    assert!(out["hinting"][3]["params"].get("layer").is_none());
    assert_eq!(out["hinting"][0]["enabled"], true);
}

#[test]
fn bad_parameters_are_refused() {
    let mut s = session(0);
    assert!(s.query("fontView.glyphMenu", &json!({"glyphs": []})).is_err());
    assert!(s.query("fontView.glyphMenu", &json!({"glyphs": ["Nope"]})).is_err());
    assert!(s.query("fontView.glyphMenu", &json!({"glyphs": ["Aa"], "master": "nope"})).is_err());
}
