//! A tab's text clipboard, preview features and pair display: `editView.copyText`, `editView.pasteText`,
//! `editView.setFeature` and its kin, `editView.featureList`, `editView.showPairInTab`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// A new font with a ligature `f_i` (no character) and the features `liga` (f i → f_i) and `ccmp` (x → y z).
fn font() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "f_i", "unicodes": [], "width": 700}));
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub f i by f_i;"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "ccmp", "code": "sub x by y z;"}));
    s
}

fn items(s: &mut Session, tab: &str) -> Value {
    run(s, "editView.getText", json!({"tab": tab}))["items"].clone()
}

#[test]
fn copied_text_pastes_back_as_the_same_items() {
    let mut s = font();
    run(&mut s, "editView.setText", json!({"glyphs": ["A", "f_i", "V"]}));
    // Nothing selected: nothing to copy.
    assert_eq!(run(&mut s, "editView.copyText", json!({}))["text"], Value::Null);
    run(&mut s, "editView.setCursor", json!({"index": 3, "anchor": 0}));
    let copied = run(&mut s, "editView.copyText", json!({}))["text"].as_str().unwrap().to_string();
    assert!(copied.contains("/f_i"), "a glyph without a character is copied as /name: {copied}");

    run(&mut s, "editView.pasteText", json!({"tab": "b", "text": copied}));
    assert_eq!(items(&mut s, "b"), json!(["A", "f_i", "V"]));
    // A Windows line break is one line break.
    run(&mut s, "editView.pasteText", json!({"tab": "c", "text": "A\r\nV"}));
    assert_eq!(items(&mut s, "c"), json!(["A", {"lineBreak": true}, "V"]));

    // Copied glyphs and oversized text are refused, and the text stays.
    let before = items(&mut s, "c");
    assert!(s.execute("editView.pasteText", &json!({"tab": "c", "text": "{\"format\": \"glyphs\", \"glyphs\": []}"})).is_err());
    assert!(s.execute("editView.pasteText", &json!({"tab": "c", "text": "a".repeat((1 << 20) + 1)})).is_err());
    assert_eq!(items(&mut s, "c"), before);
}

#[test]
fn a_feature_turned_on_shapes_the_tab_and_shows_in_the_feature_list() {
    let mut s = font();
    run(&mut s, "font.features.compile", json!({}));
    run(&mut s, "editView.setText", json!({"chars": "fixa"}));
    let r = run(&mut s, "editView.setFeature", json!({"tag": "liga"}));
    assert_eq!(r["features"]["active"], json!(["liga"]));

    let list = run(&mut s, "editView.featureList", json!({}));
    assert_eq!(list["compiled"], true);
    let features = list["features"].as_array().unwrap();
    let liga = features.iter().find(|f| f["tag"] == "liga").unwrap();
    assert_eq!((liga["table"].clone(), liga["active"].clone()), (json!("GSUB"), json!(true)));
    assert_eq!(features.iter().find(|f| f["tag"] == "ccmp").unwrap()["active"], false);

    // editView.layout and editView.getText {shaped} shape the tab with its own features.
    let l = run(&mut s, "editView.layout", json!({}));
    assert_eq!(l["items"][0]["glyph"], "f_i");
    assert_eq!(l["features"], json!(["liga"]));
    let t = run(&mut s, "editView.getText", json!({"layout": true, "shaped": true}));
    assert_eq!(t["layout"]["placed"][0]["glyph"], "f_i");

    // Toggling again turns it off; `replace` leaves one feature; clearing turns all off.
    assert_eq!(run(&mut s, "editView.setFeature", json!({"tag": "liga"}))["features"]["active"], json!([]));
    run(&mut s, "editView.setFeature", json!({"tag": "liga", "mode": "add"}));
    assert_eq!(run(&mut s, "editView.setFeature", json!({"tag": "ccmp", "mode": "replace"}))["features"]["active"], json!(["ccmp"]));
    let r = run(&mut s, "editView.setTabLocalizedForms", json!({"script": "latn", "language": "TRK"}));
    assert_eq!((r["features"]["localized"].clone(), r["features"]["language"].clone()), (json!(true), json!("TRK")));
    let r = run(&mut s, "editView.clearTabFeatures", json!({}));
    assert_eq!((r["features"]["active"].clone(), r["features"]["localized"].clone()), (json!([]), json!(false)));

    // A tag that is not one to four printable characters is refused.
    for bad in ["", "toolong", "a\u{7f}"] {
        assert!(s.execute("editView.setFeature", &json!({"tag": bad})).is_err(), "{bad:?}");
    }
    assert!(s.execute("editView.setFeature", &json!({"tag": "liga", "mode": "flip"})).is_err());
}

#[test]
fn show_pair_replaces_the_pair_at_the_current_glyph() {
    let mut s = font();
    run(&mut s, "editView.setText", json!({"chars": "nAVn"}));
    // The current glyph is V (after the cursor), so A V gives way to T o.
    run(&mut s, "editView.setCursor", json!({"index": 2}));
    let t = run(&mut s, "editView.showPairInTab", json!({"left": "T", "right": "o"}));
    assert_eq!(t["items"], json!(["n", "T", "o", "n"]));
    assert_eq!((t["cursor"].clone(), t["current"].clone()), (json!(2), json!("o")));
    // An empty tab gets the pair alone; a direction also becomes the tab's.
    let t = run(&mut s, "editView.showPairInTab", json!({"tab": "new", "left": "A", "right": "V", "direction": "rtl"}));
    assert_eq!((t["items"].clone(), t["cursor"].clone(), t["direction"].clone()), (json!(["A", "V"]), json!(1), json!("rtl")));
    assert!(s.execute("editView.showPairInTab", &json!({"left": "@nogroup", "right": "o"})).is_err());
    assert!(s.execute("editView.showPairInTab", &json!({"left": "nope", "right": "o"})).is_err());
}
