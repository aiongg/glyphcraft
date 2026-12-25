//! Behaviour of four Font Info fixes (`font.info.cleanNames`, `font.info.sortZones`,
//! `font.instance.cleanUp`, `font.instance.syncStyleLinking`), the filter folder commands of the
//! font view, `layer.display` and `hint.tt.removeStemDefinition`: the result, one undo step,
//! refused calls that change nothing.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::plist::{Array, Number, Value as Plist};
use glyphcraft_engine::model::{Axis, Component, Font, Glyph, Instance, Layer, Path, Shape, StemDef};
use glyphcraft_engine::settings::Reserved;
use glyphcraft_hinting::{Direction, NodeRef, StemRef, TtInstruction, TtKind, TtPoint, set_tt_instructions, tt_instructions};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Runs a command that changes the font: one `edit.undo` gives back the very font it started from
/// and `edit.redo` the result. Returns the result.
fn undoable(s: &mut Session, id: &str, p: Value) -> Value {
    let before = s.doc().unwrap().font.clone();
    let out = run(s, id, p);
    let after = s.doc().unwrap().font.clone();
    assert!(!Arc::ptr_eq(&after, &before), "{id} changed nothing");
    run(s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id}: one undo does not restore the font");
    run(s, "edit.redo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &after), "{id}: redo does not restore the result");
    out
}

/// A command that must fail and leave the font the same object; returns the message.
fn refused(s: &mut Session, id: &str, p: Value) -> String {
    let before = s.doc().unwrap().font.clone();
    let e = s.execute(id, &p).expect_err(id).to_string();
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id} {p}: a refused command changed the font");
    e
}

fn int(n: i64) -> Plist {
    Plist::Number(Number::int(n))
}

fn ints(v: &[i64]) -> Plist {
    Plist::Array(Array { items: v.iter().map(|n| int(*n)).collect(), ..Default::default() })
}

fn instance(name: &str) -> Instance {
    Instance { name: name.into(), ..Instance::default() }
}

fn filters(s: &Session) -> Value {
    s.settings().reserved(Reserved::Filters).unwrap().unwrap()
}

// ── Font Info fixes ─────────────────────────────────────────────────────────────────────────────

#[test]
fn clean_names_is_one_undo_step_and_a_dry_run_changes_nothing() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.family_name = " Spaced  Out ".into();
        let info = Arc::make_mut(&mut font.info);
        info.properties.set("designers", "Jane\nDoe", true);
        Ok(())
    })
    .unwrap();
    let before = s.doc().unwrap().font.clone();
    let dry = run(&mut s, "font.info.cleanNames", json!({"dryRun": true}));
    assert_eq!(dry["dryRun"], json!(true));
    assert!(!dry["changed"].as_array().unwrap().is_empty());
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "a dry run leaves the very font");

    let r = undoable(&mut s, "font.info.cleanNames", json!({}));
    assert_eq!(r["changed"], dry["changed"], "the dry run lists the edits the fix makes");
    assert_eq!(s.font().unwrap().family_name, "Spaced Out");
    assert_eq!(s.font().unwrap().info.properties.value("designers"), Some("Jane Doe"), "a line break becomes a space");

    // keepLineBreaks keeps the break.
    s.edit("setup", |font| {
        Arc::make_mut(&mut font.info).properties.set("designers", "Jane\nDoe ", true);
        Ok(())
    })
    .unwrap();
    run(&mut s, "font.info.cleanNames", json!({"keepLineBreaks": true}));
    assert_eq!(s.font().unwrap().info.properties.value("designers"), Some("Jane\nDoe"));

    // A clean font gives an empty result (the kept line break is clean under keepLineBreaks).
    assert!(run(&mut s, "font.info.cleanNames", json!({"keepLineBreaks": true}))["changed"].as_array().unwrap().is_empty());
}

#[test]
fn clean_names_keeps_an_empty_family_name_and_refuses_bad_parameters() {
    // The model refuses a family name of white space only, but allows an empty one; instance
    // names may be blank.
    let mut s = Session::with_document();
    s.edit("blank", |font| {
        font.family_name = String::new();
        font.instances = Arc::new(vec![instance("   ")]);
        Ok(())
    })
    .unwrap();
    run(&mut s, "font.info.cleanNames", json!({}));
    assert_eq!(s.font().unwrap().family_name, "", "an empty family name stays empty");
    assert_eq!(s.font().unwrap().instances[0].name, "   ", "an instance name that would be left empty keeps its old value");
    refused(&mut s, "font.info.cleanNames", json!({"keepLineBreaks": "yes"}));
    refused(&mut s, "font.info.cleanNames", json!({"dryRun": 3}));
}

#[test]
fn sort_zones_orders_every_list_in_one_step_and_leaves_odd_lists_alone() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let m = &mut Arc::make_mut(&mut font.masters)[0];
        m.params.set("postscriptBlueValues", ints(&[-15, 0, 715, 700]));
        m.params.set("postscriptOtherBlues", ints(&[-190, -210]));
        m.params.set("postscriptFamilyBlues", ints(&[0, -15, 700, 715]));
        let odd = Plist::Array(Array { items: vec![int(9), Plist::String("x".into()), int(1)], ..Default::default() });
        m.params.set("postscriptFamilyOtherBlues", odd);
        Ok(())
    })
    .unwrap();
    let r = undoable(&mut s, "font.info.sortZones", json!({}));
    assert_eq!(r["changed"].as_array().unwrap().len(), 3, "{r}");
    let p = &s.font().unwrap().masters[0].params;
    assert_eq!(p.get("postscriptBlueValues"), Some(&ints(&[-15, 0, 700, 715])));
    assert_eq!(p.get("postscriptOtherBlues"), Some(&ints(&[-210, -190])));
    assert_eq!(p.get("postscriptFamilyBlues"), Some(&ints(&[-15, 0, 700, 715])));
    assert_eq!(
        p.get("postscriptFamilyOtherBlues").map(|v| v.as_array().map(|a| a.items.len())),
        Some(Some(3)),
        "a list with a value that is not a number is left alone"
    );
    assert!(run(&mut s, "font.info.sortZones", json!({}))["changed"].as_array().unwrap().is_empty(), "sorted lists need nothing");
    refused(&mut s, "font.info.sortZones", json!({"dryRun": "maybe"}));
}

fn weight_font() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
        Arc::make_mut(&mut font.masters)[0].location = PerAxis::as_read(vec![400.0]);
        let list = Arc::make_mut(&mut font.instances);
        for (name, w, exports) in
            [("Bold", 700.0, true), ("Regular", 400.0, true), ("Regular", 400.0, false), ("Light", 300.0, true), ("Regular", 400.0, true)]
        {
            list.push(Instance { location: PerAxis::as_read(vec![w]), exports, ..instance(name) });
        }
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn instance_clean_up_is_one_undo_step_and_keeps_a_repeat_with_another_export_setting() {
    let mut s = weight_font();
    let r = undoable(&mut s, "font.instance.cleanUp", json!({}));
    let list: Vec<(&str, bool)> = s.font().unwrap().instances.iter().map(|i| (i.name.as_str(), i.exports)).collect();
    assert_eq!(list, [("Light", true), ("Regular", true), ("Regular", false), ("Bold", true)]);
    assert_eq!(r["changed"][0]["field"], json!("removed"));
    assert_eq!(r["changed"].as_array().unwrap().len(), 2, "one removal and the new order: {r}");
    assert!(run(&mut s, "font.instance.cleanUp", json!({}))["changed"].as_array().unwrap().is_empty());

    // The same name and place, but another family name: two fonts, both kept.
    s.edit("another font", |font| {
        let list = Arc::make_mut(&mut font.instances);
        let mut other = list[0].clone();
        other.params.set("fileName", glyphcraft_engine::model::plist::Value::String("Other-Light".into()));
        list.insert(1, other);
        Ok(())
    })
    .unwrap();
    assert!(run(&mut s, "font.instance.cleanUp", json!({}))["changed"].as_array().unwrap().is_empty());
    assert_eq!(s.font().unwrap().instances.len(), 5);

    // A dry run lists the same edits and keeps the very font.
    let mut s = weight_font();
    let before = s.doc().unwrap().font.clone();
    let dry = run(&mut s, "font.instance.cleanUp", json!({"dryRun": true}));
    assert_eq!(dry["changed"], r["changed"]);
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));
    refused(&mut s, "font.instance.cleanUp", json!({"dryRun": []}));
}

#[test]
fn sync_style_linking_is_one_undo_step_and_a_second_run_finds_nothing() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let list = Arc::make_mut(&mut font.instances);
        for name in ["Regular", "Bold", "Italic", "Semibold Italic"] {
            list.push(instance(name));
        }
        Ok(())
    })
    .unwrap();
    let before = s.doc().unwrap().font.clone();
    let dry = run(&mut s, "font.instance.syncStyleLinking", json!({"dryRun": true}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));
    let r = undoable(&mut s, "font.instance.syncStyleLinking", json!({}));
    assert_eq!(r["changed"], dry["changed"]);
    let font = s.font().unwrap();
    let got: Vec<(bool, bool, Option<&str>)> = font.instances.iter().map(|i| (i.is_bold, i.is_italic, i.link_style.as_deref())).collect();
    // "Semibold" is not in the font, so "Semibold Italic" has nothing to link to.
    assert_eq!(got, [(false, false, None), (true, false, Some("Regular")), (false, true, Some("Regular")), (false, true, None)]);
    assert!(run(&mut s, "font.instance.syncStyleLinking", json!({}))["changed"].as_array().unwrap().is_empty());
    refused(&mut s, "font.instance.syncStyleLinking", json!({"dryRun": "x"}));
}

// ── Font view filter folders ────────────────────────────────────────────────────────────────────

#[test]
fn filter_folders_nest_and_removing_one_takes_what_it_holds() {
    let mut s = Session::with_document();
    let font_before = s.doc().unwrap().font.clone();
    assert_eq!(run(&mut s, "fontView.addFilterFolder", json!({"name": "Work"}))["filter"], json!(["Work"]));
    assert_eq!(run(&mut s, "fontView.addFilterFolder", json!({"name": "Inner", "parent": "Work"}))["filter"], json!(["Work", "Inner"]));
    run(&mut s, "fontView.addListFilter", json!({"name": "Deep", "glyphs": ["A"], "folder": "Work/Inner"}));
    let names = |s: &Session| -> Vec<String> { filters(s).as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap().to_string()).collect() };
    assert!(names(&s).contains(&"Work".to_string()));

    // The same name may be used in another folder, not twice in one.
    run(&mut s, "fontView.addFilterFolder", json!({"name": "Inner"}));
    let before = filters(&s);
    for (id, p) in [
        ("fontView.addFilterFolder", json!({"name": "Work"})),
        ("fontView.addFilterFolder", json!({"name": "Inner", "parent": "Work"})),
        ("fontView.addFilterFolder", json!({"name": "   "})),
        ("fontView.addFilterFolder", json!({})),
        ("fontView.addFilterFolder", json!({"name": "X", "parent": "Nowhere"})),
        ("fontView.addFilterFolder", json!({"name": "X", "parent": "Work/Inner/Deep"})),
        ("fontView.removeFilter", json!({"filter": "Nowhere"})),
        ("fontView.removeFilter", json!({"filter": "Work/Nowhere"})),
        ("fontView.removeFilter", json!({})),
    ] {
        assert!(s.execute(id, &p).is_err(), "{id} {p} should be refused");
        assert_eq!(filters(&s), before, "{id} {p}: a refusal changed the stored filters");
    }

    // The folder's dialog shows this message as it stands.
    for (id, p) in [("fontView.addFilterFolder", json!({"name": "  "})), ("fontView.editFilter", json!({"filter": "Work", "name": ""}))] {
        let message = s.execute(id, &p).unwrap_err().to_string();
        assert!(message.ends_with("type a name for the folder"), "{id} {p}: {message}");
    }
    assert_eq!(filters(&s), before);

    let r = run(&mut s, "fontView.removeFilter", json!({"filter": "Work/Inner"}));
    assert_eq!((r["kind"].clone(), r["removed"].clone()), (json!("folder"), json!(["Work", "Inner"])));
    let work = filters(&s).as_array().unwrap().iter().find(|f| f["name"] == "Work").cloned().unwrap();
    assert!(!work.to_string().contains("Inner"), "the inner folder and its list filter are gone: {work}");
    assert!(names(&s).contains(&"Inner".to_string()), "the top-level folder of the same name stays");
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &font_before), "filters change no document");
}

// ── layer.display ───────────────────────────────────────────────────────────────────────────────

fn display_session() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut base = Glyph::new("base");
        let mut l = Layer::new("m01", 600.0);
        l.id = "m01".into();
        l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, 200.0, 100.0)));
        base.layers.push(l);
        font.glyphs.push(base);
        let mut host = Glyph::new("host");
        let mut l = Layer::new("m01", 600.0);
        l.id = "m01".into();
        l.shapes.push(Shape::Component(Component::new("base", 10.0, 0.0)));
        host.layers.push(l);
        font.glyphs.push(host);
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn layer_display_is_a_query_and_refuses_what_it_cannot_describe() {
    let mut s = display_session();
    let before = s.doc().unwrap().font.clone();
    let r = run(&mut s, "layer.display", json!({"glyph": "host"}));
    assert_eq!((r["glyph"].clone(), r["side"].clone(), r["width"].clone()), (json!("host"), json!("foreground"), json!(600.0)));
    assert_eq!(r["components"][0]["state"], json!("horizontal"), "a part alone on its layer keeps its height");
    assert_eq!(r["atLocation"], Value::Null);
    let named = run(&mut s, "layer.display", json!({"glyph": "host", "layer": "m01"}));
    assert_eq!(named["layer"], json!("m01"));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "a query changes nothing");

    for p in [
        json!({"glyph": "nowhere"}),
        json!({"glyph": "host", "layer": "m99"}),
        json!({"glyph": "host", "side": "middle"}),
        json!({"glyph": ["host", "base"]}),
        json!({"glyph": "host", "location": ["x"]}),
        json!({"glyph": "host", "location": vec![0; 65]}),
    ] {
        assert!(s.execute("layer.display", &p).is_err(), "{p} should be refused");
    }
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));
}

// ── hint.tt.removeStemDefinition ────────────────────────────────────────────────────────────────

fn stem_session(tt: &[TtInstruction]) -> (Session, String) {
    let mut s = Session::with_document();
    let out = s.execute("font.master.duplicate", &json!({"masters": ["m01"]})).unwrap();
    let second = out["masters"][0]["id"].as_str().unwrap().to_string();
    s.edit("setup", |font| {
        let def = |name: &str, horizontal: bool| StemDef { name: name.into(), horizontal, ..StemDef::default() };
        font.stems = vec![def("lc bar", true), def("lc stem", false)].into();
        for m in Arc::make_mut(&mut font.masters).iter_mut() {
            m.stem_values = glyphcraft_model::Keyed::as_read(vec![60.0, 80.0]);
        }
        let mut g = font.glyph_mut("I")?;
        let layer = g.layer_mut("m01").unwrap();
        layer.shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 200.0, 700.0)), Shape::Path(Path::rect(300.0, 0.0, 400.0, 700.0))];
        set_tt_instructions(layer, tt).unwrap();
        Ok(())
    })
    .unwrap();
    (s, second)
}

fn stem_ref(i: usize, direction: Direction) -> TtInstruction {
    let mut t = TtInstruction::new(TtKind::Stem { stem: StemRef::Index(i), triple: None }, direction, TtPoint::Node(NodeRef::new(1, 1)));
    t.origin = Some(TtPoint::Node(NodeRef::new(1, 0)));
    t
}

fn kinds(font: &Font) -> Vec<TtKind> {
    let layer = font.glyph("I").unwrap().layer("m01").unwrap().clone();
    tt_instructions(&layer).unwrap().into_iter().map(|(_, t)| t.kind).collect()
}

fn stem_names(s: &Session, master: &str) -> Vec<String> {
    glyphcraft_hinting::HintSettings::for_master(s.font().unwrap(), master).unwrap().tt_stems.iter().map(|t| t.name.clone()).collect()
}

#[test]
fn remove_stem_definition_reports_the_instructions_it_turns_to_auto_and_undoes_in_one_step() {
    let (mut s, second) = stem_session(&[stem_ref(1, Direction::Horizontal), stem_ref(0, Direction::Vertical)]);
    let r = undoable(&mut s, "hint.tt.removeStemDefinition", json!({"master": "m01", "stem": "lc stem"}));
    assert_eq!(r["instructions"], json!(1), "the instruction that names the stem is reported: {r}");
    assert_eq!(stem_names(&s, "m01"), ["lc bar"]);
    assert_eq!(stem_names(&s, &second), ["lc bar"], "the stem leaves every master");
    let k = kinds(s.font().unwrap());
    assert_eq!(k[0], TtKind::Stem { stem: StemRef::Auto, triple: None });
    assert_eq!(k[1], TtKind::Stem { stem: StemRef::Index(0), triple: None }, "the other stem keeps its place");

    // A stem no instruction names reports none; the last stem leaves an empty list.
    let r = run(&mut s, "hint.tt.removeStemDefinition", json!({"master": "m01", "stem": "lc bar"}));
    assert_eq!(r["instructions"], json!(1));
    assert!(stem_names(&s, "m01").is_empty());
}

#[test]
fn remove_stem_definition_refuses_unknown_masters_and_stems() {
    let (mut s, second) = stem_session(&[stem_ref(0, Direction::Horizontal)]);
    for p in [
        json!({"master": "nope", "stem": "lc bar"}),
        json!({"master": "m01", "stem": "nope"}),
        json!({"master": "m01"}),
        json!({"stem": "lc bar"}),
        json!({"master": second, "stem": "uc bar"}),
    ] {
        refused(&mut s, "hint.tt.removeStemDefinition", p);
    }
    assert_eq!(kinds(s.font().unwrap()), [TtKind::Stem { stem: StemRef::Index(0), triple: None }]);
}
