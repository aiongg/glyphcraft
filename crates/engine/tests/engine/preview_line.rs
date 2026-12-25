//! The previews' lines as data: `preview.line`, `preview.location` and `preview.editViewLine`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Axis, Font, Glyph, GlyphTable, Instance, Layer, Master, Path, Shape};
use serde_json::{Value, json};

/// A box `w` wide, advance `w + 100`.
fn layer(master: &str, w: f64) -> Layer {
    let mut l = Layer::new(master, w + 100.0);
    l.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, w, 700.0))];
    l
}

fn glyph(name: &str, unicode: u32, thin: f64, black: f64) -> Arc<Glyph> {
    let mut g = Glyph::new(name);
    g.unicodes = vec![unicode];
    g.layers = vec![layer("thin", thin), layer("black", black)];
    Arc::new(g)
}

/// Thin (wght 100) and Black (900); static instances Light (300), Regular (500) and Hidden (700, its eye off), and a
/// variable font setting. `a` advances 200 to 400, `b` 300 to 700; no kerning.
fn session() -> Session {
    let mut f = Font::new("Preview Line");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    f.masters = Arc::new(
        [("thin", 100.0), ("black", 900.0)]
            .iter()
            .map(|(id, w)| Master { id: (*id).into(), name: (*id).into(), location: PerAxis::as_read(vec![*w]), ..Master::default() })
            .collect(),
    );
    f.instances = Arc::new(vec![
        Instance { name: "Light".into(), location: PerAxis::as_read(vec![300.0]), ..Instance::default() },
        Instance { name: "Regular".into(), location: PerAxis::as_read(vec![500.0]), ..Instance::default() },
        Instance { name: "Hidden".into(), location: PerAxis::as_read(vec![700.0]), visible: false, ..Instance::default() },
        Instance { name: "Variable".into(), kind: Some("variable".into()), ..Instance::default() },
    ]);
    f.glyphs = GlyphTable::from_glyphs(vec![glyph("a", 0x61, 100.0, 300.0), glyph("b", 0x62, 200.0, 600.0)]);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn run_err(s: &mut Session, id: &str, p: Value) -> String {
    s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} succeeded")).to_string()
}

fn near(v: &Value, expected: f64) -> bool {
    v.as_f64().is_some_and(|v| (v - expected).abs() < 1e-6)
}

fn column<'a>(items: &'a Value, key: &str) -> Vec<&'a Value> {
    items.as_array().unwrap().iter().map(|i| &i[key]).collect()
}

#[test]
fn an_instance_target_lays_the_line_out_at_the_instance_location() {
    let mut s = session();
    let r = run(&mut s, "preview.line", json!({"target": "instance", "instance": "Regular", "glyphs": ["a", "b"]}));
    assert_eq!(r["target"], "instance");
    assert!(near(&r["location"]["wght"], 500.0), "{r}");
    let items = &r["items"];
    assert_eq!(column(items, "glyph"), [&json!("a"), &json!("b")]);
    assert_eq!(column(items, "source"), [&json!("Regular"), &json!("Regular")]);
    assert!(near(&items[0]["x"], 0.0) && near(&items[0]["advance"], 300.0), "{items}");
    assert!(near(&items[1]["x"], 300.0) && near(&items[1]["advance"], 500.0), "{items}");
    assert!(near(&r["extent"][1], 800.0), "{r}");

    let instances = r["instances"].as_array().unwrap();
    assert_eq!(instances.len(), 3, "the variable font setting is not listed: {r}");
    let chosen: Vec<&Value> = instances.iter().filter(|i| i["chosen"] == true).map(|i| &i["name"]).collect();
    assert_eq!(chosen, [&json!("Regular")]);

    // Without a target, `instance` picks the instance target; a master line stands at the master.
    let same = run(&mut s, "preview.line", json!({"instance": 1, "text": "ab"}));
    assert_eq!(same["items"], r["items"]);
    let thin = run(&mut s, "preview.line", json!({"glyphs": ["a"], "size": 100}));
    assert!(near(&thin["location"]["wght"], 100.0) && near(&thin["items"][0]["advance"], 200.0), "{thin}");
    assert_eq!(thin["items"][0]["source"], "thin");
    assert!(thin["scale"].as_f64().is_some_and(|v| v > 0.0), "{thin}");

    assert!(run_err(&mut s, "preview.line", json!({"target": "instance", "instance": "Variable", "glyphs": ["a"]})).contains("variable"));
    assert!(run_err(&mut s, "preview.line", json!({"target": "master", "location": {"wght": 300}, "glyphs": ["a"]})).contains("location"));
}

#[test]
fn all_lists_the_glyph_once_for_every_visible_instance() {
    let mut s = session();
    let r = run(&mut s, "preview.line", json!({"target": "all", "glyphs": ["a"]}));
    let items = &r["items"];
    assert_eq!(column(items, "source"), [&json!("Light"), &json!("Regular")], "Hidden's eye is off: {r}");
    assert!(near(&items[0]["x"], 0.0) && near(&items[0]["advance"], 250.0), "{items}");
    assert!(near(&items[1]["x"], 250.0) && near(&items[1]["advance"], 300.0), "{items}");
    assert!(near(&r["extent"][1], 550.0), "{r}");
    assert!(r["location"].is_null());
    assert!(r["instances"].as_array().unwrap().iter().all(|i| i["chosen"] == false));

    run(&mut s, "preview.toggleInstanceVisibility", json!({"instance": "Hidden", "on": true}));
    let r = run(&mut s, "preview.line", json!({"target": "all", "glyphs": ["a"]}));
    assert_eq!(column(&r["items"], "source"), [&json!("Light"), &json!("Regular"), &json!("Hidden")]);
}

#[test]
fn a_sweep_at_half_way_between_two_masters_is_their_midpoint() {
    let mut s = session();
    let at = |s: &mut Session, p: Value| run(s, "preview.location", p)["location"]["wght"].as_f64().unwrap();
    assert_eq!(at(&mut s, json!({"shows": "master"})), 100.0);
    assert_eq!(at(&mut s, json!({"shows": "master", "master": "black"})), 900.0);
    assert_eq!(at(&mut s, json!({"shows": "instance", "instance": "Light"})), 300.0);
    assert_eq!(at(&mut s, json!({"shows": "location", "sliders": {"wght": 650}})), 650.0);
    assert_eq!(at(&mut s, json!({"shows": "master", "sliders": {"wght": 650}})), 100.0, "the sliders are read only for a location");
    assert_eq!(at(&mut s, json!({"shows": "instance", "instance": "Light", "sweep": {"axis": "wght", "position": 0.5}})), 500.0);
    assert_eq!(at(&mut s, json!({"sweep": {"axis": "wght", "position": 0.0}})), 100.0);
    assert!(run_err(&mut s, "preview.location", json!({"sweep": {"axis": "wght", "position": 1.5}})).contains("position"));
    assert!(run_err(&mut s, "preview.location", json!({"shows": "location", "sliders": {"wdth": 100}})).contains("wdth"));
}

#[test]
fn the_edit_view_line_is_the_tab_text_with_its_direction_and_valid_features() {
    let mut s = session();
    run(&mut s, "editView.setText", json!({"tab": "t", "text": "ab"}));
    run(&mut s, "editView.setWritingDirection", json!({"tab": "t", "direction": "rtl"}));
    let r = run(&mut s, "preview.editViewLine", json!({"tab": "t", "features": ["liga", "toolongtag"], "script": "latn"}));
    assert_eq!(r["shown"], true);
    let line = &r["line"];
    assert_eq!(line["glyphs"], json!(["a", "b"]));
    assert_eq!(line["direction"], "rtl");
    assert_eq!(line["features"], json!(["liga"]));
    assert_eq!((&line["script"], &line["language"]), (&json!("latn"), &json!("dflt")));
    assert_eq!(line["master"], "thin");

    let plain = run(&mut s, "preview.editViewLine", json!({"tab": "t", "script": "latn", "localized": false}));
    assert!(plain["line"].get("script").is_none(), "{plain}");
    let empty = run(&mut s, "preview.editViewLine", json!({"tab": "none"}));
    assert_eq!((&empty["shown"], &empty["line"]["glyphs"]), (&json!(false), &json!([])));
}
