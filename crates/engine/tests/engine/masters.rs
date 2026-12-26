//! Master commands: list, get (several masters at once), set, add, duplicate, remove, reorder and
//! the master icon, on a two-master font built in code with a brace layer and kerning.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::cmd::masters::MASTER_ICONS;
use glyphcraft_engine::{EngineError, Session};
use glyphcraft_interp::sources::is_inactive;
use glyphcraft_interp::{Designspace, GlyphSources};
use glyphcraft_model::fc_keys::LINKED_SOURCE;
use glyphcraft_model::plist::{Array, Dict, Str, Value as Plist};
use glyphcraft_model::{AlignmentZone, Axis, AxisRule, Component, Font, Instance, Layer, Master, MetricValue, Param, PerAxis, Shape, fc_keys};
use glyphcraft_testkit::temp_dir;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Runs a command that must be refused, with a message holding `needle`, and leave the font as it
/// was: the very same pointer.
fn refused(s: &mut Session, id: &str, p: Value, needle: &str) {
    let before = Arc::clone(&s.doc().unwrap().font);
    match s.execute(id, &p) {
        Err(EngineError::BadParams { message, .. }) => assert!(message.contains(needle), "{id} {p}: {message}"),
        other => panic!("{id} {p}: expected a refusal naming `{needle}`, got {other:?}"),
    }
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().font), "{id} {p}: a refused command changed the font");
}

fn font(s: &Session) -> &Font {
    s.font().unwrap()
}

fn master_ids(s: &Session) -> Vec<String> {
    font(s).masters.iter().map(|m| m.id.clone()).collect()
}

/// Regular (`m01`, wght 400) and Bold (`m02`, wght 700). Every glyph has a layer for both;
/// `a` also has a brace layer tied to Bold at wght 550. Kerning: T–o −40 in Regular, −60 in Bold.
/// Regular's `Get Hints From Master` parameter names Bold.
fn two_masters() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() });
        let masters = Arc::make_mut(&mut font.masters);
        let regular = masters.get_mut(0).unwrap();
        regular.location = PerAxis::as_read(vec![400.0]);
        regular.params.0.push(Param::new("Get Hints From Master", Plist::String(Str::new("Bold"))));
        let mut bold = Master { id: "m02".into(), name: "Bold".into(), location: PerAxis::as_read(vec![700.0]), ..Default::default() };
        bold.metric_values = regular.metric_values.clone();
        if let Some(v) = bold.metric_values.values_mut().next() {
            *v = MetricValue { pos: 820.0, over: 16.0 };
        }
        masters.push(bold);
        for i in 0..font.glyphs.len() {
            let mut g = font.glyphs.get_mut_at(i).unwrap();
            let width = g.layers[0].width + 40.0;
            g.layers.push(Layer::new("m02", width));
            if g.name == "a" {
                let mut brace = Layer::new("m02", width);
                brace.id = "brace-a".into();
                brace.info.name = Some("{550}".into());
                brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(550.0)]);
                g.layers.push(brace);
            }
        }
        let k = Arc::make_mut(&mut font.kerning);
        k.ltr.set("m01", "T", "o", -40.0);
        k.ltr.set("m02", "T", "o", -60.0);
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn a_new_font_has_one_master_called_regular() {
    let mut s = Session::with_document();
    let r = run(&mut s, "font.master.list", json!({}));
    let masters = r["masters"].as_array().unwrap();
    assert_eq!(masters.len(), 1);
    assert_eq!(masters[0]["name"], "Regular");
}

#[test]
fn list_and_get_report_each_master_and_null_where_several_differ() {
    let mut s = two_masters();
    let r = run(&mut s, "font.master.list", json!({}));
    let none = json!({"color": null, "colorDark": null, "background": null, "backgroundDark": null, "stroke": null, "strokeDark": null});
    assert_eq!(r["masters"][1], json!({"index": 1, "id": "m02", "name": "Bold", "icon": null, "axes": {"wght": 700.0}, "colors": none}));

    let bold = run(&mut s, "font.master.get", json!({"master": "Bold"}));
    assert_eq!(bold["id"], "m02");
    assert_eq!(bold["metrics"]["ascender"], json!({"position": 820.0, "zone": 16.0}));

    let both = run(&mut s, "font.master.get", json!({"masters": ["m01", "m02"]}));
    assert_eq!(both["ids"], json!(["m01", "m02"]));
    assert_eq!(both["name"], Value::Null, "the names differ");
    assert_eq!(both["axes"]["wght"], Value::Null, "the coordinates differ");
    assert_eq!(both["metrics"]["ascender"]["position"], Value::Null, "the ascenders differ");
    assert_eq!(both["metrics"]["ascender"]["zone"], json!(16.0), "the zones agree");
    assert_eq!(both["metrics"]["x-height"], json!({"position": 500.0, "zone": 16.0}));
}

#[test]
fn set_writes_every_named_master_in_one_undo_step() {
    let mut s = two_masters();
    run(&mut s, "font.master.set", json!({"masters": ["Regular", "Bold"], "metrics": {"x-height": {"position": 520}}, "axes": {"wght": 450}}));
    for m in font(&s).masters.iter() {
        assert_eq!(font(&s).metric_pos(m, "x-height", 0.0), 520.0, "{}", m.name);
        assert_eq!(*m.location.in_order(&font(&s).axes), [450.0], "{}", m.name);
    }
    run(&mut s, "edit.undo", json!({}));
    let f = font(&s);
    assert_eq!(f.masters.iter().map(|m| m.location.in_order(&f.axes)[0]).collect::<Vec<_>>(), vec![400.0, 700.0], "one undo restores both masters");

    run(&mut s, "font.master.set", json!({"masters": ["m02"], "name": "Black"}));
    assert_eq!(font(&s).masters[1].name, "Black");
    refused(&mut s, "font.master.set", json!({"masters": ["m02"], "name": "  "}), "empty");
    refused(&mut s, "font.master.set", json!({"masters": ["m02"], "metrics": {"overshoot": {"position": 1}}}), "no metric `overshoot`");
    refused(&mut s, "font.master.set", json!({"masters": ["m02"], "axes": {"wdth": 100}}), "no axis `wdth`");
    refused(&mut s, "font.master.set", json!({"masters": ["m02"], "numbers": {"stroke": 10}}), "no number `stroke`");
    refused(&mut s, "font.master.set", json!({"masters": ["m02"]}), "at least one");
}

/// `font.master.set` takes the metric and stem values `font.master.setMetric` and `setStem` take, and no others.
#[test]
fn set_refuses_values_a_metric_or_stem_cannot_have() {
    let mut s = two_masters();
    run(&mut s, "font.metrics.add", json!({"category": "italic angle"}));
    run(&mut s, "font.stems.add", json!({"name": "bar", "orientation": "horizontal"}));
    let mut bad = |values: Value, needle: &str| {
        let mut p = json!({"masters": ["m02"]});
        p.as_object_mut().unwrap().extend(values.as_object().unwrap().clone());
        refused(&mut s, "font.master.set", p, needle);
    };
    bad(json!({"metrics": {"baseline": {"position": 50}}}), "always at 0");
    bad(json!({"metrics": {"italic angle": {"position": 90}}}), "-89 to 89");
    bad(json!({"metrics": {"italic angle": {"zone": 10}}}), "no zone");
    bad(json!({"stems": {"bar": -5}}), "0 to 16384");
    // What font.master.get gives can be written back.
    let got = run(&mut s, "font.master.get", json!({"master": "m02"}));
    run(&mut s, "font.master.set", json!({"masters": ["m02"], "metrics": got["metrics"], "stems": got["stems"]}));
}

#[test]
fn add_appends_an_empty_master_with_a_layer_in_every_glyph() {
    let mut s = two_masters();
    let r = run(&mut s, "font.master.add", json!({}));
    let id = r["master"]["id"].as_str().unwrap().to_string();
    assert_eq!(r["master"]["index"], 2);
    let f = font(&s);
    let m = &f.masters[2];
    assert_eq!(m.name, "Regular");
    assert_eq!(*m.location.in_order(&f.axes), [400.0], "the first master's coordinates");
    assert_eq!(f.metric(m, "ascender"), Some(MetricValue { pos: 800.0, over: 16.0 }));
    assert_eq!(f.metric(m, "descender"), Some(MetricValue { pos: -200.0, over: -16.0 }));
    for g in f.glyphs.iter() {
        let layer = g.layers.iter().find(|l| l.id == id).unwrap_or_else(|| panic!("{} has no layer for the new master", g.name));
        assert!(layer.shapes.is_empty() && layer.anchors.is_empty());
    }

    run(&mut s, "font.master.add", json!({"name": "Thin", "axes": {"wght": 100}}));
    assert_eq!(*font(&s).masters[3].location.in_order(&font(&s).axes), [100.0]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font(&s).masters.len(), 3);
}

#[test]
fn duplicate_copies_layers_alternate_layers_and_kerning_right_after_the_original() {
    let mut s = two_masters();
    s.edit("an alternate layer", |font| {
        let mut bracket = Layer::new("m02", 640.0);
        bracket.id = "bracket-a".into();
        bracket.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(600.0), max: None }]);
        font.glyph_mut("a")?.layers.push(bracket);
        Ok(())
    })
    .unwrap();
    run(&mut s, "font.master.set", json!({"masters": ["m01"], "icon": "Light"}));
    let r = run(&mut s, "font.master.duplicate", json!({"masters": ["m01", "Bold"]}));
    let made = r["masters"].as_array().unwrap();
    let regular_copy = made[0]["id"].as_str().unwrap().to_string();
    let bold_copy = made[1]["id"].as_str().unwrap().to_string();
    assert_eq!(master_ids(&s), vec!["m01".to_string(), regular_copy.clone(), "m02".into(), bold_copy.clone()]);
    assert_eq!(made[0]["index"], 1);
    assert_eq!(made[1]["index"], 3);

    let f = font(&s);
    assert_eq!(f.masters[3].name, "Bold", "a copy keeps the name");
    assert_eq!(f.masters[1].icon.as_deref(), Some("Light"));
    let a = f.glyph("a").unwrap();
    let copy_layer = a.layers.iter().find(|l| l.id == bold_copy).unwrap();
    assert_eq!(copy_layer.width, a.layers.iter().find(|l| l.id == "m02").unwrap().width);
    let brackets: Vec<&Layer> = a.layers.iter().filter(|l| !l.info.attrs.axis_rules.is_empty()).collect();
    assert_eq!(brackets.len(), 2, "the alternate layer is copied");
    assert!(brackets.iter().any(|l| l.master == bold_copy && l.id != "bracket-a"), "the copy is tied to the new master with an id of its own");
    assert_eq!(places(&s, "a"), [("m02".to_string(), 550.0, true)], "the copy of the brace layer would be where the brace layer is");
    assert_eq!(f.kerning.ltr.get(&bold_copy, "T", "o"), Some(-60.0));
    assert_eq!(f.kerning.ltr.get(&regular_copy, "T", "o"), Some(-40.0));

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(master_ids(&s), vec!["m01".to_string(), "m02".into()], "one undo step");
}

/// The intermediate layers of a glyph: their master, their weight and whether they take part in interpolation.
fn places(s: &Session, glyph: &str) -> Vec<(String, f64, bool)> {
    let layers = &font(s).glyph(glyph).unwrap().layers;
    let weight = |l: &Layer| l.info.attrs.coordinates.values().flatten().next().copied();
    layers.iter().filter_map(|l| Some((l.master.clone(), weight(l)?, !is_inactive(l)))).collect()
}

/// [`two_masters`] with a brace layer of its own in `a`, at `brace` under a Bold at `bold`.
fn others(bold: f64, brace: f64) -> Font {
    let mut s = two_masters();
    s.edit("other places", |font| {
        Arc::make_mut(&mut font.masters)[1].location = PerAxis::as_read(vec![bold]);
        let mut a = font.glyph_mut("a")?;
        let layer = a.layers.iter_mut().find(|l| l.id == "brace-a").unwrap();
        layer.id = "brace-b".into();
        layer.info.attrs.coordinates = PerAxis::as_read(vec![Some(brace)]);
        Ok(())
    })
    .unwrap();
    font(&s).clone()
}

/// [`two_masters`] with the brace layer of `a` under Regular.
fn under_regular() -> Font {
    let mut font = others(700.0, 550.0);
    font.glyph_mut("a").unwrap().layers.iter_mut().find(|l| l.id == "brace-b").unwrap().master = "m01".into();
    font
}

/// A session with `font` as it was opened.
fn opened(font: Font) -> Session {
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

/// `s` as it was saved, and then Bold copied to where the brace layer of `a` is, and that layer drawn wider.
fn a_master_added_since(s: &mut Session) {
    *s = opened(font(s).clone());
    run(s, "font.master.duplicate", json!({"masters": ["m02"], "axes": {"wght": 550}}));
    s.edit("draw", |font| {
        font.glyph_mut("a")?.layers.iter_mut().find(|l| l.id == "brace-a").unwrap().width = 999.0;
        Ok(())
    })
    .unwrap();
}

/// Copies the glyph `a` of the second document, which has a brace layer under Regular, over the one of the first.
fn use_the_other_font(s: &mut Session, command: &str, from: &str, to: &str) -> String {
    s.add_document(under_regular(), None).unwrap();
    run(s, "document.activate", json!({"index": 0}));
    let row = json!({from: {"document": 1, "master": "m01"}, to: {"document": 0, "master": "m01"}, "row": {"category": "glyph", "key": "a"}});
    let r = run(s, command, row.clone());
    says(&r, "`a` stand where another source of the glyph does: they are left out of interpolation");
    assert_eq!((&r["changed"], &run(s, command, row)["changed"]), (&json!(true), &json!(false)), "the second copy has nothing to change");
    "a".into()
}

/// `s` saved in a file and opened from it, and the file changed by another program since.
fn another_program_changes(s: &mut Session, name: &str, change: impl FnOnce(&mut Session)) {
    let path = temp_dir(name).join("Shared.glyphcraft");
    run(s, "file.saveAs", json!({"path": path}));
    *s = Session::new();
    run(s, "file.open", json!({"path": path}));
    let mut other = Session::new();
    run(&mut other, "file.open", json!({"path": path}));
    change(&mut other);
    run(&mut other, "file.save", json!({}));
}

/// A second intermediate layer of `a` under Bold, at 500.
fn a_layer_at_500(s: &mut Session, id: &str) {
    s.edit("layer", |font| {
        let mut a = font.glyph_mut("a")?;
        let mut layer = a.layers.iter().find(|l| l.id == "brace-a").unwrap().clone();
        layer.id = id.into();
        layer.info.name = Some("{500}".into());
        layer.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
        a.layers.push(layer);
        Ok(())
    })
    .unwrap();
}

fn says(reply: &Value, text: &str) {
    assert!(reply["warnings"].to_string().contains(text), "no word of `{text}`: {reply}");
}

/// The glyph `a` of `from`, copied.
fn copied(from: Font) -> Value {
    let mut s = Session::new();
    s.add_document(from, None).unwrap();
    run(&mut s, "edit.copy", json!({"glyphs": ["a"]}))["json"].clone()
}

/// Every way to copy a master, or the layers of masters, to paste, to take back and to merge leaves each glyph with one
/// source at a place, and the reply names the glyphs with a layer that gave way. An intermediate layer goes with the copy
/// where it has a place of its own there. The glyph has one at 550 under Bold, which is at 700.
#[test]
fn no_copy_of_a_master_puts_two_sources_of_a_glyph_at_one_place() {
    type Way = fn(&mut Session) -> String;
    let set = |own: &[(&str, f64, bool)]| own.iter().map(|(m, v, on)| (m.to_string(), *v, *on)).collect::<Vec<_>>();
    type Case = (&'static str, Way, Vec<(String, f64, bool)>);
    let ways: [Case; 16] = [
        (
            "a copy that is moved afterwards",
            |s| {
                let r = run(s, "font.master.duplicate", json!({"masters": ["m02"]}));
                says(&r, "`a` stay with master `Bold` alone");
                run(s, "font.master.setAxisLocation", json!({"masters": [{"id": r["masters"][0]["id"]}], "location": {"wght": 800}}));
                "a".into()
            },
            set(&[("m02", 550.0, true)]),
        ),
        (
            "a copy at a place",
            |s| {
                says(&run(s, "font.master.duplicate", json!({"masters": ["m02"], "axes": {"wght": 800}})), "`a` stay with master `Bold` alone");
                "a".into()
            },
            set(&[("m02", 550.0, true)]),
        ),
        (
            "a copy at the place of the intermediate layer",
            |s| {
                let r = run(s, "font.master.duplicate", json!({"masters": ["m02"], "axes": {"wght": 550}}));
                assert!(r["warnings"][0].as_str().unwrap().contains("`a`"), "{r}");
                "a".into()
            },
            set(&[("m02", 550.0, false)]),
        ),
        (
            "a variation on the axis of the intermediate layer",
            |s| {
                run(s, "font.addVariation", json!({"axis": "wght", "location": 800, "from": "m02"}));
                "a".into()
            },
            set(&[("m02", 550.0, true)]),
        ),
        (
            "a variation on another axis",
            |s| {
                run(s, "font.addVariation", json!({"axis": {"tag": "wdth", "name": "Width"}, "location": 75, "start": 100, "from": "m02"}));
                "a".into()
            },
            set(&[("m02", 550.0, true), ("m03", 550.0, true)]),
        ),
        (
            "a master of another font",
            |s| {
                s.add_document(others(550.0, 480.0), None).unwrap();
                run(s, "document.activate", json!({"index": 0}));
                let r = run(s, "font.master.addFromOtherFont", json!({"sources": [{"font": 1, "master": "Bold"}]}));
                assert!(r["warnings"].to_string().contains("intermediate layers of `a`"), "{r}");
                "a".into()
            },
            set(&[("m02", 550.0, false)]),
        ),
        (
            "a glyph of a font with other places",
            |s| {
                let r = run(s, "edit.paste", json!({"json": copied(others(900.0, 700.0))}));
                let glyph = r["glyphs"][0].as_str().unwrap().to_string();
                says(&r, &format!("`{glyph}` stand where another source of the glyph does: they are backup layers now"));
                glyph
            },
            Vec::new(),
        ),
        (
            "a glyph pasted over one with an intermediate layer there",
            |s| {
                says(&run(s, "edit.pasteSpecial", json!({"json": copied(others(700.0, 550.0)), "mode": "sameName"})), "`a` stand where");
                let a = font(s).glyph("a").unwrap();
                assert!(["brace-a", "brace-b"].iter().all(|id| a.layers.iter().any(|l| l.id == *id)), "no drawing is lost");
                "a".into()
            },
            set(&[("m02", 550.0, true)]),
        ),
        (
            "a glyph copied from the right font",
            |s| use_the_other_font(s, "compareFonts.useRight", "right", "left"),
            set(&[("m02", 550.0, true), ("m01", 550.0, false)]),
        ),
        (
            "a glyph copied from the left font",
            |s| use_the_other_font(s, "compareFonts.useLeft", "left", "right"),
            set(&[("m02", 550.0, true), ("m01", 550.0, false)]),
        ),
        (
            "a glyph taken back from the saved document",
            |s| {
                a_master_added_since(s);
                says(&run(s, "document.takeFrom", json!({"glyphs": ["a"]})), "`a` stand where");
                "a".into()
            },
            set(&[("m02", 550.0, false)]),
        ),
        (
            "a glyph reverted",
            |s| {
                a_master_added_since(s);
                says(&run(s, "file.revertGlyph", json!({"glyphs": ["a"]})), "`a` stand where");
                "a".into()
            },
            set(&[("m02", 550.0, false)]),
        ),
        (
            "a layer reverted",
            |s| {
                a_master_added_since(s);
                says(&run(s, "file.revertGlyph", json!({"glyphs": ["a"], "layers": ["brace-a"]})), "`a` stand where");
                "a".into()
            },
            set(&[("m02", 550.0, false)]),
        ),
        (
            "the layers of a glyph merged from a file with other places",
            |s| {
                let path = temp_dir("merged-places").join("Other.glyphcraft");
                run(&mut opened(others(900.0, 700.0)), "file.saveAs", json!({"path": path}));
                let found = run(s, "document.compareWithFile", json!({"path": path}));
                let id = found["changes"].as_array().unwrap().iter().find(|c| c["field"] == "otherLayers").unwrap()["id"].clone();
                says(&run(s, "document.mergeFromFile", json!({"path": path, "take": [id]})), "`a` stand where");
                "a".into()
            },
            set(&[("m02", 700.0, false)]),
        ),
        (
            "a layer another program drew where one was drawn here",
            |s| {
                another_program_changes(s, "external-layer", |other| a_layer_at_500(other, "theirs"));
                a_layer_at_500(s, "ours");
                says(&run(s, "file.reviewExternalChanges", json!({"accept": "all"})), "`a` stand where");
                let a = font(s).glyph("a").unwrap();
                assert!(["ours", "theirs"].iter().all(|id| a.layers.iter().any(|l| l.id == *id)), "no drawing is lost");
                "a".into()
            },
            set(&[("m02", 550.0, true), ("m02", 500.0, true), ("m02", 500.0, false)]),
        ),
        (
            "a master another program added where a layer was drawn here",
            |s| {
                another_program_changes(s, "external-master", |other| {
                    run(other, "font.master.add", json!({"name": "Middle", "axes": {"wght": 500}}));
                });
                a_layer_at_500(s, "ours");
                says(&run(s, "file.reviewExternalChanges", json!({"accept": "all"})), "`a` stand where");
                assert_eq!(font(s).masters.len(), 3);
                "a".into()
            },
            set(&[("m02", 550.0, true), ("m02", 500.0, false)]),
        ),
    ];
    for (what, way, wanted) in ways {
        let mut s = two_masters();
        let glyph = way(&mut s);
        assert_eq!(places(&s, &glyph), wanted, "{what}");
        let designspace = Designspace::new(font(&s)).unwrap();
        for g in font(&s).glyphs.iter() {
            let sources = GlyphSources::of(font(&s), &designspace, &g.name);
            assert!(sources.is_ok(), "{what}: {sources:?}");
        }
    }
}

/// A place given for a copy has to be free of other masters, those copied by the same call included.
#[test]
fn a_copy_of_a_master_is_not_placed_on_another_master() {
    let mut s = two_masters();
    for (masters, at, there) in [(json!(["m01"]), 700, "`Bold`"), (json!(["m02"]), 700, "`Bold`"), (json!(["m01", "m02"]), 500, "`Regular`")] {
        refused(&mut s, "font.master.duplicate", json!({"masters": masters, "axes": {"wght": at}}), &format!("where master {there} is"));
    }
    let onto_bold = json!({"axis": "wght", "location": 700, "from": "m01"});
    refused(&mut s, "font.addVariation", onto_bold, "`location` places the copy of `Regular` where master `Bold` is");
    run(&mut s, "font.master.duplicate", json!({"masters": ["m01", "m02"]}));
    assert_eq!(font(&s).masters.len(), 4, "without a place the copies stand on their originals");
}

#[test]
fn a_merge_names_the_masters_it_puts_at_one_place() {
    let path = temp_dir("merged-masters").join("Other.glyphcraft");
    let mut other = two_masters();
    run(&mut other, "font.master.add", json!({"name": "Heavy", "axes": {"wght": 700}}));
    run(&mut other, "file.saveAs", json!({"path": path}));
    says(&run(&mut two_masters(), "document.mergeFromFile", json!({"path": path, "take": "all"})), "masters `Bold` and `Heavy` are at one place");
}

/// Else two sources would be at one place again once the file is opened.
#[test]
fn a_layer_left_out_of_interpolation_is_left_out_in_the_file() {
    let mut s = two_masters();
    use_the_other_font(&mut s, "compareFonts.useRight", "right", "left");
    let took_part = |s: &Session| {
        let mut found: Vec<(f64, bool)> = places(s, "a").into_iter().map(|(_, at, on)| (at, on)).collect();
        found.sort_by(|a, b| a.partial_cmp(b).unwrap());
        found
    };
    assert_eq!(took_part(&s), [(550.0, false), (550.0, true)]);
    for file in ["Places.glyphcraft", "Places.glyphs", "Places.designspace"] {
        let path = temp_dir("saved-places").join(file);
        run(&mut opened(font(&s).clone()), "file.saveAs", json!({"path": path}));
        let mut back = Session::new();
        run(&mut back, "file.open", json!({"path": path}));
        assert_eq!(took_part(&back), [(550.0, false), (550.0, true)], "{file}");
        let sources = GlyphSources::of(font(&back), &Designspace::new(font(&back)).unwrap(), "a");
        assert!(sources.is_ok(), "{file}: {sources:?}");
    }
}

#[test]
fn a_copy_of_a_linked_master_belongs_to_the_document() {
    let mut s = two_masters();
    s.edit("link Bold", |font| {
        let bold = Arc::make_mut(&mut font.masters).get_mut(1).unwrap();
        bold.user_data.0.insert(LINKED_SOURCE, Plist::String(Str::new("Other.glyphs")));
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "font.master.duplicate", json!({"masters": ["m02"]}));
    let copy = r["masters"][0]["id"].as_str().unwrap().to_string();
    let f = font(&s);
    let m = f.masters.iter().find(|m| m.id == copy).unwrap();
    assert!(m.user_data.get(LINKED_SOURCE).is_none(), "the copy is saved with the document, so it carries no linked mark");
    assert!(f.masters[1].user_data.get(LINKED_SOURCE).is_some(), "the linked original keeps its mark");
}

#[test]
fn a_name_two_masters_share_is_refused_as_a_target() {
    let mut s = two_masters();
    run(&mut s, "font.master.duplicate", json!({"masters": ["Bold"]}));
    refused(&mut s, "font.master.get", json!({"master": "Bold"}), "more than one master");
    refused(&mut s, "font.master.remove", json!({"masters": ["Bold"]}), "more than one master");
}

#[test]
fn remove_takes_layers_and_kerning_and_refuses_the_last_master() {
    let mut s = two_masters();
    let r = run(&mut s, "font.master.remove", json!({"masters": ["Bold"]}));
    assert_eq!(r["removed"], json!(["m02"]));
    let warnings = r["warnings"].as_array().unwrap();
    assert!(warnings.iter().any(|w| w.as_str().unwrap().contains("Get Hints From Master")), "{warnings:?}");
    let f = font(&s);
    assert_eq!(master_ids(&s), vec!["m01".to_string()]);
    assert!(f.glyphs.iter().all(|g| g.layers.iter().all(|l| l.master == "m01")), "no layer is left tied to Bold");
    assert_eq!(f.kerning.ltr.get("m02", "T", "o"), None);
    assert_eq!(f.kerning.ltr.get("m01", "T", "o"), Some(-40.0));
    assert_eq!(f.masters[0].params.get("Get Hints From Master").and_then(Plist::as_str), Some("Bold"), "the parameter stays");

    refused(&mut s, "font.master.remove", json!({"masters": ["Regular"]}), "at least one master");
    run(&mut s, "edit.undo", json!({}));
    refused(&mut s, "font.master.remove", json!({"masters": ["m01", "m02"]}), "at least one master");
}

#[test]
fn reorder_moves_a_master_and_undoes() {
    let mut s = two_masters();
    let r = run(&mut s, "font.master.reorder", json!({"master": "Bold", "toIndex": 0}));
    assert_eq!(r, json!({"master": "m02", "masters": ["m02"], "index": 0, "indices": [0]}));
    assert_eq!(master_ids(&s), vec!["m02".to_string(), "m01".into()]);
    refused(&mut s, "font.master.reorder", json!({"master": "Bold", "toIndex": 2}), "toIndex");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(master_ids(&s), vec!["m01".to_string(), "m02".into()]);
}

#[test]
fn set_icon_takes_a_built_in_icon_or_a_glyph() {
    let mut s = two_masters();
    assert_eq!(MASTER_ICONS.len(), 25);
    run(&mut s, "font.master.setIcon", json!({"masters": ["m01", "m02"], "icon": "Bold_Condensed"}));
    assert!(font(&s).masters.iter().all(|m| m.icon.as_deref() == Some("Bold_Condensed")));
    run(&mut s, "font.master.setIcon", json!({"masters": ["m02"], "glyph": "n"}));
    assert_eq!(font(&s).masters[1].icon.as_deref(), Some("n"));
    refused(&mut s, "font.master.setIcon", json!({"masters": ["m02"], "icon": "Heavy"}), "not a built-in master icon");
    refused(&mut s, "font.master.setIcon", json!({"masters": ["m02"], "glyph": "nosuch"}), "no glyph `nosuch`");
    refused(&mut s, "font.master.setIcon", json!({"masters": ["m02"], "icon": "Bold", "glyph": "n"}), "not both");
}

fn text(s: &str) -> Plist {
    Plist::String(Str::new(s))
}

fn names(list: &[&str]) -> Plist {
    Plist::Array(Array { items: list.iter().map(|n| text(n)).collect(), ..Default::default() })
}

/// `two_masters` and Black (`m03`, wght 900), with a variable font setting whose Disable Masters
/// is `disabled`, and the font parameters `params`.
fn with_setting(disabled: Plist, params: &[(&str, &str)]) -> Session {
    let mut s = two_masters();
    s.edit("setting", |font| {
        let masters = Arc::make_mut(&mut font.masters);
        let mut black = masters[1].clone();
        (black.id, black.name, black.location) = ("m03".into(), "Black".into(), PerAxis::as_read(vec![900.0]));
        masters.push(black);
        for i in 0..font.glyphs.len() {
            let mut g = font.glyphs.get_mut_at(i).unwrap();
            let width = g.layers[0].width;
            g.layers.push(Layer::new("m03", width));
        }
        let mut setting = Instance { name: "Trial".into(), kind: Some("variable".into()), ..Default::default() };
        setting.params.0.push(Param::new("Disable Masters", disabled));
        Arc::make_mut(&mut font.instances).push(setting);
        for (name, value) in params {
            Arc::make_mut(&mut font.info).params.0.push(Param::new(*name, text(value)));
        }
        Ok(())
    })
    .unwrap();
    s
}

/// The ids of the masters the variable font setting keeps.
fn kept(s: &Session) -> Vec<String> {
    Designspace::for_setting(font(s), 0).unwrap().masters().iter().map(|m| m.id.clone()).collect()
}

fn disable_masters(s: &Session) -> &Plist {
    font(s).instances[0].params.get("Disable Masters").unwrap()
}

#[test]
fn a_renamed_master_stays_disabled() {
    for (value, renamed) in [(names(&["Bold", "Gone"]), names(&["Heavy", "Gone"])), (text("Bold, Gone"), text("Heavy, Gone"))] {
        let mut s = with_setting(value.clone(), &[]);
        assert_eq!(kept(&s), ["m01", "m03"]);
        let r = run(&mut s, "font.master.set", json!({"masters": ["Bold"], "name": " Heavy "}));
        assert_eq!(r, json!({"masters": ["m02"], "warnings": []}));
        assert_eq!(font(&s).masters[1].name, "Heavy");
        assert_eq!(disable_masters(&s), &renamed);
        assert_eq!(kept(&s), ["m01", "m03"]);
        run(&mut s, "edit.undo", json!({}));
        assert_eq!((disable_masters(&s), font(&s).masters[1].name.as_str()), (&value, "Bold"), "one undo step");

        // Font Info writes the name through its own command.
        run(&mut s, "font.info.set", json!({"scope": "master", "targets": ["m02"], "values": {"name": "Heavy"}}));
        assert_eq!(disable_masters(&s), &renamed);
    }
    // A comma would split the name in a text.
    let mut s = with_setting(text("Bold"), &[]);
    run(&mut s, "font.master.set", json!({"masters": ["Bold"], "name": "Bold, wide"}));
    assert_eq!(disable_masters(&s), &names(&["Bold, wide"]));
    assert_eq!(kept(&s), ["m01", "m03"]);
}

#[test]
fn disable_masters_keeps_its_masters_when_names_are_shared() {
    // Bold and its copy are both left out; renaming one leaves both out.
    let mut s = with_setting(names(&["Bold"]), &[]);
    run(&mut s, "font.master.duplicate", json!({"masters": ["m02"]}));
    assert_eq!(kept(&s), ["m01", "m03"]);
    run(&mut s, "font.master.set", json!({"masters": ["m02"], "name": "Heavy"}));
    assert_eq!(disable_masters(&s), &names(&["Bold", "Heavy"]));
    assert_eq!(kept(&s), ["m01", "m03"]);

    // Black takes the name of a master left out: names cannot tell them apart.
    let mut s = with_setting(names(&["Bold"]), &[]);
    let r = run(&mut s, "font.master.set", json!({"masters": ["Black"], "name": "Bold"}));
    let w = r["warnings"][0].as_str().unwrap();
    assert!(w.contains("instance `Trial`") && w.contains("master #2"), "{r}");
}

#[test]
fn parameters_that_name_one_master_stay_on_it() {
    let origin = |s: &Session| Designspace::new(font(s)).unwrap().origin().unwrap().id.clone();
    let value = |s: &Session, name: &str| font(s).info.params.get(name).and_then(Plist::as_str).unwrap().to_string();

    for name in ["Variable Font Origin", "Variation Font Origin"] {
        let mut s = with_setting(names(&[]), &[(name, "Bold")]);
        assert_eq!(origin(&s), "m02");
        run(&mut s, "font.master.set", json!({"masters": ["m02"], "name": "Heavy"}));
        assert_eq!((value(&s, name), origin(&s)), ("Heavy".to_string(), "m02".to_string()));
    }
    // An id stays, and so does a name no master has.
    let mut s = with_setting(names(&[]), &[("Variable Font Origin", "m02"), ("Link Metrics With Master", "Gone")]);
    run(&mut s, "font.master.set", json!({"masters": ["m02"], "name": "Heavy"}));
    assert_eq!((value(&s, "Variable Font Origin"), value(&s, "Link Metrics With Master")), ("m02".into(), "Gone".into()));
    assert_eq!(font(&s).masters[0].params.get("Get Hints From Master").and_then(Plist::as_str), Some("Heavy"), "a master's parameter too");

    // Regular, first in the list, takes the name: the id says which master is meant.
    let mut s = with_setting(names(&[]), &[("Variable Font Origin", "Bold")]);
    let r = run(&mut s, "font.master.set", json!({"masters": ["m01"], "name": "Bold"}));
    assert_eq!((value(&s, "Variable Font Origin"), origin(&s)), ("m02".to_string(), "m02".to_string()));
    assert_eq!(r["warnings"], json!([]));
    // The older parameter takes no id.
    let mut s = with_setting(names(&[]), &[("Variation Font Origin", "Bold")]);
    let r = run(&mut s, "font.master.set", json!({"masters": ["m01"], "name": "Bold"}));
    assert!(r["warnings"][0].as_str().unwrap().contains("Variation Font Origin"), "{r}");
}

#[test]
fn removing_a_master_reports_disable_masters_and_pinned_components() {
    let mut s = with_setting(names(&["Bold", "Black"]), &[("Variation Font Origin", "Bold")]);
    s.edit("pin and ignore", |font| {
        {
            let mut g = font.glyph_mut("b")?;
            let mut c = Component::new("a", 0.0, 0.0);
            c.info.master_id = Some("m02".into());
            g.layers[0].shapes = vec![Shape::Component(c)];
        }
        let ignored = |master: &str| {
            let mut d = Dict::new();
            d.insert("check", text("check.outlines.overlap"));
            d.insert("master", text(master));
            Plist::Dict(d)
        };
        let mut audit = Dict::new();
        audit.insert("ignored", Plist::Array(Array { items: vec![ignored("m02"), ignored("m01")], ..Default::default() }));
        Arc::make_mut(&mut font.info).user_data.0.insert(fc_keys::AUDIT, Plist::Dict(audit));
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "font.master.remove", json!({"masters": ["m02"]}));
    let has = |needle: &str| r["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains(needle));
    assert!(has("instance `Trial`'s parameter `Disable Masters` names the deleted master `Bold`"), "{r}");
    assert!(has("the font's parameter `Variation Font Origin`") && has("components in `b`"), "{r}");
    assert_eq!(disable_masters(&s), &names(&["Bold", "Black"]), "the parameter stays");
    let audit = font(&s).info.user_data.get(fc_keys::AUDIT).unwrap().as_dict().unwrap();
    let left = audit.get("ignored").unwrap().as_array().unwrap();
    assert_eq!(left.items.len(), 1);
    assert_eq!(left.items[0].as_dict().unwrap().get("master").and_then(Plist::as_str), Some("m01"));

    // A copy of the same name is still left out by it.
    let mut s = with_setting(names(&["Bold"]), &[]);
    run(&mut s, "font.master.duplicate", json!({"masters": ["m02"]}));
    let r = run(&mut s, "font.master.remove", json!({"masters": ["m02"]}));
    assert!(!r["warnings"].to_string().contains("Disable Masters"), "{r}");
}

#[test]
fn list_gives_the_colours_each_master_is_displayed_in() {
    let mut s = two_masters();
    s.edit("colours", |font| {
        let bold = &mut Arc::make_mut(&mut font.masters)[1];
        for (name, value) in [
            ("Master Color", "255,0,0,128"),
            ("Master Color Dark", "#00FF00"),
            ("Master Background Color", "250, 250, 250"),
            ("Master Background Color Dark", "#14141480"),
            ("Master Stroke Color", "white"),
        ] {
            bold.params.0.push(Param::new(name, Plist::String(Str::new(value))));
        }
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "font.master.list", json!({}));
    assert_eq!(
        r["masters"][1]["colors"],
        json!({
            "color": [255, 0, 0, 128],
            "colorDark": [0, 255, 0, 255],
            "background": [250, 250, 250, 255],
            "backgroundDark": [20, 20, 20, 128],
            "stroke": null,
            "strokeDark": null,
        })
    );
    assert_eq!(r["masters"][0]["colors"]["color"], Value::Null, "the other master sets none");
}

#[test]
fn a_master_gets_the_values_of_another_one_and_nothing_else() {
    let mut s = two_masters();
    s.edit("values", |font| {
        Arc::make_mut(&mut font.masters)[0].zones = vec![AlignmentZone { pos: 300.0, size: 12.0 }];
        Ok(())
    })
    .unwrap();
    run(&mut s, "font.stems.add", json!({"name": "Main", "orientation": "vertical", "values": {"m01": 80, "m02": 140}}));
    let (regular, bold) = (font(&s).masters[0].clone(), font(&s).masters[1].clone());

    let copied = run(&mut s, "font.master.copyValues", json!({"from": "Regular", "masters": ["Bold"], "values": ["zones", "heights"]}));
    assert_eq!(copied, json!({"from": "m01", "masters": ["m02"], "values": ["heights", "zones"]}));
    let now = &font(&s).masters[1];
    assert_eq!((&now.metric_values, &now.zones), (&regular.metric_values, &regular.zones));
    assert_eq!((&now.stem_values, &now.location, &now.name), (&bold.stem_values, &bold.location, &bold.name));

    run(&mut s, "font.master.copyValues", json!({"from": "Regular", "masters": ["Bold"]}));
    assert_eq!(font(&s).masters[1].stem_values, regular.stem_values);
    // The same again is no change and no step.
    assert_eq!(run(&mut s, "font.master.copyValues", json!({"from": "Regular", "masters": ["Bold"]}))["values"], json!([]));
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font(&s).masters[1], bold);

    refused(&mut s, "font.master.copyValues", json!({"from": "Bold", "masters": ["Regular", "Bold"]}), "come from");
    refused(&mut s, "font.master.copyValues", json!({"from": "Bold", "masters": ["Regular"], "values": ["widths"]}), "widths");
}

/// A .glyphs file keeps an overshoot with the angle. Two masters of one angle have the same slant whatever it is.
#[test]
fn the_overshoot_of_an_italic_angle_is_no_slant() {
    let mut s = two_masters();
    s.edit("angles", |font| {
        font.set_metric_pos("m01", "italic angle", 0.0)?;
        let angle = font.metrics.iter().find(|d| d.is_plain("italic angle")).unwrap().id;
        for (master, over) in Arc::make_mut(&mut font.masters).iter_mut().zip([16.0, -10.0]) {
            master.metric_values.put(&font.metrics, angle, MetricValue { pos: 0.0, over });
        }
        Ok(())
    })
    .unwrap();
    let slant = json!({"from": "Regular", "masters": ["Bold"], "values": ["slant"]});
    assert_eq!(run(&mut s, "font.master.copyValues", slant.clone())["values"], json!([]));

    s.edit("slope", |font| Ok(font.set_metric_pos("m01", "italic angle", 12.0)?)).unwrap();
    assert_eq!(run(&mut s, "font.master.copyValues", slant)["values"], json!(["slant"]));
    let bold = &font(&s).masters[1];
    let angle = font(&s).metric(bold, "italic angle").unwrap();
    assert_eq!((angle.pos, angle.over), (12.0, -10.0));
}
