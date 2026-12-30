//! The export entry commands (`font.instance.*`) on fonts built in code: defaults, value checks,
//! warnings, undo, and the order of entries leaving exported files alone.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_compile::Options;
use glyphcraft_compile::exported::ExportedNames;
use glyphcraft_engine::{EngineError, Session};
use glyphcraft_model::plist::{Str, Value as Plist};
use glyphcraft_model::{Axis, Font, Instance, Master, PerAxis, SourceFormat};
use glyphcraft_testkit::temp_dir;
use serde_json::{Value, json};
use skrifa::MetadataProvider;
use skrifa::raw::TableProvider;
use skrifa::string::StringId;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// The command's refusal message; panics when it succeeds.
fn refused(s: &mut Session, id: &str, p: Value) -> String {
    match s.execute(id, &p) {
        Err(EngineError::BadParams { message, .. }) => message,
        other => panic!("{id} {p}: expected a refusal, got {other:?}"),
    }
}

/// "Test Sans" with a weight axis and its one master at weight 400, plus `instances`.
fn font(instances: Vec<Instance>) -> Session {
    let mut f = Font::new("Test Sans");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    for m in Arc::make_mut(&mut f.masters) {
        m.location = PerAxis::as_read(vec![400.0]);
    }
    f.instances = Arc::new(instances);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn instance(name: &str) -> Instance {
    Instance { name: name.into(), location: PerAxis::as_read(vec![400.0]), ..Instance::default() }
}

fn list(s: &mut Session) -> Vec<Value> {
    run(s, "font.instance.list", json!({}))["instances"].as_array().unwrap().clone()
}

fn names(s: &mut Session) -> Vec<String> {
    list(s).iter().map(|i| i["name"].as_str().unwrap().to_string()).collect()
}

#[test]
fn font_instance_add_list_and_get() {
    let mut s = font(Vec::new());
    let out = run(&mut s, "font.instance.add", json!({}));
    assert_eq!(out["index"], 0);
    assert_eq!(out["name"], "Regular");
    assert_eq!(out["warnings"], json!([]));
    let bold = run(&mut s, "font.instance.add", json!({"styleName": "Bold", "weightClass": 700, "axes": {"wght": 700}}));
    assert_eq!(bold["index"], 1, "behind the lighter one");

    let all = list(&mut s);
    assert_eq!(all.len(), 2);
    let regular = &all[0];
    assert_eq!(regular["name"], "Regular");
    assert_eq!(regular["type"], "static");
    assert_eq!(regular["active"], true);
    assert_eq!(regular["weightClass"], 400);
    assert_eq!(regular["widthClass"], 5);
    assert_eq!(regular["axes"], json!({"wght": 400}), "the first master's coordinates");
    assert_eq!(regular["isBold"], false);
    assert_eq!(regular["linkStyle"], Value::Null);
    assert_eq!(all[1]["weightClass"], 700);
    assert_eq!(all[1]["axes"], json!({"wght": 700}));

    assert_eq!(run(&mut s, "font.instance.list", json!({"type": "variable"}))["instances"], json!([]));
    assert_eq!(run(&mut s, "font.instance.list", json!({"type": "static"}))["instances"].as_array().unwrap().len(), 2);
    assert!(refused(&mut s, "font.instance.list", json!({"type": "other"})).contains("type"));

    let got = run(&mut s, "font.instance.get", json!({"instance": "Bold"}))["instance"].clone();
    assert_eq!(got["name"], "Bold");
    assert_eq!(got["index"], 1);
    assert_eq!(got["visible"], true);
    assert_eq!(got["properties"], json!({}));
    assert_eq!(got["customParameters"], json!([]));
    assert!(refused(&mut s, "font.instance.get", json!({"instance": "Black"})).contains("Black"));

    // One undo step per add.
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(names(&mut s), ["Regular"]);
}

/// "Test Sans" with the axes `tags` and a master at each of the `places`, and no instances.
fn family(tags: &[&str], places: &[(&str, &[f64])]) -> Session {
    let mut f = Font::new("Test Sans");
    f.axes = tags.iter().map(|tag| Axis { name: (*tag).into(), tag: (*tag).into(), ..Axis::default() }).collect();
    let first = f.masters[0].clone();
    let master = |(i, (name, at)): (usize, &(&str, &[f64]))| Master {
        id: format!("m{:02}", i + 1),
        name: (*name).into(),
        location: PerAxis::as_read(at.to_vec()),
        ..first.clone()
    };
    f.masters = Arc::new(places.iter().enumerate().map(master).collect());
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

/// Every order of `items`.
fn orders<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    let Some((first, rest)) = items.split_first() else { return vec![Vec::new()] };
    let put = |order: Vec<T>| {
        (0..=order.len()).map(move |at| {
            let mut order = order.clone();
            order.insert(at, first.clone());
            order
        })
    };
    orders(rest).into_iter().flat_map(put).collect()
}

/// In whatever order the weights of a family are added, they stand in the list as `check.variations.instancesInOrder`
/// wants them, and the reply names the place. The last family says with its weight classes alone that its axis falls.
#[test]
fn font_instance_add_puts_every_weight_in_its_place() {
    type Style<'a> = (&'a str, u32, &'a [(&'a str, f64)]);
    let rising: [Style; 4] = [
        ("Light", 300, &[("wght", 300.0)]),
        ("Regular", 400, &[("wght", 400.0)]),
        ("Medium", 500, &[("wght", 500.0)]),
        ("Bold", 700, &[("wght", 700.0)]),
    ];
    let stems: [Style; 3] = [("Light", 300, &[("wght", 40.0)]), ("Regular", 400, &[("wght", 80.0)]), ("Black", 900, &[("wght", 220.0)])];
    let falling: [Style; 3] = [("Regular", 400, &[("wght", 900.0)]), ("Medium", 500, &[("wght", 500.0)]), ("Bold", 700, &[("wght", 100.0)])];
    // Black lies beyond the drawings.
    for (ends, styles) in [([100.0, 900.0], &rising[..]), ([40.0, 160.0], &stems[..]), ([900.0, 100.0], &falling[..])] {
        let expected: Vec<&str> = styles.iter().map(|s| s.0).collect();
        for order in orders(styles) {
            let mut s = family(&["wght"], &[("A", &[ends[0]]), ("B", &[ends[1]])]);
            for (name, class, axes) in &order {
                let axes: BTreeMap<&str, f64> = axes.iter().copied().collect();
                let out = run(&mut s, "font.instance.add", json!({"styleName": name, "weightClass": class, "axes": axes}));
                assert_eq!(names(&mut s)[out["index"].as_u64().unwrap() as usize], *name);
            }
            assert_eq!(names(&mut s), expected, "{order:?}");
        }
    }
}

#[test]
fn font_instance_add_keeps_to_the_styles_that_differ_in_weight_alone() {
    let at = |name: &str, wght: f64, wdth: f64| Instance { name: name.into(), location: PerAxis::as_read(vec![wght, wdth]), ..Instance::default() };
    let setting = || Instance { kind: Some("variable".into()), ..at("VF", 100.0, 100.0) };
    let bold = || at("Bold", 700.0, 100.0);
    let narrow = || at("Narrow Bold", 700.0, 75.0);
    for (what, there, wdth, expected) in [
        ("the first of a width", vec![bold()], 75.0, vec!["Bold", "New"]),
        ("two widths", vec![bold(), narrow()], 100.0, vec!["New", "Bold", "Narrow Bold"]),
        ("the second width", vec![bold(), narrow()], 75.0, vec!["Bold", "New", "Narrow Bold"]),
        (
            "widths in turn",
            vec![at("Light", 300.0, 100.0), at("Narrow Light", 300.0, 75.0), bold(), narrow()],
            75.0,
            vec!["Light", "Narrow Light", "New", "Bold", "Narrow Bold"],
        ),
        ("a variable font setting", vec![setting(), bold()], 100.0, vec!["VF", "New", "Bold"]),
        ("a setting alone", vec![setting()], 100.0, vec!["VF", "New"]),
        ("the same place", vec![at("Twin", 400.0, 100.0), bold()], 100.0, vec!["Twin", "New", "Bold"]),
        ("a list that was out of order", vec![bold(), at("Light", 300.0, 100.0)], 100.0, vec!["Bold", "Light", "New"]),
    ] {
        let mut s = family(&["wght", "wdth"], &[("A", &[100.0, 100.0]), ("B", &[900.0, 100.0]), ("C", &[100.0, 75.0])]);
        s.edit("instances", |f| {
            f.instances = Arc::new(there);
            Ok(())
        })
        .unwrap();
        run(&mut s, "font.instance.add", json!({"styleName": "New", "axes": {"wght": 400, "wdth": wdth}}));
        assert_eq!(names(&mut s), expected, "{what}");
    }

    let mut s = family(&["wdth"], &[("A", &[100.0]), ("B", &[75.0])]);
    for (name, wdth) in [("Regular", 100), ("Condensed", 75)] {
        run(&mut s, "font.instance.add", json!({"styleName": name, "axes": {"wdth": wdth}}));
    }
    assert_eq!(names(&mut s), ["Regular", "Condensed"], "without a weight axis they stay as they were added");
}

#[test]
fn add_for_each_master_puts_the_weights_in_order_and_says_where() {
    let mut s = family(&["wght"], &[("Regular", &[400.0]), ("Bold", &[700.0]), ("Light", &[300.0])]);
    run(&mut s, "font.instance.add", json!({"styleName": "Medium", "axes": {"wght": 500}}));
    let out = run(&mut s, "font.instance.addForEachMaster", json!({}));
    let all = names(&mut s);
    assert_eq!(all, ["Light", "Regular", "Medium", "Bold"]);
    let made: Vec<(&str, &str)> = out["instances"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["name"].as_str().unwrap(), all[m["index"].as_u64().unwrap() as usize].as_str()))
        .collect();
    assert_eq!(made, [("Regular", "Regular"), ("Bold", "Bold"), ("Light", "Light")]);
}

#[test]
fn font_instance_add_refuses_bad_values_and_changes_nothing() {
    let mut s = font(vec![instance("Regular")]);
    for (params, needle) in [
        (json!({"weightClass": 0}), "weightClass"),
        (json!({"weightClass": 1001}), "weightClass"),
        (json!({"weightClass": 400.5}), "weightClass"),
        (json!({"widthClass": 0}), "widthClass"),
        (json!({"widthClass": 10}), "widthClass"),
        (json!({"axes": {"wdth": 100}}), "wdth"),
        (json!({"axes": {"wght": "heavy"}}), "wght"),
        (json!({"styleName": "  "}), "styleName"),
    ] {
        let message = refused(&mut s, "font.instance.add", params.clone());
        assert!(message.contains(needle), "{params}: {message}");
    }
    assert_eq!(names(&mut s), ["Regular"]);
    // The ends of the ranges are accepted.
    run(&mut s, "font.instance.add", json!({"styleName": "Hairline", "weightClass": 1, "widthClass": 1}));
    run(&mut s, "font.instance.add", json!({"styleName": "Ultra", "weightClass": 1000, "widthClass": 9}));
    assert_eq!(names(&mut s), ["Regular", "Hairline", "Ultra"]);
}

#[test]
fn font_instance_set_writes_several_entries_in_one_step() {
    let mut s = font(vec![instance("Regular"), instance("Bold"), instance("Black")]);
    let out = run(&mut s, "font.instance.set", json!({"instances": ["Regular", "Bold"], "widthClass": 3, "active": false}));
    assert_eq!(out["changed"], json!(["active", "widthClass"]));
    assert_eq!(out["instances"], json!([0, 1]));
    let all = list(&mut s);
    assert_eq!((all[0]["widthClass"].clone(), all[0]["active"].clone()), (json!(3), json!(false)));
    assert_eq!((all[1]["widthClass"].clone(), all[1]["active"].clone()), (json!(3), json!(false)));
    assert_eq!((all[2]["widthClass"].clone(), all[2]["active"].clone()), (json!(5), json!(true)));

    let out = run(&mut s, "font.instance.set", json!({"instances": ["Bold"], "styleName": "Semibold", "axes": {"wght": 600}}));
    assert_eq!(out["warnings"], json!([]));
    assert_eq!(names(&mut s), ["Regular", "Semibold", "Black"]);

    // One failing target or value fails the whole call.
    refused(&mut s, "font.instance.set", json!({"instances": ["Regular", "Thin"], "widthClass": 4}));
    refused(&mut s, "font.instance.set", json!({"instances": ["Regular"], "widthClass": 4, "weightClass": 2000}));
    refused(&mut s, "font.instance.set", json!({"instances": ["Regular"]}));
    assert_eq!(list(&mut s)[0]["widthClass"], 3);

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(names(&mut s), ["Regular", "Bold", "Black"]);
    run(&mut s, "edit.undo", json!({}));
    let all = list(&mut s);
    assert!(all.iter().all(|i| i["widthClass"] == 5 && i["active"] == true), "{all:?}");
}

#[test]
fn font_instance_set_weight_class_and_width_class_leave_the_axes_alone() {
    let mut s = font(vec![instance("Regular")]);
    run(&mut s, "font.instance.setWeightClass", json!({"instances": ["Regular"], "weightClass": 350}));
    run(&mut s, "font.instance.setWidthClass", json!({"instances": ["Regular"], "widthClass": 7}));
    let regular = list(&mut s)[0].clone();
    assert_eq!(regular["weightClass"], 350, "values between the standard steps are accepted");
    assert_eq!(regular["widthClass"], 7);
    assert_eq!(regular["axes"], json!({"wght": 400}), "the classes do not move the instance");

    run(&mut s, "font.instance.set", json!({"instances": ["Regular"], "axes": {"wght": 900}}));
    let regular = list(&mut s)[0].clone();
    assert_eq!(regular["axes"], json!({"wght": 900}));
    assert_eq!(regular["weightClass"], 350, "the coordinates do not change the class");

    for (id, params) in [
        ("font.instance.setWeightClass", json!({"instances": ["Regular"], "weightClass": 0})),
        ("font.instance.setWeightClass", json!({"instances": ["Regular"], "weightClass": 1001})),
        ("font.instance.setWeightClass", json!({"instances": ["Regular"]})),
        ("font.instance.setWidthClass", json!({"instances": ["Regular"], "widthClass": 10})),
        ("font.instance.setWidthClass", json!({"instances": ["Regular"], "widthClass": 0})),
    ] {
        refused(&mut s, id, params);
    }
    let regular = list(&mut s)[0].clone();
    assert_eq!((regular["weightClass"].clone(), regular["widthClass"].clone()), (json!(350), json!(7)));
}

#[test]
fn font_instance_style_name_warnings() {
    let mut s = font(vec![instance("Regular")]);
    let warnings = |out: &Value| out["warnings"].as_array().unwrap().iter().map(|w| w.as_str().unwrap().to_string()).collect::<Vec<_>>();

    let out = run(&mut s, "font.instance.set", json!({"instances": ["Regular"], "styleName": "Bold"}));
    assert!(warnings(&out).is_empty());
    // "Test Sans" and the style name together over 20 characters.
    let out = run(&mut s, "font.instance.set", json!({"instances": ["Bold"], "styleName": "Extra Condensed Bold"}));
    let w = warnings(&out);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].contains("PostScript Name"), "{w:?}");
    // Outside ASCII: warned, not refused.
    let out = run(&mut s, "font.instance.add", json!({"styleName": "Grâce"}));
    let w = warnings(&out);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].contains("under other languages"), "{w:?}");
    assert_eq!(names(&mut s), ["Extra Condensed Bold", "Grâce"]);

    // An abbreviated PostScript name silences the length warning; the reply says that it stays.
    let mut long = instance("Regular");
    long.properties.set("postscriptFontName", "TestSans-XCnBd", false);
    let mut s = font(vec![long]);
    let out = run(&mut s, "font.instance.set", json!({"instances": ["Regular"], "styleName": "Extra Condensed Bold"}));
    let w = warnings(&out);
    assert!(matches!(&w[..], [one] if one.contains("stay as they are") && one.contains("postscriptFontName `TestSans-XCnBd`")), "{w:?}");
}

/// The queries give each entry's warnings by field, in the words the edits return them.
#[test]
fn font_instance_queries_carry_the_edit_warnings() {
    let mut regular = instance("Regular");
    // Another family, short enough that the Regular itself draws no length warning.
    regular.properties.set("familyNames", "Test Display", true);
    let mut s = font(vec![regular, instance("Italic")]);
    let messages = |out: &Value| out["warnings"].as_array().unwrap().iter().map(|w| w.as_str().unwrap().to_string()).collect::<Vec<_>>();

    let named = run(&mut s, "font.instance.set", json!({"instances": ["Italic"], "styleName": "Extra Condensed Italic"}));
    let linked =
        run(&mut s, "font.instance.setStyleLinking", json!({"instances": ["Extra Condensed Italic"], "isItalic": true, "linkStyle": "Regular"}));
    let classed = run(&mut s, "font.instance.setWeightClass", json!({"instances": ["Extra Condensed Italic"], "weightClass": 350}));
    assert_eq!(classed["instances"], json!([1]));
    let (named, linked, classed) = (messages(&named), messages(&linked), messages(&classed));
    assert_eq!((named.len(), linked.len(), classed.len()), (1, 1, 1), "{named:?} {linked:?} {classed:?}");
    assert!(classed[0].contains("350"), "{classed:?}");

    let entry = list(&mut s)[1].clone();
    let by_field: Vec<(String, String)> = entry["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| (w["field"].as_str().unwrap().to_string(), w["message"].as_str().unwrap().to_string()))
        .collect();
    let expected = [("styleName", &named[0]), ("styleLinking", &linked[0]), ("weightClass", &classed[0])];
    assert_eq!(by_field, expected.map(|(f, m)| (f.to_string(), m.clone())));
    let got = run(&mut s, "font.instance.get", json!({"instance": 1}))["instance"].clone();
    assert_eq!(got["warnings"], entry["warnings"]);
    assert_eq!(list(&mut s)[0]["warnings"], json!([]), "a plain Regular has none");

    // A standard step clears the class warning.
    let out = run(&mut s, "font.instance.setWeightClass", json!({"instances": [1], "weightClass": 400}));
    assert_eq!(out["warnings"], json!([]));
}

#[test]
fn font_instance_duplicate_names_each_copy_and_undoes_in_one_step() {
    let mut bold = instance("Bold");
    bold.id = Some("i-bold".into());
    bold.location = PerAxis::as_read(vec![700.0]);
    bold.is_bold = true;
    // Its name is taken, so the copy of Bold is the second.
    let mut s = font(vec![instance("Regular"), bold, instance("Bold copy")]);
    let out = run(&mut s, "font.instance.duplicate", json!({"instances": ["i-bold", "Regular"]}));
    assert_eq!((&out["instances"], &out["names"]), (&json!([1, 3]), &json!(["Regular copy", "Bold copy 2"])));
    assert_eq!(names(&mut s), ["Regular", "Regular copy", "Bold", "Bold copy 2", "Bold copy"]);
    let items = list(&mut s);
    assert_eq!((&items[2]["id"], &items[3]["id"]), (&json!("i-bold"), &Value::Null));
    assert_eq!((&items[3]["axes"], &items[3]["isBold"]), (&items[2]["axes"], &json!(true)));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(names(&mut s), ["Regular", "Bold", "Bold copy"]);

    let out = run(&mut s, "font.instance.duplicate", json!({"instances": ["Bold", "Regular"], "to": 3}));
    assert_eq!(out["instances"], json!([3, 4]));
    assert_eq!(names(&mut s), ["Regular", "Bold", "Bold copy", "Regular copy", "Bold copy 2"]);

    for bad in [json!({}), json!({"instances": []}), json!({"instances": ["Thin"]}), json!({"instances": ["Bold"], "to": 6})] {
        refused(&mut s, "font.instance.duplicate", bad);
    }
    assert_eq!(names(&mut s).len(), 5);
}

#[test]
fn font_instance_duplicate_renames_the_style_names_property_and_a_chosen_postscript_name() {
    let mut light = instance("");
    light.properties.set("styleNames", "Light", true);
    light.properties.set("postscriptFontName", "Chosen-Light", false);
    let mut s = font(vec![light]);
    let out = run(&mut s, "font.instance.duplicate", json!({"instances": [0]}));
    assert_eq!(out["names"], json!(["Light copy"]));
    assert_eq!(out["warnings"], json!([]), "{out}");
    let copy = run(&mut s, "font.instance.get", json!({"instance": "Light copy"}));
    assert_eq!(copy["instance"]["properties"]["styleNames"], json!({"dflt": "Light copy"}));
    assert_eq!(copy["instance"]["properties"]["postscriptFontName"], "Chosen-Lightcopy");
    assert_eq!(run(&mut s, "font.instance.get", json!({"instance": "Light"}))["instance"]["index"], 0);
}

/// Several entries move together in list order, as one undo step; a move that leaves every entry where it is makes none.
#[test]
fn font_instance_reorder_moves_several_entries_together() {
    let mut s = font(vec![instance("A"), instance("B"), instance("C"), instance("D")]);
    let r = run(&mut s, "font.instance.reorder", json!({"instances": ["D", "A"], "toIndex": 1}));
    assert_eq!(r, json!({"index": 1, "indices": [1, 2]}));
    assert_eq!(names(&mut s), ["B", "A", "D", "C"]);
    refused(&mut s, "font.instance.reorder", json!({"instances": ["A", "D"], "toIndex": 3}));
    run(&mut s, "font.instance.reorder", json!({"instances": ["A", "D"], "toIndex": 1}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(names(&mut s), ["A", "B", "C", "D"]);
}

#[test]
fn font_instance_set_active_remove_and_reorder() {
    let mut s = font(vec![instance("Regular"), instance("Bold"), instance("Black")]);
    assert_eq!(run(&mut s, "font.instance.setActive", json!({"instances": ["Bold"], "active": false}))["instances"], json!([1]));
    let active: Vec<Value> = run(&mut s, "font.instance.list", json!({"activeOnly": true}))["instances"].as_array().unwrap().clone();
    assert_eq!(active.iter().map(|i| i["name"].clone()).collect::<Vec<_>>(), [json!("Regular"), json!("Black")]);
    assert_eq!(active[1]["index"], 2, "indexes are positions in the whole list");
    refused(&mut s, "font.instance.setActive", json!({"instances": ["Bold"]}));

    assert_eq!(run(&mut s, "font.instance.reorder", json!({"instance": "Black", "toIndex": 0}))["index"], 0);
    assert_eq!(names(&mut s), ["Black", "Regular", "Bold"]);
    refused(&mut s, "font.instance.reorder", json!({"instance": "Black", "toIndex": 3}));
    refused(&mut s, "font.instance.reorder", json!({"instance": "Black"}));

    assert_eq!(run(&mut s, "font.instance.remove", json!({"instances": ["Regular", "Black"]}))["removed"], 2);
    assert_eq!(names(&mut s), ["Bold"]);
    refused(&mut s, "font.instance.remove", json!({"instances": ["Regular"]}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(names(&mut s), ["Black", "Regular", "Bold"], "remove is one undo step");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(names(&mut s), ["Regular", "Bold", "Black"]);
}

#[test]
fn font_instance_set_style_linking() {
    let mut s = font(vec![instance("Regular"), instance("Bold Italic")]);
    let out =
        run(&mut s, "font.instance.setStyleLinking", json!({"instances": ["Bold Italic"], "isBold": true, "isItalic": true, "linkStyle": "Regular"}));
    assert_eq!(out["changed"], json!(["isBold", "isItalic", "linkStyle"]));
    assert_eq!(out["warnings"], json!([]));
    let got = run(&mut s, "font.instance.get", json!({"instance": "Bold Italic"}))["instance"].clone();
    assert_eq!((got["isBold"].clone(), got["isItalic"].clone(), got["linkStyle"].clone()), (json!(true), json!(true), json!("Regular")));
    // An empty base clears the link.
    run(&mut s, "font.instance.setStyleLinking", json!({"instances": ["Bold Italic"], "linkStyle": ""}));
    assert_eq!(list(&mut s)[1]["linkStyle"], Value::Null);
    refused(&mut s, "font.instance.setStyleLinking", json!({"instances": ["Bold Italic"]}));
    refused(&mut s, "font.instance.setStyleLinking", json!({"instances": ["Bold Italic"], "isBold": "yes"}));

    // A base with another family name is linked, with a warning.
    let mut regular = instance("Regular");
    regular.properties.set("familyNames", "Test Sans Display", true);
    let mut s = font(vec![regular, instance("Italic")]);
    let out = run(&mut s, "font.instance.setStyleLinking", json!({"instances": ["Italic"], "isItalic": true, "linkStyle": "Regular"}));
    let w = out["warnings"].as_array().unwrap();
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].as_str().unwrap().contains("Test Sans Display"), "{w:?}");
    assert_eq!(list(&mut s)[1]["linkStyle"], "Regular");
}

/// Each exported font, by instance name, as base64.
fn export(s: &mut Session) -> BTreeMap<String, String> {
    let out = run(s, "file.exportStatic", json!({"timestamp": 0}));
    out["fonts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["instance"].as_str().unwrap().to_string(), f["files"][0]["dataBase64"].as_str().unwrap().to_string()))
        .collect()
}

#[test]
fn reordering_export_entries_changes_no_exported_byte() {
    let mut s = font(Vec::new());
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": [{"x": 60, "y": 0}, {"x": 560, "y": 0}, {"x": 560, "y": 700}, {"x": 60, "y": 700}]}));
    run(&mut s, "font.instance.add", json!({}));
    run(&mut s, "font.instance.add", json!({"styleName": "Bold", "weightClass": 700}));
    run(&mut s, "font.instance.setStyleLinking", json!({"instances": ["Bold"], "isBold": true, "linkStyle": "Regular"}));
    let before = export(&mut s);
    assert_eq!(before.keys().collect::<Vec<_>>(), ["Bold", "Regular"]);

    run(&mut s, "font.instance.reorder", json!({"instance": "Bold", "toIndex": 0}));
    assert_eq!(names(&mut s), ["Bold", "Regular"]);
    assert_eq!(export(&mut s), before, "the order of the entries is organisational only");

    // Linked styles of one family: same name ID 1, and the bold one is marked bold.
    let decode = |b64: &str| base64::engine::general_purpose::STANDARD.decode(b64).unwrap();
    let family = |bytes: &[u8]| {
        let f = skrifa::FontRef::new(bytes).unwrap();
        f.localized_strings(StringId::FAMILY_NAME).english_or_first().unwrap().to_string()
    };
    let regular = decode(&before["Regular"]);
    let bold = decode(&before["Bold"]);
    assert_eq!(family(&regular), "Test Sans");
    assert_eq!(family(&bold), "Test Sans");
    let bold_font = skrifa::FontRef::new(&bold).unwrap();
    assert_eq!(bold_font.os2().unwrap().fs_selection().bits() & 0x21, 0x20, "BOLD set, ITALIC clear");
    let regular_font = skrifa::FontRef::new(&regular).unwrap();
    assert_eq!(regular_font.os2().unwrap().fs_selection().bits() & 0x20, 0);

    // The two stay one family when the plain one gets another name.
    run(&mut s, "font.instance.set", json!({"instances": ["Regular"], "styleName": "Book"}));
    let after = export(&mut s);
    assert_eq!((family(&decode(&after["Book"])), family(&decode(&after["Bold"]))), ("Test Sans Book".to_string(), "Test Sans Book".to_string()));
}

/// A style by its name, its Bold and Italic checkboxes and its Link Style.
type Linked = (&'static str, bool, bool, Option<&'static str>);

#[test]
fn links_between_styles_follow_a_new_name_and_go_with_a_removed_style() {
    let set = |instances: Value, name: &str| ("font.instance.set", json!({"instances": instances, "styleName": name}));
    let remove = |instances: Value| ("font.instance.remove", json!({"instances": instances}));
    const LIGHT: Linked = ("Light", false, false, None);
    type Case<'a> = (&'a str, Vec<Linked>, (&'a str, Value), Vec<Linked>);
    let cases: Vec<Case> = vec![
        (
            "a new name",
            vec![LIGHT, ("Heavy", true, false, Some("Light")), ("Light Italic", false, true, Some("Light"))],
            set(json!([0]), "Thin"),
            vec![("Thin", false, false, None), ("Heavy", true, false, Some("Thin")), ("Light Italic", false, true, Some("Thin"))],
        ),
        (
            "a new name as a field of Font Info",
            vec![LIGHT, ("Heavy", true, false, Some("Light"))],
            ("font.info.set", json!({"scope": "instance", "targets": [0], "values": {"name": "Thin"}})),
            vec![("Thin", false, false, None), ("Heavy", true, false, Some("Thin"))],
        ),
        (
            "links that only the names give",
            vec![("Regular", false, false, None), ("Bold", true, false, None), LIGHT, ("Light Italic", false, true, None)],
            set(json!([0]), "Book"),
            vec![("Book", false, false, None), ("Bold", true, false, Some("Book")), LIGHT, ("Light Italic", false, true, None)],
        ),
        (
            "a linked style with a new name of its own",
            vec![LIGHT, ("Light Italic", false, true, None), ("Heavy", true, false, None)],
            set(json!([2]), "Black"),
            vec![LIGHT, ("Light Italic", false, true, None), ("Black", true, false, None)],
        ),
        (
            "another style keeps the old name",
            vec![LIGHT, LIGHT, ("Heavy", true, false, Some("Light"))],
            set(json!([0]), "Thin"),
            vec![("Thin", false, false, None), LIGHT, ("Heavy", true, false, Some("Light"))],
        ),
        (
            "both styles of the name get the new one",
            vec![LIGHT, LIGHT, ("Heavy", true, false, Some("Light"))],
            set(json!([0, 1]), "Thin"),
            vec![("Thin", false, false, None), ("Thin", false, false, None), ("Heavy", true, false, Some("Thin"))],
        ),
        (
            "a name another style has",
            vec![LIGHT, ("Thin", false, false, None), ("Heavy", true, false, Some("Light"))],
            set(json!([0]), "Thin"),
            vec![("Thin", false, false, None), ("Thin", false, false, None), ("Heavy", true, false, Some("Thin"))],
        ),
        ("a link to itself", vec![("Light", true, false, Some("Light"))], set(json!([0]), "Thin"), vec![("Thin", true, false, Some("Thin"))]),
        (
            "a link in other letter case, which an export reads as another family, and one to a style of another file",
            vec![LIGHT, ("Heavy", true, false, Some("light")), ("Slanted", false, true, Some("Display"))],
            set(json!([0]), "Thin"),
            vec![("Thin", false, false, None), ("Heavy", true, false, Some("light")), ("Slanted", false, true, Some("Display"))],
        ),
        (
            "a link given with the name",
            vec![("Light", true, false, Some("Light")), ("Book", false, false, None)],
            ("font.instance.set", json!({"instances": [0], "styleName": "Thin", "linkStyle": "Book"})),
            vec![("Thin", true, false, Some("Book")), ("Book", false, false, None)],
        ),
        (
            "names made clean",
            vec![("Semi  Light", false, false, None), ("Heavy", true, false, Some("Semi  Light"))],
            ("font.info.cleanNames", json!({})),
            vec![("Semi Light", false, false, None), ("Heavy", true, false, Some("Semi Light"))],
        ),
        (
            "a style is removed",
            vec![LIGHT, ("Heavy", true, true, Some("Light")), ("Light Bold", true, false, Some("Light")), ("Slanted", false, true, Some("Display"))],
            remove(json!([0])),
            // An italic without a link would be the italic of Regular.
            vec![("Heavy", false, true, Some("Heavy")), ("Light Bold", true, false, None), ("Slanted", false, true, Some("Display"))],
        ),
        (
            "one of two styles of the name is removed",
            vec![LIGHT, LIGHT, ("Heavy", true, false, Some("Light"))],
            remove(json!([1])),
            vec![LIGHT, ("Heavy", true, false, Some("Light"))],
        ),
    ];
    for (what, before, (command, params), after) in cases {
        let of = |(name, is_bold, is_italic, link): &Linked| Instance {
            is_bold: *is_bold,
            is_italic: *is_italic,
            link_style: link.map(str::to_string),
            ..instance(name)
        };
        let mut s = font(before.iter().map(of).collect());
        let was = Arc::clone(&s.doc().unwrap().font);
        run(&mut s, command, params);
        let now = Arc::clone(&s.doc().unwrap().font);
        let now: Vec<_> = now.instances.iter().map(|i| (i.name.clone(), i.is_bold, i.is_italic, i.link_style.clone())).collect();
        let after: Vec<_> = after.iter().map(of).map(|i| (i.name, i.is_bold, i.is_italic, i.link_style)).collect();
        assert_eq!(now, after, "{what}");
        run(&mut s, "edit.undo", json!({}));
        assert!(*s.doc().unwrap().font == *was, "{what}: one undo step");
    }
}

/// A font holds a Regular for each of its families, and a link means the one of its own.
#[test]
fn a_link_follows_the_style_of_its_own_family() {
    let linked = |family: &str, name: &str, bold: bool| {
        let mut i = Instance { is_bold: bold, link_style: bold.then(|| "Regular".to_string()), ..instance(name) };
        i.properties.set("familyNames", family, true);
        i
    };
    let mut s =
        font(vec![linked("One", "Regular", false), linked("One", "Bold", true), linked("Two", "Regular", false), linked("Two", "Bold", true)]);
    run(&mut s, "font.instance.set", json!({"instances": [2], "styleName": "Book"}));
    let links: Vec<_> = list(&mut s).iter().map(|i| i["linkStyle"].clone()).collect();
    assert_eq!(links, [Value::Null, json!("Regular"), Value::Null, json!("Book")]);
    assert_eq!(run(&mut s, "font.instance.remove", json!({"instances": [0]}))["unlinked"], json!(["Bold"]));
}

/// Name IDs 1, 2, 16 and 17 and the style bits of an export; 16 and 17 as 1 and 2 when they are left out.
type Slot = (String, String, String, String, u16);

fn slots(s: &mut Session) -> Vec<Slot> {
    let font = Arc::clone(&s.doc().unwrap().font);
    let exports = ExportedNames::new(&font);
    (0..font.instances.len())
        .map(|i| {
            let info = exports.static_instance(i, &Options::default()).unwrap().info;
            let (family, style) = (info.name(1).unwrap(), info.name(2).unwrap());
            let (whole, name) = (info.name(16).unwrap_or_else(|| family.clone()), info.name(17).unwrap_or_else(|| style.clone()));
            // Italic, bold and regular; head.macStyle is made from the first two.
            (family, style, whole, name, info.selection.bits() & 0x61)
        })
        .collect()
}

/// For each style, the styles it shares its style-linked family with.
fn groups(slots: &[Slot]) -> Vec<Vec<usize>> {
    let same = |a: &Slot, b: &Slot| a.0 == b.0 && a.2 == b.2;
    slots.iter().map(|a| (0..slots.len()).filter(|i| same(a, &slots[*i])).collect()).collect()
}

/// A style of a family (empty: the font's) by its name, its Bold and Italic checkboxes and its Link Style.
type Member = (&'static str, &'static str, bool, bool, Option<&'static str>);

/// Whatever style of a family gets another name, each export keeps its style bits and shares name ID 1 with the
/// same styles as before.
#[test]
fn a_new_name_keeps_the_style_linked_families_of_an_export() {
    const REGULAR: Member = ("", "Regular", false, false, None);
    const BOLD: Member = ("", "Bold", true, false, None);
    const LIGHT: Member = ("", "Light", false, false, None);
    let both: &[SourceFormat] = &[SourceFormat::Glyphs, SourceFormat::Designspace];
    let glyphs: &[SourceFormat] = &[SourceFormat::Glyphs];
    let designspace: &[SourceFormat] = &[SourceFormat::Designspace];
    // The formats, the family name, the styles, the renamed one with its new name, name ID 1 of each style afterwards, and the
    // entries whose fields change with it.
    type Case<'a> = (&'a str, &'a [SourceFormat], &'a str, Vec<Member>, (usize, &'a str), Vec<&'a str>, Vec<usize>);
    let cases: Vec<Case> = vec![
        (
            "links by name stay in their own family",
            both,
            "Fam",
            vec![REGULAR, BOLD, ("B", "Bold", true, false, None)],
            (0, "Book"),
            vec!["Fam Book", "Fam Book", "B"],
            vec![1],
        ),
        (
            "two families with the same styles",
            both,
            "Fam",
            vec![REGULAR, BOLD, ("B", "Regular", false, false, None), ("B", "Bold", true, false, Some("Regular"))],
            (2, "Book"),
            vec!["Fam", "Fam", "B Book", "B Book"],
            vec![3],
        ),
        (
            "an empty link is one to the family's Regular",
            designspace,
            "Fam",
            vec![REGULAR, ("", "Black", true, false, Some(""))],
            (0, "Text"),
            vec!["Fam Text", "Fam Text"],
            vec![1],
        ),
        (
            "an empty link is none to the style of the name",
            designspace,
            "Fam",
            vec![REGULAR, ("", "Display", false, false, None), ("", "Display Bold", true, false, Some(""))],
            (1, "Show"),
            vec!["Fam", "Fam Show", "Fam"],
            vec![],
        ),
        (
            "a link to Regular is one, whatever the name says",
            both,
            "Fam",
            vec![REGULAR, LIGHT, ("", "Light Italic", false, true, Some("Regular"))],
            (0, "Book"),
            vec!["Fam Book", "Fam Light", "Fam Book"],
            vec![2],
        ),
        (
            "the italic of a light whose link says Regular",
            both,
            "Fam",
            vec![REGULAR, LIGHT, ("", "Light Italic", false, true, Some("Regular"))],
            (1, "Thin"),
            vec!["Fam", "Fam Thin", "Fam"],
            vec![],
        ),
        (
            "a regular that gets the name Regular",
            both,
            "Fam",
            vec![("", "Text", false, false, None), ("", "Black", true, false, Some("Text")), ("", "Text Italic", false, true, None)],
            (0, "Regular"),
            vec!["Fam", "Fam", "Fam"],
            vec![1, 2],
        ),
        ("a bold with a name of its own", both, "Fam", vec![REGULAR, BOLD, LIGHT], (1, "Heavy"), vec!["Fam", "Fam", "Fam Light"], vec![]),
        (
            "an italic with a name of its own",
            both,
            "Fam",
            vec![REGULAR, LIGHT, ("", "Light Italic", false, true, None)],
            (2, "Light Slanted"),
            vec!["Fam", "Fam Light", "Fam Light"],
            vec![],
        ),
        (
            "four styles of one family",
            both,
            "Fam",
            vec![REGULAR, BOLD, ("", "Italic", false, true, None), ("", "Bold Italic", true, true, Some("Regular"))],
            (0, "Book"),
            vec!["Fam Book", "Fam Book", "Fam Book", "Fam Book"],
            vec![1, 2, 3],
        ),
        (
            "a bold and an italic without a regular",
            both,
            "Fam",
            vec![REGULAR, ("", "Light Bold", true, false, None), ("", "Light Italic", false, true, None)],
            (1, "Strong"),
            vec!["Fam", "Fam Light", "Fam Light"],
            vec![],
        ),
        ("a bold alone", both, "Fam", vec![REGULAR, ("", "Light Bold", true, false, None)], (1, "Thin Bold"), vec!["Fam", "Fam Thin"], vec![]),
        (
            "a bold alone whose new name doesn't say that it is one",
            both,
            "Fam",
            vec![REGULAR, BOLD, ("", "Light Bold", true, false, None)],
            (2, "Heavy"),
            vec!["Fam", "Fam", "Fam Heavy"],
            vec![],
        ),
        (
            "nothing to keep",
            both,
            "Fam",
            vec![REGULAR, BOLD, LIGHT, ("", "Medium", false, false, None)],
            (3, "Semibold"),
            vec!["Fam", "Fam", "Fam Light", "Fam Semibold"],
            vec![],
        ),
        (
            "a style-linked family stated over the link",
            glyphs,
            "Fam",
            vec![LIGHT, ("map:Fam Light", "Heavy", true, false, Some("Text"))],
            (0, "Thin"),
            vec!["Fam Thin", "Fam Thin"],
            vec![1],
        ),
        (
            "a font without a family name of its own",
            both,
            "Untitled",
            vec![REGULAR, BOLD],
            (0, "Book"),
            vec!["Untitled Book", "Untitled Book"],
            vec![1],
        ),
        (
            "a bold with a name of its own, without a family name",
            both,
            "Untitled",
            vec![REGULAR, BOLD],
            (1, "Heavy"),
            vec!["Untitled", "Untitled"],
            vec![],
        ),
    ];
    for (what, formats, family, before, (index, name), after, changed) in cases {
        for format in formats {
            let what = format!("{what} ({format:?})");
            let mut s = font(before.iter().map(member).collect());
            s.edit("Source", |font| {
                font.family_name = family.into();
                font.source.format = *format;
                Ok(())
            })
            .unwrap();
            let was = Arc::clone(&s.doc().unwrap().font);
            let old = slots(&mut s);
            run(&mut s, "font.instance.set", json!({"instances": [index], "styleName": name}));
            let now = Arc::clone(&s.doc().unwrap().font);
            let new = slots(&mut s);
            assert_eq!(new.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), after, "{what}");
            assert_eq!(groups(&new), groups(&old), "{what}");
            for (i, (old, new)) in old.iter().zip(&new).enumerate() {
                let own = if i == index { name.to_string() } else { old.3.clone() };
                assert_eq!((&new.1, &new.2, &new.3, new.4), (&old.1, &old.2, &own, old.4), "{what}: style {i}");
            }
            let touched: Vec<usize> = (0..now.instances.len()).filter(|i| *i != index && now.instances[*i] != was.instances[*i]).collect();
            assert_eq!(touched, changed, "{what}");
            run(&mut s, "edit.undo", json!({}));
            assert!(*s.doc().unwrap().font == *was, "{what}: one undo step");
        }
    }
}

/// `map:` before a family is one that styleMapFamilyNames states.
fn member((family, name, is_bold, is_italic, link): &Member) -> Instance {
    let mut inst = Instance { is_bold: *is_bold, is_italic: *is_italic, link_style: link.map(str::to_string), ..instance(name) };
    match family.strip_prefix("map:") {
        Some(map) => inst.properties.set("styleMapFamilyNames", map, true),
        None if !family.is_empty() => inst.properties.set("familyNames", family, true),
        None => {}
    }
    inst
}

/// A bold whose name doesn't say so stays the bold of Regular through names, a new family name and a new link, and what
/// an edit says of a style stands.
#[test]
fn a_bold_of_regular_keeps_its_place_until_an_edit_gives_it_another() {
    let families = |s: &mut Session| slots(s).into_iter().map(|x| x.0).collect::<Vec<_>>();
    let member_of = |s: &mut Session, i: usize| {
        let i = list(s)[i].clone();
        (i["name"].as_str().unwrap().to_string(), i["linkStyle"].clone())
    };
    let started = || font(vec![instance("Regular"), Instance { is_bold: true, ..instance("Bold") }, instance("Light")]);
    let set = |s: &mut Session, params: Value| run(s, "font.instance.set", params);

    let mut s = started();
    set(&mut s, json!({"instances": [1], "styleName": "Heavy"}));
    assert_eq!(member_of(&mut s, 1), ("Heavy".to_string(), Value::Null));
    assert_eq!(families(&mut s), ["Test Sans", "Test Sans", "Test Sans Light"]);
    run(&mut s, "font.info.set", json!({"scope": "font", "values": {"familyName": "Fam"}}));
    assert_eq!(families(&mut s), ["Fam", "Fam", "Fam Light"], "a new family name");
    set(&mut s, json!({"instances": [0], "styleName": "Book"}));
    assert_eq!(member_of(&mut s, 1), ("Heavy".to_string(), json!("Book")));
    assert_eq!(families(&mut s), ["Fam Book", "Fam Book", "Fam Light"], "a new name of the regular");
    set(&mut s, json!({"instances": [0], "styleName": "Regular"}));
    assert_eq!(families(&mut s), ["Fam", "Fam", "Fam Light"]);
    set(&mut s, json!({"instances": [1], "linkStyle": "Light"}));
    assert_eq!(families(&mut s), ["Fam", "Fam Light", "Fam Light"], "a link given later");

    for (said, family) in
        [(json!({"linkStyle": "Light"}), "Test Sans Light"), (json!({"linkStyle": ""}), "Test Sans"), (json!({"isBold": false}), "Test Sans Heavy")]
    {
        let mut s = started();
        let mut params = json!({"instances": [1], "styleName": "Heavy"});
        params.as_object_mut().unwrap().extend(said.as_object().unwrap().clone());
        set(&mut s, params);
        assert_eq!(families(&mut s)[1], family, "{said}");
    }

    // The exported name of a style can be a field of its own.
    let mut s = started();
    run(&mut s, "font.info.addField", json!({"scope": "instance", "targets": [0], "key": "styleNames", "value": "Book"}));
    assert_eq!(families(&mut s), ["Test Sans Book", "Test Sans Book", "Test Sans Light"]);
    run(&mut s, "font.info.removeField", json!({"scope": "instance", "targets": [0], "keys": ["styleNames"]}));
    assert_eq!(families(&mut s), ["Test Sans", "Test Sans", "Test Sans Light"]);
}

/// The family name of a new font, or an empty one, is never written into a style. Where a style can't stay in its family
/// without that, a warning says so.
#[test]
fn no_style_states_a_family_the_font_has_no_name_for() {
    let place = |s: &Session| {
        let inst = &s.font().unwrap().instances[1];
        let stated = inst.properties.get("styleMapFamilyNames").is_some() || inst.params.get("styleMapFamilyName").is_some();
        (inst.link_style.clone(), stated)
    };
    let warned = |out: &Value| out["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("no longer exports"));
    let started = |family: &str| {
        let mut s = font(vec![instance("Regular"), Instance { is_bold: true, ..instance("Bold") }]);
        s.edit("Source", |font| {
            font.family_name = family.into();
            Ok(())
        })
        .unwrap();
        s
    };
    let heavy = json!({"instances": [1], "styleName": "Heavy"});
    // No document has a name of blanks alone: the model refuses it, and a file that states one is read as unnamed.
    for family in ["", "Untitled", " Untitled ", "Fam"] {
        let mut s = started(family);
        let out = run(&mut s, "font.instance.set", heavy.clone());
        assert_eq!((place(&s), warned(&out)), ((None, false), false), "`{family}`: {out}");
    }
    // A style that is neither bold nor italic is in the family of Regular only where a field says it.
    let mut s = started("Fam");
    s.edit("Medium", |font| {
        let medium = &mut Arc::make_mut(&mut font.instances)[1];
        (medium.name, medium.is_bold) = ("Medium".into(), false);
        medium.properties.set("styleMapFamilyNames", "Fam", true);
        Ok(())
    })
    .unwrap();
    let out = run(&mut s, "font.info.set", json!({"scope": "font", "values": {"familyName": "Untitled"}}));
    assert_eq!((place(&s), warned(&out)), ((Some("Regular".to_string()), false), true));
}

/// Regular, a bold called `bold` and Light in a `.glyphs` document of the family `family`. With `stated` the bold states
/// the family "Test Sans"; it has no Link Style.
fn three(family: &str, bold: &str, stated: bool) -> Font {
    let mut bold = Instance { is_bold: true, ..instance(bold) };
    if stated {
        bold.properties.set("styleMapFamilyNames", "Test Sans", true);
    }
    let mut out = font(vec![instance("Regular"), bold, instance("Light")]).font().unwrap().clone();
    out.family_name = family.into();
    out.source.format = SourceFormat::Glyphs;
    out
}

fn opened(font: Font) -> Session {
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

fn families(s: &mut Session) -> Vec<String> {
    slots(s).into_iter().map(|x| x.0).collect()
}

fn rename(s: &mut Session, from: &str, to: &str) {
    run(s, "font.instance.set", json!({"instances": [from], "styleName": to}));
}

/// The change of the document to the file at `path` whose field ends with `field`.
fn change_to(s: &mut Session, path: &std::path::Path, field: &str) -> Value {
    let found = run(s, "document.compareWithFile", json!({"path": path}));
    let is = |c: &&Value| c["field"].as_str().is_some_and(|f| f.ends_with(field));
    found["changes"].as_array().unwrap().iter().find(is).unwrap_or_else(|| panic!("no {field} in {found}"))["id"].clone()
}

/// A bold that only a field links to Regular, and one whose source states its family, go along with a new family name,
/// in whatever way the font gets it.
#[test]
fn a_family_name_given_in_any_way_keeps_the_style_linked_families() {
    type Way = fn(&mut Session, &std::path::Path);
    // Takes one row of Compare Fonts from a second document, which `change` made of the unnamed one.
    fn taken_over(s: &mut Session, key: &str, change: impl FnOnce(&mut Font)) {
        let mut other = three("Test Sans", "Bold", false);
        change(&mut other);
        s.add_document(other, None).unwrap();
        run(s, "document.activate", json!({"index": 0}));
        let row = json!({"category": "fontInfo", "key": key});
        run(s, "compareFonts.useRight", json!({"left": {"document": 0}, "right": {"document": 1}, "row": row}));
    }
    let ways: [(&str, Way); 9] = [
        ("the field", |s, _| {
            run(s, "font.info.set", json!({"scope": "font", "values": {"familyName": "Port"}}));
        }),
        ("a field for languages", |s, _| {
            run(s, "font.info.addField", json!({"scope": "font", "key": "familyNames", "value": "Port"}));
        }),
        ("a pasted row", |s, _| {
            run(s, "font.info.pasteRows", json!({"rows": [{"kind": "field", "key": "familyName", "value": "Port"}]}));
        }),
        ("the name of another font", |s, _| taken_over(s, "familyName", |other| other.family_name = "Port".into())),
        ("the names of another font for languages", |s, _| {
            taken_over(s, "property:familyNames", |other| Arc::make_mut(&mut other.info).properties.set("familyNames", "Port", true));
        }),
        ("the parameter of another font", |s, _| {
            taken_over(s, "parameter:familyName", |other| {
                Arc::make_mut(&mut other.info).params.set("familyName", Plist::String(Str::new("Port")));
            });
        }),
        ("a merge", |s, dir| {
            let path = dir.join("Merged.glyphcraft");
            run(&mut opened(three("Port", "Bold", false)), "file.saveAs", json!({"path": path}));
            let id = change_to(s, &path, "familyName");
            run(s, "document.mergeFromFile", json!({"path": path, "take": [id]}));
        }),
        ("the information another program changed", |s, dir| {
            let path = dir.join("Shared.glyphcraft");
            run(s, "file.saveAs", json!({"path": path}));
            let mut other = Session::new();
            run(&mut other, "file.open", json!({"path": path}));
            run(&mut other, "font.info.set", json!({"scope": "font", "values": {"familyName": "Port"}}));
            run(&mut other, "file.save", json!({}));
            run(s, "file.reviewExternalChanges", json!({"accept": [{"part": "info"}]}));
        }),
        ("a designspace saved under another name", |s, dir| {
            run(s, "file.saveAs", json!({"path": dir.join("Port.designspace"), "familyName": "Port"}));
        }),
    ];
    for (n, (what, way)) in ways.into_iter().enumerate() {
        for (bold, stated) in [("Bold", false), ("Bold", true), ("Heavy", true)] {
            let what = format!("{what}, {bold}, stated: {stated}");
            let mut s = opened(three("Test Sans", bold, stated));
            if !stated {
                rename(&mut s, bold, "Heavy");
            }
            assert_eq!(families(&mut s), ["Test Sans", "Test Sans", "Test Sans Light"], "{what}");
            let old = slots(&mut s);
            way(&mut s, &temp_dir(&format!("family-name-{n}-{bold}-{stated}")));
            assert_eq!(families(&mut s), ["Port", "Port", "Port Light"], "{what}");
            let style = |x: &Slot| (x.1.clone(), x.4);
            assert_eq!(slots(&mut s).iter().map(style).collect::<Vec<_>>(), old.iter().map(style).collect::<Vec<_>>(), "{what}");
        }
    }
}

/// A merge that takes everything gives the font of the file, also where that font lost its bold; one that takes a part
/// keeps the families, and so does one into a document that renamed the bold since.
#[test]
fn a_merge_keeps_the_style_linked_families_unless_it_takes_everything() {
    let dir = temp_dir("family-merges");
    // A bold that kept the old family, as a program leaves it that knows nothing of the field.
    let document = three("Test Sans", "Heavy", true);
    let mut other = document.clone();
    other.family_name = "Port".into();
    other.version_major = 7;
    let path = dir.join("Stale.glyphcraft");
    run(&mut opened(other.clone()), "file.saveAs", json!({"path": path}));

    let mut s = opened(document.clone());
    run(&mut s, "document.mergeFromFile", json!({"path": path, "take": "all"}));
    assert_eq!(families(&mut s), ["Port", "Test Sans", "Port Light"], "everything");
    assert_eq!(s.font().unwrap().instances, other.instances);
    let mut s = opened(document.clone());
    let id = change_to(&mut s, &path, "familyName");
    run(&mut s, "document.mergeFromFile", json!({"path": path, "take": [id]}));
    assert_eq!(families(&mut s), ["Port", "Port", "Port Light"], "the family name alone");

    // The same from another program.
    for (renamed, wanted) in [(false, ["Port", "Test Sans", "Port Light"]), (true, ["Port", "Port", "Port Light"])] {
        let path = dir.join(format!("Shared-{renamed}.glyphcraft"));
        run(&mut opened(if renamed { three("Test Sans", "Bold", false) } else { document.clone() }), "file.saveAs", json!({"path": path}));
        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": path}));
        let mut other = Session::new();
        run(&mut other, "file.open", json!({"path": path}));
        other
            .edit("Another program", |font| {
                font.family_name = "Port".into();
                Ok(())
            })
            .unwrap();
        run(&mut other, "file.save", json!({}));
        if renamed {
            rename(&mut s, "Bold", "Heavy");
        }
        run(&mut s, "file.reviewExternalChanges", json!({"accept": "all"}));
        assert_eq!(families(&mut s), wanted, "renamed here: {renamed}");
    }

    // The family name and the styles of that program, without its drawings: the names the styles state go with the family too.
    let path = dir.join("Partly.glyphcraft");
    let mut stated = three("Test Sans", "Bold", false);
    Arc::make_mut(&mut stated.instances)[2].properties.set("postscriptFontName", "TestSans-Light", false);
    run(&mut opened(stated), "file.saveAs", json!({"path": path}));
    let (mut s, mut other) = (Session::new(), Session::new());
    run(&mut s, "file.open", json!({"path": path}));
    run(&mut other, "file.open", json!({"path": path}));
    other
        .edit("Another program", |font| {
            font.family_name = "Port".into();
            Arc::make_mut(&mut font.instances)[2].is_italic = true;
            font.glyph_mut("space").unwrap().layers[0].width += 10.0;
            Ok(())
        })
        .unwrap();
    run(&mut other, "file.save", json!({}));
    run(&mut s, "file.reviewExternalChanges", json!({"accept": [{"part": "info"}, {"part": "instances"}]}));
    let light = &s.font().unwrap().instances[2];
    assert_eq!((light.is_italic, light.properties.value("postscriptFontName")), (true, Some("Port-Light")));

    // The new name of the regular without the new link of its bold.
    let mut book = opened(three("Test Sans", "Bold", false));
    rename(&mut book, "Regular", "Book");
    let path = dir.join("Book.glyphcraft");
    run(&mut book, "file.saveAs", json!({"path": path}));
    let mut s = opened(three("Test Sans", "Bold", false));
    let id = change_to(&mut s, &path, "Regular/name");
    run(&mut s, "document.mergeFromFile", json!({"path": path, "take": [id]}));
    assert_eq!(families(&mut s), ["Test Sans Book", "Test Sans Book", "Test Sans Light"]);

    // The new names of the family and the regular, without that link.
    let mut book = opened(three("Port", "Bold", false));
    rename(&mut book, "Regular", "Book");
    let path = dir.join("Port Book.glyphcraft");
    run(&mut book, "file.saveAs", json!({"path": path}));
    let mut s = opened(three("Test Sans", "Bold", false));
    let ids = ["familyName", "Regular/name"].map(|field| change_to(&mut s, &path, field));
    run(&mut s, "document.mergeFromFile", json!({"path": path, "take": ids}));
    assert_eq!(families(&mut s), ["Port Book", "Port Book", "Port Light"]);
}

/// The copy of a style that is linked to another one is a style of its own: its family has no second bold or italic.
#[test]
fn a_copy_of_a_linked_style_is_a_style_of_its_own() {
    let path = temp_dir("linked-copies").join("Heavy.glyphcraft");
    let mut stated = three("Test Sans", "Heavy", true);
    Arc::make_mut(&mut stated.instances)[1].link_style = Some("Regular".into());
    run(&mut opened(stated), "file.saveAs", json!({"path": path}));

    // No field says it: a bold whose name doesn't say so is the bold of Regular.
    let mut s = opened(three("Test Sans", "Heavy", false));
    run(&mut s, "font.instance.duplicate", json!({"instances": ["Heavy"]}));
    assert_eq!(names(&mut s), ["Regular", "Heavy", "Heavy copy", "Light"]);
    let made = slots(&mut s);
    assert_eq!(groups(&made), [vec![0, 1], vec![0, 1], vec![2], vec![3]]);
    assert_eq!((made[2].0.as_str(), made[2].1.as_str()), ("Test Sans Heavy copy", "Regular"));

    // An italic stays one.
    for link in [None, Some("Light")] {
        let mut font = three("Test Sans", "Slanted", false);
        let slanted = &mut Arc::make_mut(&mut font.instances)[1];
        (slanted.is_bold, slanted.is_italic, slanted.link_style) = (false, true, link.map(str::to_string));
        let mut s = opened(font);
        run(&mut s, "font.instance.duplicate", json!({"instances": ["Slanted"]}));
        let copy = &slots(&mut s)[2];
        assert_eq!((copy.0.as_str(), copy.1.as_str()), ("Test Sans Slanted copy", "Italic"), "{link:?}");
    }

    // A project's copies keep the name.
    let mut s = Session::new();
    run(&mut s, "file.newProject", json!({"font": path}));
    run(&mut s, "project.duplicateInstances", json!({"instances": ["Heavy"]}));
    let styles = &s.projects()[0].data.instances;
    let linked = |i: &Instance| (i.name.clone(), i.link_style.is_some(), i.properties.get("styleMapFamilyNames").is_some());
    assert_eq!((linked(&styles[1]), linked(&styles[2])), (("Heavy".to_string(), true, true), ("Heavy".to_string(), false, false)));
}

#[test]
fn a_style_on_a_master_moves_with_it_and_its_weight_class_follows() {
    let mut s = family(&["wght"], &[("Regular", &[400.0]), ("Bold", &[710.0])]);
    run(&mut s, "font.instance.add", json!({"styleName": "Bold", "axes": {"wght": 710}}));
    run(&mut s, "font.instance.add", json!({"styleName": "Between", "weightClass": 600, "axes": {"wght": 600}}));
    let taken = |s: &mut Session| list(s).iter().map(|i| (i["axes"]["wght"].clone(), i["weightClass"].clone())).collect::<Vec<_>>();
    let before = taken(&mut s);
    assert_eq!(before, [(json!(600), json!(600)), (json!(710), json!(710))]);

    run(&mut s, "font.master.setAxisLocation", json!({"masters": [1], "location": {"wght": 720}}));
    assert_eq!(taken(&mut s), [(json!(600), json!(600)), (json!(720), json!(720))]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(taken(&mut s), before, "one step");
}
