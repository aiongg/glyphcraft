//! Space Center headless: every token of the text syntax, the layout answer, and matrix entry.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

/// n, o, e, a, H drawn as rectangles and encoded; a.sc; o in the left group `round`, e in the right group `round`.
fn session() -> Session {
    let mut s = Session::with_document();
    for (name, code, x, width) in
        [("n", "006E", 50, 400), ("o", "006F", 40, 420), ("e", "0065", 45, 410), ("a", "0061", 60, 380), ("H", "0048", 80, 500)]
    {
        s.execute("path.addRectangle", &json!({"glyph": name, "x": x, "y": 0, "width": width, "height": 500})).unwrap();
        s.execute("glyph.setUnicodes", &json!({"glyphs": [name], "unicodes": [code]})).unwrap();
    }
    s.execute("glyph.newGlyph", &json!({"name": "a.sc"})).unwrap();
    s.execute("path.addRectangle", &json!({"glyph": "a.sc", "x": 30, "y": 0, "width": 300, "height": 400})).unwrap();
    s.edit("setup", |font| {
        font.glyph_mut("o")?.kern_groups.left = Some("round".into());
        font.glyph_mut("e")?.kern_groups.right = Some("round".into());
        Ok(())
    })
    .unwrap();
    s
}

fn layout(s: &mut Session, p: Value) -> Value {
    s.query("spaceCenter.layout", &p).unwrap()
}

fn names(r: &Value) -> Vec<&str> {
    r["glyphs"].as_array().unwrap().iter().map(|g| g["glyph"].as_str().unwrap()).collect()
}

#[test]
fn each_token_of_the_input_syntax() {
    let mut s = session();
    let r = layout(&mut s, json!({"text": "n/a.sc /!\\no/H"}));
    assert_eq!(names(&r), ["n", "a.sc", "o", "H"]);
    assert_eq!(r["lines"], json!(2));

    let r = layout(&mut s, json!({"text": "/?/!", "current": "H", "selection": ["n", "o"]}));
    assert_eq!(names(&r), ["H", "n", "o"]);

    let mut group: Vec<String> = names(&layout(&mut s, json!({"text": "/:round"}))).into_iter().map(String::from).collect();
    group.sort();
    assert_eq!(group, ["e", "o"]);

    let r = layout(&mut s, json!({"text": "n\ne"}));
    assert_eq!((names(&r), r["lines"].clone()), (vec!["n", "e"], json!(2)));
}

#[test]
fn unknown_names_and_layers_are_reported() {
    let mut s = session();
    let r = layout(&mut s, json!({"text": "/:nothing/n@Nowhere"}));
    assert_eq!(r["problems"].as_array().unwrap().len(), 2, "{r}");
    assert!(r["problems"][0].as_str().unwrap().contains("nothing"));
    assert_eq!(names(&r), ["n"], "an unknown layer still shows the glyph from the master");
    assert!(s.query("spaceCenter.layout", &json!({"text": "n", "master": "nope"})).is_err());
    assert!(s.query("spaceCenter.layout", &json!({"text": "n", "current": "nope"})).is_err());
    assert!(s.query("spaceCenter.layout", &json!({"text": "n", "direction": "up"})).is_err());
}

#[test]
fn layout_answers_advances_sidebearings_and_suffix() {
    let mut s = session();
    let r = layout(&mut s, json!({"text": "na", "suffix": "sc", "before": "H"}));
    assert_eq!(r["count"], json!(2));
    assert_eq!(r["replaced"], json!(1), "a is shown as a.sc");
    assert_eq!(names(&r), ["n", "a.sc"]);
    // `n` keeps the 600-unit advance the new font gives it; its rectangle spans 50 to 450.
    let n = &r["glyphs"][0];
    assert_eq!((n["left"].as_f64(), n["right"].as_f64()), (Some(50.0), Some(150.0)));
    assert_eq!(n["advance"].as_f64(), Some(600.0));
}

#[test]
fn matrix_entry_sets_the_right_value_and_refusals_change_nothing() {
    let mut s = session();
    let left = |s: &mut Session, g: &str| layout(s, json!({"text": format!("/{g}")}))["glyphs"][0]["left"].as_f64().unwrap();
    let e = left(&mut s, "e");
    let r = s.execute("spaceCenter.setValue", &json!({"glyph": "n", "row": "left", "text": "=e+10"})).unwrap();
    assert_eq!(r["value"].as_f64(), Some(e + 10.0));
    assert_eq!(left(&mut s, "n"), e + 10.0);

    s.execute("spaceCenter.setValue", &json!({"glyph": "o", "row": "width", "text": "612.5"})).unwrap();
    let r = layout(&mut s, json!({"text": "o"}));
    assert_eq!(r["glyphs"][0]["advance"].as_f64(), Some(613.0), "halves round up");

    let before = left(&mut s, "n");
    for bad in [
        json!({"glyph": "n", "row": "left", "text": "=zzz"}),
        json!({"glyph": "n", "row": "left", "text": "x"}),
        json!({"glyph": "n", "row": "up", "text": "1"}),
        json!({"glyph": "nope", "row": "left", "text": "1"}),
        json!({"glyph": "n", "row": "width", "text": "99999999"}),
    ] {
        assert!(s.execute("spaceCenter.setValue", &bad).is_err(), "{bad}");
    }
    assert_eq!(left(&mut s, "n"), before);
}

#[test]
fn waterfall_gives_a_row_for_each_size_and_one_line() {
    let mut s = session();
    let r = layout(&mut s, json!({"text": "no\nn", "lineMode": "waterfall", "size": 30}));
    assert_eq!((r["lineMode"].clone(), r["lines"].clone(), r["count"].clone()), (json!("waterfall"), json!(1), json!(3)));
    let rows = r["rows"].as_array().unwrap();
    let sizes: Vec<f64> = rows.iter().map(|row| row["size"].as_f64().unwrap()).collect();
    assert_eq!(sizes, [9.0, 10.0, 12.0, 14.0, 18.0, 24.0, 30.0]);
    assert!(rows.iter().all(|row| row["columns"] == json!([0, 3]) && row["line"] == 0));
    // The row's length at its size: the line's length in font units scaled by size over the em.
    let (units, points) = (rows[6]["length"].as_f64().unwrap(), rows[6]["points"].as_f64().unwrap());
    assert!((points - units * 30.0 / 1000.0).abs() < 1e-9, "{units} {points}");

    // Single is one line too, at one size; multi keeps its own line breaks.
    let r = layout(&mut s, json!({"text": "no\nn", "lineMode": "single"}));
    assert_eq!((r["lines"].clone(), r["rows"].as_array().unwrap().len(), r["size"].clone()), (json!(1), 1, json!(72.0)));
    assert_eq!(layout(&mut s, json!({"text": "no\nn"}))["rows"].as_array().unwrap().len(), 2);
    for bad in [json!({"lineMode": "grid"}), json!({"size": 3}), json!({"size": 1001}), json!({"width": 0})] {
        let mut p = json!({"text": "n"});
        p.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        assert!(s.query("spaceCenter.layout", &p).is_err(), "{p}");
    }
}

#[test]
fn multi_line_text_wraps_at_the_width_after_a_space() {
    let mut s = session();
    let unwrapped = layout(&mut s, json!({"text": "no no"}));
    assert_eq!(unwrapped["lines"], json!(1));
    let advance = |i: usize| unwrapped["glyphs"][i]["advance"].as_f64().unwrap();
    // Wide enough for "no", not for the second "no": the line breaks after the space between them.
    let width = advance(0) + advance(1) + 1.0;
    let r = layout(&mut s, json!({"text": "no no", "width": width}));
    assert_eq!(r["lines"], json!(2));
    let rows = r["rows"].as_array().unwrap();
    assert_eq!((rows[0]["columns"].clone(), rows[1]["columns"].clone()), (json!([0, 3]), json!([3, 5])));
    let lines: Vec<_> = r["glyphs"].as_array().unwrap().iter().map(|g| g["line"].clone()).collect();
    assert_eq!(lines, [0, 0, 0, 1, 1].map(|l| json!(l)));
}

#[test]
fn right_to_left_rows_are_cut_from_the_reading_start() {
    let mut s = session();
    let unwrapped = layout(&mut s, json!({"text": "no no", "direction": "rtl"}));
    let advance = |i: usize| unwrapped["glyphs"][i]["advance"].as_f64().unwrap();
    let width = advance(0) + advance(1) + 1.0;
    let r = layout(&mut s, json!({"text": "no no", "direction": "rtl", "width": width}));
    let rows = r["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{r}");
    assert_eq!((rows[0]["columns"].clone(), rows[1]["columns"].clone()), (json!([0, 3]), json!([3, 5])), "the first row holds the first word read");
    assert_eq!(rows[0]["length"].as_f64().unwrap(), advance(0) + advance(1) + advance(2), "the space hangs at the row's end");
    let lines: Vec<_> = r["glyphs"].as_array().unwrap().iter().map(|g| g["line"].clone()).collect();
    assert_eq!(lines, [0, 0, 0, 1, 1].map(|l| json!(l)));
}

#[test]
fn rows_break_after_the_space_glyph_and_not_after_a_no_break_space() {
    let mut s = session();
    s.execute("glyph.newGlyph", &json!({"name": "nbspace"})).unwrap();
    s.execute("glyph.setUnicodes", &json!({"glyphs": ["nbspace"], "unicodes": ["00A0"]})).unwrap();
    let text = "n no\u{a0}no";
    let unwrapped = layout(&mut s, json!({"text": text}));
    assert_eq!(names(&unwrapped), ["n", "space", "n", "o", "nbspace", "n", "o"]);
    let advance = |i: usize| unwrapped["glyphs"][i]["advance"].as_f64().unwrap();
    // Room for everything up to the no-break space: the row ends after the space instead.
    let width = (0..5).map(advance).sum::<f64>() + 1.0;
    let r = layout(&mut s, json!({"text": text, "width": width}));
    assert_eq!(r["rows"][0]["columns"], json!([0, 2]), "{r}");
}

#[test]
fn overlays_are_listed_for_each_glyph_that_has_the_layer() {
    let mut s = session();
    s.edit("alt layer", |font| {
        let mut glyph = font.glyph_mut("n")?;
        let mut alt = glyph.layers[0].clone();
        alt.id = "n-alt".into();
        alt.info.name = Some("Alt".into());
        glyph.layers.push(alt);
        Ok(())
    })
    .unwrap();
    let r = layout(&mut s, json!({"text": "no", "overlays": ["Alt", "Alt", " Nowhere "]}));
    assert_eq!(r["overlays"], json!(["Alt", "Nowhere"]));
    assert_eq!(r["glyphs"][0]["overlays"], json!([{"name": "Alt", "layer": "n-alt"}]));
    assert_eq!(r["glyphs"][1]["overlays"], json!([]), "o has no such layer");
    assert!(layout(&mut s, json!({"text": "no"}))["glyphs"][0].get("overlays").is_none());
    let nine: Vec<String> = (0..9).map(|i| format!("L{i}")).collect();
    assert!(s.query("spaceCenter.layout", &json!({"text": "n", "overlays": nine})).is_err());
}

#[test]
fn tracking_line_spacing_and_the_beam_reach_the_layout() {
    let mut s = session();
    let plain = layout(&mut s, json!({"text": "nnoe"}));
    let tracked = layout(&mut s, json!({"text": "nnoe", "tracking": 20}));
    let length = |r: &Value| r["rows"][0]["length"].as_f64().unwrap();
    assert!((length(&tracked) - length(&plain) - 60.0).abs() < 1e-9, "20 units between each of four glyphs: 20 × 3");
    let x = |r: &Value, i: usize| r["glyphs"][i]["x"].as_f64().unwrap();
    assert_eq!(x(&plain, 0), 0.0);
    assert!((x(&tracked, 2) - x(&plain, 2) - 40.0).abs() < 1e-9, "the third glyph moves by two trackings");
    assert_eq!(tracked["tracking"], json!(20.0));

    let spaced = layout(&mut s, json!({"text": "n\nn", "lineSpace": 2}));
    let single = layout(&mut s, json!({"text": "n\nn"}));
    let height = |r: &Value| r["lineHeight"].as_f64().unwrap();
    assert!((height(&spaced) - 2.0 * height(&single)).abs() < 1e-6);

    let beam = layout(&mut s, json!({"text": "n", "beam": 250}));
    assert_eq!(beam["beam"], json!(250.0));
    assert_eq!(beam["glyphs"][0]["beam"][0], json!(50.0), "n's rectangle starts 50 units in");
    let high = layout(&mut s, json!({"text": "n", "beam": 900}));
    assert!(high["glyphs"][0]["beam"].is_null(), "the beam above the outline meets nothing");
    assert!(plain["glyphs"][0].get("beam").is_none(), "no beam asked, none measured");

    for bad in [json!({"text": "n", "tracking": 2000}), json!({"text": "n", "lineSpace": 0.1}), json!({"text": "n", "beam": "middle"})] {
        assert!(s.query("spaceCenter.layout", &bad).is_err(), "{bad}");
    }
}

fn interpret(s: &mut Session, gesture: Value) -> Value {
    s.query("spaceCenter.interpret", &json!({"glyph": "n", "gesture": gesture})).unwrap()
}

#[test]
fn arrow_keys_and_drags_turn_into_spacing_commands() {
    let mut s = session();
    let run = |r: &Value| (r["run"]["command"].as_str().unwrap_or_default().to_string(), r["run"]["params"]["amount"].as_f64());
    let key = |key: &str, mods: Value| json!({"kind": "key", "key": key, "mods": mods});
    assert_eq!(run(&interpret(&mut s, key("right", json!({})))), ("spacing.increaseRightSidebearing".into(), Some(1.0)));
    assert_eq!(run(&interpret(&mut s, key("left", json!({"shift": true})))), ("spacing.increaseRightSidebearing".into(), Some(-10.0)));
    assert_eq!(run(&interpret(&mut s, key("right", json!({"shift": true, "cmd": true})))).1, Some(100.0));
    assert_eq!(run(&interpret(&mut s, key("right", json!({"alt": true})))), ("spacing.increaseLeftSidebearing".into(), Some(-1.0)));
    assert_eq!(run(&interpret(&mut s, key("left", json!({"ctrl": true, "cmd": true})))), ("spacing.shiftOutlineRight".into(), Some(-1.0)));
    for (k, mods) in [("up", json!({})), ("right", json!({"cmd": true})), ("right", json!({"ctrl": true}))] {
        let r = interpret(&mut s, key(k, mods));
        assert!(r["run"].is_null() && r["commands"].as_array().unwrap().is_empty(), "{k}");
    }

    let drag = |grip: &str, dx: f64, alt: bool| json!({"kind": "drag", "grip": grip, "dx": dx, "mods": {"alt": alt}});
    assert!(interpret(&mut s, drag("body", 0.3, false))["run"].is_null(), "under half a unit runs nothing");
    let left = interpret(&mut s, drag("left", -12.4, false));
    assert_eq!(run(&left), ("spacing.increaseLeftSidebearing".into(), Some(12.0)), "a left margin dragged left grows");
    assert_eq!(left["label"], "Increase Left Sidebearing");

    s.execute("font.master.duplicate", &json!({"masters": ["m01"]})).unwrap();
    let every = interpret(&mut s, drag("body", 5.0, true));
    assert_eq!(every["run"]["command"], "command.batch", "Alt edits every master layer in one undo step");
    let steps = every["run"]["params"]["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 2);
    assert_ne!(steps[0]["params"]["layer"], steps[1]["params"]["layer"], "one step per master layer");
    assert_eq!(steps[0]["command"], "spacing.shiftOutlineRight");
    let one = interpret(&mut s, drag("right", 5.0, false));
    assert_eq!(one["commands"].as_array().unwrap().len(), 1, "without Alt only the master's layer");

    assert!(s.query("spaceCenter.interpret", &json!({"glyph": "n", "gesture": {"kind": "drag", "grip": "top", "dx": 1}})).is_err());
    assert!(s.query("spaceCenter.interpret", &json!({"glyph": "n", "gesture": {"kind": "drag", "grip": "body", "dx": 1e300}})).is_err());
    assert!(s.query("spaceCenter.interpret", &json!({"glyph": "nothing", "gesture": {"kind": "key", "key": "left"}})).is_err());
}

#[test]
fn the_hit_test_finds_the_glyph_and_its_grip() {
    let mut s = session();
    let shown = layout(&mut s, json!({"text": "no", "size": 100}));
    let scale = 100.0 / 1000.0;
    let advance = shown["glyphs"][0]["advance"].as_f64().unwrap();
    let hit = |s: &mut Session, x: f64, y: f64| s.query("spaceCenter.hit", &json!({"text": "no", "size": 100, "x": x, "y": y})).unwrap();

    let right = hit(&mut s, advance * scale - 2.0, 5.0);
    assert_eq!((right["glyph"].as_str(), right["grip"].as_str(), right["column"].as_u64()), (Some("n"), Some("right"), Some(0)));
    let body = hit(&mut s, advance * scale / 2.0, 5.0);
    assert_eq!(body["grip"], "body");
    assert!((body["at"].as_f64().unwrap() - advance / 2.0).abs() < 1e-6);
    let left = hit(&mut s, 1.0, 5.0);
    assert_eq!(left["grip"], "left");
    let second = hit(&mut s, advance * scale + 20.0, 5.0);
    assert_eq!((second["glyph"].as_str(), second["column"].as_u64()), (Some("o"), Some(1)));
    assert!(hit(&mut s, 5.0, -1.0)["glyph"].is_null(), "above the rows");
    assert!(hit(&mut s, 5_000.0, 5.0)["glyph"].is_null(), "beyond the line");
}

#[test]
fn the_hit_test_finds_the_glyphs_of_a_wrapped_row() {
    let mut s = session();
    let plain = layout(&mut s, json!({"text": "no no"}));
    let advance = |i: usize| plain["glyphs"][i]["advance"].as_f64().unwrap();
    for direction in ["ltr", "rtl"] {
        let mut ask = json!({"text": "no no", "size": 100, "width": advance(0) + advance(1) + 1.0, "direction": direction});
        let shown = layout(&mut s, ask.clone());
        assert_eq!(shown["rows"].as_array().unwrap().len(), 2, "{shown}");
        // The second row's visual left end is x 0: its first glyph left to right, its last right to left.
        let leftmost = if direction == "ltr" { 3 } else { 4 };
        assert_eq!(shown["glyphs"][leftmost]["x"].as_f64(), Some(0.0), "{direction}: {shown}");
        let row = shown["lineHeight"].as_f64().unwrap() * 100.0 / 1000.0;
        for (key, value) in [("x", advance(leftmost) * 0.05), ("y", row * 1.5)] {
            ask[key] = json!(value);
        }
        let hit = s.query("spaceCenter.hit", &ask).unwrap();
        assert_eq!((hit["column"].as_u64(), hit["row"].as_u64()), (Some(leftmost as u64), Some(1)), "{direction}: {hit}");
    }
}
