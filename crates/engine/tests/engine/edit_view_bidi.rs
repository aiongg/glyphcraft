//! Lines of both writing directions in a text tab (`editView.setWritingDirection` with `bidi`): the order of the runs,
//! the cursor, selection boxes, clicks, arrow keys, kerning keys, the Info box's kerning and the shaping of each run.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// a b ␣ alef bet gimel ␣ 1 2, which a left-to-right line shows as a b ␣ 1 2 ␣ gimel bet alef.
const MIXED: &str = "ab \u{5d0}\u{5d1}\u{5d2} 12";

/// A new font (a-z at 600, space at 250) with Hebrew and Arabic letters and digits, each of its own width.
fn font() -> Session {
    let mut s = Session::with_document();
    for (name, unicode, width) in [
        ("alef", "05D0", 500),
        ("bet", "05D1", 450),
        ("gimel", "05D2", 400),
        ("one", "0031", 550),
        ("two", "0032", 540),
        ("alefar", "0627", 310),
        ("behar", "0628", 700),
    ] {
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": [unicode], "width": width}));
    }
    run(&mut s, "glyph.newGlyph", json!({"name": "alef_bet", "unicodes": [], "width": 800}));
    s
}

/// [`font`] with a tab holding `text`, lines of both directions on.
fn mixed(text: &str, direction: &str) -> Session {
    let mut s = font();
    run(&mut s, "editView.setText", json!({"chars": text}));
    run(&mut s, "editView.setWritingDirection", json!({"direction": direction, "bidi": true}));
    s
}

fn xs(layout: &Value) -> Vec<f64> {
    layout["items"].as_array().unwrap().iter().map(|i| i["x"].as_f64().unwrap()).collect()
}

/// The x of the text cursor before item `index`.
fn caret(s: &mut Session, index: usize) -> f64 {
    run(s, "editView.setCursor", json!({"index": index}));
    run(s, "editView.layout", json!({}))["caret"][0][0].as_f64().unwrap()
}

fn spans(boxes: &Value) -> Vec<(f64, f64)> {
    boxes.as_array().unwrap().iter().map(|b| (b[0].as_f64().unwrap(), b[2].as_f64().unwrap())).collect()
}

#[test]
fn the_option_belongs_to_the_tab_and_is_off_until_it_is_turned_on() {
    let mut s = font();
    let t = run(&mut s, "editView.setText", json!({"chars": MIXED}));
    assert_eq!(t["bidi"], false);
    let plain = run(&mut s, "editView.layout", json!({}));
    assert_eq!((&plain["bidi"], &plain["levels"]), (&json!(false), &Value::Null));
    assert!(xs(&plain).windows(2).all(|p| p[0] < p[1]), "every item follows the tab's direction");

    // The direction stays when only `bidi` is given, and `bidi` when only the direction is.
    let t = run(&mut s, "editView.setWritingDirection", json!({"bidi": true}));
    assert_eq!((&t["direction"], &t["bidi"]), (&json!("ltr"), &json!(true)));
    let l = run(&mut s, "editView.layout", json!({}));
    assert_eq!(l["levels"], json!([0, 0, 0, 1, 1, 1, 1, 2, 2]));
    assert_eq!(xs(&l), [0.0, 600.0, 1200.0, 3640.0, 3190.0, 2790.0, 2540.0, 1450.0, 2000.0]);
    let read = |s: &mut Session, p: Value| run(s, "editView.getText", p)["layout"]["levels"].clone();
    assert_eq!(read(&mut s, json!({"layout": true})), l["levels"], "getText follows the tab");
    assert_eq!(read(&mut s, json!({"layout": true, "bidi": false})), Value::Null, "unless the call says otherwise");
    let t = run(&mut s, "editView.setWritingDirection", json!({"direction": "rtl"}));
    assert_eq!((&t["direction"], &t["bidi"]), (&json!("rtl"), &json!(true)));

    // Another tab keeps its own; a refused call changes nothing.
    assert_eq!(run(&mut s, "editView.setText", json!({"tab": "2", "chars": "a"}))["bidi"], false);
    for p in [json!({}), json!({"direction": "ltr", "bidi": "yes"}), json!({"direction": "up", "bidi": false})] {
        assert!(s.execute("editView.setWritingDirection", &p).is_err(), "{p}");
    }
    let t = run(&mut s, "editView.getText", json!({}));
    assert_eq!((&t["direction"], &t["bidi"]), (&json!("rtl"), &json!(true)));

    // Top-to-bottom text ignores it.
    run(&mut s, "editView.setWritingDirection", json!({"direction": "ttb"}));
    let on = run(&mut s, "editView.layout", json!({}));
    assert_eq!(on["levels"], Value::Null);
    run(&mut s, "editView.setWritingDirection", json!({"bidi": false}));
    assert_eq!(run(&mut s, "editView.layout", json!({}))["items"], on["items"]);
}

#[test]
fn twenty_mixed_strings_stand_as_text_preview_sets_them() {
    let words = ["ab", "\u{5d0}\u{5d1}", "12", "cd", "\u{628}\u{627}", "x", "\u{5d0}\u{5d1}\u{5d2}", "21", "\u{627}2", "a1"];
    let mut s = font();
    let mut reordered = 0;
    for direction in ["ltr", "rtl"] {
        run(&mut s, "editView.setWritingDirection", json!({"direction": direction, "bidi": true}));
        for k in 0..20usize {
            let text = (0..2 + k % 4).map(|j| words[(k * 7 + j * 3 + k / 3) % words.len()]).collect::<Vec<_>>().join(" ");
            run(&mut s, "editView.setText", json!({"chars": text}));
            let edit = run(&mut s, "editView.layout", json!({}));
            let preview = run(&mut s, "textPreview.layout", json!({"text": text, "direction": direction, "lineLength": 100_000}));
            let lines = preview["lines"].as_array().unwrap();
            assert_eq!(lines.len(), 1, "{text:?}");
            let glyphs = lines[0]["glyphs"].as_array().unwrap();
            assert!(!glyphs.is_empty(), "{text:?}");
            let items = xs(&edit);
            for g in glyphs {
                let (i, x) = (g["item"].as_u64().unwrap() as usize, g["x"].as_f64().unwrap());
                assert!((items[i] - x).abs() < 1e-6, "{text:?} {direction}: item {i} at {} and {x}", items[i]);
            }
            reordered += usize::from(!edit["levels"].is_null());
        }
    }
    assert!(reordered > 20, "most strings hold both directions: {reordered}");
}

#[test]
fn the_cursor_stands_on_the_leading_edge_and_a_click_there_brings_it_back() {
    let mut s = mixed(MIXED, "ltr");
    // Before alef, bet and gimel the cursor stands on their right edge; the end of the text is the line's far end.
    let carets: Vec<f64> = (0..=9).map(|i| caret(&mut s, i)).collect();
    assert_eq!(carets, [0.0, 600.0, 1200.0, 4140.0, 3640.0, 3190.0, 2790.0, 1450.0, 2000.0, 4140.0]);
    for direction in ["ltr", "rtl"] {
        run(&mut s, "editView.setWritingDirection", json!({"direction": direction}));
        for i in 0..=9 {
            let x = caret(&mut s, i);
            let back = run(&mut s, "editView.hit", json!({"x": x, "y": 0}))["index"].as_u64().unwrap() as usize;
            assert_eq!(caret(&mut s, back), x, "{direction}: place {i} came back as {back}");
        }
    }
    run(&mut s, "editView.setWritingDirection", json!({"direction": "ltr"}));
    // The left half of bet is its end side; `side` stays the visual half.
    assert_eq!(run(&mut s, "editView.hit", json!({"x": 3200, "y": 100})), json!({"index": 5, "item": 4, "side": "left"}));
    assert_eq!(run(&mut s, "editView.hit", json!({"x": 3600, "y": 100})), json!({"index": 4, "item": 4, "side": "right"}));

    // A drag from the space to bet's left half selects the space, alef and bet, which stand in two places.
    let r = run(
        &mut s,
        "editView.pointer",
        json!({"events": [{"kind": "down", "x": 1210, "y": 100}, {"kind": "drag", "x": 3200, "y": 100}, {"kind": "up", "x": 3200, "y": 100}]}),
    );
    assert_eq!(r["selection"], json!([2, 5]));
    let l = run(&mut s, "editView.layout", json!({}));
    assert_eq!(spans(&l["selection"]), [(1200.0, 1450.0), (3640.0, 4140.0), (3190.0, 3640.0)]);

    // The arrows go through the text in its own order: Right is forward in the Hebrew run too.
    run(&mut s, "editView.setCursor", json!({"index": 3}));
    for cursor in 4..=7 {
        assert_eq!(run(&mut s, "editView.key", json!({"key": "Right"}))["cursor"], cursor);
    }
    assert_eq!(run(&mut s, "editView.key", json!({"key": "Left"}))["cursor"], 6);
}

#[test]
fn kerning_keys_take_the_pair_and_the_direction_of_the_run() {
    let mut s = mixed(MIXED, "ltr");
    // Bet is current. On its left stands gimel, the glyph after it: Ctrl+Alt+Shift+Right decreases that pair.
    run(&mut s, "editView.setCursor", json!({"index": 4}));
    let r = run(&mut s, "editView.key", json!({"key": "Right", "mods": ["ctrl", "alt", "shift"]}));
    let p = &r["command"]["params"];
    assert_eq!((&p["left"], &p["right"], &p["direction"]), (&json!("bet"), &json!("gimel"), &json!("rtl")), "{r}");
    let l = run(&mut s, "editView.layout", json!({}));
    assert_eq!((l["items"][5]["x"].as_f64(), l["items"][4]["x"].as_f64()), (Some(2790.0), Some(3180.0)));
    assert_eq!(l["kerned"].as_array().unwrap().len(), 1, "{}", l["kerned"]);
    assert_eq!((spans(&json!([l["kerned"][0]["box"]])), &l["kerned"][0]["negative"]), (vec![(3180.0, 3190.0)], &json!(true)));

    // The Info box reads the same pair, on the edge it stands at.
    let c = s.query("editView.kerningContext", &json!({"textMode": true})).unwrap();
    assert_eq!((&c["glyph"], &c["direction"], &c["precedingGroupCommand"]), (&json!("bet"), &json!("rtl"), &json!("kerning.setLeftGroup")));
    assert_eq!((&c["edges"][0]["neighbour"], c["edges"][0]["pair"]["value"].as_f64()), (&json!("gimel"), Some(-10.0)));
    assert_eq!((&c["edges"][1]["neighbour"], &c["preceding"]["left"]), (&json!("alef"), &json!("alef")));

    // Alef begins the Hebrew run: nothing stands on its right, and the space before it in the text is no pair.
    run(&mut s, "editView.setCursor", json!({"index": 3}));
    let c = s.query("editView.kerningContext", &json!({"textMode": true})).unwrap();
    assert_eq!((&c["edges"][0]["neighbour"], &c["edges"][1]["neighbour"]), (&json!("bet"), &Value::Null));
    assert_eq!((&c["edges"][1]["pair"], &c["preceding"]), (&Value::Null, &Value::Null));
    let revision = s.doc().unwrap().revision;
    // Increase Kerning on Right Side by 10.
    let key = if cfg!(target_os = "macos") { "Right" } else { "End" };
    let refused = s.execute("editView.key", &json!({"key": key, "mods": ["cmd", "alt", "shift"]}));
    assert!(refused.is_err_and(|e| e.to_string().contains("a glyph on each side of the pair")));
    assert_eq!(s.doc().unwrap().revision, revision);
    // The digit 1 follows the first space on the line and the second one in the text.
    run(&mut s, "editView.setCursor", json!({"index": 7}));
    let c = s.query("editView.kerningContext", &json!({})).unwrap();
    assert_eq!((&c["direction"], &c["edges"][0]["neighbour"], &c["edges"][0]["pair"]), (&json!("ltr"), &json!("space"), &Value::Null));

    // In a right-to-left tab the Latin run keeps its own sides: a stands left of b.
    run(&mut s, "editView.setWritingDirection", json!({"direction": "rtl"}));
    run(&mut s, "editView.setCursor", json!({"index": 1}));
    let r = run(&mut s, "editView.key", json!({"key": "Right", "mods": ["ctrl", "alt", "shift"]}));
    let p = &r["command"]["params"];
    assert_eq!((&p["left"], &p["right"], &p["direction"]), (&json!("a"), &json!("b"), &json!("ltr")), "{r}");
}

#[test]
fn a_ligature_forms_in_a_right_to_left_run_inside_a_left_to_right_line() {
    let mut s = font();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub alef bet by alef_bet;"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "ss01", "code": "sub gimel by bet gimel;"}));
    run(&mut s, "editView.setText", json!({"chars": "a \u{5d0}\u{5d1}\u{5d2} b"}));
    run(&mut s, "editView.setWritingDirection", json!({"bidi": true}));
    run(&mut s, "editView.setFeature", json!({"tag": "liga", "mode": "add"}));
    // a ␣ gimel alef_bet ␣ b.
    let l = run(&mut s, "editView.layout", json!({}));
    assert_eq!(l["shapingError"], Value::Null);
    let items = &l["items"];
    assert_eq!((&items[2]["glyph"], items[2]["advance"].as_f64(), items[2]["x"].as_f64()), (&json!("alef_bet"), Some(800.0), Some(1250.0)));
    assert_eq!((&items[3]["glyph"], items[3]["advance"].as_f64()), (&Value::Null, Some(0.0)));
    assert_eq!((items[4]["x"].as_f64(), items[6]["x"].as_f64()), (Some(850.0), Some(2300.0)));

    // A glyph that becomes several sets them from the right, as the run reads.
    run(&mut s, "editView.setFeature", json!({"tag": "ss01", "mode": "add"}));
    let l = run(&mut s, "editView.layout", json!({}));
    let gimel = &l["items"][4];
    assert_eq!((&gimel["glyph"], gimel["x"].as_f64(), gimel["advance"].as_f64()), (&json!("bet"), Some(1250.0), Some(850.0)));
    assert_eq!((&gimel["extra"][0]["glyph"], gimel["extra"][0]["x"].as_f64()), (&json!("gimel"), Some(850.0)));
}

#[test]
fn a_viewer_outside_the_window_draws_the_mixed_line_the_tab_shows() {
    let mut s = mixed(MIXED, "ltr");
    let line = run(&mut s, "preview.editViewLine", json!({}))["line"].clone();
    assert_eq!(line["bidi"], true);
    let drawn = run(&mut s, "preview.line", json!({"glyphs": line["glyphs"], "direction": line["direction"], "bidi": line["bidi"]}));
    assert_eq!(xs(&drawn), xs(&run(&mut s, "editView.layout", json!({}))));
    run(&mut s, "editView.setWritingDirection", json!({"bidi": false}));
    assert!(run(&mut s, "preview.editViewLine", json!({}))["line"].get("bidi").is_none());
}
